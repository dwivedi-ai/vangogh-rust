//! The neutral token model: docs/08 variables (collections, modes, aliases, scopes, code syntax),
//! widened to the DTCG value types so a DTCG file fits without loss.

use std::collections::{BTreeMap, HashMap};

use crate::Error;

/// A whole token file: collections of variables.
///
/// Variable names are slash paths (`color/action/primary`), the same names vanGogh's codegen
/// provider binds (`vangogh_codegen::Provider::token`). Names are unique across the set (DTCG
/// aliases name a token by path alone), and so are variable ids.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TokenSet {
    pub collections: Vec<Collection>,
}

/// A variable collection with its modes (light/dark, brand A/B, compact/comfortable, EN/DE…).
#[derive(Debug, Clone, PartialEq)]
pub struct Collection {
    pub id: String,
    pub name: String,
    /// At least one. Order is the file's mode order.
    pub modes: Vec<Mode>,
    /// The id of the mode used when nothing selects one.
    pub default_mode: String,
    pub variables: Vec<Variable>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mode {
    pub id: String,
    pub name: String,
}

/// One design token.
#[derive(Debug, Clone, PartialEq)]
pub struct Variable {
    pub id: String,
    /// Slash path: `color/bg/surface`. Each segment is non-empty and has no `.`, `{` or `}`, and
    /// does not start with `$` (the DTCG name rules; `/` is the group separator).
    pub name: String,
    pub kind: Kind,
    /// Mode id → value. Every mode of the collection has exactly one.
    pub values_by_mode: BTreeMap<String, Value>,
    /// Where the token may be applied (vanGogh's scope names, opaque to this crate). `None` = not
    /// said, which means everywhere (Figma's default); `Some([])` = nowhere: plumbing that pickers
    /// never offer.
    pub scopes: Option<Vec<String>>,
    /// Platform names that override the derived ones: Web `--color-bg-surface` (or
    /// `var(--color-bg-surface)`), iOS `Color.bgSurface`, Android `colorBgSurface` (the last
    /// `.` segment is the member name).
    pub code_syntax: BTreeMap<Platform, String>,
    /// Empty when there is none.
    pub description: String,
}

/// A token's type. vanGogh's variables use `Color`, `Number`, `String` and `Boolean`; the others
/// come from DTCG files (`Dimension`, `FontWeight` and `Duration` are numbers with meaning,
/// `FontFamily` a string list, `Shadow` and `Typography` composites).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Color,
    Dimension,
    Number,
    String,
    Boolean,
    FontFamily,
    FontWeight,
    Duration,
    Shadow,
    Typography,
}

impl Kind {
    pub const ALL: [Kind; 10] = [
        Kind::Color,
        Kind::Dimension,
        Kind::Number,
        Kind::String,
        Kind::Boolean,
        Kind::FontFamily,
        Kind::FontWeight,
        Kind::Duration,
        Kind::Shadow,
        Kind::Typography,
    ];

    /// The DTCG `$type`. `string` and `boolean` are not in the DTCG spec; they are the names
    /// Figma and Tokens Studio use, so files from those tools import as-is.
    pub fn dtcg_name(self) -> &'static str {
        match self {
            Kind::Color => "color",
            Kind::Dimension => "dimension",
            Kind::Number => "number",
            Kind::String => "string",
            Kind::Boolean => "boolean",
            Kind::FontFamily => "fontFamily",
            Kind::FontWeight => "fontWeight",
            Kind::Duration => "duration",
            Kind::Shadow => "shadow",
            Kind::Typography => "typography",
        }
    }

    pub fn from_dtcg_name(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.dtcg_name() == s)
    }
}

impl std::fmt::Display for Kind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.dtcg_name())
    }
}

