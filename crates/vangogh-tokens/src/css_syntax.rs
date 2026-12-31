//! A small CSS reader: just enough structure to find custom properties in a real stylesheet.
//!
//! It reads blocks (`prelude { … }`, at any depth) and declarations (`name: value;`), keeping
//! strings intact (a `/*` or `;` inside a string is text) and dropping comments, except that a
//! comment on the same line right after a declaration's `;` is kept as that declaration's
//! comment (`--paper: #fffffe; /* page base */`). At-statements (`@import …;`) are skipped.
//! Values are kept as written (comments become a space), for the value parser.

use crate::Error;

/// One item of a block.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Item {
    /// `prelude { … }`: a rule (`:root`) or an at-rule with a block (`@theme`, `@media …`).
    Block { prelude: String, line: usize, items: Vec<Item> },
    /// `name: value`.
    Decl { name: String, value: String, line: usize, comment: Option<String> },
}

/// Blocks nest at most this deep (real stylesheets: a handful). Reading recurses per block, so
/// a pathological file must be an error, not a stack overflow.
const MAX_DEPTH: usize = 64;

/// The items of a stylesheet, or the first syntax error (an unclosed or unexpected brace, or
/// blocks nested deeper than [`MAX_DEPTH`]).
pub(crate) fn parse(text: &str) -> Result<Vec<Item>, Error> {
    let mut r = Reader { s: text.chars().collect(), i: 0, line: 1, depth: 0 };
    r.items(None)
}

fn syntax(line: usize, message: impl Into<String>) -> Error {
    Error::Css { at: format!("line {line}"), message: message.into() }
}

struct Reader {
    s: Vec<char>,
    i: usize,
    line: usize,
    /// Blocks open around the reader.
    depth: usize,
}

impl Reader {
    fn peek(&self, k: usize) -> Option<char> {
        self.s.get(self.i + k).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.s.get(self.i).copied()?;
        self.i += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    fn at_comment(&self) -> bool {
        self.peek(0) == Some('/') && self.peek(1) == Some('*')
    }

    /// Consume a comment (at `/*`) and return its text.
    fn comment(&mut self) -> String {
        self.i += 2;
        let mut out = String::new();
        while self.peek(0).is_some() && !self.at_comment_end() {
            out.push(self.bump().expect("not at the end"));
        }
        self.i = (self.i + 2).min(self.s.len());
        out
    }

    fn at_comment_end(&self) -> bool {
        self.peek(0) == Some('*') && self.peek(1) == Some('/')
    }

    fn skip_space_and_comments(&mut self) {
        loop {
            match self.peek(0) {
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                Some('/') if self.at_comment() => {
                    self.comment();
                }
                _ => return,
            }
        }
    }

    /// The items up to the closing `}` of the block that opened on `open` (or the end of input
    /// at the top level).
    fn items(&mut self, open: Option<usize>) -> Result<Vec<Item>, Error> {
        let mut items = Vec::new();
        loop {
            self.skip_space_and_comments();
            match self.peek(0) {
                None => {
                    return match open {
                        Some(line) => Err(syntax(line, "this block is never closed (missing '}')")),
                        None => Ok(items),
                    };
                }
                Some('}') => {
                    let line = self.line;
                    self.bump();
                    return match open {
                        Some(_) => Ok(items),
                        None => Err(syntax(line, "unexpected '}'")),
                    };
                }
                Some(_) => {}
            }
            let line = self.line;
            let text = self.chunk();
            match self.peek(0) {
                Some('{') => {
                    if self.depth == MAX_DEPTH {
                        return Err(syntax(line, format!("blocks nest deeper than {MAX_DEPTH} levels")));
                    }
                    self.bump();
                    self.depth += 1;
                    let inner = self.items(Some(line))?;
                    self.depth -= 1;
                    items.push(Item::Block { prelude: text.trim().to_string(), line, items: inner });
                }
                Some(';') => {
                    self.bump();
                    let comment = self.trailing_comment();
                    items.extend(decl(&text, line, comment));
                }
                // `}` or the end: a last declaration without `;`.
                _ => items.extend(decl(&text, line, None)),
            }
        }
    }

    /// Text up to the next `;`, `{` or `}` outside strings, parentheses and brackets, with
    /// comments replaced by a space.
    fn chunk(&mut self) -> String {
        let mut out = String::new();
        let mut depth = 0usize;
        while let Some(c) = self.peek(0) {
            match c {
                ';' | '{' | '}' if depth == 0 => break,
                '/' if self.at_comment() => {
                    self.comment();
                    out.push(' ');
                }
                '"' | '\'' => self.string(c, &mut out),
                '(' | '[' => {
                    depth += 1;
                    out.push(self.bump().expect("peeked"));
                }
                ')' | ']' => {
                    depth = depth.saturating_sub(1);
                    out.push(self.bump().expect("peeked"));
                }
                _ => out.push(self.bump().expect("peeked")),
            }
        }
        out
    }

    /// Copy a string literal (with its quotes and escapes) into `out`.
    fn string(&mut self, quote: char, out: &mut String) {
        out.push(self.bump().expect("at the quote"));
        while let Some(c) = self.bump() {
            out.push(c);
            if c == '\\' {
                if let Some(e) = self.bump() {
                    out.push(e);
                }
            } else if c == quote || c == '\n' {
                return;
            }
        }
    }

    /// A comment on the rest of this line (only spaces before it).
    fn trailing_comment(&mut self) -> Option<String> {
        let mut k = 0;
        while matches!(self.peek(k), Some(' ' | '\t')) {
            k += 1;
        }
        if self.peek(k) == Some('/') && self.peek(k + 1) == Some('*') {
            self.i += k;
            let text = self.comment();
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            return (!text.is_empty()).then_some(text);
        }
        None
    }
}

/// A declaration from `name: value` (none for an at-statement or text without a colon).
fn decl(text: &str, line: usize, comment: Option<String>) -> Option<Item> {
    let text = text.trim();
    if text.starts_with('@') {
        return None;
    }
    let (name, value) = text.split_once(':')?;
    Some(Item::Decl { name: name.trim().to_string(), value: value.trim().to_string(), line, comment })
}

/// Split `s` on `sep` at the top level (outside strings and parentheses); parts are trimmed and
/// empty parts dropped.
pub(crate) fn split_top(s: &str, sep: impl Fn(char) -> bool) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut quote, mut escaped, mut start) = (0usize, None::<char>, false, 0);
    for (i, c) in s.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            c if depth == 0 && sep(c) => {
                parts.push(s[start..i].trim());
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    parts.push(s[start..].trim());
    parts.retain(|p| !p.is_empty());
    parts
}

