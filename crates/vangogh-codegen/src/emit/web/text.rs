//! Text layers on the web: the layer's own declarations, and its content as elements — styled
//! ranges as `<span>`s (links as `<a>`), paragraphs as blocks with their spacing and indent, list
//! markers, and the wrapper vertical alignment needs. It follows vanGogh's text layout
//! (vangogh-render `text.rs`, the editor's `richTextHtml.ts`) so the page draws what the canvas
//! draws:
//! - line boxes: Auto and percentage line heights follow each run's size, px is one height for all;
//! - one block per paragraph, `paragraphSpacing` below each but the last, first-line indent;
//! - list content indented `(indent + 1) × 1.5` em of the layer's size, the marker right-aligned
//!   `0.5` em before it in the style of the paragraph's first character;
//! - truncation: at most `maxLines` lines, the last ending in an ellipsis.
//!
//! Decorations propagate to descendants in CSS and can't be switched off there, so when a range
//! changes the decoration every range carries its own (as the canvas draws them per run).

use super::{Flavor, Rule, color_value, gradient_css, len_value, top_color, tw_arb};
use crate::ir::*;
use crate::names::{css_string, num, px};

/// A piece of a text layer's content.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Inline {
    Text(String),
    /// A line break inside a paragraph (U+2028, ⇧Enter), or an empty paragraph's one line.
    Break,
    El(InlineEl),
}

/// An element inside a text layer.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InlineEl {
    pub tag: &'static str,
    /// What it is, for its class name (`span`, `paragraph`, `marker`, `content`).
    pub hint: &'static str,
    pub rule: Rule,
    pub attrs: Vec<(&'static str, String)>,
    pub children: Vec<Inline>,
}

/// A line separator (U+2028): the canvas breaks the line there, browsers don't.
const LINE_SEPARATOR: char = '\u{2028}';

/// Whether text needs its spaces kept as typed (the canvas draws them so): runs of them, tabs, or
/// spaces starting or ending a paragraph.
fn keeps_spaces(s: &str) -> bool {
    s.contains("  ") || s.contains('\t') || s.split('\n').any(|p| p.starts_with(' ') || p.ends_with(' '))
}

fn family(r: &mut Rule, f: &str) {
    let tw = format!("font-['{}',sans-serif]", tw_arb(&f.replace(['\'', '"', '[', ']', '\\'], "")));
    r.add_tw("font-family", format!("{}, sans-serif", css_string(f)), vec![tw]);
}

fn decoration_decls(r: &mut Rule, d: Option<&IrDecoration>) {
    let Some(d) = d else { return };
    let line = match d.line {
        IrDecorationLine::None => "none",
        IrDecorationLine::Underline => "underline",
        IrDecorationLine::Strikethrough => "line-through",
    };
    r.add("text-decoration-line", line);
    if d.line == IrDecorationLine::None {
        return;
    }
    match d.style {
        IrDecorationStyle::Solid => {}
        IrDecorationStyle::Dotted => r.add("text-decoration-style", "dotted"),
        IrDecorationStyle::Wavy => r.add("text-decoration-style", "wavy"),
    }
    // Unset: the font's own position and thickness, as the canvas draws them.
    match d.offset {
        Some(o) => r.add("text-underline-offset", px(o)),
        None if d.line == IrDecorationLine::Underline => r.add("text-underline-position", "from-font"),
        None => {}
    }
    r.add("text-decoration-thickness", d.thickness.map_or_else(|| "from-font".to_string(), px));
}

fn case_decls(r: &mut Rule, c: IrTextCase, reset: bool) {
    let transform = match c {
        IrTextCase::Upper => Some("uppercase"),
        IrTextCase::Lower => Some("lowercase"),
        IrTextCase::Title => Some("capitalize"),
        IrTextCase::Original | IrTextCase::SmallCaps => reset.then_some("none"),
    };
    if let Some(t) = transform {
        r.add("text-transform", t);
    }
    if c == IrTextCase::SmallCaps {
        r.add("font-variant-caps", "small-caps");
    } else if reset {
        r.add("font-variant-caps", "normal");
    }
}

