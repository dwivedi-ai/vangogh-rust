//! The docs/07 CSS mapping, as executable code: [`to_html`] turns a layout tree into HTML/CSS
//! that a browser lays out the same way the engine does (within the documented deviations).
//!
//! It is the reference for handoff / code export and is what the CSS conformance suite renders in
//! headless Chrome. Every element carries `data-layout-id="<id>"`.
//!
//! | Engine | CSS |
//! |---|---|
//! | every box | `box-sizing: border-box; margin: 0; min-width: 0; min-height: 0` (unless min/max set) |
//! | Horizontal / Vertical | `display: flex; flex-direction: row / column` |
//! | wrap | `flex-wrap: wrap`; `cross_gap` → `row-gap` (row) / `column-gap` (column) |
//! | gap Fixed / Auto | `column-gap` (row) / `row-gap` (column); Auto → `0` + `justify-content: space-between` |
//! | padding | `padding` |
//! | main_align / wrap_content_align | `justify-content` / `align-content` (`flex-start`, `center`, `flex-end`, `space-between`) |
//! | cross_align / align_self | `align-self` on each item (`baseline` in rows, `flex-start` in columns) |
//! | Fixed | `width` / `height` in px; flex items `flex: 0 0 auto` |
//! | Hug | containers: `width: max-content`, `height: auto`; measured leaves: an inner box with the measured size |
//! | Fill (main) | `flex: 1 1 0px` (+ `min-width: 0`) |
//! | Fill (cross) | `align-self: stretch` with an auto size |
//! | min / max | `min-width`, `max-width`, … |
//! | strokes in layout | container: transparent `border` of the inside stroke part; children: `margin` of the outside part |
//! | absolute / non-auto-layout children | `position: absolute` with insets from constraints (see [`crate::apply_constraints`]) |
//! | hidden | `display: none` |
//! | Grid | `display: grid`; tracks: `Npx`, `minmax(0px, Nfr)`, `max-content`; implicit tracks `max-content`; `grid-column/row: start / span n` |
//! | grid item alignment | `justify-self` / `align-self` (`stretch` for Fill) |
//! | direction | `direction: rtl / ltr` where it differs from the parent's (the root: when RTL); padding, margins and constraint insets stay physical (`left` / `right`) |
//!
//! Measured leaves are rendered as a box with an inner `width × height` block (their content) and,
//! when they have a baseline, a zero-width inline-block of the baseline's height, so that the
//! browser sees the same intrinsic size and first baseline as the engine. Real export emits the
//! actual text instead.

use std::fmt::Write as _;

use crate::measure::MeasureInput;
use crate::style::{Align, Axis, Constraint, Direction, Gap, LayoutMode, MainAlign, Sizing, Track};
use crate::tree::{Kind, LayoutTree, NodeId};

