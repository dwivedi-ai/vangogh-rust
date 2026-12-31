//! Dashed strokes on boxes: an `<svg>` over the element, since the canvas draws a box's stroke
//! above its content and dashes it along the box's edge. The dashes run clockwise from the top
//! edge's start, where SVG starts a `<rect>` and where vangogh-render starts one. Placed in
//! percentages, the SVG follows the element as it resizes.

use vangogh_schema::{Size, StrokeAlign, StrokeWeights};

use super::elements::{SvgShape, stroke_presentation};
use super::{Flavor, Rule};
use crate::ir::*;
use crate::names::num;

/// Far enough to cover any box (px): masks and half-planes reach this far.
const FAR: f64 = 100_000.0;

/// Something is drawn over `n` that an `<img>` can't hold: its stroke, when per-side weights
/// (`::after`) or dashes ([`svg`]) draw it, or an inner shadow (the picture would cover it).
/// Such an image is a `<div>`.
pub(crate) fn overlaid(n: &IrNode) -> bool {
    n.style.stroke.as_ref().is_some_and(|s| s.weights.is_some() || !s.dashes.is_empty())
        || n.style.effects.iter().any(|e| matches!(e, IrEffect::InnerShadow { .. }))
}

/// The dashed stroke [`svg`] draws: boxes, stacks, grids and images (vectors dash their paths).
fn dashed(n: &IrNode) -> Option<&IrStroke> {
    let boxy = matches!(n.kind, IrKind::Box | IrKind::Stack | IrKind::Grid | IrKind::Image | IrKind::ComponentRef);
    n.style.stroke.as_ref().filter(|s| boxy && !s.dashes.is_empty())
}

/// Weights per side: top, right, bottom, left.
fn weights(s: &IrStroke) -> [f64; 4] {
    s.weights.as_ref().map_or([s.weight.value(); 4], |w| [w.top, w.right, w.bottom, w.left])
}

/// Per side, the part of the stroke inside the box that takes room in a strokes-in-layout
/// container (as a border would).
pub(super) fn room(n: &IrNode, s: &IrStroke) -> [f64; 4] {
    let in_layout = n.layout.auto_layout.as_ref().is_some_and(|al| al.strokes_in_layout);
    weights(s).map(|v| match (in_layout, s.align) {
        (false, _) | (_, IrStrokeAlign::Outside) => 0.0,
        (true, IrStrokeAlign::Inside) => v,
        (true, IrStrokeAlign::Center) => v / 2.0,
    })
}

/// The CSS border a strokes-in-layout stroke is (top, right, bottom, left): its inside part. A
/// dashed stroke's room is padding instead (`layout`).
pub(super) fn border(n: &IrNode) -> [f64; 4] {
    match &n.style.stroke {
        Some(s) if s.dashes.is_empty() => room(n, s),
        _ => [0.0; 4],
    }
}

/// The element's own declarations for a dashed stroke: a containing block for the SVG. The room
/// it takes in a strokes-in-layout frame is padding (`layout`): a frame clips at its padding
/// box, so a border would clip the stroke away.
pub(super) fn element_decls(r: &mut Rule, n: &IrNode, s: &IrStroke) {
    if !r.has("position") {
        r.add("position", "relative");
    }
    let reaches_out = s.align != IrStrokeAlign::Inside;
    if n.style.clips_content && reaches_out {
        r.note("The stroke's outer part is clipped with the content (overflow: hidden).");
    }
}

/// The level that keeps a drawing over `n`'s children: a reversed stack numbers its children
/// up from 1 (`markup`), and isolates itself, so the level stays inside it.
pub(crate) fn over_children(n: &IrNode) -> Option<usize> {
    let reversed = n.layout.auto_layout.as_ref().is_some_and(|al| al.reverse_z) && n.children.len() > 1;
    reversed.then_some(n.children.len() + 1)
}

/// The SVG drawing `n`'s dashed stroke: its own rule (it covers the element's border box), its
/// content, and notes on what it leaves out.
pub(crate) struct StrokeSvg {
    pub rule: Rule,
    pub content: Vec<SvgShape>,
    pub notes: Vec<String>,
}