/// `'tnum' 1, 'ss01' 1` (single quotes: a Tailwind class can't hold double ones; tags are 4 ASCII letters).
fn tags<T: Copy>(m: &std::collections::BTreeMap<String, T>, fmt: impl Fn(T) -> String) -> String {
    m.iter().map(|(k, v)| format!("'{}' {}", k.replace(['\'', '\\'], ""), fmt(*v))).collect::<Vec<_>>().join(", ")
}

fn features_decls(r: &mut Rule, f: &std::collections::BTreeMap<String, u32>) {
    if !f.is_empty() {
        r.add("font-feature-settings", tags(f, |v| v.to_string()));
    }
}

fn variations_decls(r: &mut Rule, v: &std::collections::BTreeMap<String, f64>) {
    if !v.is_empty() {
        r.add("font-variation-settings", tags(v, num));
    }
}

/// The glyph color of `fills` (the top paint; a gradient shows through the glyphs).
fn paint_decls(r: &mut Rule, fills: &[IrPaint], size: (f64, f64), flavor: Flavor) {
    match fills.last() {
        None => r.add("color", "transparent"),
        Some(IrPaint::Gradient { kind, start, end, width, stops }) => {
            let mut notes = Vec::new();
            let g = gradient_css(*kind, *start, *end, *width, stops, size, &mut notes);
            r.comments.extend(notes);
            let tw = vec![format!("bg-[{}]", tw_arb(&g))];
            r.add_tw("background", g, tw);
            r.add("background-clip", "text");
            r.add("color", "transparent");
        }
        Some(_) => {
            let mut notes = Vec::new();
            if let Some(c) = top_color(fills, flavor, "text", &mut notes) {
                let tw = if c.starts_with('#') {
                    vec![format!("text-[{c}]")]
                } else {
                    vec![format!("text-[color:{}]", tw_arb(&c))]
                };
                r.add_tw("color", c, tw);
            }
            r.comments.extend(notes);
        }
    }
}

/// Whether some range changes the decoration: then every range carries its own.
fn decoration_per_range(t: &IrText) -> bool {
    t.runs.iter().any(|r| r.style.decoration.is_some())
}

/// Whether the content is laid out as one block per paragraph.
fn paragraph_blocks(t: &IrText, s: &IrTextStyle) -> bool {
    !t.paragraphs.is_empty() || s.paragraph_indent != 0.0 || (s.paragraph_spacing > 0.0 && t.content.contains('\n'))
}

/// Vertical alignment needs a flex box around the content.
fn aligned_v(s: &IrTextStyle) -> bool {
    s.resize == IrTextResize::Fixed && s.align_v != IrTextAlignV::Top
}

/// The content goes in an inner block: to align it vertically, or to clamp it in a fixed box (a
/// clamped box taller than its lines would still show the lines after them).
fn wrapped(s: &IrTextStyle) -> bool {
    aligned_v(s) || (s.max_lines.is_some() && s.resize == IrTextResize::Fixed)
}

/// Clamp to `lines` lines with an ellipsis.
fn clamp_decls(r: &mut Rule, lines: u32) {
    r.set_tw("display", "-webkit-box", vec![]);
    r.add_tw("-webkit-box-orient", "vertical", vec![]);
    // Tailwind 3 names 1 to 6; any other count is an arbitrary value.
    let tw = if lines <= 6 { format!("line-clamp-{lines}") } else { format!("line-clamp-[{lines}]") };
    r.add_tw("-webkit-line-clamp", lines.to_string(), vec![tw]);
    r.add_tw("overflow", "hidden", vec![]);
}

