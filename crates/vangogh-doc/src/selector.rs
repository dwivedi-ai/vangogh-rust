//! Selector engine (TODO P4.6, docs/03 § Querying): CSS-like selectors over the layer tree, for
//! the AI's `find_layers`, the CLI and (later) plugins.
//!
//! ```text
//! Screen > Frame[name^="Card"] Text        types, attributes, combinators (space > + ~)
//! Text[font="Inter"][fontSize>=24]         fonts, numbers compare as Figma shows them (2 decimals)
//! *[fill="#1473E6"], Rect[cornerRadius]    colors as hex; a bare attribute = set (not 0/false/empty)
//! Frame[autoLayout=horizontal]:has(> Text) auto layout, :has / :not / :is
//! #3:17 > *:first-child                    ids, sibling position, :visible :hidden :locked :mask :empty
//! [name*="button" i]  [text.align=center]  `i` = ignore case; any other dotted path reads the layer's JSON
//! Instance[component="Button"][variant.size=lg]   instances by component (set or main name) and variant
//! *[bound="color/bg/*"]  Text[style="Body"]  variables bound (also through styles) and styles, `*` = any
//! Frame:detached                             frames detached from an instance
//! ```
//!
//! Children are in document order: bottom to top in the layers panel, which is the flow order of
//! an auto layout. `A + B` is the layer right after `A` in that order. `:visible`/`:locked` look
//! at ancestors too (is it drawn / can it be picked); `[visible=false]`/`[locked]` only at the
//! layer itself.

use crate::doc::Doc;
use serde_json::Value;
use std::borrow::Cow;
use std::sync::OnceLock;
use vangogh_schema::{Node, NodeId, NodeKind, Paint, ROOT_ID};

/// Longest selector accepted, in bytes.
pub const SELECTOR_MAX_LEN: usize = 2000;
/// Deepest nesting of `:not(…)`, `:is(…)`, `:has(…)`.
const MAX_NESTING: usize = 8;

/// A parse error a model (or a person) can act on: what's wrong and where.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("invalid selector at {at}: {message}")]
pub struct SelectorError {
    /// Byte offset in the selector text.
    pub at: usize,
    pub message: String,
}

/// A parsed selector list (`A, B` matches either).
#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
    alts: Vec<Complex>,
}

/// Compounds joined by combinators: `combs[i]` relates `parts[i]` (left) to `parts[i + 1]`.
#[derive(Debug, Clone, PartialEq)]
struct Complex {
    parts: Vec<Compound>,
    combs: Vec<Comb>,
}