/// A token value: a literal, or an alias of another variable (by variable id) of the same kind.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Literal(Literal),
    Alias(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Literal {
    Color(Color),
    Dimension(Dimension),
    Number(f64),
    String(String),
    Boolean(bool),
    /// Families in fallback order; at least one.
    FontFamily(Vec<String>),
    /// 1–1000 (DTCG weight names import as their numbers: `bold` → 700).
    FontWeight(f64),
    Duration(Duration),
    /// One or more layered shadows.
    Shadow(Vec<Shadow>),
    Typography(Box<Typography>),
}

impl Literal {
    pub fn kind(&self) -> Kind {
        match self {
            Literal::Color(_) => Kind::Color,
            Literal::Dimension(_) => Kind::Dimension,
            Literal::Number(_) => Kind::Number,
            Literal::String(_) => Kind::String,
            Literal::Boolean(_) => Kind::Boolean,
            Literal::FontFamily(_) => Kind::FontFamily,
            Literal::FontWeight(_) => Kind::FontWeight,
            Literal::Duration(_) => Kind::Duration,
            Literal::Shadow(_) => Kind::Shadow,
            Literal::Typography(_) => Kind::Typography,
        }
    }
}

/// An sRGB color, channels 0–1 (vanGogh's `vangogh_schema::Color`: copy the four fields).
///
/// Hex rule (everywhere in this crate): a channel's byte is `round(clamp(v, 0, 1) × 255)` and a
/// hex byte reads back as `byte / 255`. Hex has 6 digits when the alpha byte is 255, else 8
/// (`#RRGGBBAA`), uppercase. So a = 0.999 prints as `#000000` and a = 0.99 as `#000000FC`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Color {
        Color { r, g, b, a }
    }

    /// The 8-bit channels.
    pub fn to_bytes(self) -> [u8; 4] {
        let ch = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [ch(self.r), ch(self.g), ch(self.b), ch(self.a)]
    }

    /// `#RRGGBB` when the alpha byte is 255, else `#RRGGBBAA`.
    pub fn to_hex(self) -> String {
        let [r, g, b, a] = self.to_bytes();
        if a == 255 { format!("#{r:02X}{g:02X}{b:02X}") } else { format!("#{r:02X}{g:02X}{b:02X}{a:02X}") }
    }

    /// Parse `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa` (case-insensitive, `#` required).
    pub fn from_hex(s: &str) -> Option<Color> {
        let h = s.strip_prefix('#')?;
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let digit = |i: usize| u8::from_str_radix(&h[i..i + 1], 16).ok().map(|v| v * 17);
        let pair = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
        let bytes = match h.len() {
            3 | 4 => [digit(0)?, digit(1)?, digit(2)?, if h.len() == 4 { digit(3)? } else { 255 }],
            6 | 8 => [pair(0)?, pair(2)?, pair(4)?, if h.len() == 8 { pair(6)? } else { 255 }],
            _ => return None,
        };
        let f = |b: u8| b as f32 / 255.0;
        Some(Color::rgba(f(bytes[0]), f(bytes[1]), f(bytes[2]), f(bytes[3])))
    }
}

/// A length. Platforms without rem convert at [`REM_PX`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dimension {
    pub value: f64,
    pub unit: DimensionUnit,
}

/// Pixels per rem when a platform has no rem (SwiftUI points, Compose dp).
pub const REM_PX: f64 = 16.0;

impl Dimension {
    pub const fn px(value: f64) -> Dimension {
        Dimension { value, unit: DimensionUnit::Px }
    }

