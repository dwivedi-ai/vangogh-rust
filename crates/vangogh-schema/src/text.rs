//! Rich text (docs/09): a text layer's characters, its base style, style runs over ranges of the
//! characters, and per-paragraph settings (lists).
//!
//! **Offsets are UTF-16 code units** (decision D13 in docs/02): what the browser's editing APIs,
//! JS strings and Figma's plugin API use. A run boundary may not split a surrogate pair.
//!
//! The base fields of [`TextData`] are the layer's style; a [`TextRun`] overrides some of them on
//! `[start, end)`. Runs are kept *normalized*: sorted, non-overlapping, non-empty, no field equal
//! to the base value, adjacent runs with equal styles merged. Every editing helper here returns
//! normalized data; the web mirror (`apps/web/src/editor/doc/richText.ts`) follows the same rules
//! and shares the fixtures in `crates/vangogh-schema/tests/fixtures/rich-text.json`.

use crate::node::{MAX_PAINTS, TextAlign, TextResize};
use crate::paint::Paint;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;

/// Most characters a text layer may hold (UTF-16 code units).
pub const MAX_TEXT_LEN: usize = 1 << 20;
/// Most style runs per text layer.
pub const MAX_TEXT_RUNS: usize = 10_000;
/// Deepest list indentation level.
pub const MAX_LIST_INDENT: u8 = 8;

// Exported to the editor via the constants contract.
pub const MAX_FONT_SIZE: f64 = 4096.0;
pub const MAX_FONT_WEIGHT: u16 = 1000;
pub const MAX_FONT_FAMILY_BYTES: usize = 256;
pub const MAX_LETTER_SPACING: f64 = 1000.0;
pub const MAX_TEXT_SPACING: f64 = 10000.0;
pub const MAX_LINES: u32 = 10000;
pub const MAX_LINK_BYTES: usize = 2048;
pub const MAX_FEATURES: usize = 64;
pub const MAX_FEATURE_VALUE: u32 = 99;
pub const LINK_PREFIXES: [&str; 3] = ["https://", "http://", "mailto:"];

/// Vertical alignment of the text inside a box taller than the text (fixed size).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TextAlignV {
    #[default]
    Top,
    Middle,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TextDecoration {
    #[default]
    None,
    Underline,
    Strikethrough,
}

/// How an underline or strikethrough is drawn (Figma: Type settings ▸ Decoration style).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TextDecorationStyle {
    #[default]
    Solid,
    Dotted,
    Wavy,
}

/// Vertical trim (Figma: Type settings ▸ Vertical trim): `standard` keeps the whole line box;
/// `capHeight` trims the box to the cap height above the first line and to the baseline below the
/// last (CSS `text-box: trim-both cap alphabetic`), so the text sits flush in layouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum VerticalTrim {
    #[default]
    Standard,
    CapHeight,
}

/// Letter case transform (the characters themselves are unchanged).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TextCase {
    #[default]
    Original,
    Upper,
    Lower,
    Title,
    SmallCaps,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ListKind {
    /// • – by indentation level.
    Bullet,
    /// 1. a. i. by indentation level, numbered within consecutive list paragraphs.
    Ordered,
}

/// Settings of one paragraph (a line ending in `\n`, or the last line).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ParagraphStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub list: Option<ListKind>,
    /// List nesting level, 0–8.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    #[ts(as = "Option<u8>", optional)]
    pub indent: u8,
}

impl ParagraphStyle {
    pub fn is_plain(&self) -> bool {
        self.list.is_none() && self.indent == 0
    }
}

fn is_zero_u8(v: &u8) -> bool {
    *v == 0
}
fn is_zero(v: &f64) -> bool {
    *v == 0.0
}
fn is_false(v: &bool) -> bool {
    !*v
}
fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// A line height or letter spacing: px, or a percentage of the font size (Figma's units; for
/// letter spacing 1% = 0.01 em). JSON: a plain number is px (so files written before units
/// existed read and write unchanged), `{"value": 150, "unit": "percent"}` is a percentage.
/// Input also accepts `{"unit": "px"}` objects and strings like `"150%"`, `"24px"`, `"24"`.
/// Always convert through [`TextLength::px`] (or the [`TextData`] resolvers): never read the
/// number alone, a percentage is not px.
#[derive(Debug, Clone, Copy, PartialEq, TS)]
#[ts(export, type = "number | { value: number, unit: \"percent\" }")]
pub enum TextLength {
    Px(f64),
    Percent(f64),
}

impl Default for TextLength {
    fn default() -> Self {
        TextLength::Px(0.0)
    }
}

impl TextLength {
    /// The length in px for text set at `font_size`.
    pub fn px(self, font_size: f64) -> f64 {
        match self {
            TextLength::Px(v) => v,
            TextLength::Percent(p) => p / 100.0 * font_size,
        }
    }
    /// The number as written (px or %).
    pub fn value(self) -> f64 {
        match self {
            TextLength::Px(v) | TextLength::Percent(v) => v,
        }
    }
    pub fn is_percent(self) -> bool {
        matches!(self, TextLength::Percent(_))
    }
    pub fn is_zero(self) -> bool {
        self.value() == 0.0
    }
    /// Scaled by `k` (the Scale tool): px scales, a percentage already follows the font size.
    pub fn scaled(self, k: f64) -> Self {
        match self {
            TextLength::Px(v) => TextLength::Px(v * k),
            p => p,
        }
    }
}

/// `24` / `1.5` (px) or `150%`.
impl std::fmt::Display for TextLength {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TextLength::Px(v) => write!(f, "{v}"),
            TextLength::Percent(v) => write!(f, "{v}%"),
        }
    }
}

/// Parses `150%`, `24px`, `24` (px); spaces around the number are allowed.
impl std::str::FromStr for TextLength {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let s = s.trim();
        let (num, pct) = if let Some(n) = s.strip_suffix('%') {
            (n, true)
        } else if let Some(n) = s.strip_suffix("px") {
            (n, false)
        } else {
            (s, false)
        };
        let v: f64 = num.trim().parse().map_err(|_| format!("{s:?} is not a length (like 24, 24px or 150%)"))?;
        if !v.is_finite() {
            return Err(format!("{s:?} is not a finite length"));
        }
        Ok(if pct { TextLength::Percent(v) } else { TextLength::Px(v) })
    }
}

impl Serialize for TextLength {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match *self {
            TextLength::Px(v) => s.serialize_f64(v),
            TextLength::Percent(v) => {
                use serde::ser::SerializeStruct;
                let mut st = s.serialize_struct("TextLength", 2)?;
                st.serialize_field("value", &v)?;
                st.serialize_field("unit", "percent")?;
                st.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for TextLength {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        enum Unit {
            Px,
            Percent,
        }
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Number(f64),
            Text(String),
            Object { value: f64, unit: Unit },
        }
        match Repr::deserialize(d).map_err(|_| {
            serde::de::Error::custom(
                "expected a length: a number (px), {\"value\": 150, \"unit\": \"percent\"}, or \"150%\"",
            )
        })? {
            Repr::Number(v) => Ok(TextLength::Px(v)),
            Repr::Text(s) => s.parse().map_err(serde::de::Error::custom),
            Repr::Object { value, unit: Unit::Px } => Ok(TextLength::Px(value)),
            Repr::Object { value, unit: Unit::Percent } => Ok(TextLength::Percent(value)),
        }
    }
}

impl JsonSchema for TextLength {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "TextLength".into()
    }
    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "A length in px (a plain number, e.g. 24) or a percentage of the font size \
                ({\"value\": 150, \"unit\": \"percent\"}, or the string \"150%\"). For letter spacing 1% = 0.01 em.",
            "anyOf": [
                { "type": "number" },
                {
                    "type": "object",
                    "properties": {
                        "value": { "type": "number" },
                        "unit": { "type": "string", "enum": ["px", "percent"] }
                    },
                    "required": ["value", "unit"],
                    "additionalProperties": false
                },
                { "type": "string", "pattern": "^\\s*-?[0-9.]+(e-?[0-9]+)?\\s*(px|%)?\\s*$" }
            ]
        })
    }
}

