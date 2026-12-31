//! Position, sizing, constraints and flex/grid declarations in CSS and Tailwind.

use super::{Ctx, Flavor, Rule, len_value, sides, tw_arb};
use crate::Options;
use crate::ir::*;
use crate::names::{num, px};

/// Emit the layout first. Centering translations precede the layer's own transform.
pub(super) fn declarations(r: &mut Rule, n: &IrNode, ctx: Ctx, flavor: Flavor, opts: &Options) -> Vec<String> {
    let parent = ctx.parent;
    let mut transforms = Vec::new();
    let shift = snap(n, ctx);
    if shift != [0.0; 2] {
        let at = |v: f64| if v == 0.0 { "0".to_string() } else { px(v) };
        transforms.push(format!("translate({}, {})", at(shift[0]), at(shift[1])));
    }

    // Position.
    match n.layout.position {
        IrPosition::Root | IrPosition::Flow => {
            if n.has_absolute_children() || shift != [0.0; 2] {
                r.add("position", "relative");
            }
            for (side, v) in [("left", shift[0]), ("top", shift[1])] {
                if v != 0.0 {
                    r.add(side, px(-v));
                }
            }
        }
        IrPosition::Absolute => {
            r.add("position", "absolute");
            if let Some(p) = parent {
                absolute_insets(r, n, p, shift, &mut transforms);
            }
        }
    }

    if let Some(z) = ctx.z_index {
        r.add_tw("z-index", z.to_string(), vec![format!("z-[{z}]")]);
    }

    // Display.
    let container =
        n.layout.auto_layout.as_ref().filter(|_| matches!(n.kind, IrKind::Stack | IrKind::Grid | IrKind::ComponentRef));
    match container.map(|c| c.mode) {
        Some(IrLayoutMode::Grid) => r.add("display", "grid"),
        Some(_) => r.add("display", "flex"),
        None if ctx.inline_tag => r.add("display", "block"),
        None => {}
    }

    // Size.
    for axis in [0, 1] {
        size_decls(r, n, parent, axis, flavor, opts);
    }

    // As an item of the parent's auto layout.
    let mut margins = [0.0; 4];
    if n.layout.position == IrPosition::Flow
        && let Some(al) = parent.and_then(|p| p.layout.auto_layout.as_ref())
    {
        item_decls(r, n, ctx, al, &mut margins);
    }
    // A line's box is its stroke, centred on it: it keeps taking no room.
    let (bx, by) = super::band(n);
    margins[3] -= bx / 2.0;
    margins[1] -= bx / 2.0;
    margins[0] -= by / 2.0;
    margins[2] -= by / 2.0;
    // A rotated, skewed or mirrored layer takes the room of its bounding box in an auto layout.
    for (m, v) in margins.iter_mut().zip(n.layout.turned_room()) {
        *m += v;
    }
    if margins.iter().all(|m| *m == margins[0]) {
        if margins[0] != 0.0 {
            r.add("margin", px(margins[0]));
        }
    } else {
        for (m, prop) in margins.iter().zip(["margin-top", "margin-right", "margin-bottom", "margin-left"]) {
            if *m != 0.0 {
                r.add(prop, px(*m));
            }
        }
    }

    // As a container.
    if let Some(al) = container {
        container_decls(r, n, al, flavor);
    }

    transforms
}

fn css_align(a: IrAlign, row: bool) -> &'static str {
    match a {
        IrAlign::Start => "flex-start",
        IrAlign::Center => "center",
        IrAlign::End => "flex-end",
        IrAlign::Baseline if row => "baseline",
        IrAlign::Baseline => "flex-start",
    }
}

fn grid_align(a: IrAlign) -> &'static str {
    match a {
        IrAlign::Start | IrAlign::Baseline => "start",
        IrAlign::Center => "center",
        IrAlign::End => "end",
    }
}

fn css_main(a: IrMainAlign) -> &'static str {
    match a {
        IrMainAlign::Start => "flex-start",
        IrMainAlign::Center => "center",
        IrMainAlign::End => "flex-end",
        IrMainAlign::SpaceBetween => "space-between",
    }
}

