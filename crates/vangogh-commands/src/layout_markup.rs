//! Auto layout, resizing and constraints as markup attributes (TODO P4.2, P4.8; docs/12 F3).
//!
//! The same words go both ways: `get_outline` writes them and `markup.apply` reads them, so an
//! outline read back unchanged changes nothing.
//!
//! ```text
//! <Frame name="Card" layout="vertical" gap=12 padding="16 24" crossAlign="center" w=320 sizingV="hug">
//!   <Text sizingH="fill">Title</Text>
//!   <Frame layout="horizontal" gap="auto" sizingH="fill">…</Frame>
//!   <Rect absolute constraints="right top" x=296 y=8 w=16 h=16/>
//! </Frame>
//! <Frame layout="grid" columns="1fr 1fr 120px" rows="hug hug" columnGap=8 rowGap=8>
//!   <Rect gridColumn="1 / span 2" w="fill" h=40/>
//! </Frame>
//! ```
//!
//! Grid lines are 1-based like CSS (`gridColumn="2"` = the second column); the document stores
//! them 0-based.

use std::fmt::Write;
use vangogh_schema::{
    Constraint, Constraints, CrossAlign, GridLine, GridTrack, LayoutItem, LayoutMode, MainAlign, Node, Padding, Sizing,
    TextResize,
};

/// Attributes of auto-layout frames (`<Frame>`, `<Screen>`).
pub const FRAME_ATTRS: &[&str] = &[
    "layout",
    "wrap",
    "gap",
    "crossGap",
    "padding",
    "mainAlign",
    "crossAlign",
    "wrapAlign",
    "strokesInLayout",
    "reverseZ",
    "columns",
    "rows",
    "columnGap",
    "rowGap",
];

/// Attributes of any layer about its own sizing and place in its parent.
pub const ITEM_ATTRS: &[&str] = &[
    "sizingH",
    "sizingV",
    "minW",
    "maxW",
    "minH",
    "maxH",
    "absolute",
    "alignSelf",
    "justifySelf",
    "gridColumn",
    "gridRow",
    "constraints",
];

pub(crate) fn rounded(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Compact numbers in an outline. Geometry readers compare against this same rounding.
pub fn num(v: f64) -> String {
    let r = rounded(v);
    if r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r}") }
}

// ------------------------------------------------------------------ words

pub fn mode_text(m: LayoutMode) -> &'static str {
    match m {
        LayoutMode::Horizontal => "horizontal",
        LayoutMode::Vertical => "vertical",
        LayoutMode::Grid => "grid",
    }
}

/// `layout=` value: a mode, or `None` for "none" (no auto layout). `row`/`column` are accepted.
pub fn parse_mode(s: &str) -> Result<Option<LayoutMode>, String> {
    Ok(Some(match s {
        "horizontal" | "row" => LayoutMode::Horizontal,
        "vertical" | "column" => LayoutMode::Vertical,
        "grid" => LayoutMode::Grid,
        "none" => return Ok(None),
        other => return Err(format!("layout is horizontal, vertical, grid or none (not {other:?})")),
    }))
}

pub fn main_text(a: MainAlign) -> &'static str {
    match a {
        MainAlign::Start => "start",
        MainAlign::Center => "center",
        MainAlign::End => "end",
        MainAlign::SpaceBetween => "spaceBetween",
    }
}

pub fn parse_main(name: &str, s: &str) -> Result<MainAlign, String> {
    Ok(match s {
        "start" => MainAlign::Start,
        "center" => MainAlign::Center,
        "end" => MainAlign::End,
        "spaceBetween" => MainAlign::SpaceBetween,
        other => return Err(format!("{name} is start, center, end or spaceBetween (not {other:?})")),
    })
}

pub fn cross_text(a: CrossAlign) -> &'static str {
    match a {
        CrossAlign::Start => "start",
        CrossAlign::Center => "center",
        CrossAlign::End => "end",
        CrossAlign::Baseline => "baseline",
    }
}

pub fn parse_cross(name: &str, s: &str) -> Result<CrossAlign, String> {
    Ok(match s {
        "start" => CrossAlign::Start,
        "center" => CrossAlign::Center,
        "end" => CrossAlign::End,
        "baseline" => CrossAlign::Baseline,
        other => return Err(format!("{name} is start, center, end or baseline (not {other:?})")),
    })
}