/// Style overrides for a range of characters. Absent fields use the layer's base style.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[ts(export)]
pub struct TextStyle {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub font_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub font_weight: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub italic: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub font_size: Option<f64>,
    /// Letter spacing: px or % of the font size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub letter_spacing: Option<TextLength>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub decoration: Option<TextDecoration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub case: Option<TextCase>,
    /// Text color(s) of the range; absent = the layer's fills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fills: Option<Vec<Paint>>,
    /// Hyperlink URL (https:, http:, mailto:) or a `#<node id>` link to a layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub link: Option<String>,
    /// OpenType features by 4-letter tag (`tnum`, `liga`, `ss01`…): 1 = on, 0 = off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub features: Option<BTreeMap<String, u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub decoration_style: Option<TextDecorationStyle>,
    /// Underline offset below the baseline: px or % of the font size (absent: the font's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub decoration_offset: Option<TextLength>,
    /// Underline / strikethrough thickness: px or % of the font size (absent: the font's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub decoration_thickness: Option<TextLength>,
    /// Variable font axes other than weight (`wdth`, `opsz`, `slnt`, custom tags) → value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub variations: Option<BTreeMap<String, f64>>,
}

impl TextStyle {
    pub fn is_empty(&self) -> bool {
        *self == TextStyle::default()
    }

    /// `self` with every field set in `patch` replaced.
    pub fn merged(&self, patch: &TextStyle) -> TextStyle {
        TextStyle {
            font_family: patch.font_family.clone().or_else(|| self.font_family.clone()),
            font_weight: patch.font_weight.or(self.font_weight),
            italic: patch.italic.or(self.italic),
            font_size: patch.font_size.or(self.font_size),
            letter_spacing: patch.letter_spacing.or(self.letter_spacing),
            decoration: patch.decoration.or(self.decoration),
            case: patch.case.or(self.case),
            fills: patch.fills.clone().or_else(|| self.fills.clone()),
            link: patch.link.clone().or_else(|| self.link.clone()),
            features: match (&self.features, &patch.features) {
                (Some(a), Some(b)) => {
                    let mut m = a.clone();
                    m.extend(b.iter().map(|(k, v)| (k.clone(), *v)));
                    Some(m)
                }
                (a, b) => b.clone().or_else(|| a.clone()),
            },
            decoration_style: patch.decoration_style.or(self.decoration_style),
            decoration_offset: patch.decoration_offset.or(self.decoration_offset),
            decoration_thickness: patch.decoration_thickness.or(self.decoration_thickness),
            variations: match (&self.variations, &patch.variations) {
                (Some(a), Some(b)) => {
                    let mut m = a.clone();
                    m.extend(b.iter().map(|(k, v)| (k.clone(), *v)));
                    Some(m)
                }
                (a, b) => b.clone().or_else(|| a.clone()),
            },
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if let Some(f) = &self.font_family {
            check_family(f)?;
        }
        if let Some(w) = self.font_weight {
            check_weight(w)?;
        }
        if let Some(s) = self.font_size {
            check_size(s)?;
        }
        if let Some(l) = self.letter_spacing {
            check_letter_spacing(l)?;
        }
        if let Some(f) = &self.fills
            && (f.len() > MAX_PAINTS || f.iter().any(|p| !p.is_valid()))
        {
            return Err(format!("text run fills must be valid paints (at most {MAX_PAINTS})"));
        }
        if let Some(l) = &self.link {
            check_link(l)?;
        }
        if let Some(f) = &self.features {
            check_features(f)?;
        }
        check_decoration_lengths(self.decoration_offset, self.decoration_thickness)?;
        if let Some(v) = &self.variations {
            check_variations(v)?;
        }
        Ok(())
    }
}

static NO_OVERRIDES: TextStyle = TextStyle {
    font_family: None,
    font_weight: None,
    italic: None,
    font_size: None,
    letter_spacing: None,
    decoration: None,
    case: None,
    fills: None,
    link: None,
    features: None,
    decoration_style: None,
    decoration_offset: None,
    decoration_thickness: None,
    variations: None,
};

/// A styled range `[start, end)` of the characters (UTF-16 code units).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TextRun {
    pub start: u32,
    pub end: u32,
    pub style: TextStyle,
}

/// A text layer: characters, base style, style runs and paragraph settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TextData {
    pub characters: String,
    pub font_family: String,
    pub font_weight: u16,
    #[serde(default, skip_serializing_if = "is_false")]
    #[ts(as = "Option<bool>", optional)]
    pub italic: bool,
    pub font_size: f64,
    /// Line height: px or % of the font size; `None` = the font's natural line height ("Auto").
    /// Resolve with [`TextData::line_height_px`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub line_height: Option<TextLength>,
    /// Letter spacing: px or % of the font size (1% = 0.01 em). Resolve per run with
    /// [`TextData::resolve`] (a percentage follows each run's font size).
    #[serde(default)]
    pub letter_spacing: TextLength,
    pub align: TextAlign,
    pub resize: TextResize,
    #[serde(default, skip_serializing_if = "is_default")]
    #[ts(as = "Option<TextAlignV>", optional)]
    pub align_v: TextAlignV,
    #[serde(default, skip_serializing_if = "is_default")]
    #[ts(as = "Option<TextDecoration>", optional)]
    pub decoration: TextDecoration,
    #[serde(default, skip_serializing_if = "is_default")]
    #[ts(as = "Option<TextCase>", optional)]
    pub case: TextCase,
    /// Extra space after each paragraph, px.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[ts(as = "Option<f64>", optional)]
    pub paragraph_spacing: f64,
    /// First-line indent of each paragraph, px.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[ts(as = "Option<f64>", optional)]
    pub paragraph_indent: f64,
    /// End with an ellipsis when the text doesn't fit its box (or `maxLines`).
    #[serde(default, skip_serializing_if = "is_false")]
    #[ts(as = "Option<bool>", optional)]
    pub truncate: bool,
    /// With `truncate`: the most lines shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub max_lines: Option<u32>,
    /// OpenType features of the whole layer (runs may override single tags).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub features: Option<BTreeMap<String, u32>>,
    #[serde(default, skip_serializing_if = "is_default")]
    #[ts(as = "Option<TextDecorationStyle>", optional)]
    pub decoration_style: TextDecorationStyle,
    /// Underline offset below the baseline: px or % of the font size (absent: the font's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub decoration_offset: Option<TextLength>,
    /// Underline / strikethrough thickness: px or % of the font size (absent: the font's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub decoration_thickness: Option<TextLength>,
    /// Variable font axes other than weight (`wdth`, `opsz`, custom tags) → value; runs may
    /// override single axes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub variations: Option<BTreeMap<String, f64>>,
    #[serde(default, skip_serializing_if = "is_default")]
    #[ts(as = "Option<VerticalTrim>", optional)]
    pub vertical_trim: VerticalTrim,
    /// Style runs (normalized: sorted, non-overlapping, no empty or redundant overrides).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<TextRun>>", optional)]
    pub runs: Vec<TextRun>,
    /// One entry per paragraph, or empty when no paragraph has settings.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(as = "Option<Vec<ParagraphStyle>>", optional)]
    pub paragraphs: Vec<ParagraphStyle>,
}

