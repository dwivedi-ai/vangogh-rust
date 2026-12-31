//! Rich text inside `<Text>…</Text>` markup (what `get_outline` writes and `markup.apply` reads):
//!
//! ```text
//! <Text size=16>Plain, <b>bold</b>, <i>italic</i>, <u>underlined</u>, <s>struck</s>,
//! <a href="https://vangogh.design">a link</a> and <span weight=600 color="#1473E6" size=20>styled</span><br/>
//! <li>a bullet</li>
//! <li ordered indent=1>a numbered item one level in</li></Text>
//! ```
//!
//! Line breaks in the content are line breaks (so is `<br/>`); entities `&lt; &gt; &amp; &quot;`.
//! `<li>` makes the paragraph it starts in a list item. `<span>` (and `<a>`) attributes: font,
//! size, weight, italic, color (paints like `fill`), letterSpacing, decoration
//! (underline|strikethrough|none), decorationStyle (solid|dotted|wavy), decorationOffset and
//! decorationThickness (px or %), case (upper|lower|title|smallCaps|original), link, features
//! ("tnum ss01", "liga=0"), variations (variable axes: "wdth=80 opsz=14").

use crate::layout_markup::num;
use std::collections::BTreeMap;
use std::fmt::Write;
use vangogh_schema::text::{len16, paragraph_starts};
use vangogh_schema::{
    ListKind, TextCase, TextData, TextDecoration, TextDecorationStyle, TextLength, TextRun, TextStyle, VerticalTrim,
    paints_css, parse_paints_css,
};

/// Parsed rich content: characters, runs and paragraph settings (not yet normalized).
#[derive(Debug)]
pub struct Rich {
    pub characters: String,
    pub runs: Vec<TextRun>,
    pub lists: Vec<(usize, ListKind, u8)>,
}

fn entity(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&nbsp;", "\u{a0}")
        .replace("&amp;", "&")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// An attribute value: `&` as an entity (values are entity-decoded), `\\` and `"` escaped.
fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('&', "&amp;").replace('\\', "\\\\").replace('"', "\\\""))
}

/// The end (`>`) of the tag `s` starts, outside quoted values: a link may contain `>` (H1 R22).
fn tag_end(s: &str) -> Option<usize> {
    let mut quoted = false;
    let mut escaped = false;
    for (i, c) in s.bytes().enumerate() {
        match c {
            _ if escaped => escaped = false,
            b'\\' if quoted => escaped = true,
            b'"' => quoted = !quoted,
            b'>' if !quoted => return Some(i),
            _ => {}
        }
    }
    None
}

/// The content without the line breaks (and indentation) that markup puts around it:
/// whitespace at either end is dropped only if it holds a line break. Other spaces are text
/// (H1 R22); [`to_inline`] writes line breaks at the ends as `<br/>`.
fn trim_breaks(s: &str) -> &str {
    let end = |w: &str| w.contains('\n');
    let s = match s.find(|c: char| !c.is_whitespace()) {
        Some(i) if end(&s[..i]) => &s[i..],
        None if end(s) => "",
        _ => s,
    };
    match s.rfind(|c: char| !c.is_whitespace()) {
        Some(i) => {
            let j = i + s[i..].chars().next().map_or(1, char::len_utf8);
            if end(&s[j..]) { &s[..j] } else { s }
        }
        None => s,
    }
}