fn track_css(t: &IrTrack) -> String {
    match t {
        IrTrack::Fixed { value } => px(*value),
        IrTrack::Fr { value } => format!("minmax(0, {}fr)", num(*value)),
        IrTrack::Hug => "max-content".into(),
    }
}

fn tracks_css(ts: &[IrTrack]) -> String {
    if ts.len() > 1 && ts.iter().all(|t| t == &ts[0]) {
        format!("repeat({}, {})", ts.len(), track_css(&ts[0]))
    } else {
        ts.iter().map(track_css).collect::<Vec<_>>().join(" ")
    }
}

fn tracks_tw(prefix: &str, ts: &[IrTrack], css: &str) -> String {
    if (1..=12).contains(&ts.len()) && ts.iter().all(|t| *t == IrTrack::Fr { value: 1.0 }) {
        format!("{prefix}-{}", ts.len())
    } else {
        format!("{prefix}-[{}]", tw_arb(css))
    }
}

/// The inside part of a container's stroke that insets its content (strokes in layout).
/// `calc(<pct> ± <offset>)`, or just the percentage when the offset is 0.
fn calc(pct: &str, offset: f64) -> String {
    let o = px(offset.abs());
    match o.as_str() {
        "0" => pct.to_string(),
        _ if offset < 0.0 => format!("calc({pct} - {o})"),
        _ => format!("calc({pct} + {o})"),
    }
}

fn dim_names(axis: usize) -> (&'static str, &'static str, &'static str) {
    if axis == 0 { ("width", "min-width", "max-width") } else { ("height", "min-height", "max-height") }
}

fn size_decls(r: &mut Rule, n: &IrNode, parent: Option<&IrNode>, axis: usize, flavor: Flavor, opts: &Options) {
    let (d, dmin, dmax) = dim_names(axis);
    let l = &n.layout;
    let (sizing, size, constraint, min, max) = if axis == 0 {
        (l.sizing.x, l.bounds.width, l.constraints.x, l.min.x, l.max.x)
    } else {
        (l.sizing.y, l.bounds.height, l.constraints.y, l.min.y, l.max.y)
    };
    let binding = if axis == 0 { &l.width } else { &l.height };
    let band = if axis == 0 { super::band(n).0 } else { super::band(n).1 };
    let (size, binding) = if band > 0.0 { (band, &None) } else { (size, binding) };
    let hug = sizing == IrSizing::Hug;
    let mut value: Option<String> = match sizing {
        IrSizing::Fixed => Some(binding.as_ref().map_or_else(|| px(size), |v| len_value(v, flavor))),
        IrSizing::Hug if n.kind == IrKind::Text => opts.pin_text_size.then(|| px(size)),
        IrSizing::Hug if axis == 0 => Some("max-content".into()),
        IrSizing::Hug => None,
        IrSizing::Fill => None,
    };
    if l.position == IrPosition::Absolute
        && !hug
        && let Some(p) = parent
    {
        let pb = p.layout.bounds;
        let parent_size = if axis == 0 { pb.width } else { pb.height };
        let border = super::overlay::border(p);
        let across = if axis == 0 { border[1] + border[3] } else { border[0] + border[2] };
        match constraint {
            IrConstraint::MinMax => value = None,
            // Percentages are of the padding box, inside the border.
            IrConstraint::Scale if parent_size > 0.0 => {
                let rw = size / parent_size;
                value = Some(calc(&format!("{}%", num(rw * 100.0)), rw * across));
            }
            _ => {}
        }
    }
    if let Some(v) = value {
        r.add(d, v);
    }
    if let Some(m) = min {
        r.add(dmin, px(m));
    }
    if let Some(m) = max {
        r.add(dmax, px(m));
    }
}