pub(crate) fn svg(n: &IrNode, flavor: Flavor) -> Option<StrokeSvg> {
    let s = dashed(n)?;
    let mut rule = Rule::default();
    let k = if s.weights.is_none() && s.align != IrStrokeAlign::Center { 2.0 } else { 1.0 };
    let mut notes = Vec::new();
    let (attrs, style) = stroke_presentation(s, k, flavor, &mut notes)?;
    // Over the padding box, which is the whole box (the room a stroke takes is padding).
    rule.add_tw("position", "absolute", vec!["absolute".into()]);
    rule.add("left", "0");
    rule.add("top", "0");
    rule.add_tw("width", "100%", vec!["w-full".into()]);
    rule.add_tw("height", "100%", vec!["h-full".into()]);
    rule.add_tw("overflow", "visible", vec!["overflow-visible".into()]);
    rule.add_tw("pointer-events", "none", vec!["pointer-events-none".into()]);
    if let Some(z) = over_children(n) {
        rule.add_tw("z-index", z.to_string(), vec![format!("z-[{z}]")]);
    }
    let id = |what: &str| format!("{what}-{}-{}", n.source.session, n.source.counter);
    let content = match &s.weights {
        None => uniform(n, s, attrs, style, &id("sd")),
        Some(w) => per_side(n, s, w, attrs, style, &id("sr")),
    };
    Some(StrokeSvg { rule, content, notes })
}