/// Attributes of an inline tag: `name=value`, `name="value"`, `name={value}` or a bare flag.
fn attrs(src: &str) -> Result<Vec<(String, String)>, String> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut out = vec![];
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'-' || b[i] == b'_') {
            i += 1;
        }
        if start == i {
            return Err(format!("unexpected {:?} in a text tag", b[i] as char));
        }
        let name = src[start..i].to_string();
        if i < b.len() && b[i] == b'=' {
            i += 1;
            let (v, next) = match b.get(i) {
                Some(b'"') => {
                    let mut j = i + 1;
                    let mut v = String::new();
                    while j < b.len() && b[j] != b'"' {
                        if b[j] == b'\\' && j + 1 < b.len() {
                            j += 1;
                        }
                        let c = src[j..].chars().next().unwrap();
                        v.push(c);
                        j += c.len_utf8();
                    }
                    if j >= b.len() {
                        return Err(format!("{name}=\"… is never closed"));
                    }
                    (v, j + 1)
                }
                Some(b'{') => {
                    let j = src[i..].find('}').map(|k| i + k).ok_or_else(|| format!("{name}={{… is never closed"))?;
                    (src[i + 1..j].trim().trim_matches('"').to_string(), j + 1)
                }
                _ => {
                    let mut j = i;
                    while j < b.len() && !b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    (src[i..j].to_string(), j)
                }
            };
            out.push((name, entity(&v)));
            i = next;
        } else {
            out.push((name, "true".into()));
        }
    }
    Ok(out)
}

/// A line height / letter spacing for markup: `24` (px) or `"150%"` (of the font size).
pub fn length_text(l: TextLength) -> String {
    match l {
        TextLength::Px(v) => num(v),
        TextLength::Percent(v) => quote(&format!("{}%", num(v))),
    }
}

/// Parse a markup length: `24`, `24px` or `150%`.
pub fn parse_length(name: &str, v: &str) -> Result<TextLength, String> {
    v.parse()
        .map_err(|_| format!("{name}={v:?} needs px (like {name}=2) or a percentage of the font size ({name}=\"5%\")"))
}

fn num_attr(name: &str, v: &str) -> Result<f64, String> {
    v.parse::<f64>().ok().filter(|f| f.is_finite()).ok_or_else(|| format!("{name}={v:?} is not a number"))
}

fn flag(v: &str) -> bool {
    !matches!(v, "false" | "0" | "no")
}

/// Parse `features` text: `"tnum ss01"` (on) or `"liga=0 tnum=1"`.
pub fn parse_features(v: &str) -> Result<BTreeMap<String, u32>, String> {
    v.split([' ', ','])
        .filter(|s| !s.is_empty())
        .map(|f| match f.split_once('=') {
            Some((k, n)) => {
                Ok((k.to_string(), n.parse::<u32>().map_err(|_| format!("feature {f:?}: value must be 0–99"))?))
            }
            None => Ok((f.to_string(), 1)),
        })
        .collect()
}

pub fn features_text(f: &BTreeMap<String, u32>) -> String {
    f.iter().map(|(k, v)| if *v == 1 { k.clone() } else { format!("{k}={v}") }).collect::<Vec<_>>().join(" ")
}

/// Parse `variations` text: variable axes as `"wdth=80 opsz=14"`.
pub fn parse_variations(v: &str) -> Result<BTreeMap<String, f64>, String> {
    v.split([' ', ','])
        .filter(|s| !s.is_empty())
        .map(|a| {
            let (k, n) = a.split_once('=').ok_or_else(|| format!("axis {a:?}: write it as tag=value (wdth=80)"))?;
            Ok((k.to_string(), num_attr(k, n)?))
        })
        .collect()
}

pub fn variations_text(v: &BTreeMap<String, f64>) -> String {
    v.iter().map(|(k, n)| format!("{k}={}", num(*n))).collect::<Vec<_>>().join(" ")
}

pub fn parse_decoration_style(v: &str) -> Result<TextDecorationStyle, String> {
    Ok(match v {
        "solid" => TextDecorationStyle::Solid,
        "dotted" => TextDecorationStyle::Dotted,
        "wavy" => TextDecorationStyle::Wavy,
        _ => return Err(format!("decorationStyle is solid, dotted or wavy (not {v:?})")),
    })
}

fn decoration_style_text(d: TextDecorationStyle) -> &'static str {
    match d {
        TextDecorationStyle::Solid => "solid",
        TextDecorationStyle::Dotted => "dotted",
        TextDecorationStyle::Wavy => "wavy",
    }
}