/// The contents of a CSS string literal (`"…"` or `'…'`, the whole of `s`), escapes decoded.
pub(crate) fn unquote(s: &str) -> Option<String> {
    let quote = s.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let inner = s.strip_prefix(quote)?.strip_suffix(quote)?;
    let mut out = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        if c == quote {
            return None; // an unescaped quote: more than one string
        }
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            None => return None,
            Some('\n') => {} // a line continuation
            Some(h) if h.is_ascii_hexdigit() => {
                let mut hex = String::from(h);
                while hex.len() < 6 && chars.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                    hex.push(chars.next().expect("peeked"));
                }
                if chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
                let code = u32::from_str_radix(&hex, 16).expect("hex digits");
                out.push(char::from_u32(code).filter(|&c| c != '\0').unwrap_or('\u{FFFD}'));
            }
            Some(e) => out.push(e),
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_blocks_declarations_and_trailing_comments() {
        let css = "@import url('a;b');\n@source '../**/*.{astro}';\n/* x { */ :root {\n  --a: 1px; /* page\n base */\n  --b: url(\"x;y\") ;\n  .n { color: red }\n  --c: 2\n}\n";
        let items = parse(css).unwrap();
        assert_eq!(items.len(), 1);
        let Item::Block { prelude, line, items } = &items[0] else { panic!() };
        assert_eq!((prelude.as_str(), *line), (":root", 3));
        let decl = |i: usize| match &items[i] {
            Item::Decl { name, value, line, comment } => (name.as_str(), value.as_str(), *line, comment.clone()),
            other => panic!("{other:?}"),
        };
        assert_eq!(decl(0), ("--a", "1px", 4, Some("page base".into())));
        assert_eq!(decl(1), ("--b", "url(\"x;y\")", 6, None));
        assert!(matches!(&items[2], Item::Block { prelude, .. } if prelude == ".n"));
        assert_eq!(decl(3), ("--c", "2", 8, None));
    }

    #[test]
    fn reports_unbalanced_braces() {
        assert_eq!(
            parse(":root {\n --a: 1;").unwrap_err().to_string(),
            "line 1: this block is never closed (missing '}')"
        );
        assert_eq!(parse("a {}\n}").unwrap_err().to_string(), "line 2: unexpected '}'");
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_stack_overflow() {
        let deep = |n: usize| format!("{}--a: 1;{}", "a {".repeat(n), "}".repeat(n));
        assert!(parse(&deep(MAX_DEPTH)).is_ok());
        assert_eq!(
            parse(&deep(MAX_DEPTH + 1)).unwrap_err().to_string(),
            format!("line 1: blocks nest deeper than {MAX_DEPTH} levels")
        );
        // A hostile upload: hundreds of thousands of `{`.
        assert!(parse(&"a {".repeat(300_000)).is_err());
    }

    #[test]
    fn splits_and_unquotes() {
        assert_eq!(split_top("'A, B', serif , rgb(1, 2, 3)", |c| c == ','), ["'A, B'", "serif", "rgb(1, 2, 3)"]);
        assert_eq!(split_top("inset  0 1px var(--x)", char::is_whitespace), ["inset", "0", "1px", "var(--x)"]);
        assert_eq!(unquote("\"a\\\"b\\\\c\\a d\"").as_deref(), Some("a\"b\\c\nd"));
        assert_eq!(unquote("'x'").as_deref(), Some("x"));
        assert_eq!(unquote("\"a\" \"b\""), None);
        assert_eq!(unquote("x"), None);
    }
}
