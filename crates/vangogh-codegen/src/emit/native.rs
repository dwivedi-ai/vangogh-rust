//! What SwiftUI and Compose share: the strokes of boxes that a platform's own border can't draw
//! the way the canvas does (vangogh-render, the web's `overlay`), as outlines relative to the
//! box, so the drawing follows the box as it resizes.
//! - Weights per side: the ring between the stroke's outer and inner edges (vangogh-schema
//!   `stroke_ring`: CSS border corners, elliptical between unequal sides), or, dashed, each
//!   side's centre line with its own weight, kept inside the outer edge (`side_dash_lines`).
//! - One weight, dashed (or, for a platform without centred and outside borders, any one
//!   weight not inside): the box's outline, clockwise from the end of the top-left corner (an
//!   ellipse from its right end), stroked at twice the weight and kept inside or outside it, or
//!   centred on it; a rectangle's solid stroke is the ring.

use vangogh_schema::{Size, StrokeAlign, StrokeWeights};

use crate::ir::*;

/// A rounded rectangle in from a box's edges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Outline {
    /// Top, right, bottom, left: how far each edge is in from the box's (negative: out).
    pub insets: [f64; 4],
    /// Top-left, top-right, bottom-right, bottom-left: `[horizontal, vertical]` (both 0, or both
    /// positive).
    pub radii: [[f64; 2]; 4],
}

impl Outline {
    fn of(r: &vangogh_schema::RingRect, size: (f64, f64)) -> Outline {
        // `+ 0.0`: no -0 from a side of weight 0 halved.
        let insets = [r.y, size.0 - r.x - r.w, size.1 - r.y - r.h, r.x].map(|v| v + 0.0);
        Outline { insets, radii: r.radii }
    }
}

/// A point of a box: a fraction of its size plus an offset in px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Anchor {
    pub unit: [f64; 2],
    pub offset: [f64; 2],
}

/// One side's dashed line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SideLine {
    pub from: Anchor,
    pub to: Anchor,
    pub weight: f64,
}

/// The shape a uniform dashed stroke follows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Path {
    Oval,
    Rounded(Outline),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum BoxStroke {
    /// Weights per side, solid: everything inside `outer` and outside `inner` (`None`: the strokes
    /// fill the box).
    Ring { outer: Outline, inner: Option<Outline> },
    /// Weights per side, dashed.
    Sides { outer: Outline, lines: Vec<SideLine> },
    /// One weight: `path` stroked `width` wide (twice the weight unless centred), dashed as the
    /// stroke is, kept on the stroke's side of it.
    Traced { path: Path, width: f64, align: IrStrokeAlign },
}

/// How `n`'s stroke is drawn when the platform's own border can't (`None`: one solid weight, or
/// with `inside_only`, one solid weight inside). Vectors dash their own paths; text has no box
/// stroke.
pub(crate) fn box_stroke(n: &IrNode, inside_only: bool) -> Option<BoxStroke> {
    let s = n.style.stroke.as_ref()?;
    let plain = s.weights.is_none() && s.dashes.is_empty();
    if matches!(n.kind, IrKind::Text | IrKind::Vector) || (plain && (!inside_only || s.align == IrStrokeAlign::Inside))
    {
        return None;
    }
    let b = n.layout.bounds;
    let size = (b.width, b.height);
    let radius = n.style.corner_radius.as_ref().map_or(0.0, |r| r.value());
    let uniform =
        IrSides { top: s.weight.value(), right: s.weight.value(), bottom: s.weight.value(), left: s.weight.value() };
    let w = match &s.weights {
        // A rectangle's solid stroke is its ring.
        None if plain && n.shape != IrShape::Ellipse => &uniform,
        Some(w) => w,
        None => {
            let r = radius.max(0.0).min(b.width / 2.0).min(b.height / 2.0);
            let path = if n.shape == IrShape::Ellipse {
                Path::Oval
            } else {
                Path::Rounded(Outline { insets: [0.0; 4], radii: [[r, r]; 4] })
            };
            let k = if s.align == IrStrokeAlign::Center { 1.0 } else { 2.0 };
            return Some(BoxStroke::Traced { path, width: s.weight.value() * k, align: s.align });
        }
    };
    let align = match s.align {
        IrStrokeAlign::Inside => StrokeAlign::Inside,
        IrStrokeAlign::Center => StrokeAlign::Center,
        IrStrokeAlign::Outside => StrokeAlign::Outside,
    };
    let weights = StrokeWeights { top: w.top, right: w.right, bottom: w.bottom, left: w.left };
    let (o, i) = vangogh_schema::stroke_ring(Size::new(b.width, b.height), radius, weights, align);
    let outer = Outline::of(&o, size);
    if s.dashes.is_empty() {
        return Some(BoxStroke::Ring { outer, inner: i.map(|i| Outline::of(&i, size)) });
    }
    Some(BoxStroke::Sides { outer, lines: side_lines(&outer, w) })
}