/// A `:has(…)` argument: a complex selector relative to the layer being tested.
#[derive(Debug, Clone, PartialEq)]
struct Relative {
    comb: Comb,
    complex: Complex,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Comb {
    /// `A B`: B inside A, at any depth.
    Descendant,
    /// `A > B`: B a direct child of A.
    Child,
    /// `A + B`: B right after A among their siblings.
    Next,
    /// `A ~ B`: B somewhere after A among their siblings.
    Later,
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Compound {
    ty: Option<Type>,
    filters: Vec<Filter>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Type {
    Kind(NodeKind),
    /// A frame directly on a page.
    Screen,
    /// Rectangle, ellipse, polygon, star, line, vector or boolean.
    Shape,
}

#[derive(Debug, Clone, PartialEq)]
enum Filter {
    Id(NodeId),
    Attr(Attr),
    State(State),
    Not(Vec<Complex>),
    Is(Vec<Complex>),
    Has(Vec<Relative>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Visible,
    Hidden,
    Locked,
    Mask,
    Empty,
    /// A frame detached from an instance (`detachedFrom`).
    Detached,
    FirstChild,
    LastChild,
    OnlyChild,
}

#[derive(Debug, Clone, PartialEq)]
struct Attr {
    name: AttrName,
    test: Option<(Op, Operand)>,
    ignore_case: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum AttrName {
    Id,
    Name,
    Kind,
    Visible,
    Locked,
    Opacity,
    X,
    Y,
    Width,
    Height,
    Rotation,
    /// Text content.
    Text,
    /// Font families of a text layer (base style and ranges).
    Font,
    FontSize,
    FontWeight,
    /// Hex colors of visible solid fills (text ranges' too).
    Fill,
    /// Hex colors of visible solid strokes.
    Stroke,
    /// Blob hashes of image paints.
    Image,
    /// Auto layout direction: horizontal, vertical or grid.
    AutoLayout,
    /// A screen's device: desktop, tablet, phone or custom.
    Device,
    /// An instance's component: its set's (or lone main's) name, the main's own name and its
    /// `Set[variant]` label; a main or set: its own.
    Component,
    /// The value of a variant property (case-insensitive name) of an instance's main or of a
    /// variant.
    Variant(String),
    /// Names of the variables bound to the layer, directly or through its styles.
    Bound,
    /// Names of the styles linked to the layer.
    Style,
    /// Any other property, by its JSON path (`text.align`, `autoLayout.gap`).
    Path(String),
}

/// Shortcut names, then what they read. Everything else must start with a layer property.
const SHORTCUTS: &[(&str, AttrName)] = &[
    ("id", AttrName::Id),
    ("name", AttrName::Name),
    ("kind", AttrName::Kind),
    ("visible", AttrName::Visible),
    ("locked", AttrName::Locked),
    ("opacity", AttrName::Opacity),
    ("x", AttrName::X),
    ("y", AttrName::Y),
    ("width", AttrName::Width),
    ("w", AttrName::Width),
    ("height", AttrName::Height),
    ("h", AttrName::Height),
    ("rotation", AttrName::Rotation),
    ("text", AttrName::Text),
    ("characters", AttrName::Text),
    ("font", AttrName::Font),
    ("fontFamily", AttrName::Font),
    ("fontSize", AttrName::FontSize),
    ("fontWeight", AttrName::FontWeight),
    ("fill", AttrName::Fill),
    ("stroke", AttrName::Stroke),
    ("image", AttrName::Image),
    ("autoLayout", AttrName::AutoLayout),
    ("device", AttrName::Device),
    ("component", AttrName::Component),
    ("bound", AttrName::Bound),
    ("style", AttrName::Style),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    /// `=`
    Eq,
    /// `!=`: no value equals.
    Ne,
    /// `^=`
    Prefix,
    /// `$=`
    Suffix,
    /// `*=`
    Contains,
    /// `~=`: one of its whitespace-separated words.
    Word,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Op {
    fn is_numeric(self) -> bool {
        matches!(self, Op::Lt | Op::Le | Op::Gt | Op::Ge)
    }
}

/// The right-hand side of an attribute test, pre-parsed for each way it may be compared.
#[derive(Debug, Clone, PartialEq)]
struct Operand {
    text: String,
    number: Option<f64>,
    /// Normalized hex when it reads as a color.
    color: Option<String>,
}

/// One value of a layer's attribute.
enum Val<'a> {
    Str(Cow<'a, str>),
    Num(f64),
    Bool(bool),
    /// Normalized hex (`#RRGGBB` or `#RRGGBBAA`).
    Color(String),
}

/// Equal as the design panel shows numbers (two decimals).
const NUM_EPS: f64 = 0.005;

fn normalize_color(s: &str) -> Option<String> {
    let h = s.trim();
    if !h.starts_with('#') {
        return None;
    }
    vangogh_schema::Color::from_hex(h).map(|c| c.to_hex())
}

fn format_num(n: f64) -> String {
    let r = (n * 100.0).round() / 100.0;
    if r == r.trunc() { format!("{}", r as i64) } else { format!("{r}") }
}

impl Val<'_> {
    fn text(&self) -> Cow<'_, str> {
        match self {
            Val::Str(s) => Cow::Borrowed(s),
            Val::Num(n) => Cow::Owned(format_num(*n)),
            Val::Bool(b) => Cow::Borrowed(if *b { "true" } else { "false" }),
            Val::Color(c) => Cow::Borrowed(c),
        }
    }

    /// Set, as a bare `[attr]` asks: not false, zero or empty.
    fn truthy(&self) -> bool {
        match self {
            Val::Str(s) => !s.is_empty(),
            Val::Num(n) => *n != 0.0,
            Val::Bool(b) => *b,
            Val::Color(_) => true,
        }
    }

    fn test(&self, op: Op, rhs: &Operand, ignore_case: bool) -> bool {
        let num = match self {
            Val::Num(n) => Some(*n),
            _ => None,
        };
        match op {
            Op::Lt | Op::Le | Op::Gt | Op::Ge => {
                let (Some(a), Some(b)) = (num, rhs.number) else { return false };
                match op {
                    Op::Lt => a < b - NUM_EPS,
                    Op::Le => a <= b + NUM_EPS,
                    Op::Gt => a > b + NUM_EPS,
                    _ => a >= b - NUM_EPS,
                }
            }
            Op::Eq | Op::Ne => {
                let eq = match (self, rhs.number, &rhs.color) {
                    (Val::Num(a), Some(b), _) => (a - b).abs() <= NUM_EPS,
                    (Val::Color(a), _, Some(b)) => a == b,
                    _ => str_eq(&self.text(), &rhs.text, ignore_case),
                };
                eq == (op == Op::Eq)
            }
            Op::Prefix | Op::Suffix | Op::Contains | Op::Word => {
                let (hay, needle) = if ignore_case {
                    (Cow::Owned(self.text().to_lowercase()), Cow::Owned(rhs.text.to_lowercase()))
                } else {
                    (self.text(), Cow::Borrowed(rhs.text.as_str()))
                };
                match op {
                    Op::Prefix => !needle.is_empty() && hay.starts_with(&*needle),
                    Op::Suffix => !needle.is_empty() && hay.ends_with(&*needle),
                    Op::Contains => !needle.is_empty() && hay.contains(&*needle),
                    _ => hay.split_whitespace().any(|w| w == needle),
                }
            }
        }
    }
}

/// `s` matches `pattern`, where `*` stands for any text (`color/bg/*`).
fn glob(pattern: &str, s: &str, ignore_case: bool) -> bool {
    let (p, s) = if ignore_case { (pattern.to_lowercase(), s.to_lowercase()) } else { (pattern.into(), s.into()) };
    let parts: Vec<&str> = p.split('*').collect();
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !s.starts_with(first) || s.len() < first.len() + last.len() || !s[first.len()..].ends_with(last) {
        return false;
    }
    let mut rest = &s[first.len()..s.len() - last.len()];
    for mid in &parts[1..parts.len() - 1] {
        match rest.find(mid) {
            Some(i) => rest = &rest[i + mid.len()..],
            None => return false,
        }
    }
    true
}

fn str_eq(a: &str, b: &str, ignore_case: bool) -> bool {
    if ignore_case { a.to_lowercase() == b.to_lowercase() } else { a == b }
}

/// Top-level properties of a layer's JSON (the first segment of a path attribute).
fn node_fields() -> &'static [String] {
    static FIELDS: OnceLock<Vec<String>> = OnceLock::new();
    FIELDS.get_or_init(|| {
        let schema = serde_json::to_value(schemars::schema_for!(Node)).expect("schema serializes");
        let mut fields: Vec<String> =
            schema["properties"].as_object().map(|p| p.keys().cloned().collect()).unwrap_or_default();
        fields.sort();
        fields
    })
}

// ---------------------------------------------------------------------------------------------
// Parsing

struct Parser<'a> {
    src: &'a str,
    pos: usize,
    depth: usize,
}

type PResult<T> = Result<T, SelectorError>;

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

impl<'a> Parser<'a> {
    fn err<T>(&self, message: impl Into<String>) -> PResult<T> {
        Err(SelectorError { at: self.pos, message: message.into() })
    }

    fn peek(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        if self.peek() == Some(c) {
            self.pos += c.len_utf8();
            true
        } else {
            false
        }
    }

    /// Skip whitespace; true if any was skipped.
    fn ws(&mut self) -> bool {
        let start = self.pos;
        while self.peek().is_some_and(char::is_whitespace) {
            self.bump();
        }
        self.pos > start
    }

    fn ident(&mut self) -> &'a str {
        let start = self.pos;
        while self.peek().is_some_and(is_ident_char) {
            self.bump();
        }
        &self.src[start..self.pos]
    }

    fn expect(&mut self, c: char, what: &str) -> PResult<()> {
        if self.eat(c) { Ok(()) } else { self.err(format!("expected `{c}` {what}")) }
    }

    /// A list of complex selectors, up to `)` (nested) or the end.
    fn list(&mut self) -> PResult<Vec<Complex>> {
        let mut alts = vec![];
        loop {
            self.ws();
            alts.push(self.complex()?);
            self.ws();
            if !self.eat(',') {
                return Ok(alts);
            }
        }
    }

    fn relative_list(&mut self) -> PResult<Vec<Relative>> {
        let mut out = vec![];
        loop {
            self.ws();
            let comb = self.explicit_comb().unwrap_or(Comb::Descendant);
            self.ws();
            out.push(Relative { comb, complex: self.complex()? });
            self.ws();
            if !self.eat(',') {
                return Ok(out);
            }
        }
    }

    fn explicit_comb(&mut self) -> Option<Comb> {
        let comb = match self.peek()? {
            '>' => Comb::Child,
            '+' => Comb::Next,
            '~' => Comb::Later,
            _ => return None,
        };
        self.bump();
        Some(comb)
    }

    fn complex(&mut self) -> PResult<Complex> {
        let mut c = Complex { parts: vec![self.compound()?], combs: vec![] };
        loop {
            let spaced = self.ws();
            let comb = match self.explicit_comb() {
                Some(comb) => comb,
                None if spaced && self.peek().is_some_and(|c| c != ',' && c != ')') => Comb::Descendant,
                None => return Ok(c),
            };
            self.ws();
            c.combs.push(comb);
            c.parts.push(self.compound()?);
        }
    }

    fn compound(&mut self) -> PResult<Compound> {
        let start = self.pos;
        let mut c = Compound::default();
        if self.eat('*') {
        } else if self.peek().is_some_and(char::is_alphabetic) {
            let at = self.pos;
            let name = self.ident();
            c.ty = Some(parse_type(name).ok_or_else(|| SelectorError {
                at,
                message: format!(
                    "unknown layer type `{name}`; use Page, Screen, Frame, Group, Rectangle, Ellipse, Text, Line, \
                     Polygon, Star, Vector, Boolean, Section, Component, ComponentSet, Instance, Shape or *"
                ),
            })?);
        }
        loop {
            match self.peek() {
                Some('#') => {
                    self.bump();
                    let at = self.pos;
                    let raw: String =
                        self.src[self.pos..].chars().take_while(|c| c.is_ascii_digit() || *c == ':').collect();
                    self.pos += raw.len();
                    let id = raw.parse::<NodeId>().map_err(|_| SelectorError {
                        at,
                        message: "`#` must be followed by a layer id like #3:17".into(),
                    })?;
                    c.filters.push(Filter::Id(id));
                }
                Some('[') => {
                    self.bump();
                    c.filters.push(Filter::Attr(self.attr()?));
                }
                Some(':') => {
                    self.bump();
                    c.filters.push(self.pseudo()?);
                }
                _ => break,
            }
        }
        if self.pos == start {
            return match self.peek() {
                None => self.err("expected a layer type, *, #id, [attribute] or :pseudo-class, found the end"),
                Some(ch) => {
                    self.err(format!("expected a layer type, *, #id, [attribute] or :pseudo-class, found `{ch}`"))
                }
            };
        }
        Ok(c)
    }

    fn attr(&mut self) -> PResult<Attr> {
        self.ws();
        let at = self.pos;
        let start = self.pos;
        while self.peek().is_some_and(|c| is_ident_char(c) || c == '.') {
            self.bump();
        }
        let raw = &self.src[start..self.pos];
        if raw.is_empty() {
            return self.err("expected an attribute name, e.g. [name^=\"Card\"]");
        }
        let name = match SHORTCUTS.iter().find(|(n, _)| *n == raw) {
            Some((_, a)) => a.clone(),
            None if raw.strip_prefix("variant.").is_some_and(|p| !p.is_empty() && !p.contains('.')) => {
                AttrName::Variant(raw["variant.".len()..].to_string())
            }
            None => {
                let first = raw.split('.').next().unwrap_or_default();
                if raw.split('.').any(str::is_empty) || !node_fields().iter().any(|f| f == first) {
                    let shortcuts: Vec<&str> = SHORTCUTS.iter().map(|(n, _)| *n).collect();
                    return Err(SelectorError {
                        at,
                        message: format!(
                            "unknown attribute `{raw}`; use one of {}, variant.<property>, or a layer property \
                             path like text.align (properties: {})",
                            shortcuts.join(", "),
                            node_fields().join(", ")
                        ),
                    });
                }
                AttrName::Path(raw.to_string())
            }
        };
        self.ws();
        let op = match (self.peek(), self.src[self.pos..].chars().nth(1)) {
            (Some(']'), _) => None,
            (Some('='), _) => Some((Op::Eq, 1)),
            (Some('!'), Some('=')) => Some((Op::Ne, 2)),
            (Some('^'), Some('=')) => Some((Op::Prefix, 2)),
            (Some('$'), Some('=')) => Some((Op::Suffix, 2)),
            (Some('*'), Some('=')) => Some((Op::Contains, 2)),
            (Some('~'), Some('=')) => Some((Op::Word, 2)),
            (Some('<'), Some('=')) => Some((Op::Le, 2)),
            (Some('>'), Some('=')) => Some((Op::Ge, 2)),
            (Some('<'), _) => Some((Op::Lt, 1)),
            (Some('>'), _) => Some((Op::Gt, 1)),
            _ => return self.err("expected `]` or an operator: = != ^= $= *= ~= < <= > >="),
        };
        let Some((op, len)) = op else {
            self.bump();
            return Ok(Attr { name, test: None, ignore_case: false });
        };
        self.pos += len;
        self.ws();
        let value_at = self.pos;
        let text = self.value()?;
        let operand = Operand {
            number: text.trim().parse::<f64>().ok().filter(|n| n.is_finite()),
            color: normalize_color(&text),
            text,
        };
        if op.is_numeric() {
            if operand.number.is_none() {
                return Err(SelectorError { at: value_at, message: format!("`{raw}` compares with a number here") });
            }
            if matches!(
                name,
                AttrName::Id
                    | AttrName::Name
                    | AttrName::Kind
                    | AttrName::Text
                    | AttrName::Font
                    | AttrName::Fill
                    | AttrName::Stroke
                    | AttrName::Image
                    | AttrName::AutoLayout
                    | AttrName::Device
                    | AttrName::Visible
                    | AttrName::Locked
                    | AttrName::Component
                    | AttrName::Variant(_)
                    | AttrName::Bound
                    | AttrName::Style
            ) {
                return Err(SelectorError { at, message: format!("`{raw}` is not a number; compare it with = or *=") });
            }
        }
        self.ws();
        let mut ignore_case = false;
        if self.peek().is_some_and(|c| c == 'i' || c == 'I' || c == 's' || c == 'S') {
            ignore_case = matches!(self.bump(), Some('i' | 'I'));
            self.ws();
        }
        self.expect(']', "to close the attribute")?;
        Ok(Attr { name, test: Some((op, operand)), ignore_case })
    }

    fn value(&mut self) -> PResult<String> {
        match self.peek() {
            Some(q @ ('"' | '\'')) => {
                self.bump();
                let mut out = String::new();
                loop {
                    match self.bump() {
                        None => return self.err(format!("unterminated string; close it with {q}")),
                        Some('\\') => match self.bump() {
                            Some(c) => out.push(c),
                            None => return self.err("unterminated string"),
                        },
                        Some(c) if c == q => return Ok(out),
                        Some(c) => out.push(c),
                    }
                }
            }
            _ => {
                let start = self.pos;
                while self.peek().is_some_and(|c| !c.is_whitespace() && c != ']') {
                    self.bump();
                }
                if self.pos == start {
                    return self.err("expected a value; quote text with spaces: [name=\"Sign in\"]");
                }
                Ok(self.src[start..self.pos].to_string())
            }
        }
    }

    fn pseudo(&mut self) -> PResult<Filter> {
        let at = self.pos;
        let name = self.ident();
        let nested = |p: &mut Parser, f: fn(&mut Parser) -> PResult<Filter>| -> PResult<Filter> {
            p.expect('(', "after the pseudo-class name")?;
            p.depth += 1;
            if p.depth > MAX_NESTING {
                return p.err(format!(":not/:is/:has may be nested at most {MAX_NESTING} deep"));
            }
            let out = f(p)?;
            p.depth -= 1;
            p.ws();
            p.expect(')', "to close the pseudo-class")?;
            Ok(out)
        };
        Ok(match name.to_ascii_lowercase().as_str() {
            "visible" => Filter::State(State::Visible),
            "hidden" => Filter::State(State::Hidden),
            "locked" => Filter::State(State::Locked),
            "mask" => Filter::State(State::Mask),
            "empty" => Filter::State(State::Empty),
            "detached" => Filter::State(State::Detached),
            "first-child" => Filter::State(State::FirstChild),
            "last-child" => Filter::State(State::LastChild),
            "only-child" => Filter::State(State::OnlyChild),
            "not" => nested(self, |p| Ok(Filter::Not(p.list()?)))?,
            "is" | "where" => nested(self, |p| Ok(Filter::Is(p.list()?)))?,
            "has" => nested(self, |p| Ok(Filter::Has(p.relative_list()?)))?,
            _ => {
                return Err(SelectorError {
                    at,
                    message: format!(
                        "unknown pseudo-class `:{name}`; use :visible :hidden :locked :mask :empty :detached \
                         :first-child :last-child :only-child :not(…) :is(…) :has(…)"
                    ),
                });
            }
        })
    }
}

fn parse_type(name: &str) -> Option<Type> {
    Some(match name.to_ascii_lowercase().as_str() {
        "page" => Type::Kind(NodeKind::Page),
        "screen" => Type::Screen,
        "frame" => Type::Kind(NodeKind::Frame),
        "group" => Type::Kind(NodeKind::Group),
        "rectangle" | "rect" => Type::Kind(NodeKind::Rectangle),
        "ellipse" => Type::Kind(NodeKind::Ellipse),
        "text" => Type::Kind(NodeKind::Text),
        "line" => Type::Kind(NodeKind::Line),
        "polygon" => Type::Kind(NodeKind::Polygon),
        "star" => Type::Kind(NodeKind::Star),
        "vector" => Type::Kind(NodeKind::Vector),
        "boolean" | "booleanop" => Type::Kind(NodeKind::BooleanOp),
        "section" => Type::Kind(NodeKind::Section),
        "component" => Type::Kind(NodeKind::Component),
        "componentset" | "set" => Type::Kind(NodeKind::ComponentSet),
        "instance" => Type::Kind(NodeKind::Instance),
        "shape" => Type::Shape,
        _ => return None,
    })
}

impl std::str::FromStr for Selector {
    type Err = SelectorError;
    fn from_str(s: &str) -> Result<Selector, SelectorError> {
        Selector::parse(s)
    }
}

impl Selector {
    pub fn parse(src: &str) -> Result<Selector, SelectorError> {
        if src.len() > SELECTOR_MAX_LEN {
            return Err(SelectorError {
                at: SELECTOR_MAX_LEN,
                message: format!("longer than {SELECTOR_MAX_LEN} bytes"),
            });
        }
        let mut p = Parser { src, pos: 0, depth: 0 };
        p.ws();
        if p.peek().is_none() {
            return p.err("empty selector; e.g. Frame[name^=\"Card\"] > Text");
        }
        let alts = p.list()?;
        if let Some(c) = p.peek() {
            return p.err(format!("unexpected `{c}`"));
        }
        Ok(Selector { alts })
    }
}

// ---------------------------------------------------------------------------------------------
// Matching

/// A layer's attribute values (several for fonts, fills, …).
fn values<'a>(doc: &'a Doc, n: &'a Node, name: &AttrName, json: &mut Option<Value>) -> Vec<Val<'a>> {
    let hexes = |paints: &[Paint], out: &mut Vec<Val<'a>>| {
        for p in paints {
            if let Paint::Solid { color, visible: true, .. } = p {
                out.push(Val::Color(color.to_hex()));
            }
        }
    };
    let mut out = vec![];
    match name {
        AttrName::Id => out.push(Val::Str(Cow::Owned(n.id.to_string()))),
        AttrName::Name => out.push(Val::Str(Cow::Borrowed(&n.name))),
        AttrName::Kind => {
            out.push(Val::Str(Cow::Borrowed(kind_name(n.kind))));
            if doc.is_screen(n.id) {
                out.push(Val::Str(Cow::Borrowed("screen")));
            }
        }
        AttrName::Visible => out.push(Val::Bool(n.visible)),
        AttrName::Locked => out.push(Val::Bool(n.locked)),
        AttrName::Opacity => out.push(Val::Num(n.opacity as f64)),
        AttrName::X if n.kind.is_scene() => out.push(Val::Num(n.transform.e)),
        AttrName::Y if n.kind.is_scene() => out.push(Val::Num(n.transform.f)),
        AttrName::Width if n.kind.is_scene() => out.push(Val::Num(n.size.w)),
        AttrName::Height if n.kind.is_scene() => out.push(Val::Num(n.size.h)),
        AttrName::Rotation if n.kind.is_scene() => {
            // Counter-clockwise degrees, as the design panel shows them.
            let deg = -n.transform.decompose().rotation.to_degrees();
            out.push(Val::Num(if deg.abs() < 1e-9 { 0.0 } else { deg }));
        }
        AttrName::X | AttrName::Y | AttrName::Width | AttrName::Height | AttrName::Rotation => {}
        AttrName::Text => out.extend(n.text.as_ref().map(|t| Val::Str(Cow::Borrowed(t.characters.as_str())))),
        AttrName::Font | AttrName::FontSize | AttrName::FontWeight => {
            if let Some(t) = &n.text {
                match name {
                    AttrName::Font => {
                        out.push(Val::Str(Cow::Borrowed(t.font_family.as_str())));
                        out.extend(
                            t.runs
                                .iter()
                                .filter_map(|r| r.style.font_family.as_deref())
                                .map(|f| Val::Str(Cow::Borrowed(f))),
                        );
                    }
                    AttrName::FontSize => {
                        out.push(Val::Num(t.font_size));
                        out.extend(t.runs.iter().filter_map(|r| r.style.font_size).map(Val::Num));
                    }
                    _ => {
                        out.push(Val::Num(t.font_weight as f64));
                        out.extend(t.runs.iter().filter_map(|r| r.style.font_weight).map(|w| Val::Num(w as f64)));
                    }
                }
            }
        }
        AttrName::Fill => {
            hexes(&n.fills, &mut out);
            for run in n.text.iter().flat_map(|t| &t.runs) {
                hexes(run.style.fills.as_deref().unwrap_or_default(), &mut out);
            }
        }
        AttrName::Stroke => hexes(&n.strokes, &mut out),
        AttrName::Image => out.extend(crate::refs_of(n).into_iter().filter_map(|r| match r {
            crate::Ref::Image(h) => Some(Val::Str(Cow::Owned(h))),
            _ => None,
        })),
        AttrName::AutoLayout => {
            if let Some(a) = &n.auto_layout
                && let Ok(Value::String(mode)) = serde_json::to_value(a.mode)
            {
                out.push(Val::Str(Cow::Owned(mode)));
            }
        }
        AttrName::Device => {
            if let Some(s) = &n.screen
                && let Ok(Value::String(d)) = serde_json::to_value(s.device)
            {
                out.push(Val::Str(Cow::Owned(d)));
            }
        }
        AttrName::Component => {
            let main = match n.kind {
                NodeKind::Instance => doc.main_component(n.id),
                NodeKind::Component => Some(n.id),
                NodeKind::ComponentSet => {
                    out.push(Val::Str(Cow::Borrowed(&n.name)));
                    None
                }
                _ => None,
            };
            if let Some(m) = main.and_then(|m| doc.get(m)) {
                if let Some(set) = m.parent.and_then(|p| doc.get(p)).filter(|p| p.kind == NodeKind::ComponentSet) {
                    out.push(Val::Str(Cow::Borrowed(&set.name)));
                    out.push(Val::Str(Cow::Owned(format!("{}[{}]", set.name, m.name))));
                }
                out.push(Val::Str(Cow::Borrowed(&m.name)));
            }
        }
        AttrName::Variant(prop) => {
            let main = if n.kind == NodeKind::Instance { doc.main_component(n.id) } else { Some(n.id) };
            let values = main.and_then(|m| doc.get(m)).and_then(|m| vangogh_schema::variant_values(&m.name));
            if let Some(v) = values.and_then(|v| v.into_iter().find(|(k, _)| k.eq_ignore_ascii_case(prop))) {
                out.push(Val::Str(Cow::Owned(v.1)));
            }
        }
        AttrName::Bound => {
            let styles = n.styles.iter().flat_map(|s| s.links()).filter_map(|(_, s, _)| doc.get(s));
            let vars = n
                .bound_variables
                .iter()
                .flat_map(|b| b.values())
                .chain(styles.flat_map(|s| s.bound_variables.iter().flat_map(|b| b.values())));
            for v in vars.filter_map(|v| doc.get(*v)) {
                out.push(Val::Str(Cow::Borrowed(v.name.as_str())));
            }
        }
        AttrName::Style => {
            for s in n.styles.iter().flat_map(|s| s.links()).filter_map(|(_, s, _)| doc.get(s)) {
                out.push(Val::Str(Cow::Borrowed(s.name.as_str())));
            }
        }
        AttrName::Path(path) => {
            let json = json.get_or_insert_with(|| serde_json::to_value(n).expect("nodes serialize"));
            json_vals(json, &path.split('.').collect::<Vec<_>>(), &mut out);
        }
    }
    out
}