/// Family of the shipped resource. The renderer checks it against the
/// typeface, and the CLI exports it alongside the other shared constants.
pub const BUNDLED_FONT_FAMILY: &str = include_str!("../assets/bundled-family.txt").trim_ascii();

impl Default for TextData {
    fn default() -> Self {
        TextData {
            characters: String::new(),
            font_family: BUNDLED_FONT_FAMILY.into(),
            font_weight: 400,
            italic: false,
            font_size: 16.0,
            line_height: None,
            letter_spacing: TextLength::Px(0.0),
            align: TextAlign::Left,
            resize: TextResize::AutoWidth,
            align_v: TextAlignV::Top,
            decoration: TextDecoration::None,
            case: TextCase::Original,
            paragraph_spacing: 0.0,
            paragraph_indent: 0.0,
            truncate: false,
            max_lines: None,
            features: None,
            decoration_style: TextDecorationStyle::Solid,
            decoration_offset: None,
            decoration_thickness: None,
            variations: None,
            vertical_trim: VerticalTrim::Standard,
            runs: vec![],
            paragraphs: vec![],
        }
    }
}

/// The fully resolved style of a span of characters.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedStyle<'a> {
    pub font_family: &'a str,
    pub font_weight: u16,
    pub italic: bool,
    pub font_size: f64,
    /// Letter spacing in px at this span's font size.
    pub letter_spacing: f64,
    /// Letter spacing as written (px or %), for exporters that keep the unit.
    pub letter_spacing_length: TextLength,
    pub decoration: TextDecoration,
    pub case: TextCase,
    /// `None` = the layer's fills.
    pub fills: Option<&'a [Paint]>,
    pub link: Option<&'a str>,
    /// Layer features with the run's on top.
    pub features: BTreeMap<String, u32>,
    pub decoration_style: TextDecorationStyle,
    /// Underline offset below the baseline in px at this span's size (`None`: the font's).
    pub decoration_offset: Option<f64>,
    /// Decoration thickness in px at this span's size (`None`: the font's).
    pub decoration_thickness: Option<f64>,
    /// Layer axes with the run's on top.
    pub variations: BTreeMap<String, f64>,
}

/// A maximal range with one style: either a run or a gap between runs (base style).
#[derive(Debug, Clone, PartialEq)]
pub struct Span<'a> {
    pub start: usize,
    pub end: usize,
    pub style: Option<&'a TextStyle>,
}

// ---------------------------------------------------------------------------------------------
// Lists and letter case (drawn alike by the renderer and the code exports)

/// Indentation per list level, in em of the layer's base font size (web: `LIST_INDENT_EM`).
pub const LIST_INDENT_EM: f64 = 1.5;
/// Space between a list marker and the content, in em (web: `LIST_GAP_EM`).
pub const LIST_GAP_EM: f64 = 0.5;

pub const LIST_BULLETS: [&str; 2] = ["•", "–"];
pub const ROMAN_MARKERS: [(usize, &str); 13] = [
    (1000, "m"),
    (900, "cm"),
    (500, "d"),
    (400, "cd"),
    (100, "c"),
    (90, "xc"),
    (50, "l"),
    (40, "xl"),
    (10, "x"),
    (9, "ix"),
    (5, "v"),
    (4, "iv"),
    (1, "i"),
];

fn roman(mut n: usize) -> String {
    let mut s = String::new();
    for (v, t) in ROMAN_MARKERS {
        while n >= v {
            s.push_str(t);
            n -= v;
        }
    }
    s
}

fn alpha(mut n: usize) -> String {
    let mut s = vec![];
    while n > 0 {
        n -= 1;
        s.push((b'a' + (n % 26) as u8) as char);
        n /= 26;
    }
    s.iter().rev().collect()
}

/// List markers of every paragraph (`None` for paragraphs outside lists): bullets • – by
/// level; ordered lists count consecutive list paragraphs per level as 1. → a. → i. (web: `listMarkers`).
pub fn list_markers(t: &TextData) -> Vec<Option<String>> {
    let n = t.paragraph_count();
    let mut counters = [0usize; MAX_LIST_INDENT as usize + 1];
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let p = t.paragraph(i);
        let Some(kind) = p.list else {
            counters = [0; MAX_LIST_INDENT as usize + 1];
            out.push(None);
            continue;
        };
        let level = p.indent as usize;
        for c in &mut counters[level + 1..] {
            *c = 0;
        }
        out.push(Some(match kind {
            // Glyphs Geist has, so every renderer (incl. the browser engine) draws the same.
            ListKind::Bullet => LIST_BULLETS[level % LIST_BULLETS.len()].to_string(),
            ListKind::Ordered => {
                counters[level] += 1;
                let k = counters[level];
                match level % 3 {
                    0 => format!("{k}."),
                    1 => format!("{}.", alpha(k)),
                    _ => format!("{}.", roman(k)),
                }
            }
        }));
    }
    out
}

