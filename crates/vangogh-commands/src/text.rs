//! Text commands (docs/09): content, layer-wide style, range styles, lists, find and replace.
//! Text boxes are measured with the real text engine (`vangogh_render::measure_text`: Skia's
//! paragraph layout with the same fonts the canvas draws).

use crate::create::text_layer_name;
use crate::helpers::*;
use crate::text_markup::{parse_case, parse_decoration};
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use std::collections::BTreeMap;
use vangogh_doc::Op;
use vangogh_geometry::Size;
use vangogh_schema::text::len16;
use vangogh_schema::{
    ListKind, NodeId, NodeKind, Paint, ParagraphStyle, TextAlign, TextAlignV, TextData, TextDecorationStyle,
    TextLength, TextResize, TextRun, TextStyle, VerticalTrim,
};

pub fn register(r: &mut Registry) {
    r.register(
        "text.setContent",
        "Edit text",
        "Replace the characters of a text layer. Without `runs`, styles of the unchanged start and end are kept \
         (rich text survives small edits); with `runs`/`paragraphs` the whole rich content is replaced.",
        set_content,
    );
    r.register(
        "text.setStyle",
        "Text style",
        "Change the font, paragraph and box settings of whole text layers. Setting a character property \
         (font, size, weight, italic, letter spacing, decoration, case, features) here applies it to all the text, \
         replacing range styles of that property.",
        set_style,
    );
    r.register(
        "text.setRangeStyle",
        "Style text",
        "Style part of a text layer: the characters start–end (UTF-16 offsets), or every occurrence of `match`. \
         Only the given properties change. fills [] and link \"none\" remove those overrides.",
        set_range_style,
    );
    r.register(
        "text.setList",
        "Text list",
        "Make the paragraphs of a text layer touched by start–end (default: all) bullet or numbered list items, \
         change their indent level, or turn the list off.",
        set_list,
    );
    r.register(
        "text.replaceFonts",
        "Replace fonts",
        "Replace font families in text layers (base styles and styled ranges), e.g. missing fonts. Inside `scope` \
         (layers, frames or pages; default: the whole document).",
        replace_fonts,
    );
    r.register(
        "text.findReplace",
        "Replace text",
        "Find text in text layers (inside `scope`: layers, frames or pages; default: the whole document) and \
         replace every match. Styles of the replaced characters carry over.",
        find_replace,
    );
}

/// The box a text layer needs (`width` is the current width, kept for auto-height text).
pub(crate) fn measure_text_size(t: &TextData, width: f64) -> Size {
    let (w, h) = vangogh_render::measure_text(t, width);
    Size::new(w, h)
}

fn text_node<'a>(ctx: &'a CommandCtx, id: NodeId) -> Result<&'a vangogh_schema::Node, CommandError> {
    let n = node(ctx.doc, id)?;
    if n.kind != NodeKind::Text {
        return Err(CommandError::invalid(format!("{id} is a {:?}, not a text layer", n.kind)));
    }
    Ok(n)
}

/// Ops that write `t` back (`Doc::apply` re-measures auto-sizing text). Layers whose name follows
/// their content (never renamed) keep following it.
pub(crate) fn write_text(id: NodeId, n: &vangogh_schema::Node, t: TextData, ops: &mut Vec<Op>) {
    if let Some(old) = &n.text
        && old.characters != t.characters
        && n.name == text_layer_name(&old.characters)
    {
        let name = text_layer_name(&t.characters);
        if name != n.name {
            ops.push(Op::set(id, "name", name));
        }
    }
    if n.text.as_ref() != Some(&t) {
        ops.push(Op::set(id, "text", &t));
    }
}