/// The values at `path` under `v`; arrays on the way fan out (`fills.type` reads every fill's).
fn json_vals<'a>(v: &Value, path: &[&str], out: &mut Vec<Val<'a>>) {
    match (v, path.split_first()) {
        (Value::Array(items), _) => items.iter().for_each(|i| json_vals(i, path, out)),
        (Value::Object(o), Some((seg, rest))) => {
            if let Some(v) = o.get(*seg) {
                json_vals(v, rest, out);
            }
        }
        // A present object (e.g. `[autoLayout.padding]`) counts as set.
        (Value::Object(o), None) => {
            if !o.is_empty() {
                out.push(Val::Bool(true));
            }
        }
        (Value::Bool(b), None) => out.push(Val::Bool(*b)),
        (Value::Number(n), None) => out.extend(n.as_f64().map(Val::Num)),
        (Value::String(s), None) => out.push(Val::Str(Cow::Owned(s.clone()))),
        _ => {}
    }
}

fn kind_name(k: NodeKind) -> &'static str {
    match k {
        NodeKind::Document => "document",
        NodeKind::Page => "page",
        NodeKind::Frame => "frame",
        NodeKind::Group => "group",
        NodeKind::Rectangle => "rectangle",
        NodeKind::Ellipse => "ellipse",
        NodeKind::Text => "text",
        NodeKind::Line => "line",
        NodeKind::Polygon => "polygon",
        NodeKind::Star => "star",
        NodeKind::Vector => "vector",
        NodeKind::BooleanOp => "boolean",
        NodeKind::Section => "section",
        NodeKind::Slice => "slice",
        NodeKind::Definitions => "definitions",
        NodeKind::VariableCollection => "variableCollection",
        NodeKind::Variable => "variable",
        NodeKind::Style => "style",
        NodeKind::Component => "component",
        NodeKind::ComponentSet => "componentSet",
        NodeKind::Instance => "instance",
    }
}