/// `s` with the letter case transform applied (`prev` = the character before `s`, for title case).
pub fn apply_case(s: &str, case: TextCase, prev: Option<char>) -> String {
    match case {
        TextCase::Upper => s.to_uppercase(),
        TextCase::Lower => s.to_lowercase(),
        TextCase::Title => {
            let mut out = String::with_capacity(s.len());
            let mut prev = prev;
            for c in s.chars() {
                if c.is_alphanumeric() && !prev.is_some_and(|p| p.is_alphanumeric() || p == '\'' || p == '’') {
                    out.extend(c.to_uppercase());
                } else {
                    out.push(c);
                }
                prev = Some(c);
            }
            out
        }
        TextCase::Original | TextCase::SmallCaps => s.to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// UTF-16 helpers

/// Length of `s` in UTF-16 code units.
pub fn len16(s: &str) -> usize {
    s.chars().map(char::len_utf16).sum()
}

/// Byte offset of UTF-16 offset `i` in `s`; `None` past the end or inside a surrogate pair.
/// UTF-16 offsets that fall inside a surrogate pair (not character boundaries), ascending; one
/// pass, so checking many boundaries stays linear (H1 R4).
pub fn inside_pairs16(s: &str) -> Vec<usize> {
    let mut out = vec![];
    let mut at = 0;
    for c in s.chars() {
        if c.len_utf16() == 2 {
            out.push(at + 1);
        }
        at += c.len_utf16();
    }
    out
}

pub fn byte_at16(s: &str, i: usize) -> Option<usize> {
    let mut u = 0;
    for (b, c) in s.char_indices() {
        if u == i {
            return Some(b);
        }
        u += c.len_utf16();
        if u > i {
            return None;
        }
    }
    (u == i).then_some(s.len())
}

/// `s[start..end]` by UTF-16 offsets (clamped and snapped outward to char boundaries).
pub fn slice16(s: &str, start: usize, end: usize) -> &str {
    let (mut a, mut b) = (None, None);
    let mut u = 0;
    for (i, c) in s.char_indices() {
        if a.is_none() && u + c.len_utf16() > start {
            a = Some(i);
        }
        if b.is_none() && u >= end {
            b = Some(i);
        }
        u += c.len_utf16();
    }
    let a = a.unwrap_or(s.len());
    let b = b.unwrap_or(s.len()).max(a);
    &s[a..b]
}

/// UTF-16 offsets where each paragraph starts (the first is always 0).
pub fn paragraph_starts(s: &str) -> Vec<usize> {
    let mut out = vec![0];
    let mut u = 0;
    for c in s.chars() {
        u += c.len_utf16();
        if c == '\n' {
            out.push(u);
        }
    }
    out
}

fn count_newlines(s: &str) -> usize {
    s.bytes().filter(|&b| b == b'\n').count()
}

/// Lay runs over each other in order (later runs replace what they cover); sorted result.
fn paint_runs(input: Vec<TextRun>) -> Vec<TextRun> {
    let mut out: Vec<TextRun> = vec![];
    for r in input {
        if r.start >= r.end {
            continue;
        }
        let mut next = Vec::with_capacity(out.len() + 2);
        for o in out {
            if o.end <= r.start || o.start >= r.end {
                next.push(o);
                continue;
            }
            if o.start < r.start {
                next.push(TextRun { start: o.start, end: r.start, style: o.style.clone() });
            }
            if o.end > r.end {
                next.push(TextRun { start: r.end, end: o.end, style: o.style });
            }
        }
        next.push(r);
        next.sort_by_key(|r| r.start);
        out = next;
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Validation helpers

pub(crate) fn check_family(f: &str) -> Result<(), String> {
    if f.trim().is_empty() || f.len() > MAX_FONT_FAMILY_BYTES {
        return Err(format!("fontFamily must be 1–{MAX_FONT_FAMILY_BYTES} characters"));
    }
    Ok(())
}
fn check_weight(w: u16) -> Result<(), String> {
    if !(1..=MAX_FONT_WEIGHT).contains(&w) {
        return Err(format!("fontWeight must be between 1 and {MAX_FONT_WEIGHT}"));
    }
    Ok(())
}
fn check_size(s: f64) -> Result<(), String> {
    if !(s.is_finite() && s > 0.0 && s <= MAX_FONT_SIZE) {
        return Err(format!("fontSize must be between 0 and {MAX_FONT_SIZE}"));
    }
    Ok(())
}
/// Letter spacing limits: ±1000 px, or ±1000 % (±10 em).
fn check_letter_spacing(l: TextLength) -> Result<(), String> {
    let v = l.value();
    if !(v.is_finite() && v.abs() <= MAX_LETTER_SPACING) {
        return Err(match l {
            TextLength::Px(_) => {
                format!("letterSpacing must be between -{MAX_LETTER_SPACING} and {MAX_LETTER_SPACING} px")
            }
            TextLength::Percent(_) => {
                format!("letterSpacing must be between -{MAX_LETTER_SPACING}% and {MAX_LETTER_SPACING}%")
            }
        });
    }
    Ok(())
}
/// Line height limits: (0, 10000] px, or (0, 10000] % of the font size.
fn check_line_height(l: TextLength) -> Result<(), String> {
    let v = l.value();
    if !(v.is_finite() && v > 0.0 && v <= MAX_TEXT_SPACING) {
        return Err(match l {
            TextLength::Px(_) => format!("lineHeight must be positive (at most {MAX_TEXT_SPACING} px), or Auto"),
            TextLength::Percent(_) => format!("lineHeight must be positive (at most {MAX_TEXT_SPACING}%), or Auto"),
        });
    }
    Ok(())
}
fn check_link(l: &str) -> Result<(), String> {
    let ok = l.len() <= MAX_LINK_BYTES
        && (LINK_PREFIXES.iter().any(|prefix| l.starts_with(*prefix)) || (l.starts_with('#') && l.len() > 1));
    if !ok {
        return Err(format!(
            "link must be an https:, http: or mailto: URL, or #<layer id> (at most {MAX_LINK_BYTES} bytes)"
        ));
    }
    Ok(())
}
/// Decoration offset ±1000 px (or %), thickness 0–1000 px (or %).
fn check_decoration_lengths(offset: Option<TextLength>, thickness: Option<TextLength>) -> Result<(), String> {
    if offset.is_some_and(|o| !(o.value().is_finite() && o.value().abs() <= 1000.0)) {
        return Err("decorationOffset must be between -1000 and 1000 (px or %)".into());
    }
    if thickness.is_some_and(|t| !(t.value().is_finite() && (0.0..=1000.0).contains(&t.value()))) {
        return Err("decorationThickness must be between 0 and 1000 (px or %)".into());
    }
    Ok(())
}
/// Variable axes: at most 16, 4-character tags (weight is `fontWeight`), finite values.
fn check_variations(v: &BTreeMap<String, f64>) -> Result<(), String> {
    if v.len() > 16 {
        return Err("at most 16 variable axes".into());
    }
    for (tag, value) in v {
        if tag.len() != 4 || !tag.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(format!("variable axis tag {tag:?} must be 4 letters or digits (like \"wdth\")"));
        }
        if tag == "wght" {
            return Err("set the weight axis with fontWeight".into());
        }
        if !(value.is_finite() && value.abs() <= 100_000.0) {
            return Err(format!("variable axis {tag} must be a number between -100000 and 100000"));
        }
    }
    Ok(())
}
fn check_features(f: &BTreeMap<String, u32>) -> Result<(), String> {
    if f.len() > MAX_FEATURES {
        return Err(format!("at most {MAX_FEATURES} OpenType features"));
    }
    for (tag, v) in f {
        if tag.len() != 4 || !tag.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(format!("OpenType feature tag {tag:?} must be 4 letters or digits (like \"tnum\")"));
        }
        if *v > MAX_FEATURE_VALUE {
            return Err(format!("OpenType feature {tag} value must be 0–{MAX_FEATURE_VALUE}"));
        }
    }
    Ok(())
}

impl TextData {
    /// Whether `self` and `other` differ only in their content — characters, style ranges and
    /// paragraphs (what an instance overriding a text's characters keeps its own of). Every
    /// other field is compared: a new field must be listed here (the destructuring says so).
    pub fn same_style(&self, other: &TextData) -> bool {
        let TextData {
            characters: _,
            runs: _,
            paragraphs: _,
            font_family,
            font_weight,
            italic,
            font_size,
            line_height,
            letter_spacing,
            align,
            resize,
            align_v,
            decoration,
            case,
            paragraph_spacing,
            paragraph_indent,
            truncate,
            max_lines,
            features,
            decoration_style,
            decoration_offset,
            decoration_thickness,
            variations,
            vertical_trim,
        } = self;
        *font_family == other.font_family
            && *font_weight == other.font_weight
            && *italic == other.italic
            && *font_size == other.font_size
            && *line_height == other.line_height
            && *letter_spacing == other.letter_spacing
            && *align == other.align
            && *resize == other.resize
            && *align_v == other.align_v
            && *decoration == other.decoration
            && *case == other.case
            && *paragraph_spacing == other.paragraph_spacing
            && *paragraph_indent == other.paragraph_indent
            && *truncate == other.truncate
            && *max_lines == other.max_lines
            && *features == other.features
            && *decoration_style == other.decoration_style
            && *decoration_offset == other.decoration_offset
            && *decoration_thickness == other.decoration_thickness
            && *variations == other.variations
            && *vertical_trim == other.vertical_trim
    }

    /// The line height in px of a line set at `font_size` (each run's own size: a percentage
    /// follows it); `None` = Auto (the font's natural line height).
    pub fn line_height_px(&self, font_size: f64) -> Option<f64> {
        self.line_height.map(|l| l.px(font_size))
    }

    /// The layer's base letter spacing in px (at its base font size). Runs resolve their own
    /// with [`TextData::resolve`].
    pub fn letter_spacing_px(&self) -> f64 {
        self.letter_spacing.px(self.font_size)
    }

    /// UTF-16 length of the characters.
    pub fn len16(&self) -> usize {
        len16(&self.characters)
    }

    pub fn paragraph_count(&self) -> usize {
        count_newlines(&self.characters) + 1
    }

    /// Whether any run or paragraph carries settings (i.e. the text isn't single-style).
    pub fn is_rich(&self) -> bool {
        !self.runs.is_empty() || !self.paragraphs.is_empty()
    }

    pub fn validate(&self) -> Result<(), String> {
        check_size(self.font_size)?;
        check_weight(self.font_weight)?;
        check_family(&self.font_family)?;
        check_letter_spacing(self.letter_spacing)?;
        if let Some(l) = self.line_height {
            check_line_height(l)?;
        }
        for (name, v) in [("paragraphSpacing", self.paragraph_spacing), ("paragraphIndent", self.paragraph_indent)] {
            if !(v.is_finite() && (0.0..=MAX_TEXT_SPACING).contains(&v)) {
                return Err(format!("{name} must be between 0 and {MAX_TEXT_SPACING} px"));
            }
        }
        if self.max_lines.is_some_and(|m| !(1..=MAX_LINES).contains(&m)) {
            return Err(format!("maxLines must be between 1 and {MAX_LINES}"));
        }
        if let Some(f) = &self.features {
            check_features(f)?;
        }
        check_decoration_lengths(self.decoration_offset, self.decoration_thickness)?;
        if let Some(v) = &self.variations {
            check_variations(v)?;
        }
        let len = self.len16();
        if len > MAX_TEXT_LEN {
            return Err(format!("text is longer than {MAX_TEXT_LEN} characters"));
        }
        if self.runs.len() > MAX_TEXT_RUNS {
            return Err(format!("at most {MAX_TEXT_RUNS} style runs"));
        }
        let mut prev_end = 0;
        let inside = inside_pairs16(&self.characters);
        for r in &self.runs {
            let (s, e) = (r.start as usize, r.end as usize);
            if s >= e || s < prev_end || e > len {
                return Err(format!(
                    "text runs must be sorted, non-overlapping, non-empty ranges within 0–{len} (got {s}–{e})"
                ));
            }
            if inside.binary_search(&s).is_ok() || inside.binary_search(&e).is_ok() {
                return Err(format!("text run {s}–{e} splits a character"));
            }
            if r.style.is_empty() {
                return Err(format!("text run {s}–{e} has no style"));
            }
            r.style.validate()?;
            prev_end = e;
        }
        if !self.paragraphs.is_empty() {
            let n = self.paragraph_count();
            if self.paragraphs.len() != n {
                return Err(format!(
                    "paragraphs has {} entries but the text has {n} paragraphs",
                    self.paragraphs.len()
                ));
            }
            if let Some(p) = self.paragraphs.iter().find(|p| p.indent > MAX_LIST_INDENT) {
                return Err(format!("list indent {} is deeper than {MAX_LIST_INDENT}", p.indent));
            }
        }
        Ok(())
    }

    /// `s` without the fields equal to the base style (they override nothing).
    fn without_base_values(&self, s: &TextStyle) -> TextStyle {
        TextStyle {
            font_family: s.font_family.clone().filter(|v| *v != self.font_family),
            font_weight: s.font_weight.filter(|v| *v != self.font_weight),
            italic: s.italic.filter(|v| *v != self.italic),
            font_size: s.font_size.filter(|v| *v != self.font_size),
            letter_spacing: s.letter_spacing.filter(|v| *v != self.letter_spacing),
            decoration: s.decoration.filter(|v| *v != self.decoration),
            case: s.case.filter(|v| *v != self.case),
            fills: s.fills.clone(),
            link: s.link.clone(),
            features: s.features.clone().and_then(|f| {
                let base = self.features.clone().unwrap_or_default();
                let f: BTreeMap<String, u32> = f.into_iter().filter(|(k, v)| base.get(k) != Some(v)).collect();
                (!f.is_empty()).then_some(f)
            }),
            decoration_style: s.decoration_style.filter(|v| *v != self.decoration_style),
            decoration_offset: s.decoration_offset.filter(|v| Some(*v) != self.decoration_offset),
            decoration_thickness: s.decoration_thickness.filter(|v| Some(*v) != self.decoration_thickness),
            variations: s.variations.clone().and_then(|f| {
                let base = self.variations.clone().unwrap_or_default();
                let f: BTreeMap<String, f64> = f.into_iter().filter(|(k, v)| base.get(k) != Some(v)).collect();
                (!f.is_empty()).then_some(f)
            }),
        }
    }

    /// Restore the run invariants: resolve overlaps (later runs win), clip to the text, snap
    /// boundaries inside a surrogate pair forward, drop redundant fields and empty runs, merge
    /// equal neighbours. Also drops `paragraphs` when it doesn't match the paragraph count or
    /// carries nothing.
    pub fn normalize(&mut self) {
        let len = self.len16();
        let input = std::mem::take(&mut self.runs);
        let ordered = input.windows(2).all(|w| w[0].end <= w[1].start);
        let runs = if ordered { input } else { paint_runs(input) };
        let inside = inside_pairs16(&self.characters);
        let snap = |i: u32| -> u32 {
            let mut i = (i as usize).min(len);
            while i < len && inside.binary_search(&i).is_ok() {
                i += 1;
            }
            i as u32
        };
        let mut out: Vec<TextRun> = Vec::with_capacity(runs.len());
        for r in runs {
            let (mut start, end) = (snap(r.start), snap(r.end));
            if let Some(last) = out.last() {
                start = start.max(last.end);
            }
            if start >= end {
                continue;
            }
            let style = self.without_base_values(&r.style);
            if style.is_empty() {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.end == start && last.style == style => last.end = end,
                _ => out.push(TextRun { start, end, style }),
            }
        }
        self.runs = out;
        if self.paragraphs.len() != self.paragraph_count() || self.paragraphs.iter().all(ParagraphStyle::is_plain) {
            self.paragraphs.clear();
        }
    }

    /// Spans covering the whole text: runs, and the gaps between them (base style).
    pub fn spans(&self) -> Vec<Span<'_>> {
        let len = self.len16();
        let mut out = vec![];
        let mut at = 0;
        for r in &self.runs {
            let (s, e) = (r.start as usize, r.end as usize);
            if s > at {
                out.push(Span { start: at, end: s, style: None });
            }
            out.push(Span { start: s, end: e, style: Some(&r.style) });
            at = e;
        }
        if at < len || out.is_empty() {
            out.push(Span { start: at, end: len, style: None });
        }
        out
    }

    /// Spans containing at least one non-whitespace character. Consume the
    /// UTF-8 once, even when thousands of UTF-16 ranges share a paragraph.
    pub fn nonblank_spans(&self) -> impl Iterator<Item = Span<'_>> {
        let mut rest = self.characters.as_str();
        self.spans().into_iter().filter(move |span| {
            let end = byte_at16(rest, span.end - span.start).unwrap_or(rest.len());
            let (part, tail) = rest.split_at(end);
            rest = tail;
            !part.trim().is_empty()
        })
    }

    /// The full style of overrides `s` (or the base style).
    pub fn resolve<'a>(&'a self, s: Option<&'a TextStyle>) -> ResolvedStyle<'a> {
        let s = s.unwrap_or(&NO_OVERRIDES);
        let font_size = s.font_size.unwrap_or(self.font_size);
        let letter_spacing = s.letter_spacing.unwrap_or(self.letter_spacing);
        let mut features = self.features.clone().unwrap_or_default();
        if let Some(f) = &s.features {
            features.extend(f.iter().map(|(k, v)| (k.clone(), *v)));
        }
        let mut variations = self.variations.clone().unwrap_or_default();
        if let Some(v) = &s.variations {
            variations.extend(v.iter().map(|(k, v)| (k.clone(), *v)));
        }
        ResolvedStyle {
            font_family: s.font_family.as_deref().unwrap_or(&self.font_family),
            font_weight: s.font_weight.unwrap_or(self.font_weight),
            italic: s.italic.unwrap_or(self.italic),
            font_size,
            letter_spacing: letter_spacing.px(font_size),
            letter_spacing_length: letter_spacing,
            decoration: s.decoration.unwrap_or(self.decoration),
            case: s.case.unwrap_or(self.case),
            fills: s.fills.as_deref(),
            link: s.link.as_deref(),
            features,
            decoration_style: s.decoration_style.unwrap_or(self.decoration_style),
            decoration_offset: s.decoration_offset.or(self.decoration_offset).map(|l| l.px(font_size)),
            decoration_thickness: s.decoration_thickness.or(self.decoration_thickness).map(|l| l.px(font_size)),
            variations,
        }
    }

    /// The overrides of the character at `i` (`None` = base style).
    pub fn run_at(&self, i: usize) -> Option<&TextStyle> {
        self.runs.iter().find(|r| (r.start as usize) <= i && i < r.end as usize).map(|r| &r.style)
    }

    /// The style typing at `i` continues: the character before `i`, or the first one at 0.
    pub fn style_for_insert(&self, i: usize) -> Option<&TextStyle> {
        if i == 0 { self.run_at(0) } else { self.run_at(i - 1) }
    }

    /// Replace `[start, end)` (UTF-16) with `insert`. Inserted characters take `style` when
    /// given, else the style of the first replaced character, or (pure insertion) of the
    /// character before `start` (word-processor behavior).
    /// Paragraphs: the one containing `start` keeps its settings; new paragraphs copy them.
    /// Errors when the range is out of bounds or splits a character.
    pub fn replace(&mut self, start: usize, end: usize, insert: &str, style: Option<&TextStyle>) -> Result<(), String> {
        let len = self.len16();
        if start > end || end > len {
            return Err(format!("range {start}–{end} is outside the text (0–{len})"));
        }
        let (Some(bs), Some(be)) = (byte_at16(&self.characters, start), byte_at16(&self.characters, end)) else {
            return Err(format!("range {start}–{end} splits a character"));
        };
        let ins_len = len16(insert);
        let ins_style = match style {
            Some(s) => Some(s.clone()),
            None if end > start => self.run_at(start).cloned(),
            None => self.style_for_insert(start).cloned(),
        };
        // Paragraph settings.
        if !self.paragraphs.is_empty() {
            let removed = count_newlines(&self.characters[bs..be]);
            let added = count_newlines(insert);
            let p = count_newlines(&self.characters[..bs]);
            let keep = self.paragraphs[p];
            self.paragraphs.splice(p + 1..p + 1 + removed, std::iter::repeat_n(keep, added));
        }
        // Runs: shift, trim, split around the replaced range.
        let delta = ins_len as i64 - (end - start) as i64;
        let mut runs = Vec::with_capacity(self.runs.len() + 2);
        for r in std::mem::take(&mut self.runs) {
            let (s, e) = (r.start as usize, r.end as usize);
            if e <= start {
                runs.push(r);
            } else if s >= end {
                runs.push(TextRun { start: (s as i64 + delta) as u32, end: (e as i64 + delta) as u32, style: r.style });
            } else {
                // Overlaps the replaced range: keep the parts outside it.
                if s < start {
                    runs.push(TextRun { start: s as u32, end: start as u32, style: r.style.clone() });
                }
                if e > end {
                    runs.push(TextRun {
                        start: (end as i64 + delta) as u32,
                        end: (e as i64 + delta) as u32,
                        style: r.style,
                    });
                }
            }
        }
        if ins_len > 0
            && let Some(st) = ins_style
        {
            runs.push(TextRun { start: start as u32, end: (start + ins_len) as u32, style: st });
        }
        self.characters.replace_range(bs..be, insert);
        self.runs = runs;
        self.normalize();
        Ok(())
    }

    /// Apply `patch` to `[start, end)` (UTF-16). A `fills`/`link` set to an empty value clears
    /// the override (`fills: []`, `link: ""`).
    pub fn set_range_style(&mut self, start: usize, end: usize, patch: &TextStyle) -> Result<(), String> {
        let len = self.len16();
        if start > end || end > len {
            return Err(format!("range {start}–{end} is outside the text (0–{len})"));
        }
        if byte_at16(&self.characters, start).is_none() || byte_at16(&self.characters, end).is_none() {
            return Err(format!("range {start}–{end} splits a character"));
        }
        patch.validate_patch()?;
        if start == end {
            return Ok(());
        }
        let mut runs = vec![];
        for sp in self.spans() {
            let style = sp.style.cloned().unwrap_or_default();
            let (s, e) = (sp.start, sp.end);
            let mut piece = |a: usize, b: usize, st: TextStyle| {
                if a < b {
                    runs.push(TextRun { start: a as u32, end: b as u32, style: st });
                }
            };
            if e <= start || s >= end {
                piece(s, e, style);
                continue;
            }
            piece(s, start.max(s), style.clone());
            piece(start.max(s), end.min(e), style.merged(patch).cleared(patch));
            piece(end.min(e), e, style);
        }
        self.runs = runs;
        self.normalize();
        Ok(())
    }

    /// Set paragraph settings on every paragraph touched by `[start, end)`.
    pub fn set_paragraphs(&mut self, start: usize, end: usize, f: impl Fn(&mut ParagraphStyle)) -> Result<(), String> {
        let len = self.len16();
        if start > end || end > len {
            return Err(format!("range {start}–{end} is outside the text (0–{len})"));
        }
        let starts = paragraph_starts(&self.characters);
        if self.paragraphs.is_empty() {
            self.paragraphs = vec![ParagraphStyle::default(); starts.len()];
        }
        let first = starts.iter().rposition(|&s| s <= start).unwrap_or(0);
        let last = if end > start { starts.iter().rposition(|&s| s < end).unwrap_or(0) } else { first };
        for p in &mut self.paragraphs[first..=last.max(first)] {
            f(p);
            p.indent = p.indent.min(MAX_LIST_INDENT);
        }
        self.normalize();
        Ok(())
    }

    /// Make the paragraphs starting at the given offsets list items (kind, indent), all at once:
    /// one pass and one `normalize` however many items there are (markup `<li>`s; H1 R4).
    pub fn set_list_items(&mut self, items: &[(usize, ListKind, u8)]) -> Result<(), String> {
        if items.is_empty() {
            return Ok(());
        }
        let len = self.len16();
        let starts = paragraph_starts(&self.characters);
        if self.paragraphs.len() != starts.len() {
            self.paragraphs = vec![ParagraphStyle::default(); starts.len()];
        }
        for &(at, kind, indent) in items {
            if at > len {
                return Err(format!("offset {at} is outside the text (0–{len})"));
            }
            let p = starts.partition_point(|&s| s <= at).saturating_sub(1);
            self.paragraphs[p].list = Some(kind);
            self.paragraphs[p].indent = indent.min(MAX_LIST_INDENT);
        }
        self.normalize();
        Ok(())
    }

    /// Clear the overrides of the fields set in `fields` from every run (the layer-wide value
    /// was just set, as when the whole layer is selected in Figma).
    pub fn clear_run_fields(&mut self, fields: &TextStyle) {
        for r in &mut self.runs {
            r.style = r.style.cleared_by(fields);
        }
        self.normalize();
    }

    /// The paragraph settings of paragraph `p` (default when none are stored).
    pub fn paragraph(&self, p: usize) -> ParagraphStyle {
        self.paragraphs.get(p).copied().unwrap_or_default()
    }

    /// Replace the characters with `new`, keeping the styles of the unchanged prefix and suffix
    /// (a single replace of the differing middle).
    pub fn set_characters(&mut self, new: &str) {
        if self.characters == new {
            return;
        }
        let old = &self.characters;
        let old16: Vec<u16> = old.encode_utf16().collect();
        let new16: Vec<u16> = new.encode_utf16().collect();
        let mut p = old16.iter().zip(&new16).take_while(|(a, b)| a == b).count();
        let max_s = old16.len().min(new16.len()) - p;
        let mut s = old16.iter().rev().zip(new16.iter().rev()).take(max_s).take_while(|(a, b)| a == b).count();
        // Never split a surrogate pair.
        while p > 0 && p < old16.len() && (0xDC00..0xE000).contains(&old16[p]) {
            p -= 1;
        }
        while s > 0 && (0xDC00..0xE000).contains(&old16[old16.len() - s]) {
            s -= 1;
        }
        let insert = String::from_utf16_lossy(&new16[p..new16.len() - s]);
        let end = old16.len() - s;
        self.replace(p, end, &insert, None).expect("diff boundaries are valid");
    }
}