/// Where the browser lays out the node's box, from the root or the nearest rotated, skewed or
/// mirrored ancestor: its offset in the parent's border box plus the parent's (`ctx.origin`).
/// A line's box is its stroke, centred on it; a centred hugging box is moved back by half its
/// size in its transform.
fn laid_out(n: &IrNode, ctx: Ctx) -> [f64; 2] {
    let (b, l) = (n.layout.bounds, &n.layout);
    let (bx, by) = super::band(n);
    let centred = |c: IrConstraint, s: IrSizing, size: f64| {
        let hug = l.position == IrPosition::Absolute && c == IrConstraint::Center && s == IrSizing::Hug;
        if hug { size / 2.0 } else { 0.0 }
    };
    [
        ctx.origin[0] + b.x - bx / 2.0 + centred(l.constraints.x, l.sizing.x, b.width),
        ctx.origin[1] + b.y - by / 2.0 + centred(l.constraints.y, l.sizing.y, b.height),
    ]
}

/// Chrome lays a rotated, skewed or mirrored box at whole pixels: it rounds the box's offset and
/// drops the rest (Blink's `PaintPropertyTreeBuilder`, `UpdateForPaintOffsetTranslation`); the
/// canvas places it exactly. This is the fraction, which the box's own transform then carries
/// while its offset loses it, so every browser places it where the canvas does.
pub(super) fn snap(n: &IrNode, ctx: Ctx) -> [f64; 2] {
    if ctx.parent.is_none() || !n.layout.transformed() {
        return [0.0; 2];
    }
    let at = laid_out(n, ctx);
    // To 1/1000 px: what is left past that is the float sums' error, not a fraction.
    let frac = |v: f64| ((v - v.round()) * 1000.0).round() / 1000.0;
    [frac(at[0]), frac(at[1])]
}

/// The `origin` of the node's children: they start again at a transformed box.
pub(super) fn child_origin(n: &IrNode, ctx: Ctx) -> [f64; 2] {
    if ctx.parent.is_none() || n.layout.transformed() { [0.0; 2] } else { laid_out(n, ctx) }
}

/// `position: absolute` insets reproducing the node's constraints against its parent's box,
/// moved back by `shift` (see [`snap`]).
/// Insets are relative to the parent's padding box, so a strokes-in-layout border is subtracted.
fn absolute_insets(r: &mut Rule, n: &IrNode, p: &IrNode, shift: [f64; 2], transforms: &mut Vec<String>) {
    let sides = super::overlay::border(p);
    let pb = p.layout.bounds;
    let b = n.layout.bounds;
    let mut translate = [false, false];
    for (axis, centered) in translate.iter_mut().enumerate() {
        let (start, end) = if axis == 0 { ("left", "right") } else { ("top", "bottom") };
        let (x, w, parent, c, hug) = if axis == 0 {
            (b.x - shift[0], b.width, pb.width, n.layout.constraints.x, n.layout.sizing.x == IrSizing::Hug)
        } else {
            (b.y - shift[1], b.height, pb.height, n.layout.constraints.y, n.layout.sizing.y == IrSizing::Hug)
        };
        let c = if c == IrConstraint::Scale && parent <= 0.0 { IrConstraint::Min } else { c };
        let (border, border_end) = if axis == 0 { (sides[3], sides[1]) } else { (sides[0], sides[2]) };
        match c {
            IrConstraint::Min => r.add(start, px(x - border)),
            IrConstraint::Max => r.add(end, px(parent - x - w - border_end)),
            IrConstraint::MinMax if hug => r.add(start, px(x - border)),
            IrConstraint::MinMax => {
                r.add(start, px(x - border));
                r.add(end, px(parent - x - w - border_end));
            }
            IrConstraint::Center if hug => {
                r.add(start, calc("50%", x + w / 2.0 - parent / 2.0));
                *centered = true;
            }
            IrConstraint::Center => r.add(start, calc("50%", x - parent / 2.0)),
            IrConstraint::Scale => {
                let ratio = x / parent;
                r.add(start, calc(&format!("{}%", num(ratio * 100.0)), ratio * (border + border_end) - border));
            }
        }
    }
    if translate[0] || translate[1] {
        transforms.push(format!(
            "translate({}, {})",
            if translate[0] { "-50%" } else { "0" },
            if translate[1] { "-50%" } else { "0" }
        ));
    }
}