/// The text layer's own declarations.
/// Text's own declarations; drop shadows of text a gradient shows through go to `filters`.
pub(crate) fn text_decls(r: &mut Rule, n: &IrNode, flavor: Flavor, filters: &mut Vec<String>) {
    let Some(t) = &n.style.text else { return };
    let text = n.text.as_ref();
    let content = text.map(|t| t.content.as_str()).unwrap_or("");
    family(r, &t.font_family);
    let size = len_value(&t.font_size, flavor);
    let tw = vec![match &t.font_size {
        StyleValue::Token { .. } if flavor == Flavor::Tailwind => format!("text-[length:{size}]"),
        _ => format!("text-[{}]", tw_arb(&size)),
    }];
    r.add_tw("font-size", size, tw);
    if t.font_weight != 400 {
        r.add("font-weight", t.font_weight.to_string());
    }
    if t.italic {
        r.add("font-style", "italic");
    }
    // Always explicit: the browser's `normal` is not vanGogh's rounded Auto line box (Geist 16:
    // 20.8 vs 19 px). A percentage stays one: like vangogh-render, CSS takes it of each run's size.
    match (t.line_height_percent, &t.line_height) {
        (Some(p), Some(StyleValue::Raw { .. })) => r.add("line-height", format!("{}%", num(p))),
        _ => r.add("line-height", len_value(&t.line_box(), flavor)),
    }
    match (t.letter_spacing_percent, &t.letter_spacing) {
        (Some(p), Some(StyleValue::Raw { .. })) => r.add("letter-spacing", format!("{}em", num(p / 100.0))),
        (_, Some(ls)) => r.add("letter-spacing", len_value(ls, flavor)),
        _ => {}
    }
    if t.trim_cap_height {
        r.add("text-box", "trim-both cap alphabetic");
    }
    match t.align {
        IrTextAlign::Left => {}
        IrTextAlign::Center => r.add("text-align", "center"),
        IrTextAlign::Right => r.add("text-align", "right"),
        IrTextAlign::Justify => r.add("text-align", "justify"),
    }
    if !text.is_some_and(decoration_per_range) {
        decoration_decls(r, t.decoration.as_ref());
    }
    case_decls(r, t.case, false);
    features_decls(r, &t.features);
    variations_decls(r, &t.variations);
    let (spaces, breaks) = (keeps_spaces(content), content.contains('\n'));
    match t.resize {
        IrTextResize::AutoWidth if spaces || breaks => r.add("white-space", "pre"),
        IrTextResize::AutoWidth => r.add("white-space", "nowrap"),
        // Spaces kept as typed also stay at the end of a wrapped line, where a cut line's "…"
        // then follows them; line breaks alone don't need that (`pre-line` drops those spaces).
        _ if spaces => {
            r.add("white-space", "pre-wrap");
            if t.max_lines.is_some() {
                r.note("Its spaces are kept as typed: where a line is cut, the \u{2026} follows the space at its end; the canvas puts it right after the word.");
            }
        }
        _ if breaks => r.add("white-space", "pre-line"),
        _ => {}
    }
    // A word wider than the box breaks rather than spilling out (the editor's rule; vangogh-render
    // breaks it too, though already where it starts if other words precede it on the line).
    if t.resize != IrTextResize::AutoWidth {
        r.add_tw("overflow-wrap", "break-word", vec!["break-words".into()]);
    }
    if aligned_v(t) {
        r.set_tw("display", "flex", vec!["flex".into()]);
        r.add("flex-direction", "column");
        r.add("justify-content", if t.align_v == IrTextAlignV::Middle { "center" } else { "flex-end" });
    } else if let Some(lines) = t.max_lines.filter(|_| !wrapped(t)) {
        clamp_decls(r, lines);
    }
    paint_decls(r, &n.style.fills, (n.layout.bounds.width, n.layout.bounds.height), flavor);
    let drops: Vec<_> = n
        .style
        .effects
        .iter()
        .filter_map(|e| match e {
            IrEffect::DropShadow { color, x, y, blur, spread, .. } => Some((color, *x, *y, *blur, *spread)),
            _ => None,
        })
        .collect();
    if drops.iter().any(|d| d.4 != 0.0) {
        r.note("Shadow spread is not exported on text: CSS text shadows have none.");
    }
    if matches!(n.style.fills.last(), Some(IrPaint::Gradient { .. })) {
        // The gradient shows through transparent glyphs, so a text-shadow would paint over it;
        // a drop-shadow filter is cast from what the box draws, under it (σ = blur / 2).
        for (color, x, y, blur, _) in &drops {
            filters.push(format!(
                "drop-shadow({} {} {} {})",
                px(*x),
                px(*y),
                px(blur / 2.0),
                color_value(color, flavor)
            ));
        }
        if drops.len() > 1 {
            r.note("Each of these shadows after the first is also cast from the ones before it (CSS filters chain).");
        }
    } else if !drops.is_empty() {
        let v = drops
            .iter()
            .rev()
            .map(|(color, x, y, blur, _)| format!("{} {} {} {}", px(*x), px(*y), px(*blur), color_value(color, flavor)))
            .collect::<Vec<_>>()
            .join(", ");
        let tw = vec![format!("[text-shadow:{}]", tw_arb(&v))];
        r.add_tw("text-shadow", v, tw);
    }
    if n.style.effects.iter().any(|e| matches!(e, IrEffect::InnerShadow { .. })) {
        r.note("Inner shadows on text are not exported.");
    }
}

