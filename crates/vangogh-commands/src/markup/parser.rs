//! Parse elements and preserve source locations for validation errors.
use super::{CommandError, attrs::Keyword, ds};
use vangogh_geometry::path::PathError;

const MAX_MARKUP: usize = 256 * 1024;
const MAX_ELEMENTS: usize = 2000;
/// Deepest element nesting in one markup (the document allows vangogh_doc::MAX_TREE_DEPTH levels).
const MAX_NESTING: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Pos {
    pub(super) line: u32,
    col: u32,
    // A markup request is bounded at 256 KiB. The byte range includes
    // the attribute name and value, even with JSX braces or comments.
    start: u32,
    end: u32,
    literal: u32,
}

impl std::fmt::Display for Pos {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}, column {} (bytes {}..{})", self.line, self.col, self.start, self.end)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Value {
    Str(String),
    Num(f64),
    Flag,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Element {
    pub(super) tag: String,
    pub(super) pos: Pos,
    pub(super) attrs: Vec<(String, Value, Pos)>,
    pub(super) children: Vec<Element>,
    pub(super) text: Option<String>,
    /// Its design-system attributes, taken out by [`ds::prepare`].
    pub(super) ds: ds::Ds,
}

struct Parser<'a> {
    src: &'a str,
    i: usize,
    line: u32,
    col: u32,
    count: usize,
    /// Elements open around the one being parsed.
    depth: usize,
}

pub(super) fn err(pos: Pos, msg: impl Into<String>) -> CommandError {
    let mut message = format!("line {}, column {}: {}", pos.line, pos.col, msg.into());
    if pos.end > pos.start {
        message.push_str(&format!(" (bytes {}..{})", pos.start, pos.end));
    }
    CommandError::invalid(message)
}