/// `margins` (top, right, bottom, left) collects what the item adds to its margins.
fn item_decls(r: &mut Rule, n: &IrNode, ctx: Ctx, al: &IrAutoLayout, margins: &mut [f64; 4]) {
    let l = &n.layout;
    match al.mode {
        IrLayoutMode::Horizontal | IrLayoutMode::Vertical => {
            let row = al.mode == IrLayoutMode::Horizontal;
            let (main, cross) = if row { (l.sizing.x, l.sizing.y) } else { (l.sizing.y, l.sizing.x) };
            if main == IrSizing::Fill {
                r.add_tw("flex", "1 1 0", vec!["flex-1".into()]);
                let has_min = if row { l.min.x.is_some() } else { l.min.y.is_some() };
                if !has_min {
                    r.add(if row { "min-width" } else { "min-height" }, "0");
                }
            } else {
                r.add("flex-shrink", "0");
            }
            if cross == IrSizing::Fill {
                r.add("align-self", "stretch");
            } else if let Some(a) = l.align_self.filter(|a| *a != al.cross_align) {
                r.add("align-self", css_align(a, row));
            }
            // Negative gaps overlap items; CSS gap cannot be negative.
            if let IrGap::Fixed { value } = &al.gap
                && value.value() < 0.0
                && !ctx.first_in_flow
            {
                margins[if row { 3 } else { 0 }] += value.value();
            }
        }
        IrLayoutMode::Grid => {
            if let Some(g) = &l.grid {
                let line = |gl: &IrGridLine| match gl.start {
                    Some(s) if gl.span > 1 => Some(format!("{} / span {}", s + 1, gl.span)),
                    Some(s) => Some(format!("{}", s + 1)),
                    None if gl.span > 1 => Some(format!("span {}", gl.span)),
                    None => None,
                };
                if let Some(v) = line(&g.column) {
                    let tw = grid_line_tw("col", &g.column);
                    r.add_tw("grid-column", v, tw);
                }
                if let Some(v) = line(&g.row) {
                    let tw = grid_line_tw("row", &g.row);
                    r.add_tw("grid-row", v, tw);
                }
            }
            if l.sizing.x == IrSizing::Fill {
                r.add("justify-self", "stretch");
            } else if let Some(a) = l.justify_self {
                r.add("justify-self", grid_align(a));
            }
            if l.sizing.y == IrSizing::Fill {
                r.add("align-self", "stretch");
            } else if let Some(a) = l.align_self.filter(|a| *a != al.cross_align) {
                r.add("align-self", grid_align(a));
            }
        }
    }
    // A child's outside stroke takes space in a strokes-in-layout parent.
    if al.strokes_in_layout
        && let Some(s) = &n.style.stroke
    {
        // Each side's own weight (vangogh-layout `Stroke::outside`); top, right, bottom, left.
        let w = s.weights.as_ref().map_or([s.weight.value(); 4], |w| [w.top, w.right, w.bottom, w.left]);
        let share = match s.align {
            IrStrokeAlign::Inside => 0.0,
            IrStrokeAlign::Center => 0.5,
            IrStrokeAlign::Outside => 1.0,
        };
        for (m, w) in margins.iter_mut().zip(w) {
            *m += w * share;
        }
    }
}

fn grid_line_tw(prefix: &str, gl: &IrGridLine) -> Vec<String> {
    let mut out = Vec::new();
    let span = |n: u32| if n <= 12 { format!("{prefix}-span-{n}") } else { format!("{prefix}-span-[{n}]") };
    if let Some(s) = gl.start {
        let s = s + 1;
        out.push(if s <= 13 { format!("{prefix}-start-{s}") } else { format!("{prefix}-start-[{s}]") });
    }
    if gl.span > 1 {
        out.push(span(gl.span));
    }
    out
}

fn gap(value: &StyleValue<f64>, flavor: Flavor) -> Option<String> {
    (value.value() > 0.0 || value.token().is_some()).then(|| len_value(value, flavor))
}

fn add_gaps(r: &mut Rule, row: Option<String>, column: Option<String>) {
    match (row, column) {
        (Some(a), Some(b)) if a == b => r.add("gap", a),
        (Some(a), Some(b)) => r.add("gap", format!("{a} {b}")),
        (Some(a), None) => r.add("row-gap", a),
        (None, Some(b)) => r.add("column-gap", b),
        (None, None) => {}
    }
}