/// The box's outline at the SVG's size: a rounded `<rect>` or an `<ellipse>`. A radius is the
/// canvas's (at most half the short side, as designed); a token's when it needs no clamping.
fn outline(n: &IrNode, extra: Vec<(&'static str, String)>) -> SvgShape {
    let b = n.layout.bounds;
    if n.shape == IrShape::Ellipse {
        let mut attrs: Vec<(&'static str, String)> =
            vec![("cx", "50%".into()), ("cy", "50%".into()), ("rx", "50%".into()), ("ry", "50%".into())];
        attrs.extend(extra);
        return SvgShape::new("ellipse", attrs);
    }
    let mut attrs: Vec<(&'static str, String)> = vec![("width", "100%".into()), ("height", "100%".into())];
    let mut style = Vec::new();
    if let Some(radius) = &n.style.corner_radius {
        let cap = (b.width / 2.0).min(b.height / 2.0).max(0.0);
        match radius {
            StyleValue::Token { .. } if radius.value() <= cap => {
                let v = super::len_value(radius, Flavor::Css);
                style.push(("rx", v.clone()));
                style.push(("ry", v));
            }
            _ if radius.value() > 0.0 => {
                let v = num(radius.value().min(cap));
                attrs.push(("rx", v.clone()));
                attrs.push(("ry", v));
            }
            _ => {}
        }
    }
    attrs.extend(extra);
    SvgShape { style, ..SvgShape::new("rect", attrs) }
}

/// A uniform weight: the outline stroked, at twice the weight and kept inside (clipped to the
/// box) or outside it (masked), or centered on it.
fn uniform(
    n: &IrNode,
    s: &IrStroke,
    attrs: Vec<(&'static str, String)>,
    style: Vec<(&'static str, String)>,
    id: &str,
) -> Vec<SvgShape> {
    let mut stroke_attrs = vec![("fill", "none".to_string())];
    stroke_attrs.extend(attrs);
    let mut defs = Vec::new();
    match s.align {
        IrStrokeAlign::Center => {}
        IrStrokeAlign::Inside => {
            defs.push(SvgShape::new("clipPath", vec![("id", id.into())]).with(vec![outline(n, vec![])]));
            stroke_attrs.push(("clip-path", format!("url(#{id})")));
        }
        IrStrokeAlign::Outside => {
            let shape = outline(n, vec![("fill", "#000".into())]);
            defs.push(mask(id).with(vec![far_rect("#fff"), shape]));
            stroke_attrs.push(("mask", format!("url(#{id})")));
        }
    }
    let mut stroke = outline(n, stroke_attrs);
    stroke.style.extend(style);
    let mut out = Vec::new();
    if !defs.is_empty() {
        out.push(SvgShape::new("defs", vec![]).with(defs));
    }
    out.push(stroke);
    out
}

/// A mask in the SVG's own space, big enough for any box.
fn mask(id: &str) -> SvgShape {
    let far = num(-FAR);
    let size = num(FAR * 2.0);
    SvgShape::new(
        "mask",
        vec![
            ("id", id.into()),
            ("maskUnits", "userSpaceOnUse".into()),
            ("x", far.clone()),
            ("y", far),
            ("width", size.clone()),
            ("height", size),
        ],
    )
}

fn far_rect(fill: &str) -> SvgShape {
    rect(-FAR, -FAR, FAR * 2.0, FAR * 2.0, fill)
}

fn rect(x: f64, y: f64, w: f64, h: f64, fill: &str) -> SvgShape {
    SvgShape::new(
        "rect",
        vec![("x", num(x)), ("y", num(y)), ("width", num(w)), ("height", num(h)), ("fill", fill.into())],
    )
}

/// A nested viewport anchored at a corner of the box (`"0"` or `"100%"` each way): its content
/// is placed from there in pixels.
fn at(x: &str, y: &str, content: Vec<SvgShape>) -> SvgShape {
    let mut attrs = Vec::new();
    if x != "0" {
        attrs.push(("x", x.to_string()));
    }
    if y != "0" {
        attrs.push(("y", y.to_string()));
    }
    attrs.push(("overflow", "visible".to_string()));
    SvgShape::new("svg", attrs).with(content)
}

/// Weights per side (vangogh-render `side_dash_lines`): each side's centre line dashed with its
/// own weight, from its start corner clockwise across the stroke's whole extent, the result kept
/// inside the stroke's outer edge. Lines run on past their end; the mask stops them there.
fn per_side(
    n: &IrNode,
    s: &IrStroke,
    w: &IrSides<f64>,
    attrs: Vec<(&'static str, String)>,
    style: Vec<(&'static str, String)>,
    id: &str,
) -> Vec<SvgShape> {
    let b = n.layout.bounds;
    let align = match s.align {
        IrStrokeAlign::Inside => StrokeAlign::Inside,
        IrStrokeAlign::Center => StrokeAlign::Center,
        IrStrokeAlign::Outside => StrokeAlign::Outside,
    };
    let weights = StrokeWeights { top: w.top, right: w.right, bottom: w.bottom, left: w.left };
    let radius = n.style.corner_radius.as_ref().map_or(0.0, |r| r.value());
    let (outer, _) = vangogh_schema::stroke_ring(Size::new(b.width, b.height), radius, weights, align);
    // The outer edge from each corner of the box (px; negative: up or left).
    let (ol, ot) = (outer.x, outer.y);
    let (or, ob) = (outer.x + outer.w - b.width, outer.y + outer.h - b.height);
    // Butt-ended, like the renderer's lines: only the color and the dashes carry over.
    let keep = |k: &str| k == "stroke" || k == "stroke-opacity" || k == "stroke-dasharray";
    let line = |x1: f64, y1: f64, x2: f64, y2: f64, weight: f64| {
        let mut a = vec![("x1", num(x1)), ("y1", num(y1)), ("x2", num(x2)), ("y2", num(y2))];
        a.extend(attrs.iter().filter(|(k, _)| keep(k)).cloned());
        a.push(("stroke-width", num(weight)));
        SvgShape { style: style.iter().filter(|(k, _)| keep(k)).cloned().collect(), ..SvgShape::new("line", a) }
    };
    let mut lines = Vec::new();
    if w.top > 0.0 {
        lines.push(line(ol, ot + w.top / 2.0, FAR, ot + w.top / 2.0, w.top));
    }
    if w.right > 0.0 {
        lines.push(at("100%", "0", vec![line(or - w.right / 2.0, ot, or - w.right / 2.0, FAR, w.right)]));
    }
    if w.bottom > 0.0 {
        lines.push(at("100%", "100%", vec![line(or, ob - w.bottom / 2.0, -FAR, ob - w.bottom / 2.0, w.bottom)]));
    }
    if w.left > 0.0 {
        lines.push(at("0", "100%", vec![line(ol + w.left / 2.0, ob, ol + w.left / 2.0, -FAR, w.left)]));
    }
    // The outer edge: everything, less the half-planes past each side and the corners' outsides.
    let [tl, tr, br, bl] = outer.radii;
    let corner = |x: f64, y: f64, [rx, ry]: [f64; 2], dx: f64, dy: f64| {
        // From the corner along the top or bottom edge, round the arc, back along the side.
        let sweep = if dx * dy > 0.0 { 0 } else { 1 };
        let (ax, ay) = (num(rx), num(ry));
        let d = format!(
            "M{} {} L{} {} A{ax} {ay} 0 0 {sweep} {} {} Z",
            num(x),
            num(y),
            num(x + dx * rx),
            num(y),
            num(x),
            num(y + dy * ry)
        );
        SvgShape::new("path", vec![("d", d), ("fill", "#000".into())])
    };
    let mut cut = vec![
        far_rect("#fff"),
        rect(ol - FAR, -FAR, FAR, FAR * 3.0, "#000"),
        rect(-FAR, ot - FAR, FAR * 3.0, FAR, "#000"),
        at("100%", "0", vec![rect(or, -FAR, FAR, FAR * 3.0, "#000")]),
        at("0", "100%", vec![rect(-FAR, ob, FAR * 3.0, FAR, "#000")]),
    ];
    if tl[0] > 0.0 {
        cut.push(corner(ol, ot, tl, 1.0, 1.0));
    }
    if tr[0] > 0.0 {
        cut.push(at("100%", "0", vec![corner(or, ot, tr, -1.0, 1.0)]));
    }
    if br[0] > 0.0 {
        cut.push(at("100%", "100%", vec![corner(or, ob, br, -1.0, -1.0)]));
    }
    if bl[0] > 0.0 {
        cut.push(at("0", "100%", vec![corner(ol, ob, bl, 1.0, -1.0)]));
    }
    vec![
        SvgShape::new("defs", vec![]).with(vec![mask(id).with(cut)]),
        SvgShape::new("g", vec![("mask", format!("url(#{id})"))]).with(lines),
    ]
}