/// The declarations of a range's style: what it changes, plus its decoration when ranges carry
/// their own (`own_decoration`).
fn run_rule(n: &IrNode, t: &IrTextStyle, s: Option<&IrRunStyle>, own_decoration: bool, flavor: Flavor) -> Rule {
    let mut r = Rule::default();
    if own_decoration {
        let d = s.and_then(|s| s.decoration).or(t.decoration);
        decoration_decls(&mut r, d.as_ref().filter(|d| d.line != IrDecorationLine::None));
    }
    let Some(s) = s else { return r };
    if let Some(f) = &s.font_family {
        family(&mut r, f);
    }
    if let Some(size) = s.font_size {
        r.add_tw("font-size", px(size), vec![format!("text-[{}]", px(size))]);
        if let Some(lb) = t.run_line_box(size) {
            r.add("line-height", px(lb));
        }
    }
    if let Some(w) = s.font_weight {
        r.add("font-weight", w.to_string());
    }
    if let Some(i) = s.italic {
        r.add("font-style", if i { "italic" } else { "normal" });
    }
    if let Some(ls) = s.letter_spacing {
        r.add("letter-spacing", px(ls));
    }
    if let Some(c) = s.case {
        case_decls(&mut r, c, true);
    }
    if let Some(f) = &s.features {
        if f.is_empty() {
            r.add("font-feature-settings", "normal");
        } else {
            features_decls(&mut r, f);
        }
    }
    if let Some(v) = &s.variations {
        if v.is_empty() {
            r.add("font-variation-settings", "normal");
        } else {
            variations_decls(&mut r, v);
        }
    }
    if let Some(f) = &s.fills {
        paint_decls(&mut r, f, (n.layout.bounds.width, n.layout.bounds.height), flavor);
    }
    r
}

/// Characters as text, with each line separator a break.
fn chars(s: &str, out: &mut Vec<Inline>) {
    for (i, part) in s.split(LINE_SEPARATOR).enumerate() {
        if i > 0 {
            out.push(Inline::Break);
        }
        if !part.is_empty() {
            out.push(Inline::Text(part.to_string()));
        }
    }
}

/// How a layer's ranges are written.
#[derive(Clone, Copy)]
struct Pieces {
    /// Ranges have their own decoration (see [`decoration_per_range`]).
    own: bool,
    /// Linked ranges are links (not inside a link or a button).
    links: bool,
    flavor: Flavor,
}

/// One range of one style.
fn piece(n: &IrNode, t: &IrTextStyle, s: &str, style: Option<&IrRunStyle>, p: Pieces) -> Inline {
    let mut kids = Vec::new();
    chars(s, &mut kids);
    let rule = run_rule(n, t, style, p.own, p.flavor);
    let link = style.and_then(|s| s.link.as_deref()).filter(|_| p.links);
    if rule.decls.is_empty() && link.is_none() {
        return match <[Inline; 1]>::try_from(kids) {
            Ok([one]) => one,
            Err(kids) => Inline::El(InlineEl { tag: "span", hint: "span", rule, attrs: Vec::new(), children: kids }),
        };
    }
    let (tag, attrs) = match link {
        Some(l) if !l.starts_with('#') => ("a", vec![("href", l.to_string())]),
        Some(_) => ("a", vec![("href", "#".to_string())]),
        None => ("span", Vec::new()),
    };
    Inline::El(InlineEl { tag, hint: "span", rule, attrs, children: kids })
}