fn container_decls(r: &mut Rule, n: &IrNode, al: &IrAutoLayout, flavor: Flavor) {
    match al.mode {
        IrLayoutMode::Horizontal | IrLayoutMode::Vertical => {
            let row = al.mode == IrLayoutMode::Horizontal;
            if !row {
                r.add("flex-direction", "column");
            }
            if al.wrap {
                r.add("flex-wrap", "wrap");
            }
            let main = match &al.gap {
                IrGap::Fixed { value } => gap(value, flavor),
                IrGap::Auto => None,
            };
            let cross = if al.wrap { gap(&al.cross_gap, flavor) } else { None };
            match (main, cross) {
                (Some(m), None) => r.add("gap", m),
                (m, c) if row => add_gaps(r, c, m),
                (m, c) => add_gaps(r, m, c),
            }
            let justify = if matches!(al.gap, IrGap::Auto) { IrMainAlign::SpaceBetween } else { al.main_align };
            if justify != IrMainAlign::Start {
                r.add("justify-content", css_main(justify));
            }
            r.add("align-items", css_align(al.cross_align, row));
            if al.wrap {
                r.add("align-content", css_main(al.wrap_content_align));
            }
        }
        IrLayoutMode::Grid => {
            let g = al.grid.as_ref();
            let (cols, rows) = g.map(|g| (g.columns.as_slice(), g.rows.as_slice())).unwrap_or_default();
            if !cols.is_empty() {
                let v = tracks_css(cols);
                let tw = vec![tracks_tw("grid-cols", cols, &v)];
                r.add_tw("grid-template-columns", v, tw);
            }
            if !rows.is_empty() {
                let v = tracks_css(rows);
                let tw = vec![tracks_tw("grid-rows", rows, &v)];
                r.add_tw("grid-template-rows", v, tw);
            }
            // Implicit tracks hug their content.
            let (mut used_cols, mut used_rows) = (0u32, 0u32);
            for c in &n.children {
                if let Some(gi) = &c.layout.grid {
                    used_cols = used_cols.max(gi.resolved_column + gi.column.span);
                    used_rows = used_rows.max(gi.resolved_row + gi.row.span);
                }
            }
            if used_cols as usize > cols.len() {
                r.add("grid-auto-columns", "max-content");
            }
            if used_rows as usize > rows.len() {
                r.add("grid-auto-rows", "max-content");
            }
            if let Some(g) = g {
                add_gaps(r, gap(&g.row_gap, flavor), gap(&g.column_gap, flavor));
            }
            let justify = match al.main_align {
                IrMainAlign::Start | IrMainAlign::SpaceBetween => IrAlign::Start,
                IrMainAlign::Center => IrAlign::Center,
                IrMainAlign::End => IrAlign::End,
            };
            r.add("justify-items", grid_align(justify));
            r.add("align-items", grid_align(al.cross_align));
        }
    }
    let p = &al.padding;
    // A dashed stroke's room (`overlay`): padding, which the frame doesn't clip, unlike a border.
    let room = match &n.style.stroke {
        Some(s) if !s.dashes.is_empty() => super::overlay::room(n, s),
        _ => [0.0; 4],
    };
    if p.as_array().iter().any(|v| v.value() != 0.0 || v.token().is_some()) || room.iter().any(|v| *v > 0.0) {
        let side = |v: &StyleValue<f64>, extra: f64| match v {
            _ if extra == 0.0 => len_value(v, flavor),
            StyleValue::Token { .. } => format!("calc({} + {})", len_value(v, flavor), px(extra)),
            _ => px(v.value() + extra),
        };
        r.add(
            "padding",
            sides(side(&p.top, room[0]), side(&p.right, room[1]), side(&p.bottom, room[2]), side(&p.left, room[3])),
        );
    }
    if al.reverse_z && n.children.len() > 1 {
        r.add_tw("isolation", "isolate", vec!["isolate".into()]);
    }
}