pub fn parse_vertical_trim(v: &str) -> Result<VerticalTrim, String> {
    Ok(match v {
        "standard" | "none" => VerticalTrim::Standard,
        "capHeight" => VerticalTrim::CapHeight,
        _ => return Err(format!("verticalTrim is standard or capHeight (not {v:?})")),
    })
}

pub fn parse_case(v: &str) -> Result<TextCase, String> {
    Ok(match v {
        "original" | "none" => TextCase::Original,
        "upper" | "uppercase" => TextCase::Upper,
        "lower" | "lowercase" => TextCase::Lower,
        "title" | "capitalize" => TextCase::Title,
        "smallCaps" => TextCase::SmallCaps,
        _ => return Err(format!("case is upper, lower, title, smallCaps or original (not {v:?})")),
    })
}

pub fn parse_decoration(v: &str) -> Result<TextDecoration, String> {
    Ok(match v {
        "none" => TextDecoration::None,
        "underline" => TextDecoration::Underline,
        "strikethrough" | "line-through" => TextDecoration::Strikethrough,
        _ => return Err(format!("decoration is underline, strikethrough or none (not {v:?})")),
    })
}

fn case_text(c: TextCase) -> &'static str {
    match c {
        TextCase::Original => "original",
        TextCase::Upper => "upper",
        TextCase::Lower => "lower",
        TextCase::Title => "title",
        TextCase::SmallCaps => "smallCaps",
    }
}

fn decoration_text(d: TextDecoration) -> &'static str {
    match d {
        TextDecoration::None => "none",
        TextDecoration::Underline => "underline",
        TextDecoration::Strikethrough => "strikethrough",
    }
}

/// Style attributes of `<span>`/`<a>` → overrides.
fn span_style(tag: &str, list: &[(String, String)]) -> Result<TextStyle, String> {
    let mut s = TextStyle::default();
    for (k, v) in list {
        match k.as_str() {
            "font" => s.font_family = Some(v.clone()),
            "size" => s.font_size = Some(num_attr(k, v)?),
            "weight" => s.font_weight = Some(num_attr(k, v)?.round().clamp(1.0, 1000.0) as u16),
            "italic" => s.italic = Some(flag(v)),
            "color" | "fill" if v.starts_with('{') => {
                return Err(format!(
                    "<{tag}> can't follow the variable {v}: only a whole <Text> can. Give this part its own <Text \
                     fill=\"{v}\">, or a plain color like #RRGGBB, which stays the same in every mode"
                ));
            }
            "color" | "fill" => s.fills = Some(parse_paints_css(v)?),
            "letterSpacing" => s.letter_spacing = Some(parse_length(k, v)?),
            "decoration" => s.decoration = Some(parse_decoration(v)?),
            "case" => s.case = Some(parse_case(v)?),
            "link" | "href" => s.link = Some(v.clone()),
            "features" => s.features = Some(parse_features(v)?),
            "decorationStyle" => s.decoration_style = Some(parse_decoration_style(v)?),
            "decorationOffset" => s.decoration_offset = Some(parse_length(k, v)?),
            "decorationThickness" => s.decoration_thickness = Some(parse_length(k, v)?),
            "variations" => s.variations = Some(parse_variations(v)?),
            _ => {
                return Err(format!(
                    "<{tag}> has no attribute {k:?}; use font, size, weight, italic, color, letterSpacing, decoration, \
                     decorationStyle, decorationOffset, decorationThickness, case, link, features or variations"
                ));
            }
        }
    }
    s.validate()?;
    Ok(s)
}