pub fn sizing_text(s: Sizing) -> &'static str {
    match s {
        Sizing::Fixed => "fixed",
        Sizing::Hug => "hug",
        Sizing::Fill => "fill",
    }
}

pub fn parse_sizing(name: &str, s: &str) -> Result<Sizing, String> {
    Ok(match s {
        "fixed" => Sizing::Fixed,
        "hug" => Sizing::Hug,
        "fill" => Sizing::Fill,
        other => return Err(format!("{name} is fixed, hug or fill (not {other:?})")),
    })
}

/// CSS shorthand: `"16"`, `"12 16"` (vertical horizontal), `"8 16 12"` (top horizontal bottom) or
/// `"8 16 12 4"` (top right bottom left). `px` suffixes are fine.
pub fn parse_padding(s: &str) -> Result<Padding, String> {
    let v: Vec<f64> = s
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|t| !t.is_empty())
        .map(|t| t.trim_end_matches("px").parse::<f64>().map_err(|_| format!("padding: {t:?} is not a number")))
        .collect::<Result<_, _>>()?;
    Ok(match v.as_slice() {
        [a] => Padding::all(*a),
        [v, h] => Padding::symmetric(*v, *h),
        [t, h, b] => Padding { top: *t, right: *h, bottom: *b, left: *h },
        [t, r, b, l] => Padding { top: *t, right: *r, bottom: *b, left: *l },
        _ => return Err("padding is 1 to 4 numbers like CSS: \"16\", \"12 16\" or \"8 16 12 16\"".into()),
    })
}

/// The shortest CSS shorthand for `p`.
pub fn padding_text(p: &Padding) -> String {
    if p.top == p.right && p.top == p.bottom && p.top == p.left {
        num(p.top)
    } else if p.top == p.bottom && p.left == p.right {
        format!("{} {}", num(p.top), num(p.right))
    } else if p.left == p.right {
        format!("{} {} {}", num(p.top), num(p.right), num(p.bottom))
    } else {
        format!("{} {} {} {}", num(p.top), num(p.right), num(p.bottom), num(p.left))
    }
}

pub(crate) fn repeated_tracks(name: &str, n: u32, default: GridTrack) -> Result<Vec<GridTrack>, String> {
    if n == 0 || n as usize > vangogh_schema::MAX_GRID_TRACKS {
        return Err(format!("{name}: a grid has 1 to {} tracks", vangogh_schema::MAX_GRID_TRACKS));
    }
    Ok(vec![default; n as usize])
}

/// Grid tracks: `"1fr 1fr 120"` (fr shares, px sizes, `hug`); a bare count `"3"` is shorthand for
/// that many tracks of `default`. `"none"` leaves only implicit tracks.
pub fn parse_tracks(name: &str, s: &str, default: GridTrack) -> Result<Vec<GridTrack>, String> {
    let s = s.trim();
    if s == "none" {
        return Ok(Vec::new());
    }
    if let Ok(n) = s.parse::<u32>() {
        return repeated_tracks(name, n, default);
    }
    let tracks: Vec<GridTrack> = s
        .split_whitespace()
        .map(|t| {
            if matches!(t, "hug" | "auto" | "max-content") {
                return Ok(GridTrack::Hug);
            }
            if let Some(fr) = t.strip_suffix("fr") {
                return fr.parse::<f64>().map(|fr| GridTrack::Fr { fr }).map_err(|_| ());
            }
            t.trim_end_matches("px").parse::<f64>().map(|size| GridTrack::Fixed { size }).map_err(|_| ())
        })
        .collect::<Result<_, _>>()
        .map_err(|_| format!("{name} lists tracks like \"1fr 1fr 120 hug\" (fr shares, px sizes, hug), or a count"))?;
    if tracks.is_empty() {
        return Err(format!("{name} needs at least one track"));
    }
    Ok(tracks)
}