struct Matcher<'d> {
    doc: &'d Doc,
}

impl Matcher<'_> {
    fn siblings(&self, n: &Node) -> &[NodeId] {
        n.parent.map(|p| self.doc.children(p)).unwrap_or_default()
    }

    fn compound(&self, c: &Compound, id: NodeId) -> bool {
        let Some(n) = self.doc.get(id) else { return false };
        if n.kind == NodeKind::Document {
            return false;
        }
        match c.ty {
            None => {}
            Some(Type::Kind(k)) if n.kind == k => {}
            Some(Type::Screen) if self.doc.is_screen(id) => {}
            Some(Type::Shape)
                if matches!(
                    n.kind,
                    NodeKind::Rectangle
                        | NodeKind::Ellipse
                        | NodeKind::Polygon
                        | NodeKind::Star
                        | NodeKind::Line
                        | NodeKind::Vector
                        | NodeKind::BooleanOp
                ) => {}
            Some(_) => return false,
        }
        let mut json = None;
        c.filters.iter().all(|f| self.filter(f, n, &mut json))
    }

    fn filter(&self, f: &Filter, n: &Node, json: &mut Option<Value>) -> bool {
        match f {
            Filter::Id(id) => n.id == *id,
            Filter::Attr(a) => {
                let vals = values(self.doc, n, &a.name, json);
                // Names of components, variables and styles: `*` stands for any text.
                let names = matches!(a.name, AttrName::Component | AttrName::Bound | AttrName::Style);
                if let Some((op @ (Op::Eq | Op::Ne), rhs)) = &a.test
                    && names
                    && rhs.text.contains('*')
                {
                    let hit = vals.iter().any(|v| glob(&rhs.text, &v.text(), a.ignore_case));
                    return hit == (*op == Op::Eq);
                }
                match &a.test {
                    None => vals.iter().any(Val::truthy),
                    Some((Op::Ne, rhs)) => !vals.iter().any(|v| v.test(Op::Eq, rhs, a.ignore_case)),
                    Some((op, rhs)) => vals.iter().any(|v| v.test(*op, rhs, a.ignore_case)),
                }
            }
            Filter::State(s) => match s {
                State::Visible => self.drawn(n),
                State::Hidden => !self.drawn(n),
                State::Locked => {
                    n.locked || self.doc.ancestors(n.id).any(|a| self.doc.get(a).is_some_and(|a| a.locked))
                }
                State::Mask => n.mask.is_some(),
                State::Empty => self.doc.children(n.id).is_empty(),
                State::Detached => n.detached_from.is_some(),
                State::FirstChild => self.siblings(n).first() == Some(&n.id),
                State::LastChild => self.siblings(n).last() == Some(&n.id),
                State::OnlyChild => self.siblings(n) == [n.id],
            },
            Filter::Not(list) => !list.iter().any(|c| self.complex(c, n.id)),
            Filter::Is(list) => list.iter().any(|c| self.complex(c, n.id)),
            Filter::Has(list) => list.iter().any(|r| self.has(r, n.id)),
        }
    }

    /// Drawn: it and every ancestor are visible.
    fn drawn(&self, n: &Node) -> bool {
        n.visible && self.doc.ancestors(n.id).all(|a| self.doc.get(a).is_none_or(|a| a.visible))
    }

    fn complex(&self, c: &Complex, id: NodeId) -> bool {
        self.complex_at(c, c.parts.len() - 1, id, None)
    }

    /// `c.parts[..=i]` matches with `parts[i]` at `id`; with `anchor`, `parts[0]` must also
    /// relate to the anchor (`:has`).
    fn complex_at(&self, c: &Complex, i: usize, id: NodeId, anchor: Option<(Comb, NodeId)>) -> bool {
        if !self.compound(&c.parts[i], id) {
            return false;
        }
        if i == 0 {
            return anchor.is_none_or(|(comb, a)| self.related(comb, a, id));
        }
        let Some(n) = self.doc.get(id) else { return false };
        let prev = |x: NodeId| self.complex_at(c, i - 1, x, anchor);
        match c.combs[i - 1] {
            Comb::Descendant => self.doc.ancestors(id).any(prev),
            Comb::Child => n.parent.is_some_and(prev),
            Comb::Next => {
                let sibs = self.siblings(n);
                let at = sibs.iter().position(|s| *s == id).unwrap_or(0);
                at > 0 && prev(sibs[at - 1])
            }
            Comb::Later => {
                let sibs = self.siblings(n);
                let at = sibs.iter().position(|s| *s == id).unwrap_or(0);
                sibs[..at].iter().any(|s| prev(*s))
            }
        }
    }

    /// `b` relates to `a` by `comb` (`a comb b`).
    fn related(&self, comb: Comb, a: NodeId, b: NodeId) -> bool {
        let Some(nb) = self.doc.get(b) else { return false };
        match comb {
            Comb::Descendant => self.doc.is_ancestor(a, b),
            Comb::Child => nb.parent == Some(a),
            Comb::Next | Comb::Later => {
                if self.doc.get(a).and_then(|n| n.parent) != nb.parent {
                    return false;
                }
                let sibs = self.siblings(nb);
                let (pa, pb) = (sibs.iter().position(|s| *s == a), sibs.iter().position(|s| *s == b));
                match (pa, pb) {
                    (Some(pa), Some(pb)) if comb == Comb::Next => pb == pa + 1,
                    (Some(pa), Some(pb)) => pb > pa,
                    _ => false,
                }
            }
        }
    }

    fn has(&self, r: &Relative, anchor: NodeId) -> bool {
        // Where a match can be: inside the anchor, or inside the siblings after it.
        let roots: Vec<NodeId> = match r.comb {
            Comb::Descendant | Comb::Child => self.doc.children(anchor).to_vec(),
            Comb::Next | Comb::Later => {
                let Some(n) = self.doc.get(anchor) else { return false };
                let sibs = self.siblings(n);
                let at = sibs.iter().position(|s| *s == anchor).unwrap_or(sibs.len());
                sibs.get(at + 1..).unwrap_or_default().to_vec()
            }
        };
        let last = r.complex.parts.len() - 1;
        roots
            .into_iter()
            .flat_map(|root| self.doc.subtree(root))
            .any(|x| self.complex_at(&r.complex, last, x, Some((r.comb, anchor))))
    }
}