/// Parse the content of a `<Text>` element.
pub fn parse(raw: &str) -> Result<Rich, String> {
    let raw = trim_breaks(raw);
    let mut chars = String::new();
    let mut runs = vec![];
    let mut lists = vec![];
    // Open tags: (name, style in effect inside).
    let mut stack: Vec<(String, TextStyle)> = vec![];
    let mut at16 = 0usize;
    let mut rest = raw;
    let current = |stack: &[(String, TextStyle)]| stack.last().map(|s| s.1.clone()).unwrap_or_default();
    let push_text = |text: &str, style: TextStyle, chars: &mut String, at16: &mut usize, runs: &mut Vec<TextRun>| {
        if text.is_empty() {
            return;
        }
        let n = len16(text);
        if !style.is_empty() {
            runs.push(TextRun { start: *at16 as u32, end: (*at16 + n) as u32, style });
        }
        chars.push_str(text);
        *at16 += n;
    };
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            push_text(&entity(rest), current(&stack), &mut chars, &mut at16, &mut runs);
            break;
        };
        push_text(&entity(&rest[..lt]), current(&stack), &mut chars, &mut at16, &mut runs);
        rest = &rest[lt..];
        let gt = tag_end(rest).ok_or("a tag inside the text is never closed (use &lt; for a literal <)")?;
        let inner = rest[1..gt].trim();
        rest = &rest[gt + 1..];
        if let Some(name) = inner.strip_prefix('/') {
            let name = name.trim();
            match stack.pop() {
                Some((open, _)) if open == name => {}
                Some((open, _)) => return Err(format!("</{name}> closes <{open}>")),
                None => return Err(format!("</{name}> has no opening tag")),
            }
            continue;
        }
        let self_closing = inner.ends_with('/');
        let inner = inner.trim_end_matches('/').trim();
        let (name, attr_src) = inner.split_once(char::is_whitespace).unwrap_or((inner, ""));
        let list = attrs(attr_src)?;
        let base = current(&stack);
        let style = match name {
            "br" => {
                push_text("\n", base, &mut chars, &mut at16, &mut runs);
                continue;
            }
            "b" | "strong" => TextStyle { font_weight: Some(700), ..Default::default() },
            "i" | "em" => TextStyle { italic: Some(true), ..Default::default() },
            "u" => TextStyle { decoration: Some(TextDecoration::Underline), ..Default::default() },
            "s" | "del" => TextStyle { decoration: Some(TextDecoration::Strikethrough), ..Default::default() },
            "span" | "a" => span_style(name, &list)?,
            "li" => {
                let kind = if list.iter().any(|(k, v)| k == "ordered" && flag(v)) {
                    ListKind::Ordered
                } else {
                    ListKind::Bullet
                };
                let indent = match list.iter().find(|(k, _)| k == "indent") {
                    Some((k, v)) => num_attr(k, v)?.clamp(0.0, vangogh_schema::MAX_LIST_INDENT as f64) as u8,
                    None => 0,
                };
                if let Some((k, _)) = list.iter().find(|(k, _)| k != "ordered" && k != "indent") {
                    return Err(format!("<li> has no attribute {k:?}; use ordered and indent"));
                }
                lists.push((at16, kind, indent));
                TextStyle::default()
            }
            other => {
                return Err(format!(
                    "unknown tag <{other}> inside <Text>; use b, i, u, s, a, span, br or li (write &lt; for a literal <)"
                ));
            }
        };
        if name != "span" && name != "a" && name != "li" && !list.is_empty() {
            return Err(format!("<{name}> takes no attributes (use <span …>)"));
        }
        if !self_closing {
            stack.push((name.to_string(), base.merged(&style)));
        }
    }
    if let Some((open, _)) = stack.pop() {
        return Err(format!("<{open}> inside the text is never closed"));
    }
    Ok(Rich { characters: chars, runs, lists })
}

/// Apply parsed content to `t` (characters, runs, lists), normalized.
pub fn apply(t: &mut TextData, rich: Rich) -> Result<(), String> {
    // Limits first: normalizing is O(runs × length) (H1 R4).
    if rich.runs.len() > vangogh_schema::MAX_TEXT_RUNS {
        return Err(format!("at most {} style runs", vangogh_schema::MAX_TEXT_RUNS));
    }
    if rich.characters.encode_utf16().count() > vangogh_schema::MAX_TEXT_LEN {
        return Err(format!("text is longer than {} characters", vangogh_schema::MAX_TEXT_LEN));
    }
    t.characters = rich.characters;
    t.runs = rich.runs;
    t.paragraphs.clear();
    t.normalize();
    t.set_list_items(&rich.lists)?;
    t.validate()
}