/// The SVG lexer points into the decoded path. Advance through the original
/// literal only on failure. A backslash plus its escaped byte yielded one byte,
/// and the literal offset already skips any JSX braces and comments.
pub(super) fn path_error(source: &str, attr: Pos, e: PathError) -> CommandError {
    let origin = attr.literal as usize;
    let message = format!("d: {}", e.message);
    if source.as_bytes().get(origin) != Some(&b'"') {
        return err(attr, message);
    }
    let raw = |decoded: usize| {
        let mut at = origin + 1;
        for _ in 0..decoded {
            at += 1 + usize::from(source.as_bytes()[at] == b'\\');
        }
        at
    };
    let start = raw(e.bytes.start);
    let before = &source[attr.start as usize..start];
    let mut pos = attr;
    pos.start = start as u32;
    pos.end = raw(e.bytes.end) as u32;
    for ch in before.chars() {
        if ch == '\n' {
            pos.line += 1;
            pos.col = 1;
        } else {
            pos.col += 1;
        }
    }
    err(pos, message)
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Parser { src, i: 0, line: 1, col: 1, count: 0, depth: 0 }
    }

    fn pos(&self) -> Pos {
        Pos { line: self.line, col: self.col, start: self.i as u32, end: self.i as u32, literal: self.i as u32 }
    }

    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.i).copied()
    }

    fn starts(&self, s: &str) -> bool {
        self.src.as_bytes()[self.i..].starts_with(s.as_bytes())
    }

    fn bump(&mut self) -> Option<u8> {
        let c = self.peek()?;
        self.i += 1;
        if c == b'\n' {
            self.line += 1;
            self.col = 1;
        } else if c & 0xC0 != 0x80 {
            // Count characters, not UTF-8 continuation bytes.
            self.col += 1;
        }
        Some(c)
    }

    /// Whitespace and `{/* comments */}` between elements.
    fn skip_space(&mut self) -> Result<(), CommandError> {
        loop {
            while self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
                self.bump();
            }
            if self.starts("{/*") {
                let start = self.pos();
                while !self.starts("*/}") {
                    if self.bump().is_none() {
                        return Err(err(start, "a {/* comment */} is never closed"));
                    }
                }
                for _ in 0..3 {
                    self.bump();
                }
            } else {
                return Ok(());
            }
        }
    }

    fn ident(&mut self) -> &'a str {
        let start = self.i;
        while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-') {
            self.bump();
        }
        &self.src[start..self.i]
    }

    fn elements(&mut self, closing: Option<&str>) -> Result<Vec<Element>, CommandError> {
        let mut out = vec![];
        loop {
            self.skip_space()?;
            match self.peek() {
                None => {
                    if let Some(tag) = closing {
                        return Err(err(self.pos(), format!("<{tag}> is never closed (expected </{tag}>)")));
                    }
                    return Ok(out);
                }
                Some(b'<') if self.starts("</") => {
                    let pos = self.pos();
                    self.bump();
                    self.bump();
                    let name = self.ident();
                    self.skip_space()?;
                    if self.bump() != Some(b'>') {
                        return Err(err(pos, format!("expected > after </{name}")));
                    }
                    return match closing {
                        Some(tag) if tag == name => Ok(out),
                        Some(tag) => Err(err(pos, format!("found </{name}> but <{tag}> is still open"))),
                        None => Err(err(pos, format!("</{name}> has no matching <{name}>"))),
                    };
                }
                Some(b'<') => out.push(self.element()?),
                Some(_) => {
                    let pos = self.pos();
                    return Err(err(pos, "expected an element like <Rect …/> (text belongs inside <Text>…</Text>)"));
                }
            }
        }
    }

    fn element(&mut self) -> Result<Element, CommandError> {
        let pos = self.pos();
        self.bump(); // <
        self.count += 1;
        if self.count > MAX_ELEMENTS {
            return Err(err(pos, format!("markup can create at most {MAX_ELEMENTS} elements at once")));
        }
        let tag = self.ident().to_owned();
        if tag.is_empty() {
            return Err(err(pos, "expected a tag name after <"));
        }
        let mut attrs = vec![];
        let mut seen = std::collections::BTreeMap::new();
        loop {
            self.skip_space()?;
            let mut apos = self.pos();
            match self.peek() {
                Some(b'/') => {
                    self.bump();
                    if self.bump() != Some(b'>') {
                        return Err(err(apos, "expected /> to end the element"));
                    }
                    return Ok(Element { tag, pos, attrs, children: vec![], text: None, ds: Default::default() });
                }
                Some(b'>') => {
                    self.bump();
                    break;
                }
                Some(c) if c.is_ascii_alphabetic() => {
                    let name = self.ident();
                    apos.end = self.i as u32;
                    self.skip_space()?;
                    let value = if self.peek() == Some(b'=') {
                        self.bump();
                        self.skip_space()?;
                        let value = self.value(name, &mut apos, false)?;
                        apos.end = self.i as u32;
                        value
                    } else {
                        Value::Flag
                    };
                    if let Some(first) = seen.insert(name, apos) {
                        return Err(err(
                            apos,
                            format!("{name} appears twice on <{tag}>. First at {first}. Give each attribute once."),
                        ));
                    }
                    attrs.push((name.to_owned(), value, apos));
                }
                None => return Err(err(pos, format!("<{tag} is never finished"))),
                Some(_) => {
                    let unexpected = self.src[self.i..].chars().next().unwrap();
                    apos.end = (self.i + unexpected.len_utf8()) as u32;
                    return Err(err(apos, format!("unexpected {unexpected:?} in <{tag}>")));
                }
            }
        }
        if tag == "Text" {
            // The content may hold inline tags (<b>, <span …>, <li> …): read up to </Text>.
            let start = self.i;
            while !self.starts("</Text") {
                if self.bump().is_none() {
                    return Err(err(pos, "<Text> is never closed (expected </Text>)"));
                }
            }
            // Kept as written: the text parser drops only line breaks around the content.
            let text = self.src[start..self.i].to_owned();
            let end = self.pos();
            self.bump();
            self.bump();
            let name = self.ident();
            self.skip_space()?;
            if name != "Text" || self.bump() != Some(b'>') {
                return Err(err(end, "expected </Text>"));
            }
            return Ok(Element { tag, pos, attrs, children: vec![], text: Some(text), ds: Default::default() });
        }
        // Nesting is bounded (the parser and every tree walk recurse; H1 R2).
        if self.depth >= MAX_NESTING {
            return Err(err(pos, format!("markup can nest elements at most {MAX_NESTING} levels deep")));
        }
        self.depth += 1;
        let children = self.elements(Some(&tag))?;
        self.depth -= 1;
        Ok(Element { tag, pos, attrs, children, text: None, ds: Default::default() })
    }

    fn value(&mut self, name: &str, attr: &mut Pos, wrapped: bool) -> Result<Value, CommandError> {
        let mut pos = self.pos();
        attr.literal = pos.start;
        match self.peek() {
            Some(b'"') => {
                self.bump();
                let mut s = Vec::new();
                loop {
                    match self.bump() {
                        Some(b'"') => break,
                        Some(b'\\') => match self.bump() {
                            Some(b'n') => s.push(b'\n'),
                            Some(c) => s.push(c),
                            None => return Err(err(pos, format!("{name}=\"… is never closed"))),
                        },
                        Some(c) => s.push(c),
                        None => return Err(err(pos, format!("{name}=\"… is never closed"))),
                    }
                }
                Ok(Value::Str(String::from_utf8_lossy(&s).into_owned()))
            }
            Some(b'{') => {
                // JSX style: x={24} (one level of braces)
                self.bump();
                self.skip_space()?;
                if self.peek() == Some(b'{') {
                    return Err(err(pos, format!("{name}={{{{…}}}}: use one pair of braces, e.g. {name}={{24}}")));
                }
                let v = self.value(name, attr, true)?;
                self.skip_space()?;
                if self.bump() != Some(b'}') {
                    return Err(err(pos, format!("expected }} after {name}={{…")));
                }
                Ok(v)
            }
            _ => {
                // Consume a complete token before deciding its type. Never
                // turn e.g. "hug-more" or a binding into a sizing keyword.
                let start = self.i;
                while let Some(c) = self.peek() {
                    if c.is_ascii_whitespace()
                        || c == b'>'
                        || (wrapped && c == b'}')
                        || self.starts("/>")
                        || self.starts("{/*")
                    {
                        break;
                    }
                    self.bump();
                }
                let s = &self.src[start..self.i];
                match s {
                    "true" => return Ok(Value::Flag),
                    "false" => return Ok(Value::Str(s.into())),
                    _ => {}
                }
                if let Ok(v) = s.parse::<f64>() {
                    return Ok(Value::Num(v));
                }
                pos.end = self.i as u32;
                if !wrapped && let Some(role) = Keyword::of(name) {
                    if role.accepts(s) {
                        return Ok(Value::Str(s.into()));
                    }
                    let sample: String = s.chars().take(48).collect();
                    return Err(err(pos, format!("{name} needs {}, got {sample:?}", role.expected(name))));
                }
                Err(err(pos, format!("{name} needs a number or a \"quoted\" value")))
            }
        }
    }
}