fn invalid(e: String) -> CommandError {
    CommandError::invalid(e)
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetContent {
    id: NodeId,
    /// The new characters (or give `text`).
    characters: Option<String>,
    /// Style runs over the new characters (UTF-16 offsets). Replaces all existing runs.
    #[serde(default)]
    runs: Option<Vec<TextRun>>,
    /// One entry per paragraph (list settings). Replaces the existing ones.
    #[serde(default)]
    paragraphs: Option<Vec<ParagraphStyle>>,
    /// The whole rich text (characters, base style, runs, paragraphs) at once, as the in-place
    /// editor commits it. Excludes `characters`/`runs`/`paragraphs`.
    #[serde(default)]
    text: Option<TextData>,
}

fn set_content(ctx: &mut CommandCtx, a: SetContent) -> CommandResult {
    let n = text_node(ctx, a.id)?;
    let mut t = n.text.clone().unwrap();
    if let Some(full) = a.text {
        if a.characters.is_some() || a.runs.is_some() || a.paragraphs.is_some() {
            return Err(CommandError::invalid("give either text or characters (with runs/paragraphs), not both"));
        }
        t = full;
        t.validate().map_err(invalid)?;
        t.normalize();
    } else if a.runs.is_some() || a.paragraphs.is_some() {
        t.characters =
            a.characters.ok_or_else(|| CommandError::invalid("characters is required with runs/paragraphs"))?;
        t.runs = a.runs.unwrap_or_default();
        t.paragraphs = a.paragraphs.unwrap_or_default();
        t.validate().map_err(invalid)?;
        t.normalize();
    } else {
        let c = a.characters.ok_or_else(|| CommandError::invalid("give characters or text"))?;
        t.set_characters(&c);
    }
    t.validate().map_err(invalid)?;
    if Some(&t) == n.text.as_ref() {
        return Ok(CommandOutput::default());
    }
    let mut ops = vec![];
    write_text(a.id, n, t, &mut ops);
    Ok(CommandOutput::ops(ops))
}

/// A decoration offset or thickness argument: a [`TextLength`], or `"auto"` (the font's own).
struct AutoLength(Option<TextLength>);

fn auto_length<'de, D: serde::Deserializer<'de>>(d: D, error: &str) -> Result<Option<TextLength>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Repr {
        Auto(AutoWord),
        Length(TextLength),
    }
    #[derive(Deserialize)]
    enum AutoWord {
        #[serde(rename = "auto", alias = "Auto", alias = "AUTO")]
        Auto,
    }
    match Repr::deserialize(d).map_err(|_| serde::de::Error::custom(error))? {
        Repr::Auto(_) => Ok(None),
        Repr::Length(l) => Ok(Some(l)),
    }
}

impl<'de> Deserialize<'de> for AutoLength {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        auto_length(d, r#"expected px (2), a percentage of the font size ("10%"), or "auto""#).map(Self)
    }
}

impl JsonSchema for AutoLength {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "AutoLength".into()
    }
    fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let length = g.subschema_for::<TextLength>();
        schemars::json_schema!({
            "description": "px (a number), a percentage of the font size (\"10%\"), or \"auto\" for the font's own.",
            "anyOf": [length, { "type": "string", "enum": ["auto"] }]
        })
    }
}

/// A `lineHeight` argument: a [`TextLength`], or Auto as `"auto"` or `0`.
struct LineHeight(Option<TextLength>);

impl<'de> Deserialize<'de> for LineHeight {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let length = auto_length(
            d,
            r#"lineHeight needs px (24), a percentage of the font size ({"value": 150, "unit": "percent"} or "150%"), or "auto""#,
        )?;
        Ok(Self(length.filter(|v| v.value() != 0.0)))
    }
}