/// Inline tag for overrides `s`: the short tags for single common styles, else a `<span>`/`<a>`.
fn open_tag(s: &TextStyle) -> (String, &'static str) {
    let only = |x: TextStyle| *s == x;
    if only(TextStyle { font_weight: Some(700), ..Default::default() }) {
        return ("<b>".into(), "b");
    }
    if only(TextStyle { italic: Some(true), ..Default::default() }) {
        return ("<i>".into(), "i");
    }
    if only(TextStyle { decoration: Some(TextDecoration::Underline), ..Default::default() }) {
        return ("<u>".into(), "u");
    }
    if only(TextStyle { decoration: Some(TextDecoration::Strikethrough), ..Default::default() }) {
        return ("<s>".into(), "s");
    }
    let mut a = String::new();
    let tag = if let Some(l) = &s.link {
        let _ = write!(a, " href={}", quote(l));
        "a"
    } else {
        "span"
    };
    if let Some(v) = &s.font_family {
        let _ = write!(a, " font={}", quote(v));
    }
    if let Some(v) = s.font_size {
        let _ = write!(a, " size={}", num(v));
    }
    if let Some(v) = s.font_weight {
        let _ = write!(a, " weight={v}");
    }
    if let Some(v) = s.italic {
        a.push_str(if v { " italic" } else { " italic=false" });
    }
    if let Some(v) = &s.fills {
        let _ = write!(a, " color={}", quote(&paints_css(v).unwrap_or_else(|| "none".into())));
    }
    if let Some(v) = s.letter_spacing {
        let _ = write!(a, " letterSpacing={}", length_text(v));
    }
    if let Some(v) = s.decoration {
        let _ = write!(a, " decoration={}", quote(decoration_text(v)));
    }
    if let Some(v) = s.case {
        let _ = write!(a, " case={}", quote(case_text(v)));
    }
    if let Some(v) = &s.features {
        let _ = write!(a, " features={}", quote(&features_text(v)));
    }
    if let Some(v) = s.decoration_style {
        let _ = write!(a, " decorationStyle={}", quote(decoration_style_text(v)));
    }
    if let Some(v) = s.decoration_offset {
        let _ = write!(a, " decorationOffset={}", length_text(v));
    }
    if let Some(v) = s.decoration_thickness {
        let _ = write!(a, " decorationThickness={}", length_text(v));
    }
    if let Some(v) = &s.variations {
        let _ = write!(a, " variations={}", quote(&variations_text(v)));
    }
    (format!("<{tag}{a}>"), tag)
}

/// The content of `<Text>` for `t`: escaped characters with inline tags for runs and `<li>` for
/// list paragraphs. Plain text stays plain (only escaped).
pub fn to_inline(t: &TextData) -> String {
    let out = if t.is_rich() { rich_inline(t) } else { escape(&t.characters) };
    // Line breaks at either end as <br/>, which the parser keeps (see `trim_breaks`).
    let start = out.len() - out.trim_start().len();
    let end = out.trim_end().len().max(start);
    let br = |w: &str| w.replace('\n', "<br/>");
    format!("{}{}{}", br(&out[..start]), &out[start..end], br(&out[end..]))
}