pub fn tracks_text(t: &[GridTrack]) -> String {
    if t.is_empty() {
        return "none".into();
    }
    t.iter()
        .map(|t| match t {
            // Preserve authored precision. A lone bare number would read back as a count.
            GridTrack::Fixed { size } => format!("{size}px"),
            GridTrack::Fr { fr } => format!("{fr}fr"),
            GridTrack::Hug => "hug".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// CSS-like, 1-based: `"2"`, `"2 / span 3"`, `"span 2"`, `"auto"`. `None` = automatic, one track.
pub fn parse_grid_line(name: &str, s: &str) -> Result<Option<GridLine>, String> {
    let bad = || format!("{name} is like CSS: \"2\" (2nd track), \"2 / span 3\", \"span 2\" or \"auto\"");
    let s = s.trim();
    if s == "auto" {
        return Ok(None);
    }
    let (start, span) = match s.split_once('/') {
        Some((a, b)) => (Some(a.trim()), Some(b.trim())),
        None if s.starts_with("span") => (None, Some(s)),
        None => (Some(s), None),
    };
    let start = match start {
        None | Some("auto") => None,
        Some(a) => match a.parse::<u32>() {
            Ok(v) if v >= 1 => Some(v - 1),
            _ => return Err(bad()),
        },
    };
    let span = match span {
        None => 1,
        Some(b) => b.strip_prefix("span").map(str::trim).and_then(|v| v.parse::<u32>().ok()).ok_or_else(bad)?,
    };
    if span == 0 {
        return Err(bad());
    }
    Ok((start.is_some() || span != 1).then_some(GridLine { start, span }))
}

pub fn grid_line_text(g: &GridLine) -> String {
    match (g.start, g.span) {
        (Some(s), 1) => format!("{}", s + 1),
        (Some(s), n) => format!("{} / span {n}", s + 1),
        (None, n) => format!("span {n}"),
    }
}

/// `"left top"`: horizontal (left | right | leftRight | center | scale) then vertical (top |
/// bottom | topBottom | center | scale).
pub fn parse_constraints(s: &str) -> Result<Constraints, String> {
    let bad = || {
        format!(
            "constraints is \"<horizontal> <vertical>\": left|right|leftRight|center|scale then \
             top|bottom|topBottom|center|scale (not {s:?})"
        )
    };
    let words: Vec<&str> = s.split_whitespace().collect();
    let [h, v] = words.as_slice() else { return Err(bad()) };
    let horizontal = match *h {
        "left" => Constraint::Min,
        "right" => Constraint::Max,
        "leftRight" => Constraint::Stretch,
        "center" => Constraint::Center,
        "scale" => Constraint::Scale,
        _ => return Err(bad()),
    };
    let vertical = match *v {
        "top" => Constraint::Min,
        "bottom" => Constraint::Max,
        "topBottom" => Constraint::Stretch,
        "center" => Constraint::Center,
        "scale" => Constraint::Scale,
        _ => return Err(bad()),
    };
    Ok(Constraints { horizontal, vertical })
}

pub fn constraints_text(c: &Constraints) -> String {
    let h = match c.horizontal {
        Constraint::Min => "left",
        Constraint::Max => "right",
        Constraint::Stretch => "leftRight",
        Constraint::Center => "center",
        Constraint::Scale => "scale",
    };
    let v = match c.vertical {
        Constraint::Min => "top",
        Constraint::Max => "bottom",
        Constraint::Stretch => "topBottom",
        Constraint::Center => "center",
        Constraint::Scale => "scale",
    };
    format!("{h} {v}")
}

// ------------------------------------------------------------------ outline

/// The effective sizing of `n` on both axes (text: Hug/Fixed follow its resize mode).
pub fn effective_sizing(n: &Node) -> (Sizing, Sizing) {
    let item = n.layout.unwrap_or_default();
    let (mut h, mut v) = (item.sizing_h, item.sizing_v);
    if let Some(t) = &n.text {
        let (th, tv) = crate::layout::text_sizing(t.resize);
        if h != Sizing::Fill {
            h = th;
        }
        if v != Sizing::Fill {
            v = tv;
        }
    }
    (h, v)
}

/// Outline attributes for `n`'s auto layout (frames), sizing and place in its parent (leading
/// space included; empty when everything is default).
pub fn outline_attrs(doc: &vangogh_doc::Doc, n: &Node) -> String {
    let mut a = String::new();
    if let Some(al) = n.auto_layout.as_ref().filter(|_| n.kind.is_frame_like()) {
        let _ = write!(a, " layout=\"{}\"", mode_text(al.mode));
        // Wrapped lines can retain a minimum under space-between. Emit it
        // separately when a shorthand would hide its value or binding.
        let minimum =
            al.wrap && (al.gap != 0. || n.bound_variables.as_ref().is_some_and(|b| b.contains_key("autoLayout.gap")));
        let auto_gap = al.main_align == MainAlign::SpaceBetween && !minimum;
        if al.mode == LayoutMode::Grid {
            if let Some(g) = &al.grid {
                let _ = write!(a, " columns=\"{}\" rows=\"{}\"", tracks_text(&g.columns), tracks_text(&g.rows));
                let _ = write!(a, " columnGap={} rowGap={}", g.column_gap, g.row_gap);
            }
        } else {
            if al.wrap {
                a.push_str(" wrap");
            }
            if auto_gap {
                a.push_str(" gap=\"auto\"");
            } else {
                let _ = write!(a, " gap={}", al.gap);
            }
            if al.wrap && al.cross_gap != 0.0 {
                let _ = write!(a, " crossGap={}", al.cross_gap);
            }
        }
        if al.padding != Padding::default() {
            let _ = write!(a, " padding=\"{}\"", padding_text(&al.padding));
        }
        // Flex layouts say spaceBetween as gap="auto".
        let main = match al.mode {
            LayoutMode::Grid => matches!(al.main_align, MainAlign::Center | MainAlign::End),
            _ => al.main_align != MainAlign::Start && !auto_gap,
        };
        if main {
            let _ = write!(a, " mainAlign=\"{}\"", main_text(al.main_align));
        }
        if al.cross_align != CrossAlign::Start
            && (al.cross_align != CrossAlign::Baseline || al.mode == LayoutMode::Horizontal)
        {
            let _ = write!(a, " crossAlign=\"{}\"", cross_text(al.cross_align));
        }
        if al.mode != LayoutMode::Grid && al.wrap && al.wrap_align != MainAlign::Start {
            let _ = write!(a, " wrapAlign=\"{}\"", main_text(al.wrap_align));
        }
        if al.strokes_in_layout {
            a.push_str(" strokesInLayout");
        }
        if al.reverse_z {
            a.push_str(" reverseZ");
        }
    }
    let item = n.layout.unwrap_or_default();
    let (h, v) = effective_sizing(n);
    // Text says Hug through `resize`; only Fill is news for it.
    let show = |s: Sizing| if n.text.is_some() { s == Sizing::Fill } else { s != Sizing::Fixed };
    if show(h) {
        let _ = write!(a, " sizingH=\"{}\"", sizing_text(h));
    }
    if show(v) {
        let _ = write!(a, " sizingV=\"{}\"", sizing_text(v));
    }
    for (name, val) in [("minW", item.min_w), ("maxW", item.max_w), ("minH", item.min_h), ("maxH", item.max_h)] {
        if let Some(val) = val {
            let _ = write!(a, " {name}={}", num(val));
        }
    }
    if item.absolute {
        a.push_str(" absolute");
    }
    // Do not echo inactive placement as a new request. The raw node still
    // carries it if the parent later switches back.
    if !item.absolute
        && (item.align_self.is_some()
            || item.justify_self.is_some()
            || item.grid_column.is_some()
            || item.grid_row.is_some())
        && let Some(parent) = n.parent.and_then(|id| doc.get(id)).and_then(|p| p.auto_layout.as_ref())
    {
        if let Some(s) = item.align_self
            && (s != CrossAlign::Baseline || parent.mode == LayoutMode::Horizontal)
        {
            let _ = write!(a, " alignSelf=\"{}\"", cross_text(s));
        }
        if parent.mode == LayoutMode::Grid {
            if let Some(s) = item.justify_self.filter(|&s| s != CrossAlign::Baseline) {
                let _ = write!(a, " justifySelf=\"{}\"", cross_text(s));
            }
            if let Some(g) = &item.grid_column {
                let _ = write!(a, " gridColumn=\"{}\"", grid_line_text(g));
            }
            if let Some(g) = &item.grid_row {
                let _ = write!(a, " gridRow=\"{}\"", grid_line_text(g));
            }
        }
    }
    if let Some(c) = n.constraints.filter(|c| *c != Constraints::default()) {
        let _ = write!(a, " constraints=\"{}\"", constraints_text(&c));
    }
    a
}

/// Constraints that make a layer created at `bx` (in a frame of `parent` size, without auto
/// layout) reflow when the frame is resized: equal side margins and at least half the width →
/// left & right (auto-width text can't stretch: center); equal margins otherwise → center; flush
/// with, or close to, the bottom edge (and in the lower part) → bottom. Everything else keeps
/// Figma's default (left, top).
pub fn infer_constraints(
    parent: vangogh_geometry::Size,
    bx: vangogh_geometry::Rect,
    text: Option<TextResize>,
) -> Constraints {
    let mut c = Constraints::default();
    let (l, r) = (bx.x, parent.w - bx.right());
    if l >= 0.0 && r >= 0.0 && (l - r).abs() <= 1.0 {
        c.horizontal = if bx.w >= parent.w * 0.5 && text != Some(TextResize::AutoWidth) && bx.w < parent.w + 0.5 {
            Constraint::Stretch
        } else {
            Constraint::Center
        };
    }
    let (t, b) = (bx.y, parent.h - bx.bottom());
    if b >= 0.0 && t > 0.0 && (b <= 1.0 || (b <= 48.0 && b < t && bx.y >= parent.h * 0.6)) {
        c.vertical = Constraint::Max;
    }
    c
}

/// A text layer's resize mode for the given sizing (Hug width = auto width; Hug height = auto
/// height), and the sizing that stays on its `LayoutItem` (Fill or Fixed).
pub fn text_resize_for(h: Sizing, v: Sizing) -> (TextResize, Sizing, Sizing) {
    let resize = match (h, v) {
        (Sizing::Hug, _) => TextResize::AutoWidth,
        (_, Sizing::Hug) => TextResize::AutoHeight,
        _ => TextResize::Fixed,
    };
    let keep = |s: Sizing| if s == Sizing::Fill { Sizing::Fill } else { Sizing::Fixed };
    (resize, keep(h), keep(v))
}

/// `None` for the all-default item (keeps documents small).
pub fn clean_item(item: LayoutItem) -> Option<LayoutItem> {
    (!item.is_default()).then_some(item)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_round_trip() {
        for s in ["16", "12 16", "8 16 12", "8 16 12 4"] {
            assert_eq!(padding_text(&parse_padding(s).unwrap()), s);
        }
        assert_eq!(parse_padding("8px, 4px").unwrap(), Padding::symmetric(8.0, 4.0));
        assert!(parse_padding("1 2 3 4 5").is_err());
        let t = parse_tracks("columns", "1fr 2fr 120px hug", GridTrack::Hug).unwrap();
        assert_eq!(tracks_text(&t), "1fr 2fr 120px hug");
        // A single fixed track reads back as one track, not 120 (H1 R13).
        let one = [GridTrack::Fixed { size: 120.0 }];
        assert_eq!(parse_tracks("columns", &tracks_text(&one), GridTrack::Hug).unwrap(), one);
        assert_eq!(parse_tracks("columns", "3", GridTrack::Fr { fr: 1.0 }).unwrap().len(), 3);
        assert!(parse_tracks("rows", "wide", GridTrack::Hug).is_err());
        for s in ["2", "2 / span 3", "span 2"] {
            assert_eq!(grid_line_text(&parse_grid_line("gridColumn", s).unwrap().unwrap()), s);
        }
        assert_eq!(parse_grid_line("gridRow", "1").unwrap(), Some(GridLine { start: Some(0), span: 1 }));
        assert_eq!(parse_grid_line("gridRow", "auto").unwrap(), None);
        assert!(parse_grid_line("gridRow", "0").is_err());
        assert!(parse_grid_line("gridRow", "span 0").is_err());
        for s in ["left top", "leftRight topBottom", "center scale", "right bottom"] {
            assert_eq!(constraints_text(&parse_constraints(s).unwrap()), s);
        }
        assert!(parse_constraints("top left").is_err());
        assert_eq!(parse_mode("row").unwrap(), Some(LayoutMode::Horizontal));
        assert_eq!(parse_mode("none").unwrap(), None);
    }
}