impl JsonSchema for LineHeight {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "LineHeight".into()
    }
    fn json_schema(g: &mut schemars::SchemaGenerator) -> schemars::Schema {
        let length = g.subschema_for::<TextLength>();
        schemars::json_schema!({
            "description": "Line height: px (a number, e.g. 24), a percentage of each character's font size \
                ({\"value\": 150, \"unit\": \"percent\"} or \"150%\"), or \"auto\" (also 0) for the font's natural height.",
            "anyOf": [length, { "type": "string", "enum": ["auto"] }]
        })
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetStyle {
    ids: Vec<NodeId>,
    font_family: Option<String>,
    /// 1–1000 (400 regular, 700 bold).
    font_weight: Option<u16>,
    italic: Option<bool>,
    /// Font size in px.
    font_size: Option<f64>,
    line_height: Option<LineHeight>,
    /// Letter spacing: px (a number, e.g. 1) or a percentage of the font size ({"value": -2, "unit": "percent"}
    /// or "-2%"; 1% = 0.01 em).
    letter_spacing: Option<TextLength>,
    align: Option<TextAlign>,
    /// Vertical alignment in a fixed-size box.
    align_v: Option<TextAlignV>,
    resize: Option<TextResize>,
    /// underline | strikethrough | none.
    decoration: Option<String>,
    /// upper | lower | title | smallCaps | original.
    case: Option<String>,
    /// Space after each paragraph, px.
    paragraph_spacing: Option<f64>,
    /// First-line indent of each paragraph, px.
    paragraph_indent: Option<f64>,
    /// End with "…" when the text doesn't fit (fixed or max lines).
    truncate: Option<bool>,
    /// With truncate: most lines shown; 0 = no limit.
    max_lines: Option<u32>,
    /// OpenType features by tag (tnum, liga, ss01…): 1 on, 0 off. Merged into the current set.
    features: Option<BTreeMap<String, u32>>,
    /// solid | dotted | wavy: how underlines and strikethroughs are drawn.
    decoration_style: Option<TextDecorationStyle>,
    /// Underline offset below the baseline: px, a percentage of the font size, or "auto".
    decoration_offset: Option<AutoLength>,
    /// Decoration thickness: px, a percentage of the font size, or "auto".
    decoration_thickness: Option<AutoLength>,
    /// Variable font axes other than weight, by tag (wdth, opsz, slnt, custom): a value, or null
    /// to remove the axis. Merged into the current set.
    variations: Option<BTreeMap<String, Option<f64>>>,
    /// standard | capHeight: trim the text box to the cap height and the baseline.
    vertical_trim: Option<VerticalTrim>,
}

fn set_style(ctx: &mut CommandCtx, a: SetStyle) -> CommandResult {
    require_ids(&a.ids)?;
    let decoration = a.decoration.as_deref().map(parse_decoration).transpose().map_err(invalid)?;
    let case = a.case.as_deref().map(parse_case).transpose().map_err(invalid)?;
    let mut ops = vec![];
    for id in &a.ids {
        let n = text_node(ctx, *id)?;
        let mut t = n.text.clone().unwrap();
        // Character properties set layer-wide replace the range overrides of the same property.
        if a.font_family.as_ref().is_some_and(|s| s.trim().is_empty()) {
            return Err(CommandError::invalid("fontFamily cannot be empty"));
        }
        if let Some(v) = a.letter_spacing {
            check_finite("letterSpacing", v.value())?;
        }
        let mut cleared = TextStyle {
            font_family: a.font_family.clone(),
            font_weight: a.font_weight,
            italic: a.italic,
            font_size: a.font_size,
            letter_spacing: a.letter_spacing,
            decoration,
            case,
            features: a.features.clone(),
            decoration_style: a.decoration_style,
            decoration_offset: a.decoration_offset.as_ref().map(|v| v.0.unwrap_or_default()),
            decoration_thickness: a.decoration_thickness.as_ref().map(|v| v.0.unwrap_or_default()),
            ..Default::default()
        };
        assign(&mut t.font_family, a.font_family.clone());
        assign(&mut t.font_weight, a.font_weight);
        assign(&mut t.italic, a.italic);
        assign(&mut t.font_size, a.font_size);
        assign(&mut t.line_height, a.line_height.as_ref().map(|l| l.0));
        assign(&mut t.letter_spacing, a.letter_spacing);
        assign(&mut t.decoration, decoration);
        assign(&mut t.case, case);
        if let Some(v) = &a.features {
            let mut f = t.features.take().unwrap_or_default();
            f.extend(v.iter().map(|(k, v)| (k.clone(), *v)));
            t.features = (!f.is_empty()).then_some(f);
        }
        assign(&mut t.decoration_style, a.decoration_style);
        assign(&mut t.decoration_offset, a.decoration_offset.as_ref().map(|l| l.0));
        assign(&mut t.decoration_thickness, a.decoration_thickness.as_ref().map(|l| l.0));
        if let Some(v) = &a.variations {
            let mut axes = t.variations.take().unwrap_or_default();
            for (tag, value) in v {
                match value {
                    Some(x) => axes.insert(tag.clone(), *x),
                    None => axes.remove(tag),
                };
            }
            t.variations = (!axes.is_empty()).then_some(axes);
            cleared.variations = Some(v.keys().map(|k| (k.clone(), 0.0)).collect());
        }
        assign(&mut t.vertical_trim, a.vertical_trim);
        assign(&mut t.align, a.align);
        assign(&mut t.align_v, a.align_v);
        assign(&mut t.resize, a.resize);
        assign(&mut t.paragraph_spacing, a.paragraph_spacing);
        assign(&mut t.paragraph_indent, a.paragraph_indent);
        assign(&mut t.truncate, a.truncate);
        if let Some(v) = a.max_lines {
            t.max_lines = (v > 0).then_some(v);
        }
        t.clear_run_fields(&cleared);
        t.validate().map_err(invalid)?;
        write_text(*id, n, t, &mut ops);
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetRangeStyle {
    id: NodeId,
    /// First character (UTF-16 offset). With `end`; or use `match`.
    start: Option<usize>,
    /// End of the range (exclusive).
    end: Option<usize>,
    /// Style every occurrence of this text instead of a range.
    #[serde(rename = "match")]
    matching: Option<String>,
    font_family: Option<String>,
    font_weight: Option<u16>,
    italic: Option<bool>,
    font_size: Option<f64>,
    /// Letter spacing: px (a number) or a percentage of the font size ({"value": -2, "unit": "percent"} or "-2%").
    letter_spacing: Option<TextLength>,
    /// underline | strikethrough | none.
    decoration: Option<String>,
    /// upper | lower | title | smallCaps | original.
    case: Option<String>,
    /// Text color(s) of the range; [] = back to the layer's fills.
    fills: Option<Vec<Paint>>,
    /// https:, http:, mailto: URL or #<layer id>; "none" removes the link.
    link: Option<String>,
    /// OpenType features by tag: 1 on, 0 off.
    features: Option<BTreeMap<String, u32>>,
    /// solid | dotted | wavy.
    decoration_style: Option<TextDecorationStyle>,
    /// Underline offset: px or a percentage of the font size.
    decoration_offset: Option<TextLength>,
    /// Decoration thickness: px or a percentage of the font size.
    decoration_thickness: Option<TextLength>,
    /// Variable font axes other than weight, by tag.
    variations: Option<BTreeMap<String, f64>>,
}

impl SetRangeStyle {
    fn to_style(&self) -> Result<TextStyle, CommandError> {
        Ok(TextStyle {
            font_family: self.font_family.clone(),
            font_weight: self.font_weight,
            italic: self.italic,
            font_size: self.font_size,
            letter_spacing: self.letter_spacing,
            decoration: self.decoration.as_deref().map(parse_decoration).transpose().map_err(invalid)?,
            case: self.case.as_deref().map(parse_case).transpose().map_err(invalid)?,
            fills: self.fills.clone(),
            // "none" removes the link, as "" (the old form) does.
            link: self.link.as_deref().map(|l| if l == "none" { String::new() } else { l.to_string() }),
            features: self.features.clone(),
            decoration_style: self.decoration_style,
            decoration_offset: self.decoration_offset,
            decoration_thickness: self.decoration_thickness,
            variations: self.variations.clone(),
        })
    }
}

/// UTF-16 ranges of every occurrence of `needle` in `hay`. Without `match_case` both are
/// lowercased char by char; a match counts only where it starts and ends on whole original
/// characters (lowercasing can change byte lengths, e.g. "Ⱥ" → "ⱥ" grows by a byte).
fn occurrences(hay: &str, needle: &str, match_case: bool, whole_word: bool) -> Vec<(usize, usize)> {
    if needle.is_empty() {
        return vec![];
    }
    let fold = |c: char, out: &mut String| if match_case { out.push(c) } else { out.extend(c.to_lowercase()) };
    let mut n = String::new();
    needle.chars().for_each(|c| fold(c, &mut n));
    // The folded haystack, and for each of its byte offsets the original one (where it starts a char).
    let mut h = String::with_capacity(hay.len());
    let mut orig: Vec<Option<usize>> = Vec::with_capacity(hay.len() + 1);
    for (i, c) in hay.char_indices() {
        let at = h.len();
        fold(c, &mut h);
        orig.resize(h.len(), None);
        orig[at] = Some(i);
    }
    orig.push(Some(hay.len()));
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let mut out = vec![];
    let mut from = 0;
    while let Some(i) = h[from..].find(&n) {
        let fb = from + i;
        let fe = fb + n.len();
        let hit = match (orig[fb], orig[fe]) {
            (Some(b), Some(e)) => {
                (!whole_word || (!word(hay[..b].chars().last()) && !word(hay[e..].chars().next()))).then_some((b, e))
            }
            _ => None,
        };
        match hit {
            Some((b, e)) => {
                out.push((len16(&hay[..b]), len16(&hay[..e])));
                from = fe;
            }
            None => from = fb + h[fb..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

fn set_range_style(ctx: &mut CommandCtx, a: SetRangeStyle) -> CommandResult {
    let n = text_node(ctx, a.id)?;
    let mut t = n.text.clone().unwrap();
    let style = a.to_style()?;
    if style.is_empty() {
        return Err(CommandError::invalid("give at least one style property to set"));
    }
    let ranges = match (&a.matching, a.start, a.end) {
        (Some(m), None, None) => {
            let r = occurrences(&t.characters, m, true, false);
            if r.is_empty() {
                return Err(CommandError::new("no_match", format!("{:?} doesn't occur in {}", m, a.id)));
            }
            r
        }
        (None, Some(s), Some(e)) => vec![(s, e)],
        (None, None, None) => vec![(0, t.len16())],
        _ => return Err(CommandError::invalid("give start and end, or match (not both)")),
    };
    for (s, e) in ranges {
        t.set_range_style(s, e, &style).map_err(invalid)?;
    }
    t.validate().map_err(invalid)?;
    let mut ops = vec![];
    write_text(a.id, n, t, &mut ops);
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetList {
    /// Text layers to change.
    ids: Vec<NodeId>,
    /// Range whose paragraphs change (UTF-16 offsets; one layer only); default: the whole text.
    start: Option<usize>,
    end: Option<usize>,
    /// bullet | ordered | none.
    list: Option<String>,
    /// Indent level 0–8 (set), or change it with `indentBy` (+1 / -1).
    indent: Option<u8>,
    indent_by: Option<i8>,
}

fn set_list(ctx: &mut CommandCtx, a: SetList) -> CommandResult {
    require_ids(&a.ids)?;
    if a.ids.len() > 1 && (a.start.is_some() || a.end.is_some()) {
        return Err(CommandError::invalid("start/end need exactly one layer in ids"));
    }
    let kind = match a.list.as_deref() {
        None => None,
        Some("bullet") => Some(Some(ListKind::Bullet)),
        Some("ordered") => Some(Some(ListKind::Ordered)),
        Some("none") => Some(None),
        Some(other) => return Err(CommandError::invalid(format!("list is bullet, ordered or none (not {other:?})"))),
    };
    if kind.is_none() && a.indent.is_none() && a.indent_by.is_none() {
        return Err(CommandError::invalid("give list, indent or indentBy"));
    }
    let mut ops = vec![];
    for id in &a.ids {
        let n = text_node(ctx, *id)?;
        let mut t = n.text.clone().unwrap();
        let (s, e) = (a.start.unwrap_or(0), a.end.unwrap_or(t.len16()));
        t.set_paragraphs(s, e, |p| {
            if let Some(k) = kind {
                p.list = k;
                if k.is_none() {
                    p.indent = 0;
                }
            }
            assign(&mut p.indent, a.indent);
            if let Some(d) = a.indent_by {
                p.indent = (p.indent as i16 + d as i16).clamp(0, vangogh_schema::MAX_LIST_INDENT as i16) as u8;
            }
        })
        .map_err(invalid)?;
        t.validate().map_err(invalid)?;
        write_text(*id, n, t, &mut ops);
    }
    let label = match kind {
        Some(Some(ListKind::Bullet)) => "Bulleted list",
        Some(Some(ListKind::Ordered)) => "Numbered list",
        Some(None) => "Remove list",
        None => "Change indent",
    };
    Ok(CommandOutput::ops(ops).label(label))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FindReplace {
    /// Layers, frames or pages to search in (descendants included); default: the whole document.
    #[serde(default)]
    scope: Vec<NodeId>,
    find: String,
    replace: String,
    #[serde(default)]
    match_case: bool,
    #[serde(default)]
    whole_word: bool,
    /// Replace only this match (0-based, in document order of the matches found).
    nth: Option<usize>,
}

fn find_replace(ctx: &mut CommandCtx, a: FindReplace) -> CommandResult {
    if a.find.is_empty() {
        return Err(CommandError::invalid("find cannot be empty"));
    }
    // The whole file = its pages (not the definitions' library copies).
    let roots = if a.scope.is_empty() { ctx.doc.pages() } else { a.scope.clone() };
    let mut seen = std::collections::BTreeSet::new();
    let mut ops = vec![];
    let (mut passed, mut count) = (0, 0);
    'roots: for r in roots {
        node(ctx.doc, r)?;
        for id in ctx.doc.subtree(r) {
            let n = ctx.doc.get(id).unwrap();
            if n.kind != NodeKind::Text || n.locked || !seen.insert(id) {
                continue;
            }
            let Some(old) = &n.text else { continue };
            let mut found = occurrences(&old.characters, &a.find, a.match_case, a.whole_word);
            if let Some(nth) = a.nth {
                // Only the requested match, counting across layers in document order.
                if nth >= passed + found.len() {
                    passed += found.len();
                    continue;
                }
                found = vec![found[nth - passed]];
            }
            if found.is_empty() {
                continue;
            }
            let mut t = old.clone();
            // Back to front so earlier offsets stay valid.
            for (s, e) in found.iter().rev() {
                t.replace(*s, *e, &a.replace, None).map_err(invalid)?;
            }
            t.validate().map_err(invalid)?;
            count += found.len();
            write_text(id, n, t, &mut ops);
            if a.nth.is_some() {
                break 'roots;
            }
        }
    }
    if count == 0 {
        return Err(CommandError::new("no_match", format!("{:?} wasn't found", a.find)));
    }
    let label = if count == 1 { "Replace 1 match".to_string() } else { format!("Replace {count} matches") };
    Ok(CommandOutput::ops(ops).label(label))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FontSwap {
    from: String,
    to: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReplaceFonts {
    /// Family replacements.
    fonts: Vec<FontSwap>,
    /// Layers, frames or pages to change (descendants included); default: the whole document.
    #[serde(default)]
    scope: Vec<NodeId>,
}

fn replace_fonts(ctx: &mut CommandCtx, a: ReplaceFonts) -> CommandResult {
    if a.fonts.is_empty() {
        return Err(CommandError::invalid("fonts must list at least one replacement"));
    }
    if let Some(f) = a.fonts.iter().find(|f| f.to.trim().is_empty() || f.to.len() > 256) {
        return Err(CommandError::invalid(format!("replacement for {:?} must be a font family name", f.from)));
    }
    let swap = |family: &str| a.fonts.iter().find(|f| f.from == family).map(|f| f.to.clone());
    for r in &a.scope {
        node(ctx.doc, *r)?;
    }
    let in_scope = |id: NodeId| a.scope.is_empty() || a.scope.iter().any(|r| *r == id || ctx.doc.is_ancestor(*r, id));
    // The font index names the layers using each family: no walk over the document.
    let users: std::collections::BTreeSet<NodeId> = a
        .fonts
        .iter()
        .flat_map(|f| ctx.doc.users_of(&vangogh_doc::Ref::Font(f.from.clone())))
        .filter(|id| in_scope(*id))
        .collect();
    if users.is_empty() {
        return Err(CommandError::new("no_match", "none of these fonts are used here"));
    }
    let mut ops = vec![];
    for id in users {
        let n = ctx.doc.get(id).unwrap();
        let Some(old) = n.text.as_ref().filter(|_| n.kind == NodeKind::Text) else { continue };
        let follows = |unit: &str| follows_main(ctx.doc, id, unit, in_scope);
        let mut t = old.clone();
        if let Some(f) = swap(&t.font_family).filter(|_| !follows("text.fontFamily")) {
            t.font_family = f;
        }
        let runs = if follows("text.characters") { &mut [][..] } else { &mut t.runs[..] };
        for run in runs {
            if let Some(to) = run.style.font_family.as_deref().and_then(swap) {
                run.style.font_family = Some(to);
            }
        }
        if t != *old {
            t.normalize();
            write_text(id, n, t, &mut ops);
        }
    }
    Ok(CommandOutput::ops(ops))
}

#[cfg(test)]
mod tests {
    use super::occurrences;

    /// The web's find bar matches the same way (`apps/web/src/editor/text/findReplace.ts`): both run
    /// `tests/fixtures/find.json` (H1.MIRR).
    #[test]
    fn finds_occurrences() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/find.json");
        let cases: Vec<serde_json::Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert!(cases.len() >= 10);
        for c in &cases {
            let got = occurrences(
                c["text"].as_str().unwrap(),
                c["find"].as_str().unwrap(),
                c["matchCase"].as_bool().unwrap(),
                c["wholeWord"].as_bool().unwrap(),
            );
            let want: Vec<(usize, usize)> = serde_json::from_value(c["expect"].clone()).unwrap();
            assert_eq!(got, want, "{}", c["name"]);
        }
    }
}