fn rich_inline(t: &TextData) -> String {
    let starts = paragraph_starts(&t.characters);
    let len = t.len16();
    let mut out = String::new();
    for (pi, &ps) in starts.iter().enumerate() {
        let pe = starts.get(pi + 1).map(|n| n - 1).unwrap_or(len);
        if pi > 0 {
            out.push('\n');
        }
        let p = t.paragraph(pi);
        if let Some(kind) = p.list {
            out.push_str("<li");
            if kind == ListKind::Ordered {
                out.push_str(" ordered");
            }
            if p.indent > 0 {
                let _ = write!(out, " indent={}", p.indent);
            }
            out.push('>');
        }
        for sp in t.spans() {
            let (s, e) = (sp.start.max(ps), sp.end.min(pe));
            if s >= e {
                continue;
            }
            let text = escape(vangogh_schema::text::slice16(&t.characters, s, e));
            match sp.style {
                Some(st) => {
                    let (open, tag) = open_tag(st);
                    let _ = write!(out, "{open}{text}</{tag}>");
                }
                None => out.push_str(&text),
            }
        }
        if p.list.is_some() {
            out.push_str("</li>");
        }
    }
    out
}

/// Layer-wide text attributes beyond font/size/weight (for `get_outline`).
pub fn base_attrs(t: &TextData) -> String {
    let mut a = String::new();
    match t.resize {
        vangogh_schema::TextResize::AutoWidth => {}
        vangogh_schema::TextResize::AutoHeight => a.push_str(" resize=\"autoHeight\""),
        vangogh_schema::TextResize::Fixed => a.push_str(" resize=\"fixed\""),
    }
    if t.italic {
        a.push_str(" italic");
    }
    if !t.letter_spacing.is_zero() {
        let _ = write!(a, " letterSpacing={}", length_text(t.letter_spacing));
    }
    if t.decoration != TextDecoration::None {
        let _ = write!(a, " decoration={}", quote(decoration_text(t.decoration)));
    }
    if t.case != TextCase::Original {
        let _ = write!(a, " case={}", quote(case_text(t.case)));
    }
    if t.align_v != vangogh_schema::TextAlignV::Top {
        let _ = write!(a, " alignV={}", quote(&format!("{:?}", t.align_v).to_lowercase()));
    }
    if t.paragraph_spacing != 0.0 {
        let _ = write!(a, " paragraphSpacing={}", num(t.paragraph_spacing));
    }
    if t.paragraph_indent != 0.0 {
        let _ = write!(a, " paragraphIndent={}", num(t.paragraph_indent));
    }
    if t.truncate {
        a.push_str(" truncate");
        if let Some(m) = t.max_lines {
            let _ = write!(a, " maxLines={m}");
        }
    }
    if let Some(f) = &t.features {
        let _ = write!(a, " features={}", quote(&features_text(f)));
    }
    if t.decoration_style != TextDecorationStyle::Solid {
        let _ = write!(a, " decorationStyle={}", quote(decoration_style_text(t.decoration_style)));
    }
    if let Some(v) = t.decoration_offset {
        let _ = write!(a, " decorationOffset={}", length_text(v));
    }
    if let Some(v) = t.decoration_thickness {
        let _ = write!(a, " decorationThickness={}", length_text(v));
    }
    if let Some(v) = &t.variations {
        let _ = write!(a, " variations={}", quote(&variations_text(v)));
    }
    if t.vertical_trim == VerticalTrim::CapHeight {
        a.push_str(" verticalTrim=\"capHeight\"");
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(src: &str) -> TextData {
        let mut t = TextData::default();
        apply(&mut t, parse(src).unwrap()).unwrap();
        let again = to_inline(&t);
        let mut u = TextData::default();
        apply(&mut u, parse(&again).unwrap()).unwrap();
        assert_eq!(t, u, "{src} → {again}");
        t
    }

    #[test]
    fn parses_inline_styles() {
        let t = round_trip("Plain <b>bold</b> <i>it <b>both</b></i> <span color=\"#FF0000\" size=20>red</span>");
        assert_eq!(t.characters, "Plain bold it both red");
        assert_eq!(t.runs.len(), 4);
        assert_eq!(t.runs[0].style.font_weight, Some(700));
        assert_eq!(t.runs[2].style, TextStyle { font_weight: Some(700), italic: Some(true), ..Default::default() });
        assert_eq!(t.runs[3].style.font_size, Some(20.0));
        assert_eq!(
            to_inline(&t),
            "Plain <b>bold</b> <i>it </i><span weight=700 italic>both</span> <span size=20 color=\"#FF0000\">red</span>"
        );
    }

    #[test]
    fn lists_links_breaks_and_entities() {
        let t = round_trip(
            "Intro &lt;3<br/><li>Milk</li>\n<li ordered indent=1>Eggs &amp; <a href=\"https://x.dev\">ham</a></li>",
        );
        assert_eq!(t.characters, "Intro <3\nMilk\nEggs & ham");
        let lists: Vec<_> = t.paragraphs.iter().map(|p| (p.list, p.indent)).collect();
        assert_eq!(lists, vec![(None, 0), (Some(ListKind::Bullet), 0), (Some(ListKind::Ordered), 1)]);
        assert_eq!(t.runs[0].style.link.as_deref(), Some("https://x.dev"));
        assert!(to_inline(&t).contains("<li ordered indent=1>Eggs &amp; <a href=\"https://x.dev\">ham</a></li>"));
        let f = round_trip("<span features=\"tnum ss01=2\" case=\"upper\" decoration=\"underline\">12</span>");
        assert_eq!(f.runs[0].style.features.as_ref().unwrap()["ss01"], 2);
        // CAT.4, CAT.5: decoration style, offset, thickness and variable axes round-trip.
        let d = round_trip(
            "<span decoration=\"underline\" decorationStyle=\"wavy\" decorationOffset=3 decorationThickness=\"10%\" variations=\"wdth=80 opsz=14\">x</span>",
        );
        let s = &d.runs[0].style;
        assert_eq!(s.decoration_style, Some(TextDecorationStyle::Wavy));
        assert_eq!(
            (s.decoration_offset, s.decoration_thickness),
            (Some(TextLength::Px(3.0)), Some(TextLength::Percent(10.0)))
        );
        assert_eq!(s.variations.as_ref().unwrap()["wdth"], 80.0);
        assert!(
            parse("<span decorationStyle=\"zigzag\">x</span>")
                .and_then(|r| {
                    let mut t = TextData::default();
                    apply(&mut t, r)
                })
                .is_err()
        );
    }

    #[test]
    fn errors_are_helpful() {
        assert!(parse("a <b>b").unwrap_err().contains("never closed"));
        assert!(parse("a </b>").unwrap_err().contains("no opening"));
        assert!(parse("<blink>x</blink>").unwrap_err().contains("unknown tag"));
        assert!(parse("<span bogus=1>x</span>").unwrap_err().contains("no attribute"));
        assert!(parse("<span link=\"javascript:x\">x</span>").unwrap_err().contains("link"));
        assert!(parse("<b x=1>x</b>").unwrap_err().contains("no attributes"));
    }

    #[test]
    fn plain_text_is_only_escaped() {
        let t = TextData { characters: "a < b & c".into(), ..TextData::default() };
        assert_eq!(to_inline(&t), "a &lt; b &amp; c");
    }

    #[test]
    fn spaces_and_line_breaks_at_the_ends_round_trip() {
        // H1 R22: the content was trimmed, so echoing " hi " or "\nhi" changed the text.
        for s in [" padded ", "\nafter a break", "before a break\n", "\n \n", "  "] {
            let t = TextData { characters: s.into(), ..TextData::default() };
            let mut u = TextData::default();
            apply(&mut u, parse(&to_inline(&t)).unwrap()).unwrap();
            assert_eq!(u.characters, s, "{:?} → {:?}", s, to_inline(&t));
        }
        // Markup written over several lines: the breaks around the content aren't text.
        assert_eq!(parse("\n    Hello <b>you</b>\n  ").unwrap().characters, "Hello you");
    }

    #[test]
    fn links_with_tag_characters_round_trip() {
        let link = "https://x.dev/?a=1&b=2>1&c=\"q\"";
        let t = round_trip(&format!("<a href={}>here</a>", quote(link)));
        assert_eq!(t.runs[0].style.link.as_deref(), Some(link));
    }
}