/// vangogh-schema `side_dash_lines` as anchors: each side's centre line across the outer edge,
/// clockwise, sides of weight 0 left out.
fn side_lines(outer: &Outline, w: &IrSides<f64>) -> Vec<SideLine> {
    let [t, r, b, l] = outer.insets;
    let at = |ux: f64, x: f64, uy: f64, y: f64| Anchor { unit: [ux, uy], offset: [x, y] };
    [
        SideLine { from: at(0.0, l, 0.0, t + w.top / 2.0), to: at(1.0, -r, 0.0, t + w.top / 2.0), weight: w.top },
        SideLine {
            from: at(1.0, -r - w.right / 2.0, 0.0, t),
            to: at(1.0, -r - w.right / 2.0, 1.0, -b),
            weight: w.right,
        },
        SideLine {
            from: at(1.0, -r, 1.0, -b - w.bottom / 2.0),
            to: at(0.0, l, 1.0, -b - w.bottom / 2.0),
            weight: w.bottom,
        },
        SideLine { from: at(0.0, l + w.left / 2.0, 1.0, -b), to: at(0.0, l + w.left / 2.0, 0.0, t), weight: w.left },
    ]
    .into_iter()
    .filter(|s| s.weight > 0.0)
    .collect()
}

/// The room strokes take in a strokes-in-layout auto layout (vangogh-layout `Stroke`), per side
/// (top, right, bottom, left): a frame's own stroke insets its content by its inside part
/// (`own`), a child's stroke pushes its neighbours by its outside part.
pub(crate) fn stroke_room(n: &IrNode, own: bool) -> [f64; 4] {
    let Some(s) = &n.style.stroke else { return [0.0; 4] };
    let w = s.weights.as_ref().map_or([s.weight.value(); 4], |w| [w.top, w.right, w.bottom, w.left]);
    let share = match (s.align, own) {
        (IrStrokeAlign::Center, _) => 0.5,
        (IrStrokeAlign::Inside, true) | (IrStrokeAlign::Outside, false) => 1.0,
        _ => 0.0,
    };
    w.map(|v| v * share)
}

/// How far past its box a layer draws (dp): its drop shadows and blur, the outside of its stroke
/// (a vector's miters and caps reach twice as far), and children out of a frame that doesn't clip.
/// A picture of the layer must reach that far to hold all of it.
pub(crate) fn reach(n: &IrNode) -> f64 {
    let b = n.layout.bounds;
    // A blur fades out within 3σ = 1.5 × its radius.
    let effects = n.style.effects.iter().map(|e| match e {
        IrEffect::DropShadow { x, y, blur, spread, .. } => 1.5 * blur + spread.max(0.0) + x.abs().max(y.abs()),
        IrEffect::LayerBlur { blur } => 1.5 * blur,
        _ => 0.0,
    });
    let stroke = n.style.stroke.as_ref().map_or(0.0, |s| {
        let w = s.weights.as_ref().map_or(s.weight.value(), |w| w.top.max(w.right).max(w.bottom).max(w.left));
        let out = match s.align {
            IrStrokeAlign::Inside => 0.0,
            IrStrokeAlign::Center => w / 2.0,
            IrStrokeAlign::Outside => w,
        };
        if n.kind == IrKind::Vector { 2.0 * out } else { out }
    });
    let children = n.children.iter().filter(|_| !n.style.clips_content).map(|c| {
        let cb = c.layout.bounds;
        let past = (-cb.x).max(-cb.y).max(cb.x + cb.width - b.width).max(cb.y + cb.height - b.height);
        past.max(0.0) + reach(c)
    });
    effects.chain([stroke]).chain(children).fold(0.0, f64::max).ceil()
}