/// The content of a text layer (`None`: its characters alone, as they are). `links`: its linked
/// ranges may be links (it isn't in a link or a button).
pub(crate) fn content(n: &IrNode, flavor: Flavor, links: bool) -> Option<Vec<Inline>> {
    let (t, s) = (n.text.as_ref()?, n.style.text.as_ref()?);
    let blocks = paragraph_blocks(t, s);
    let p = Pieces { own: decoration_per_range(t), links, flavor };
    let plain = t.runs.is_empty() && !blocks && !wrapped(s) && !t.content.contains(LINE_SEPARATOR);
    if plain {
        return None;
    }
    let mut out: Vec<Inline> = if blocks {
        paragraphs(n, t, s, p)
    } else {
        t.pieces().iter().map(|(text, style)| piece(n, s, text, *style, p)).collect()
    };
    if wrapped(s) {
        let mut rule = Rule::default();
        rule.add("display", "block");
        if let Some(lines) = s.max_lines {
            clamp_decls(&mut rule, lines);
        }
        out = vec![Inline::El(InlineEl { tag: "span", hint: "content", rule, attrs: Vec::new(), children: out })];
    }
    Some(out)
}

/// The content as one block per paragraph: spacing, indent and list markers.
fn paragraphs(n: &IrNode, t: &IrText, s: &IrTextStyle, p: Pieces) -> Vec<Inline> {
    let paras = t.paragraph_pieces();
    let size = s.font_size.value();
    let last = paras.len() - 1;
    paras
        .into_iter()
        .enumerate()
        .map(|(i, list)| {
            let mut rule = Rule::default();
            rule.add("display", "block");
            if i < last && s.paragraph_spacing > 0.0 {
                rule.add("margin-bottom", px(s.paragraph_spacing));
            }
            let mut kids: Vec<Inline> = Vec::new();
            let para = t.paragraphs.get(i);
            match para.and_then(|p| p.marker.as_deref()) {
                Some(marker) => {
                    let left = (f64::from(para.map_or(0, |p| p.indent)) + 1.0) * size * LIST_INDENT_EM;
                    rule.add("position", "relative");
                    rule.add("padding-left", px(left));
                    // The marker takes the style of the paragraph's first character.
                    let first = t.marker_style(i);
                    let mut m = run_rule(n, s, first, false, p.flavor);
                    m.add("position", "absolute");
                    m.add("left", "0");
                    m.add("top", "0");
                    m.add("width", px((left - size * LIST_GAP_EM).max(1.0)));
                    m.add("text-align", "right");
                    // Markers keep their own case ("a.", "iv."), as the canvas draws them.
                    if s.case != IrTextCase::Original || first.is_some_and(|f| f.case.is_some()) {
                        case_decls(&mut m, IrTextCase::Original, true);
                    }
                    m.add("white-space", "pre");
                    m.add("user-select", "none");
                    kids.push(Inline::El(InlineEl {
                        tag: "span",
                        hint: "marker",
                        rule: m,
                        attrs: vec![("aria-hidden", "true".into())],
                        children: vec![Inline::Text(marker.to_string())],
                    }));
                }
                None if s.paragraph_indent != 0.0 => rule.add("text-indent", px(s.paragraph_indent)),
                None => {}
            }
            if list.is_empty() {
                kids.push(Inline::Break);
            }
            kids.extend(list.iter().map(|(text, style)| piece(n, s, text, *style, p)));
            Inline::El(InlineEl { tag: "span", hint: "paragraph", rule, attrs: Vec::new(), children: kids })
        })
        .collect()
}