impl Selector {
    /// Whether layer `id` matches.
    pub fn matches(&self, doc: &Doc, id: NodeId) -> bool {
        let m = Matcher { doc };
        self.alts.iter().any(|c| m.complex(c, id))
    }
}

impl Doc {
    /// Layers under `within` (inclusive; the document root = the whole file) matching `sel`, in
    /// document order, at most `limit`.
    pub fn select(&self, sel: &Selector, within: NodeId, limit: usize) -> Vec<NodeId> {
        let mut out = vec![];
        let mut stack = vec![within];
        while let Some(id) = stack.pop() {
            if out.len() >= limit {
                break;
            }
            if id != ROOT_ID && sel.matches(self, id) {
                out.push(id);
            }
            // The whole file = its pages (definitions are reached through `within`).
            if id == ROOT_ID {
                stack.extend(self.pages().iter().rev());
            } else {
                stack.extend(self.children(id).iter().rev());
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Actor, Op, Ref, Transaction};
    use vangogh_geometry::{Affine, Size};
    use vangogh_schema::{AutoLayout, Color, Device, LayoutMode, ScreenMeta, TextRun, TextStyle};

    struct Fixture {
        doc: Doc,
        next: u32,
    }

    impl Fixture {
        fn add(&mut self, parent: NodeId, kind: NodeKind, name: &str, edit: impl FnOnce(&mut Node)) -> NodeId {
            self.next += 1;
            let id: NodeId = format!("1:{}", self.next).parse().unwrap();
            let mut n = Node::new(id, kind, Some(parent), self.doc.index_for_append(parent), name);
            n.size = Size::new(100.0, 40.0);
            edit(&mut n);
            self.doc.apply(Transaction::new(vec![Op::create(n)], Actor::System, "add")).unwrap();
            id
        }
    }

    /// Page "Home": screen Login (phone, vertical auto layout) › Title, Card (horizontal) › Bg +
    /// Label, a hidden Divider, a hidden frame › Ghost; screen Feed (locked) › Avatar (image,
    /// rotated). Page "Archive": group Old › Star.
    fn fixture() -> (Fixture, Vec<NodeId>) {
        let mut f = Fixture { doc: Doc::new_with_page("Home"), next: 0 };
        let home = f.doc.pages()[0];
        let solid = |hex: &str| Paint::solid(Color::from_hex(hex).unwrap());
        let login = f.add(home, NodeKind::Frame, "Login", |n| {
            n.screen = Some(ScreenMeta { device: Device::Phone, preset_id: None, variant_of: None, route: None });
            n.auto_layout = Some(AutoLayout { mode: LayoutMode::Vertical, ..Default::default() });
        });
        let title = f.add(login, NodeKind::Text, "Title", |n| {
            let t = n.text.as_mut().unwrap();
            (t.characters, t.font_family, t.font_size, t.font_weight) =
                ("Welcome back".into(), "Inter".into(), 24.0, 700);
            n.fills = vec![solid("#111111")];
        });
        let card = f.add(login, NodeKind::Frame, "Card / Primary", |n| {
            n.auto_layout = Some(AutoLayout { mode: LayoutMode::Horizontal, ..Default::default() });
        });
        let bg = f.add(card, NodeKind::Rectangle, "Bg", |n| {
            n.fills = vec![solid("#1473E6")];
            n.corner_radius = 8.0;
        });
        let label = f.add(card, NodeKind::Text, "Label", |n| {
            let t = n.text.as_mut().unwrap();
            t.characters = "Sign in now".into();
            t.runs = vec![TextRun {
                start: 0,
                end: 4,
                style: TextStyle { font_family: Some("Roboto".into()), font_size: Some(20.0), ..Default::default() },
            }];
        });
        let divider = f.add(login, NodeKind::Rectangle, "Divider", |n| n.visible = false);
        let hidden = f.add(login, NodeKind::Frame, "Hidden group", |n| n.visible = false);
        let ghost = f.add(hidden, NodeKind::Text, "Ghost", |_| {});
        let feed = f.add(home, NodeKind::Frame, "Feed", |n| n.locked = true);
        let avatar = f.add(feed, NodeKind::Ellipse, "Avatar", |n| {
            n.fills = vec![Paint::image("a".repeat(64), 64, 64)];
            n.transform = Affine::translate(10.0, 20.5).mul(&Affine::rotate(-std::f64::consts::FRAC_PI_4));
        });
        let archive = f.add(vangogh_schema::ROOT_ID, NodeKind::Page, "Archive", |n| {
            n.page = Some(vangogh_schema::PageData { background: Some(Color::WHITE), guides: None });
        });
        let old = f.add(archive, NodeKind::Group, "Old", |_| {});
        let star = f.add(old, NodeKind::Star, "Star", |_| {});
        let ids = vec![home, login, title, card, bg, label, divider, hidden, ghost, feed, avatar, archive, old, star];
        (f, ids)
    }

    #[test]
    fn types_attributes_and_values() {
        let (f, ids) = fixture();
        let [home, login, title, card, bg, label, divider, hidden, ghost, feed, avatar, archive, old, star] =
            ids[..].try_into().unwrap();
        let doc = &f.doc;
        let q = |s: &str| doc.select(&Selector::parse(s).unwrap(), ROOT_ID, 1000);
        assert_eq!(q("Page"), vec![home, archive]);
        assert_eq!(q("screen"), vec![login, feed]);
        assert_eq!(q("Frame"), vec![login, card, hidden, feed]);
        assert_eq!(q("Shape"), vec![bg, divider, avatar, star]);
        assert_eq!(q("*").len(), ids.len(), "everything but the document");
        assert_eq!(q(&format!("#{title}")), vec![title]);
        assert_eq!(q(&format!("Rect#{title}")), vec![]);
        // Strings: CSS operators, case-sensitive unless `i`.
        assert_eq!(q("[name^=Card]"), vec![card]);
        assert_eq!(q("[name^=card]"), vec![]);
        assert_eq!(q("[name^=card i]"), vec![card]);
        assert_eq!(q("[name$=\"Primary\"]"), vec![card]);
        assert_eq!(q("[name*='group']"), vec![hidden]);
        assert_eq!(q("[name~=Primary]"), vec![card]);
        assert_eq!(q("Frame[name!=Login]"), vec![card, hidden, feed]);
        assert_eq!(q("[text*=\"sign IN\" i]"), vec![label]);
        assert_eq!(q("[kind=screen]"), vec![login, feed]);
        assert_eq!(q("[kind=frame]"), vec![login, card, hidden, feed]);
        // Fonts and numbers: any of the base style and its ranges.
        assert_eq!(q("Text[font=Inter]"), vec![title]);
        assert_eq!(q("[font=Roboto]"), vec![label]);
        assert_eq!(q("[font=Geist]"), vec![label, ghost]);
        assert_eq!(q("Text[fontSize>=20]"), vec![title, label]);
        assert_eq!(q("Text[fontSize<20]"), vec![label, ghost]);
        assert_eq!(q("[fontWeight=700]"), vec![title]);
        assert_eq!(q("[width=100.004]").len(), ids.len() - 2, "numbers equal at the panel's precision");
        assert_eq!(q("[x=10][y>20]"), vec![avatar]);
        assert_eq!(q("[rotation=45]"), vec![avatar]);
        assert_eq!(q("[opacity<1]"), vec![]);
        // Colors as hex, however written.
        assert_eq!(q("[fill=\"#1473e6\"]"), vec![bg]);
        assert_eq!(q("[fill=#1473E6FF]"), vec![bg]);
        assert_eq!(q("[fill=#111]"), vec![title]);
        assert_eq!(q("[image]"), vec![avatar]);
        assert_eq!(q(&format!("[image={}]", "a".repeat(64))), vec![avatar]);
        // Auto layout, device, a bare attribute = set, any JSON path.
        assert_eq!(q("[autoLayout]"), vec![login, card]);
        assert_eq!(q("[autoLayout=horizontal]"), vec![card]);
        assert_eq!(q("[device=phone]"), vec![login]);
        assert_eq!(q("[cornerRadius]"), vec![bg]);
        assert_eq!(q("[locked]"), vec![feed]);
        assert_eq!(q("[visible=false]"), vec![divider, hidden]);
        assert_eq!(q("[autoLayout.mode=vertical]"), vec![login]);
        assert_eq!(q("[text.align=left][text.fontSize=16]"), vec![label, ghost]);
        assert_eq!(q("[fills.type=image]"), vec![avatar]);
        assert_eq!(q("[text.runs.style.fontFamily=Roboto]"), vec![label]);
        assert_eq!(q("[screen]"), vec![login]);
        assert_eq!(q("Star, Rect[name=Bg], Star"), vec![bg, star], "a list matches each layer once, in order");
        let _ = old;
    }

    #[test]
    fn combinators_and_pseudo_classes() {
        let (f, ids) = fixture();
        let [_, login, title, card, bg, label, divider, hidden, ghost, feed, avatar, _, old, star] =
            ids[..].try_into().unwrap();
        let doc = &f.doc;
        let q = |s: &str| doc.select(&Selector::parse(s).unwrap(), ROOT_ID, 1000);
        assert_eq!(q("Screen > Text"), vec![title]);
        assert_eq!(q("Screen Text"), vec![title, label, ghost]);
        assert_eq!(q("Page > Frame > Frame Text"), vec![label, ghost]);
        assert_eq!(q("Rect + Text"), vec![label]);
        assert_eq!(q("Text + Frame"), vec![card]);
        assert_eq!(q("Text ~ Rect"), vec![divider]);
        assert_eq!(q("Text ~ *"), vec![card, divider, hidden]);
        assert_eq!(q("Screen>*:first-child"), vec![title, avatar]);
        assert_eq!(q("[autoLayout] > :last-child"), vec![label, hidden]);
        assert_eq!(q(":only-child"), vec![ghost, avatar, old, star]);
        // Drawn = visible with every ancestor; locked counts ancestors too.
        assert_eq!(q("Text:hidden"), vec![ghost]);
        assert_eq!(q("Shape:visible"), vec![bg, avatar, star]);
        assert_eq!(q(":locked"), vec![feed, avatar]);
        assert_eq!(q("Frame:empty"), vec![]);
        assert_eq!(q("Shape:empty:not(Ellipse, [name=Divider])"), vec![bg, star]);
        assert_eq!(q(":is(Ellipse, Star):not(:locked)"), vec![star]);
        // :has, relative to the layer tested.
        assert_eq!(q("Frame:has(> Text)"), vec![login, card, hidden]);
        assert_eq!(q("Frame:has(Text[font=Roboto])"), vec![login, card]);
        assert_eq!(q("Screen:has(Frame Text:visible)"), vec![login]);
        assert_eq!(q("*:has(+ Text)"), vec![bg]);
        assert_eq!(q("Text:has(~ Frame:hidden)"), vec![title]);
        assert_eq!(q("Frame:not(:has(Text))"), vec![feed]);
        assert_eq!(q("Rect:has(*)"), vec![]);
        // Scope and limit.
        let sel = Selector::parse("Text").unwrap();
        assert_eq!(doc.select(&sel, card, 10), vec![label]);
        assert_eq!(doc.select(&sel, login, 2), vec![title, label]);
        assert_eq!(doc.select(&sel, ROOT_ID, 0), vec![]);
        assert!(sel.matches(doc, ghost) && !sel.matches(doc, card));
    }

    #[test]
    fn errors_say_what_and_where() {
        let err = |s: &str| Selector::parse(s).unwrap_err();
        let e = err("Frame > Buton");
        assert_eq!(e.at, 8);
        assert!(e.message.contains("unknown layer type `Buton`"), "{e}");
        let e = err("Text[colour=red]");
        assert!(e.message.contains("unknown attribute `colour`") && e.message.contains("fill"), "{e}");
        assert!(e.message.contains("autoLayout"), "lists the layer's properties: {e}");
        assert!(err("[name=\"Card]").message.contains("unterminated string"));
        assert!(err("[width>wide]").message.contains("number"));
        assert!(err("[name>3]").message.contains("not a number"));
        assert!(err("Frame >").message.contains("found the end"));
        assert!(err("   ").message.contains("empty selector"));
        assert!(err("Frame,").message.contains("found the end"));
        assert!(err("Frame:hovered").message.contains("unknown pseudo-class `:hovered`"));
        assert!(err("Frame:has(Text").message.contains("expected `)`"));
        assert!(err("#card").message.contains("layer id"));
        assert!(err("[name=]").message.contains("expected a value"));
        assert!(err("[name=x y]").message.contains("expected `]`"));
        assert!(err("[a..b]").message.contains("unknown attribute"));
        let e = err("Frame) Text");
        assert_eq!((e.at, e.message.as_str()), (5, "unexpected `)`"));
        let deep = format!("{}Text{}", ":not(".repeat(9), ")".repeat(9));
        assert!(err(&deep).message.contains("nested at most"));
        assert!(Selector::parse(&format!("{}Text{}", "*:not(".repeat(8), ")".repeat(8))).is_ok());
        assert!(err(&"a".repeat(SELECTOR_MAX_LEN + 1)).message.contains("longer than"));
        // Every documented example parses.
        for ok in [
            "Screen > Frame[name^=\"Card\"] Text",
            "Text[font=\"Inter\"][fontSize>=24]",
            "*[fill=\"#1473E6\"], Rect[cornerRadius]",
            "Frame[autoLayout=horizontal]:has(> Text)",
            "#3:17 > *:first-child",
            "[name*=\"button\" i]  ",
            "[text.align=center]",
            "Text[ name = 'a b' s ]",
        ] {
            Selector::parse(ok).unwrap_or_else(|e| panic!("{ok}: {e}"));
        }
    }

    #[test]
    fn reverse_indexes_follow_every_edit() {
        let (mut f, ids) = fixture();
        let (title, label, avatar) = (ids[2], ids[5], ids[10]);
        let users = |doc: &Doc, r: &Ref| {
            let mut v: Vec<NodeId> = doc.users_of(r).collect();
            v.sort();
            v
        };
        let inter = Ref::Font("Inter".into());
        let roboto = Ref::Font("Roboto".into());
        assert_eq!(users(&f.doc, &inter), vec![title]);
        assert_eq!(users(&f.doc, &roboto), vec![label]);
        assert_eq!(users(&f.doc, &Ref::Image("a".repeat(64))), vec![avatar]);
        let counts: std::collections::BTreeMap<&Ref, usize> = f.doc.refs().collect();
        assert_eq!(counts[&Ref::Font("Geist".into())], 2);

        let apply = |doc: &mut Doc, ops| doc.apply(Transaction::new(ops, Actor::System, "edit")).unwrap();
        let a = apply(&mut f.doc, vec![Op::set(title, "text.fontFamily", "Roboto")]);
        assert_eq!(users(&f.doc, &roboto), vec![title, label]);
        assert!(users(&f.doc, &inter).is_empty() && !f.doc.refs().any(|(r, _)| *r == inter));
        let b = apply(&mut f.doc, vec![Op::Delete { id: ids[1] }]);
        assert!(users(&f.doc, &roboto).is_empty());
        f.doc.check_invariants().unwrap();
        // Undo puts them back.
        apply(&mut f.doc, b.inverse);
        apply(&mut f.doc, a.inverse);
        assert_eq!(users(&f.doc, &inter), vec![title]);
        assert_eq!(users(&f.doc, &roboto), vec![label]);
        // A failed transaction leaves the index as it was.
        let bad = vec![Op::set(label, "text.fontFamily", "Inter"), Op::set(label, "opacity", 7.0)];
        assert!(f.doc.apply(Transaction::new(bad, Actor::System, "bad")).is_err());
        assert_eq!(users(&f.doc, &inter), vec![title]);
        f.doc.check_invariants().unwrap();
        // The selector reads the same index-backed values.
        assert_eq!(f.doc.select(&Selector::parse("[font=Inter]").unwrap(), ROOT_ID, 10), vec![title]);
    }
}