/// The layer a mask draws: an outline mask is its own outline filled opaque black, whatever its
/// paint and without what it holds (vangogh-render `draw_mask`); alpha and luminance masks draw
/// as they are (luminance is the platform's to turn into opacity). Drawn over the layers it masks,
/// not laid out, it keeps the size it has: a mask that fills its auto layout would fill the layer
/// it masks, or nothing.
pub(crate) fn mask_drawing(m: &IrNode) -> IrNode {
    let mut d = m.clone();
    d.mask = None;
    d.layout.sizing = IrAxes::splat(IrSizing::Fixed);
    d.layout.min = IrAxes::splat(None);
    d.layout.max = IrAxes::splat(None);
    if m.mask == Some(IrMaskKind::Vector) {
        if d.kind == IrKind::Image {
            // Its outline is its box.
            d.kind = IrKind::Box;
            d.image = None;
        }
        d.style.fills = vec![IrPaint::Solid { color: StyleValue::raw(vangogh_schema::Color::BLACK) }];
        d.style.stroke = None;
        d.style.opacity = None;
        d.style.blend_mode = None;
        d.style.effects.clear();
        d.children.clear();
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(w: f64, h: f64, radius: f64, stroke: IrStroke) -> IrNode {
        let mut n = crate::emit::web::tests::node(
            IrKind::Box,
            IrRect { x: 0.0, y: 0.0, width: w, height: h },
            IrPosition::Absolute,
        );
        n.style.corner_radius = Some(StyleValue::raw(radius));
        n.style.stroke = Some(stroke);
        n
    }

    fn stroke(weights: Option<IrSides<f64>>, dashes: Vec<f64>, align: IrStrokeAlign) -> IrStroke {
        IrStroke {
            paints: vec![IrPaint::Solid { color: StyleValue::raw(vangogh_schema::Color::BLACK) }],
            weight: StyleValue::raw(2.0),
            align,
            dashes,
            join: IrStrokeJoin::Miter,
            cap: IrStrokeCap::None,
            weights,
        }
    }

    #[test]
    fn side_lines_are_the_canvas_lines() {
        let w = IrSides { top: 3.0, right: 0.0, bottom: 1.0, left: 2.0 };
        for align in [IrStrokeAlign::Inside, IrStrokeAlign::Center, IrStrokeAlign::Outside] {
            let n = node(140.0, 50.0, 10.0, stroke(Some(w.clone()), vec![5.0, 5.0], align));
            let Some(BoxStroke::Sides { outer, lines }) = box_stroke(&n, false) else { panic!("dashed sides") };
            let sa = match align {
                IrStrokeAlign::Inside => StrokeAlign::Inside,
                IrStrokeAlign::Center => StrokeAlign::Center,
                IrStrokeAlign::Outside => StrokeAlign::Outside,
            };
            let sw = StrokeWeights { top: 3.0, right: 0.0, bottom: 1.0, left: 2.0 };
            let (o, _) = vangogh_schema::stroke_ring(Size::new(140.0, 50.0), 10.0, sw, sa);
            assert_eq!(outer, Outline::of(&o, (140.0, 50.0)));
            let place = |a: Anchor| (a.unit[0] * 140.0 + a.offset[0], a.unit[1] * 50.0 + a.offset[1]);
            let ours: Vec<_> = lines.iter().map(|l| (place(l.from), place(l.to), l.weight)).collect();
            let canvas: Vec<_> =
                vangogh_schema::side_dash_lines(&o, &sw).iter().map(|(a, b, w)| ((a.x, a.y), (b.x, b.y), *w)).collect();
            assert_eq!(ours, canvas, "{align:?}");
        }
    }

    #[test]
    fn strokes_a_border_draws_are_left_to_the_platform() {
        let solid = node(100.0, 40.0, 8.0, stroke(None, vec![], IrStrokeAlign::Outside));
        assert_eq!(box_stroke(&solid, false), None);
        // Where the platform's border draws inside only, a rectangle's outside stroke is its ring.
        let Some(BoxStroke::Ring { outer, inner }) = box_stroke(&solid, true) else { panic!("a ring") };
        assert_eq!((outer.insets, outer.radii), ([-2.0; 4], [[10.0, 10.0]; 4]));
        assert_eq!(inner, Some(Outline { insets: [0.0; 4], radii: [[8.0, 8.0]; 4] }));
        let inside = node(100.0, 40.0, 8.0, stroke(None, vec![], IrStrokeAlign::Inside));
        assert_eq!(box_stroke(&inside, true), None);
        let dashed = node(100.0, 40.0, 30.0, stroke(None, vec![6.0, 3.0], IrStrokeAlign::Inside));
        let ring = Outline { insets: [0.0; 4], radii: [[20.0, 20.0]; 4] };
        assert_eq!(
            box_stroke(&dashed, false),
            Some(BoxStroke::Traced { path: Path::Rounded(ring), width: 4.0, align: IrStrokeAlign::Inside })
        );
        let w = IrSides { top: 0.0, right: 0.0, bottom: 3.0, left: 0.0 };
        let sides = node(100.0, 40.0, 0.0, stroke(Some(w), vec![], IrStrokeAlign::Inside));
        let Some(BoxStroke::Ring { outer, inner }) = box_stroke(&sides, false) else { panic!("a ring") };
        assert_eq!(outer.insets, [0.0; 4]);
        assert_eq!(inner.unwrap().insets, [0.0, 0.0, 3.0, 0.0]);
    }
}