    /// The length in px (points / dp on native platforms).
    pub fn to_px(self) -> f64 {
        match self.unit {
            DimensionUnit::Px => self.value,
            DimensionUnit::Rem => self.value * REM_PX,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DimensionUnit {
    Px,
    Rem,
}

impl DimensionUnit {
    pub fn as_str(self) -> &'static str {
        match self {
            DimensionUnit::Px => "px",
            DimensionUnit::Rem => "rem",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Duration {
    pub value: f64,
    pub unit: DurationUnit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurationUnit {
    Ms,
    S,
}

impl DurationUnit {
    pub fn as_str(self) -> &'static str {
        match self {
            DurationUnit::Ms => "ms",
            DurationUnit::S => "s",
        }
    }
}

/// One DTCG shadow. Each field may alias a variable of its kind.
#[derive(Debug, Clone, PartialEq)]
pub struct Shadow {
    /// Color.
    pub color: Value,
    /// Dimension.
    pub offset_x: Value,
    /// Dimension.
    pub offset_y: Value,
    /// Dimension.
    pub blur: Value,
    /// Dimension.
    pub spread: Value,
    pub inset: bool,
}

/// A DTCG typography composite. Each field may alias a variable of its kind.
#[derive(Debug, Clone, PartialEq)]
pub struct Typography {
    /// FontFamily.
    pub font_family: Value,
    /// Dimension.
    pub font_size: Value,
    /// FontWeight.
    pub font_weight: Value,
    /// Dimension.
    pub letter_spacing: Value,
    /// Number (a multiple of the font size).
    pub line_height: Value,
}

impl Shadow {
    /// `(DTCG field name, value, kind)` in DTCG order.
    pub(crate) fn fields(&self) -> [(&'static str, &Value, Kind); 5] {
        [
            ("color", &self.color, Kind::Color),
            ("offsetX", &self.offset_x, Kind::Dimension),
            ("offsetY", &self.offset_y, Kind::Dimension),
            ("blur", &self.blur, Kind::Dimension),
            ("spread", &self.spread, Kind::Dimension),
        ]
    }

    fn fields_mut(&mut self) -> [&mut Value; 5] {
        [&mut self.color, &mut self.offset_x, &mut self.offset_y, &mut self.blur, &mut self.spread]
    }
}

impl Typography {
    /// `(DTCG field name, value, kind)` in DTCG order.
    pub(crate) fn fields(&self) -> [(&'static str, &Value, Kind); 5] {
        [
            ("fontFamily", &self.font_family, Kind::FontFamily),
            ("fontSize", &self.font_size, Kind::Dimension),
            ("fontWeight", &self.font_weight, Kind::FontWeight),
            ("letterSpacing", &self.letter_spacing, Kind::Dimension),
            ("lineHeight", &self.line_height, Kind::Number),
        ]
    }

    fn fields_mut(&mut self) -> [&mut Value; 5] {
        [
            &mut self.font_family,
            &mut self.font_size,
            &mut self.font_weight,
            &mut self.letter_spacing,
            &mut self.line_height,
        ]
    }
}

/// A platform with its own token names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Platform {
    Web,
    Ios,
    Android,
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::Web, Platform::Ios, Platform::Android];

    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Web => "web",
            Platform::Ios => "ios",
            Platform::Android => "android",
        }
    }
}

/// The active mode per collection: collection id → mode id. Collections not listed use their
/// default mode.
pub type ModeSelection = BTreeMap<String, String>;

impl TokenSet {
    /// The variable with this id, and its collection.
    pub fn variable(&self, id: &str) -> Option<(&Collection, &Variable)> {
        self.variables().find(|(_, v)| v.id == id)
    }

    /// The variable with this name (`color/action/primary`), and its collection.
    pub fn by_name(&self, name: &str) -> Option<(&Collection, &Variable)> {
        self.variables().find(|(_, v)| v.name == name)
    }

    /// Every variable with its collection, in file order.
    pub fn variables(&self) -> impl Iterator<Item = (&Collection, &Variable)> {
        self.collections.iter().flat_map(|c| c.variables.iter().map(move |v| (c, v)))
    }

    /// A resolver over this set (indexes it once; resolve many).
    pub fn resolver(&self) -> Resolver<'_> {
        Resolver::new(self)
    }
}

impl Collection {
    pub fn mode(&self, id: &str) -> Option<&Mode> {
        self.modes.iter().find(|m| m.id == id)
    }
}

/// Resolves aliases to literals (docs/08 § Resolution): a variable takes the selected mode of its
/// own collection, and an alias is resolved in its target's collection mode, recursively. Fields
/// of composites that alias are resolved too, so a resolved literal holds no aliases.
pub struct Resolver<'a> {
    set: &'a TokenSet,
    pub(crate) by_id: HashMap<&'a str, (usize, usize)>,
}

impl<'a> Resolver<'a> {
    fn new(set: &'a TokenSet) -> Resolver<'a> {
        let mut by_id = HashMap::new();
        for (ci, c) in set.collections.iter().enumerate() {
            for (vi, v) in c.variables.iter().enumerate() {
                by_id.entry(v.id.as_str()).or_insert((ci, vi));
            }
        }
        Resolver { set, by_id }
    }

    pub(crate) fn get(&self, id: &str) -> Option<(&'a Collection, &'a Variable)> {
        self.by_id.get(id).map(|&(ci, vi)| {
            let c = &self.set.collections[ci];
            (c, &c.variables[vi])
        })
    }

    /// The literal value of variable `id` under `modes`.
    pub fn resolve(&self, id: &str, modes: &ModeSelection) -> Result<Literal, Error> {
        self.resolve_in(id, modes, &mut Vec::new())
    }

    fn resolve_in(&self, id: &str, modes: &ModeSelection, stack: &mut Vec<&'a str>) -> Result<Literal, Error> {
        let Some((c, v)) = self.get(id) else {
            let at = stack.last().and_then(|s| self.get(s)).map_or("resolve", |(_, v)| v.name.as_str());
            return Err(Error::UnknownAlias { at: at.to_string(), target: id.into() });
        };
        if stack.contains(&v.id.as_str()) {
            let mut cycle: Vec<String> =
                stack.iter().filter_map(|s| self.get(s)).map(|(_, v)| v.name.clone()).collect();
            cycle.push(v.name.clone());
            return Err(Error::AliasCycle { cycle });
        }
        let mode = modes.get(&c.id).unwrap_or(&c.default_mode);
        let mode_name = c.mode(mode).map(|m| m.name.as_str()).unwrap_or(mode);
        let value = v
            .values_by_mode
            .get(mode)
            .ok_or_else(|| Error::MissingMode { variable: v.name.clone(), mode: mode_name.to_string() })?;
        stack.push(v.id.as_str());
        let out = self.resolve_value_in(value, modes, stack);
        stack.pop();
        out
    }

    fn resolve_value_in(
        &self,
        value: &Value,
        modes: &ModeSelection,
        stack: &mut Vec<&'a str>,
    ) -> Result<Literal, Error> {
        match value {
            Value::Alias(target) => self.resolve_in(target, modes, stack),
            Value::Literal(lit) => {
                let mut lit = lit.clone();
                let fields: Vec<&mut Value> = match &mut lit {
                    Literal::Shadow(list) => list.iter_mut().flat_map(|s| s.fields_mut()).collect(),
                    Literal::Typography(t) => t.fields_mut().into_iter().collect(),
                    _ => Vec::new(),
                };
                for f in fields {
                    if let Value::Alias(target) = f {
                        *f = Value::Literal(self.resolve_in(target, modes, stack)?);
                    }
                }
                Ok(lit)
            }
        }
    }
}