impl TextStyle {
    /// Patches may clear an override with an empty value; anything else must be valid.
    fn validate_patch(&self) -> Result<(), String> {
        let mut v = self.clone();
        if v.fills.as_ref().is_some_and(Vec::is_empty) {
            v.fills = None;
        }
        if v.link.as_deref() == Some("") {
            v.link = None;
        }
        v.validate()
    }

    /// After a merge: turn the "clear" markers of `patch` (`fills: []`, `link: ""`) into absent fields.
    fn cleared(mut self, patch: &TextStyle) -> TextStyle {
        if patch.fills.as_ref().is_some_and(Vec::is_empty) {
            self.fills = None;
        }
        if patch.link.as_deref() == Some("") {
            self.link = None;
        }
        self
    }

    /// `self` without the fields that are set in `fields`.
    pub fn cleared_by(&self, fields: &TextStyle) -> TextStyle {
        let mut s = self.clone();
        if fields.font_family.is_some() {
            s.font_family = None;
        }
        if fields.font_weight.is_some() {
            s.font_weight = None;
        }
        if fields.italic.is_some() {
            s.italic = None;
        }
        if fields.font_size.is_some() {
            s.font_size = None;
        }
        if fields.letter_spacing.is_some() {
            s.letter_spacing = None;
        }
        if fields.decoration.is_some() {
            s.decoration = None;
        }
        if fields.case.is_some() {
            s.case = None;
        }
        if fields.fills.is_some() {
            s.fills = None;
        }
        if fields.link.is_some() {
            s.link = None;
        }
        if let (Some(f), Some(clear)) = (&mut s.features, &fields.features) {
            f.retain(|k, _| !clear.contains_key(k));
            if f.is_empty() {
                s.features = None;
            }
        }
        if fields.decoration_style.is_some() {
            s.decoration_style = None;
        }
        if fields.decoration_offset.is_some() {
            s.decoration_offset = None;
        }
        if fields.decoration_thickness.is_some() {
            s.decoration_thickness = None;
        }
        if let (Some(v), Some(clear)) = (&mut s.variations, &fields.variations) {
            v.retain(|k, _| !clear.contains_key(k));
            if v.is_empty() {
                s.variations = None;
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> TextData {
        TextData { characters: s.into(), ..TextData::default() }
    }
    fn bold() -> TextStyle {
        TextStyle { font_weight: Some(700), ..TextStyle::default() }
    }
    fn run(start: u32, end: u32, style: TextStyle) -> TextRun {
        TextRun { start, end, style }
    }

    #[test]
    fn list_numbers_count_in_letters_and_roman_numerals() {
        assert_eq!(alpha(1), "a");
        assert_eq!(alpha(27), "aa");
        assert_eq!(roman(14), "xiv");
        assert_eq!(roman(1999), "mcmxcix");
    }

    #[test]
    fn utf16_offsets() {
        let s = "a😀b"; // 😀 is a surrogate pair
        assert_eq!(len16(s), 4);
        assert_eq!(byte_at16(s, 1), Some(1));
        assert_eq!(byte_at16(s, 2), None);
        assert_eq!(byte_at16(s, 3), Some(5));
        assert_eq!(byte_at16(s, 4), Some(6));
        assert_eq!(byte_at16(s, 5), None);
        assert_eq!(slice16(s, 1, 3), "😀");
        assert_eq!(paragraph_starts("ab\ncd\n"), vec![0, 3, 6]);
    }

    #[test]
    fn set_range_style_splits_and_merges() {
        let mut d = t("Hello world");
        d.set_range_style(0, 5, &bold()).unwrap();
        assert_eq!(d.runs, vec![run(0, 5, bold())]);
        d.set_range_style(5, 8, &bold()).unwrap();
        assert_eq!(d.runs, vec![run(0, 8, bold())]);
        // Back to the base weight removes the override.
        d.set_range_style(2, 4, &TextStyle { font_weight: Some(400), ..Default::default() }).unwrap();
        assert_eq!(d.runs, vec![run(0, 2, bold()), run(4, 8, bold())]);
        d.validate().unwrap();
    }

    #[test]
    fn replace_inherits_the_left_style_and_shifts_runs() {
        let mut d = t("Hello world");
        d.set_range_style(0, 5, &bold()).unwrap();
        d.replace(5, 5, "!!", None).unwrap();
        assert_eq!(d.characters, "Hello!! world");
        assert_eq!(d.runs, vec![run(0, 7, bold())]);
        d.replace(0, 2, "", None).unwrap();
        assert_eq!(d.runs, vec![run(0, 5, bold())]);
        // At position 0 the inserted text takes the first character's style.
        d.replace(0, 0, "X", None).unwrap();
        assert_eq!(d.runs, vec![run(0, 6, bold())]);
        // Typing after plain text stays plain.
        d.replace(d.len16(), d.len16(), "?", None).unwrap();
        assert_eq!(d.characters, "Xllo!! world?");
        assert_eq!(d.runs, vec![run(0, 6, bold())]);
        assert!(d.replace(0, 99, "", None).is_err());
    }

    #[test]
    fn replace_keeps_paragraph_settings() {
        let mut d = t("one\ntwo\nthree");
        d.set_paragraphs(4, 4, |p| p.list = Some(ListKind::Bullet)).unwrap();
        assert_eq!(d.paragraphs.len(), 3);
        // Enter inside the list paragraph continues the list.
        d.replace(7, 7, "\nmore", None).unwrap();
        assert_eq!(d.characters, "one\ntwo\nmore\nthree");
        let lists: Vec<_> = d.paragraphs.iter().map(|p| p.list).collect();
        assert_eq!(lists, vec![None, Some(ListKind::Bullet), Some(ListKind::Bullet), None]);
        // Joining paragraphs keeps the first one's settings.
        d.replace(3, 4, "", None).unwrap();
        assert_eq!(d.characters, "onetwo\nmore\nthree");
        let lists: Vec<_> = d.paragraphs.iter().map(|p| p.list).collect();
        assert_eq!(lists, vec![None, Some(ListKind::Bullet), None]);
        d.validate().unwrap();
        // No settings left → paragraphs is dropped.
        d.set_paragraphs(0, d.len16(), |p| p.list = None).unwrap();
        assert!(d.paragraphs.is_empty());
    }

    #[test]
    fn set_characters_keeps_styles_outside_the_change() {
        let mut d = t("Price: 10 USD");
        d.set_range_style(0, 6, &bold()).unwrap();
        d.set_range_style(10, 13, &TextStyle { italic: Some(true), ..Default::default() }).unwrap();
        d.set_characters("Price: 125 USD");
        assert_eq!(d.runs[0], run(0, 6, bold()));
        assert_eq!(d.runs[1].start, 11);
        assert_eq!(d.runs[1].end, 14);
        // Surrogate pairs aren't split by the diff.
        let mut e = t("a😀b");
        e.set_range_style(1, 3, &bold()).unwrap();
        e.set_characters("a😃b");
        assert_eq!(e.runs, vec![run(1, 3, bold())]);
        e.validate().unwrap();
    }

    #[test]
    fn validation_rejects_bad_runs() {
        let mut d = t("a😀b");
        d.runs = vec![run(0, 2, bold())];
        assert!(d.validate().unwrap_err().contains("splits"));
        d.runs = vec![run(1, 3, bold()), run(0, 1, bold())];
        assert!(d.validate().is_err());
        d.runs = vec![run(0, 1, TextStyle::default())];
        assert!(d.validate().is_err());
        d.runs = vec![run(0, 1, TextStyle { link: Some("javascript:alert(1)".into()), ..Default::default() })];
        assert!(d.validate().is_err());
        d.runs = vec![];
        d.paragraphs = vec![ParagraphStyle::default(); 2];
        assert!(d.validate().is_err());
        d.paragraphs = vec![];
        d.features = Some([("tnum".to_string(), 1)].into());
        d.validate().unwrap();
        d.features = Some([("tn".to_string(), 1)].into());
        assert!(d.validate().is_err());
    }

    #[test]
    fn normalize_resolves_overlaps_later_wins() {
        let mut d = t("abcdefgh");
        let it = TextStyle { italic: Some(true), ..Default::default() };
        d.runs = vec![run(0, 6, bold()), run(2, 4, it.clone())];
        d.normalize();
        assert_eq!(d.runs, vec![run(0, 2, bold()), run(2, 4, it), run(4, 6, bold())]);
    }

    #[test]
    fn nonblank_spans_keep_original_utf16_ranges_and_styles() {
        let mut d = t("💡 \n\u{2002}Ā 🚀");
        d.runs = vec![run(0, 2, bold()), run(5, 6, bold())];
        let parts: Vec<_> = d.nonblank_spans().map(|s| (s.start, s.end, s.style.is_some())).collect();
        assert_eq!(parts, [(0, 2, true), (5, 6, true), (6, 9, false)]);
        assert_eq!(t(" ").nonblank_spans().count(), 0);
        assert_eq!(t("").nonblank_spans().count(), 0);
    }

    #[test]
    fn clear_run_fields_and_resolve() {
        let mut d = t("abcd");
        let big_bold = TextStyle { font_weight: Some(700), font_size: Some(30.0), ..Default::default() };
        d.set_range_style(0, 2, &big_bold).unwrap();
        let r = d.resolve(d.run_at(0));
        assert_eq!((r.font_weight, r.font_size), (700, 30.0));
        d.clear_run_fields(&TextStyle { font_size: Some(1.0), ..Default::default() });
        assert_eq!(d.runs, vec![run(0, 2, bold())]);
        let spans = d.spans();
        assert_eq!(spans.len(), 2);
        assert_eq!((spans[1].start, spans[1].end, spans[1].style), (2, 4, None));
        // Clearing markers.
        let red = TextStyle { fills: Some(vec![Paint::solid(crate::paint::Color::BLACK)]), ..Default::default() };
        d.set_range_style(0, 4, &red).unwrap();
        d.set_range_style(0, 4, &TextStyle { fills: Some(vec![]), ..Default::default() }).unwrap();
        assert_eq!(d.runs, vec![run(0, 2, bold())]);
    }

    #[test]
    fn old_documents_still_read() {
        let v = serde_json::json!({"characters":"Hi","fontFamily":"Geist","fontWeight":400,"fontSize":16.0,
            "letterSpacing":0.0,"align":"left","resize":"autoWidth"});
        let d: TextData = serde_json::from_value(v.clone()).unwrap();
        assert_eq!(d, t("Hi"));
        // And plain text serializes exactly as before.
        assert_eq!(serde_json::to_value(&d).unwrap(), v);
    }

    #[test]
    fn px_lengths_keep_their_old_bytes() {
        // A file written before units existed: px line height and letter spacing, a run with px spacing.
        let old = r#"{"characters":"Hi there","fontFamily":"Geist","fontWeight":400,"fontSize":16.0,"lineHeight":24.0,"letterSpacing":-0.5,"align":"left","resize":"autoWidth","runs":[{"start":0,"end":2,"style":{"letterSpacing":1.25}}]}"#;
        let d: TextData = serde_json::from_str(old).unwrap();
        assert_eq!(d.line_height, Some(TextLength::Px(24.0)));
        assert_eq!(d.letter_spacing, TextLength::Px(-0.5));
        assert_eq!(d.runs[0].style.letter_spacing, Some(TextLength::Px(1.25)));
        assert_eq!(serde_json::to_string(&d).unwrap(), old, "byte-identical after load + save");
    }

    #[test]
    fn text_lengths_parse_serialize_and_resolve() {
        let pct: TextLength = serde_json::from_str(r#"{"value":150,"unit":"percent"}"#).unwrap();
        assert_eq!(pct, TextLength::Percent(150.0));
        assert_eq!(serde_json::to_string(&pct).unwrap(), r#"{"value":150.0,"unit":"percent"}"#);
        // Lenient input: px objects and strings; written canonically.
        let px: TextLength = serde_json::from_str(r#"{"value":2,"unit":"px"}"#).unwrap();
        assert_eq!(serde_json::to_string(&px).unwrap(), "2.0");
        for (s, want) in [
            (r#""150%""#, TextLength::Percent(150.0)),
            (r#"" -2 % ""#, TextLength::Percent(-2.0)),
            (r#""24px""#, TextLength::Px(24.0)),
            (r#""1.5""#, TextLength::Px(1.5)),
            ("3", TextLength::Px(3.0)),
        ] {
            assert_eq!(serde_json::from_str::<TextLength>(s).unwrap(), want, "{s}");
        }
        for bad in [r#""wide""#, r#""%""#, r#"{"value":1,"unit":"em"}"#, "true", r#""NaN%""#] {
            assert!(serde_json::from_str::<TextLength>(bad).is_err(), "{bad}");
        }
        assert_eq!(TextLength::Percent(150.0).to_string(), "150%");
        assert_eq!(TextLength::Px(1.5).to_string(), "1.5");
        assert_eq!(TextLength::Percent(-2.0).px(20.0), -0.4);
        assert_eq!(TextLength::Px(3.0).px(20.0), 3.0);
        assert_eq!(TextLength::Px(3.0).scaled(2.0), TextLength::Px(6.0));
        assert_eq!(TextLength::Percent(5.0).scaled(2.0), TextLength::Percent(5.0));
        // The layer resolvers.
        let mut d = t("Hi");
        assert_eq!(d.line_height_px(16.0), None, "Auto");
        d.line_height = Some(TextLength::Percent(150.0));
        d.letter_spacing = TextLength::Percent(10.0);
        assert_eq!((d.line_height_px(16.0), d.line_height_px(32.0)), (Some(24.0), Some(48.0)));
        assert_eq!(d.letter_spacing_px(), 1.6);
        let r = d.resolve(None);
        assert_eq!((r.letter_spacing, r.letter_spacing_length), (1.6, TextLength::Percent(10.0)));
        d.validate().unwrap();
    }

    #[test]
    fn text_lengths_validate_per_unit() {
        let mut d = t("Hi");
        d.line_height = Some(TextLength::Percent(0.0));
        assert!(d.validate().unwrap_err().contains('%'));
        d.line_height = Some(TextLength::Px(-1.0));
        assert!(d.validate().unwrap_err().contains("px"));
        d.line_height = Some(TextLength::Percent(140.0));
        d.letter_spacing = TextLength::Percent(-1001.0);
        assert!(d.validate().unwrap_err().contains("1000%"));
        d.letter_spacing = TextLength::Percent(-5.0);
        d.runs =
            vec![run(0, 1, TextStyle { letter_spacing: Some(TextLength::Px(f64::INFINITY)), ..Default::default() })];
        assert!(d.validate().is_err());
        d.runs = vec![];
        d.validate().unwrap();
    }
}