/// Render the subtree rooted at `id` (normally the tree root). The root is absolutely positioned
/// at its stored position, so wrap it in a positioned container.
pub fn to_html(tree: &LayoutTree, id: NodeId) -> String {
    let mut out = String::new();
    if let Some(i) = tree.index_of(id) {
        write_node(tree, i, &mut out);
    }
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Context {
    Root,
    Flex { main: Axis, hug_main: bool },
    Grid,
    Constrained,
}

fn context(t: &LayoutTree, i: usize) -> Context {
    let Some(p) = t.parent_of(i) else { return Context::Root };
    let s = t.style_of(i);
    let ps = t.style_of(p);
    match &ps.layout {
        Some(_) if s.absolute => Context::Constrained,
        Some(al) if al.mode == LayoutMode::Grid => Context::Grid,
        Some(al) => {
            let main = if al.mode == LayoutMode::Vertical { Axis::Y } else { Axis::X };
            Context::Flex { main, hug_main: ps.sizing.on(main) == Sizing::Hug }
        }
        None => Context::Constrained,
    }
}

fn px(v: f64) -> String {
    format!("{}px", num(v))
}

fn num(v: f64) -> String {
    let v = if v == 0.0 { 0.0 } else { v }; // no "-0"
    format!("{v}")
}

fn dim(axis: Axis) -> (&'static str, &'static str, &'static str) {
    match axis {
        Axis::X => ("width", "min-width", "max-width"),
        Axis::Y => ("height", "min-height", "max-height"),
    }
}

fn write_node(t: &LayoutTree, i: usize, out: &mut String) {
    let s = t.style_of(i);
    let ctx = context(t, i);
    let mut css = String::from("box-sizing:border-box;margin:0;");

    // Position.
    match ctx {
        Context::Root => {
            let _ = write!(css, "position:absolute;left:{};top:{};", px(s.position.x), px(s.position.y));
        }
        Context::Constrained => css.push_str(&constraint_css(t, i)),
        Context::Flex { .. } | Context::Grid => css.push_str("position:relative;"),
    }
    // `direction` inherits in CSS, so state it only where it changes.
    let inherited = t.parent_of(i).map_or(Direction::Ltr, |p| t.style_of(p).direction);
    if s.direction != inherited {
        css.push_str(match s.direction {
            Direction::Ltr => "direction:ltr;",
            Direction::Rtl => "direction:rtl;",
        });
    }

    // Size per axis.
    let mut flex_main = false;
    for axis in [Axis::X, Axis::Y] {
        let (d, dmin, dmax) = dim(axis);
        let sizing = s.sizing.on(axis);
        let min = s.min.on(axis);
        let max = s.max.on(axis);
        let mut auto_size = false;
        match (ctx, sizing) {
            (Context::Flex { main, hug_main }, Sizing::Fill) if axis == main && !hug_main => {
                flex_main = true;
                auto_size = true;
            }
            (Context::Flex { main, .. }, Sizing::Fill) if axis != main => auto_size = true,
            (Context::Grid, Sizing::Fill) => auto_size = true,
            _ => {}
        }
        let constrained = if ctx == Context::Constrained { constrained_size(t, i, axis) } else { None };
        if let Some(v) = constrained {
            let _ = write!(css, "{d}:{v};");
        } else if auto_size {
            let _ = write!(css, "{d}:auto;");
        } else if sizing != Sizing::Fixed
            && t.can_hug(i)
            && !(sizing == Sizing::Fill && matches!(ctx, Context::Root | Context::Constrained))
        {
            // Hug (or Fill treated as Hug).
            let _ = write!(css, "{d}:{};", if axis == Axis::X { "max-content" } else { "auto" });
        } else if sizing == Sizing::Fill && matches!(ctx, Context::Flex { main, hug_main: true } if main == axis) {
            // Fill in a container hugging this axis: a shape has no content, so it contributes 0
            // (its min-width/height still applies), as the engine lays it out.
            let _ = write!(css, "{d}:0px;");
        } else {
            let _ = write!(css, "{d}:{};", px(s.size.on(axis)));
        }
        let _ = write!(css, "{dmin}:{};", px(min.unwrap_or(0.0)));
        if let Some(m) = max {
            let _ = write!(css, "{dmax}:{};", px(m));
        }
    }

    // Item properties.
    match ctx {
        Context::Flex { main, .. } => {
            css.push_str(if flex_main { "flex:1 1 0px;" } else { "flex:0 0 auto;" });
            let p = t.parent_of(i).expect("flex item has a parent");
            let al = t.style_of(p).layout.as_ref().expect("flex parent");
            let cross_fill = s.sizing.on(main.cross()) == Sizing::Fill;
            let align = if cross_fill {
                "stretch"
            } else {
                match s.align_self.unwrap_or(al.cross_align) {
                    Align::Start => "flex-start",
                    Align::Center => "center",
                    Align::End => "flex-end",
                    Align::Baseline if main == Axis::X => "baseline",
                    Align::Baseline => "flex-start",
                }
            };
            let _ = write!(css, "align-self:{align};");
            css.push_str(&margin_css(t, p, i));
        }
        Context::Grid => {
            let p = t.parent_of(i).expect("grid item has a parent");
            let al = t.style_of(p).layout.as_ref().expect("grid parent");
            let justify_default = match al.main_align {
                MainAlign::Start | MainAlign::SpaceBetween => Align::Start,
                MainAlign::Center => Align::Center,
                MainAlign::End => Align::End,
            };
            let a = |a: Align| match a {
                Align::Start | Align::Baseline => "start",
                Align::Center => "center",
                Align::End => "end",
            };
            let jx = if s.sizing.x == Sizing::Fill { "stretch" } else { a(s.justify_self.unwrap_or(justify_default)) };
            let jy = if s.sizing.y == Sizing::Fill { "stretch" } else { a(s.align_self.unwrap_or(al.cross_align)) };
            let line = |l: crate::style::GridLine| match l.start {
                Some(st) => format!("{} / span {}", st + 1, l.span),
                None => format!("auto / span {}", l.span),
            };
            let _ = write!(
                css,
                "justify-self:{jx};align-self:{jy};grid-column:{};grid-row:{};",
                line(s.grid.column),
                line(s.grid.row)
            );
            css.push_str(&margin_css(t, p, i));
        }
        Context::Root | Context::Constrained => {}
    }

    // Container properties.
    let mut inner = String::new();
    match t.kind(i) {
        Kind::Flex | Kind::Grid => {
            let al = s.layout.as_ref().expect("container");
            let pd = al.padding;
            let _ = write!(css, "padding:{} {} {} {};", px(pd.top), px(pd.right), px(pd.bottom), px(pd.left));
            if al.strokes_in_layout {
                let b = s.stroke.inside();
                let _ = write!(
                    css,
                    "border-style:solid;border-color:transparent;border-width:{} {} {} {};",
                    px(b.top),
                    px(b.right),
                    px(b.bottom),
                    px(b.left)
                );
            }
            if t.kind(i) == Kind::Flex {
                let row = al.mode == LayoutMode::Horizontal;
                let main_gap = match al.gap {
                    Gap::Fixed(g) => g.max(0.0),
                    Gap::Auto => 0.0,
                };
                let between = matches!(al.gap, Gap::Auto) || al.main_align == MainAlign::SpaceBetween;
                let ma = |m: MainAlign| match m {
                    MainAlign::Start => "flex-start",
                    MainAlign::Center => "center",
                    MainAlign::End => "flex-end",
                    MainAlign::SpaceBetween => "space-between",
                };
                let (column_gap, row_gap) = if row { (main_gap, al.cross_gap) } else { (al.cross_gap, main_gap) };
                let _ = write!(
                    css,
                    "display:flex;flex-direction:{};flex-wrap:{};justify-content:{};align-items:flex-start;align-content:{};column-gap:{};row-gap:{};",
                    if row { "row" } else { "column" },
                    if al.wrap { "wrap" } else { "nowrap" },
                    if between { "space-between" } else { ma(al.main_align) },
                    ma(al.wrap_content_align),
                    px(column_gap),
                    px(row_gap)
                );
            } else {
                let tracks = |v: &[Track]| {
                    if v.is_empty() {
                        return "none".to_string();
                    }
                    v.iter()
                        .map(|t| match t {
                            Track::Fixed(p) => px(*p),
                            Track::Fr(f) => format!("minmax(0px, {}fr)", num(*f)),
                            Track::Hug => "max-content".to_string(),
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                let _ = write!(
                    css,
                    "display:grid;grid-template-columns:{};grid-template-rows:{};grid-auto-columns:max-content;grid-auto-rows:max-content;grid-auto-flow:row;column-gap:{};row-gap:{};justify-content:start;align-content:start;",
                    tracks(&al.grid.columns),
                    tracks(&al.grid.rows),
                    px(al.grid.column_gap),
                    px(al.grid.row_gap)
                );
            }
        }
        Kind::Measured => {
            let m = t.measure_of(i).expect("measured").call(MeasureInput { width: None, height: None });
            css.push_str("font-size:0;line-height:0;");
            let _ = write!(
                inner,
                "<div style=\"width:{};height:{};font-size:0;line-height:0\">",
                px(m.size.width),
                px(m.size.height)
            );
            if let Some(b) = m.first_baseline {
                let _ = write!(
                    inner,
                    "<span style=\"display:inline-block;width:0;height:{};vertical-align:baseline\"></span>",
                    px(b)
                );
            }
            inner.push_str("</div>");
        }
        Kind::Plain => {}
    }
    if ctx != Context::Root && ctx != Context::Constrained && !matches!(t.kind(i), Kind::Flex | Kind::Grid) {
        // Leaves in a flow are plain blocks.
        css.push_str("display:block;");
    }
    if !s.visible {
        css.push_str("display:none;"); // last, so it wins over the display set above
    }

    let _ = write!(out, "<div data-layout-id=\"{}\" style=\"{css}\">{inner}", t.id_of(i).0);
    for &c in t.children_of(i) {
        write_node(t, c, out);
    }
    out.push_str("</div>");
}

fn margin_css(t: &LayoutTree, p: usize, c: usize) -> String {
    let m = t.margins(p, c);
    format!("margin:{} {} {} {};", px(m.top), px(m.right), px(m.bottom), px(m.left))
}

/// The CSS size of a constrained child on `axis` when it is not simply its stored px size:
/// `auto` between left/right insets (MinMax), or a percentage of the parent (Scale). The parent's
/// CSS border (strokes in layout) is compensated for, as percentages resolve against the padding
/// box while constraints are relative to the frame.
fn constrained_size(t: &LayoutTree, c: usize, axis: Axis) -> Option<String> {
    let s = t.style_of(c);
    if t.can_hug(c) && s.sizing.on(axis) == Sizing::Hug {
        return None;
    }
    let p = t.parent_of(c)?;
    let ps = t.style_of(p);
    let parent = ps.size.on(axis);
    match s.constraints.on(axis) {
        Constraint::MinMax => Some("auto".into()),
        Constraint::Scale if parent != 0.0 => {
            let b = border_of(t, p);
            let rw = s.size.on(axis) / parent;
            Some(format!("calc({}% + {})", num(rw * 100.0), px(rw * (b.start(axis) + b.end(axis)))))
        }
        _ => None,
    }
}

fn border_of(t: &LayoutTree, p: usize) -> crate::style::Sides<f64> {
    let ps = t.style_of(p);
    match &ps.layout {
        Some(al) if al.strokes_in_layout => ps.stroke.inside(),
        _ => Default::default(),
    }
}

/// `position: absolute` plus insets and sizes reproducing [`crate::apply_constraints`] against
/// the parent's stored size. Insets are relative to the parent's padding box, so the parent's
/// CSS border (strokes in layout) is subtracted.
fn constraint_css(t: &LayoutTree, c: usize) -> String {
    let s = t.style_of(c);
    let p = t.parent_of(c).expect("constrained child has a parent");
    let ps = t.style_of(p);
    let border = border_of(t, p);
    let mut css = String::from("position:absolute;");
    let mut translate = [false, false];
    for (k, axis) in [Axis::X, Axis::Y].into_iter().enumerate() {
        let (start, end) = match axis {
            Axis::X => ("left", "right"),
            Axis::Y => ("top", "bottom"),
        };
        let (b0, b1) = (border.start(axis), border.end(axis));
        let parent = ps.size.on(axis);
        let (x, w) = (s.position.on(axis), s.size.on(axis));
        let hug = t.can_hug(c) && s.sizing.on(axis) == Sizing::Hug;
        let mut c = s.constraints.on(axis);
        if c == Constraint::Scale && parent == 0.0 {
            c = Constraint::Min;
        }
        match c {
            Constraint::Min => {
                let _ = write!(css, "{start}:{};", px(x - b0));
            }
            Constraint::Max => {
                let _ = write!(css, "{end}:{};", px(parent - x - w - b1));
            }
            Constraint::MinMax if hug => {
                let _ = write!(css, "{start}:{};", px(x - b0));
            }
            Constraint::MinMax => {
                let _ = write!(css, "{start}:{};{end}:{};", px(x - b0), px(parent - x - w - b1));
            }
            Constraint::Center => {
                let offset = x + w / 2.0 - parent / 2.0 + (b1 - b0) / 2.0;
                let _ = write!(css, "{start}:calc(50% + {});", px(offset));
                translate[k] = true;
            }
            Constraint::Scale => {
                let r = x / parent;
                let _ = write!(css, "{start}:calc({}% + {});", num(r * 100.0), px(r * (b0 + b1) - b0));
            }
        }
    }
    if translate[0] || translate[1] {
        let _ = write!(
            css,
            "transform:translate({},{});",
            if translate[0] { "-50%" } else { "0" },
            if translate[1] { "-50%" } else { "0" }
        );
    }
    css
}