pub(super) fn parse(markup: &str) -> Result<Vec<Element>, CommandError> {
    if markup.len() > MAX_MARKUP {
        return Err(CommandError::invalid("markup is larger than 256 KB; split it into several calls"));
    }
    let mut p = Parser::new(markup);
    let els = p.elements(None)?;
    if els.is_empty() {
        return Err(CommandError::invalid("the markup has no elements"));
    }
    Ok(els)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_elements_attributes_text_and_comments() {
        let els = parse(
            "<Frame name=\"Card\" x=24 y={8} w=10 h=10 clip=false>\n  {/* note */}\n  <Text size=16>Hi &lt;you&gt;</Text>\n  <Rect w=1 h=2 hidden/>\n</Frame>",
        )
        .unwrap();
        assert_eq!(els.len(), 1);
        let f = &els[0];
        assert_eq!(f.tag, "Frame");
        assert_eq!(
            f.attrs[1],
            ("x".into(), Value::Num(24.0), Pos { line: 1, col: 20, start: 19, end: 23, literal: 21 })
        );
        assert_eq!(f.attrs[2].1, Value::Num(8.0));
        assert_eq!(f.attrs[5].1, Value::Str("false".into()));
        // Entities and inline tags are decoded by text_markup when the text is built.
        assert_eq!(f.children[0].text.as_deref(), Some("Hi &lt;you&gt;"));
        assert_eq!(
            f.children[1].attrs[2],
            ("hidden".into(), Value::Flag, Pos { line: 4, col: 17, start: 121, end: 127, literal: 121 })
        );
    }

    #[test]
    fn parse_errors_point_at_the_spot() {
        let e = parse("<Frame>\n  <Rect w=1 h=1/>\n").unwrap_err();
        assert!(e.message.contains("<Frame> is never closed"), "{}", e.message);
        let e = parse("<Frame>\n</Group>").unwrap_err();
        assert!(e.message.starts_with("line 2, column 1:") && e.message.contains("</Group>"), "{}", e.message);
        let e = parse("<Rect w=wide h=1/>").unwrap_err();
        assert!(e.message.contains("column 9") && e.message.contains("needs a number"), "{}", e.message);
        assert!(parse("hello").unwrap_err().message.contains("expected an element"));
        assert!(parse("   ").unwrap_err().message.contains("no elements"));
    }
}
