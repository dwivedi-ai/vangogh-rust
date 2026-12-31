//! Geometry derived from shape parameters, shared by commands (flatten) and renderers.

use crate::node::{LineCap, Node, NodeKind, PolygonData, STAR_INNER_RADIUS};
use vangogh_geometry::{Affine, Size, Vec2};

/// Corners of a polygon/star in local space (0,0)–size: first corner at the top, stretched so
/// the bounds fill the box (mirrors the web renderer's `polygonPoints`).
pub fn polygon_points(kind: NodeKind, data: Option<PolygonData>, size: Size) -> Vec<Vec2> {
    let star = kind == NodeKind::Star;
    let count = data.map_or(if star { 5 } else { 3 }, |d| d.point_count).clamp(3, crate::POLYGON_POINTS_MAX) as usize;
    let inner = data.and_then(|d| d.inner_radius).unwrap_or(STAR_INNER_RADIUS).clamp(0.01, 1.0);
    let steps = if star { count * 2 } else { count };
    let unit: Vec<Vec2> = (0..steps)
        .map(|i| {
            let a = -std::f64::consts::FRAC_PI_2 + i as f64 * std::f64::consts::TAU / steps as f64;
            let r = if star && i % 2 == 1 { inner } else { 1.0 };
            Vec2::new(a.cos() * r, a.sin() * r)
        })
        .collect();
    let b = vangogh_geometry::path::points_bounds(&unit).expect("at least 3 points");
    let sx = if b.w > 0.0 { b.w } else { 1.0 };
    let sy = if b.h > 0.0 { b.h } else { 1.0 };
    unit.iter().map(|p| Vec2::new((p.x - b.x) / sx * size.w, (p.y - b.y) / sy * size.h)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn triangles_fill_their_box_with_the_point_on_top() {
        let pts = polygon_points(NodeKind::Polygon, None, Size::new(100.0, 80.0));
        assert_eq!(pts.len(), 3);
        assert!((pts[0].x - 50.0).abs() < 1e-9 && pts[0].y.abs() < 1e-9);
        assert!((pts[1].y - 80.0).abs() < 1e-9 && (pts[2].y - 80.0).abs() < 1e-9, "base on the bottom edge");
        let star = polygon_points(
            NodeKind::Star,
            Some(PolygonData { point_count: 5, inner_radius: Some(0.5) }),
            Size::new(10.0, 10.0),
        );
        assert_eq!(star.len(), 10);
    }
}

use vangogh_geometry::path::PathEl;

/// A circular arc from `a0` to `a1` (radians, clockwise in y-down space) around `c` with radii
/// (`rx`, `ry`), as cubics of at most a quarter turn each (no move-to).
fn arc_els(c: Vec2, rx: f64, ry: f64, a0: f64, a1: f64, out: &mut Vec<PathEl>) {
    let n = ((a1 - a0).abs() / std::f64::consts::FRAC_PI_2 - 1e-9).ceil().max(1.0) as usize;
    let step = (a1 - a0) / n as f64;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let at = |a: f64, dx: f64, dy: f64| Vec2::new(c.x + rx * (a.cos() + dx), c.y + ry * (a.sin() + dy));
    for i in 0..n {
        let (s, e) = (a0 + step * i as f64, a0 + step * (i + 1) as f64);
        out.push(PathEl::CubicTo(at(s, -k * s.sin(), k * s.cos()), at(e, k * e.sin(), -k * e.cos()), at(e, 0.0, 0.0)));
    }
}

/// An ellipse with an arc (a pie wedge or a ring, Figma's arc handles) filling (0,0)–`size`, as
/// one closed path; `None` when the arc draws the whole ellipse. Mirrors `ellipsePath` in the web's
/// `doc/shapePaths.ts` (shared fixture `shape-paths.json`).
pub fn ellipse_arc_path(size: Size, arc: &crate::node::ArcData) -> Option<Vec<PathEl>> {
    if arc.is_full() {
        return None;
    }
    let c = Vec2::new(size.w / 2.0, size.h / 2.0);
    let (rx, ry) = (size.w / 2.0, size.h / 2.0);
    let ir = arc.inner_radius.clamp(0.0, 1.0);
    let tau = std::f64::consts::TAU;
    let sweep = (arc.ending_angle - arc.starting_angle).clamp(-tau, tau);
    let (a0, a1) = (arc.starting_angle, arc.starting_angle + sweep);
    let at = |a: f64, r: f64| Vec2::new(c.x + rx * r * a.cos(), c.y + ry * r * a.sin());
    let mut out = vec![PathEl::MoveTo(at(a0, 1.0))];
    arc_els(c, rx, ry, a0, a1, &mut out);
    if sweep.abs() >= tau - 1e-9 {
        // A full ring: the outer ellipse, and the hole drawn the other way round (nonzero leaves it empty).
        out.push(PathEl::Close);
        out.push(PathEl::MoveTo(at(a1, ir)));
        arc_els(c, rx * ir, ry * ir, a1, a0, &mut out);
    } else if ir > 0.0 {
        out.push(PathEl::LineTo(at(a1, ir)));
        arc_els(c, rx * ir, ry * ir, a1, a0, &mut out);
    } else {
        out.push(PathEl::LineTo(c));
    }
    out.push(PathEl::Close);
    Some(out)
}

/// A rectangle with smoothed corners (Figma's corner smoothing, the iOS "squircle") filling
/// (0,0)–`size`: each corner is a cubic, a circular arc and a cubic, spread over up to
/// (1 + smoothing) × radius of each side (the algorithm Figma described in "Desperately seeking
/// squircles"; a large radius gives up smoothing first). `None` without a radius or smoothing.
/// Mirrors `smoothRectPath` in the web's `doc/shapePaths.ts`.
pub fn smooth_rect_path(size: Size, radius: f64, smoothing: f64) -> Option<Vec<PathEl>> {
    let budget = size.w.min(size.h) / 2.0;
    let r = radius.min(budget).max(0.0);
    if r <= 0.0 || smoothing <= 0.0 {
        return None;
    }
    let s = smoothing.min(1.0).min(budget / r - 1.0).max(0.0);
    if s <= 1e-9 {
        // No room left to smooth: plain circular corners.
        return None;
    }
    let p = ((1.0 + s) * r).min(budget);
    let deg = |d: f64| d.to_radians();
    let arc_measure = 90.0 * (1.0 - s);
    let arc_len = deg(arc_measure / 2.0).sin() * r * std::f64::consts::SQRT_2;
    let alpha = (90.0 - arc_measure) / 2.0;
    let p34 = r * deg(alpha / 2.0).tan();
    let beta = 45.0 * s;
    let c = p34 * deg(beta).cos();
    let d = c * deg(beta).tan();
    let b = (p - arc_len - c - d) / 3.0;
    let a = 2.0 * b;
    // Corners clockwise from top-left: the corner point, the side arriving at it (e1) and leaving it (e2).
    let (w, h) = (size.w, size.h);
    let corners = [
        (Vec2::new(0.0, 0.0), Vec2::new(0.0, -1.0), Vec2::new(1.0, 0.0)),
        (Vec2::new(w, 0.0), Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0)),
        (Vec2::new(w, h), Vec2::new(0.0, 1.0), Vec2::new(-1.0, 0.0)),
        (Vec2::new(0.0, h), Vec2::new(-1.0, 0.0), Vec2::new(0.0, -1.0)),
    ];
    let mut out = vec![];
    for (i, (k, e1, e2)) in corners.into_iter().enumerate() {
        // (u, v) = k + u·e1 + v·e2: u < 0 before the corner, v > 0 after it.
        let pt = |u: f64, v: f64| Vec2::new(k.x + u * e1.x + v * e2.x, k.y + u * e1.y + v * e2.y);
        let start = pt(-p, 0.0);
        out.push(if i == 0 { PathEl::MoveTo(start) } else { PathEl::LineTo(start) });
        out.push(PathEl::CubicTo(pt(-p + a, 0.0), pt(-p + a + b, 0.0), pt(-p + a + b + c, d)));
        if arc_len > 1e-9 {
            // The arc lies on the circle of radius r in the corner, symmetric about its diagonal.
            let o = pt(-r, r);
            let (q0, q1) = (pt(-p + a + b + c, d), pt(-d, p - a - b - c));
            let ang = |q: Vec2| (q.y - o.y).atan2(q.x - o.x);
            let (s0, mut s1) = (ang(q0), ang(q1));
            // Clockwise in screen space: the short way round (less than a quarter turn).
            while s1 < s0 {
                s1 += std::f64::consts::TAU;
            }
            arc_els(o, r, r, s0, s1, &mut out);
        }
        out.push(PathEl::CubicTo(pt(0.0, p - a - b), pt(0.0, p - a), pt(0.0, p)));
    }
    out.push(PathEl::Close);
    Some(out)
}

/// A cap at an open end of a line or vector network.
#[derive(Debug, Clone, Copy)]
pub struct EndCap {
    /// Line start (0), line end (1), or the vertex in the network.
    pub vertex: usize,
    pub kind: LineCap,
    /// From the coordinates of [`cap_path`] to the layer's local space.
    pub transform: Affine,
}

impl Node {
    /// Placement is shared by painting and inspection. A vector's endpoint
    /// tangent can change when it is resized or a corner is rounded.
    pub fn end_caps(&self) -> Vec<EndCap> {
        let place = |(vertex, p, d, kind): (usize, Vec2, Vec2, LineCap)| EndCap {
            vertex,
            kind,
            transform: Affine { a: d.x, b: d.y, c: -d.y, d: d.x, e: p.x, f: p.y },
        };
        match self.kind {
            NodeKind::Line => {
                let c = self.line.unwrap_or_default();
                [
                    (0, Vec2::ZERO, Vec2::new(-1.0, 0.0), c.start_cap),
                    (1, Vec2::new(self.size.w, 0.0), Vec2::new(1.0, 0.0), c.end_cap),
                ]
                .into_iter()
                .filter(|e| e.3 != LineCap::None)
                .map(place)
                .collect()
            }
            NodeKind::Vector => self
                .vector
                .as_ref()
                .filter(|net| net.vertices.iter().any(|v| v.cap.unwrap_or_default() != LineCap::None))
                .map(|net| net.drawn(self.size).capped_vertices().map(place).collect())
                .unwrap_or_default(),
            _ => vec![],
        }
    }
}

/// An end cap (Figma's start/end point) for a stroke of `weight`, in a frame where the path ends
/// at the origin heading along +x: the cap's outline, and whether it is filled (an open line
/// arrow is stroked instead). `None` for no cap. Mirrors `capPath` in the web's `doc/shapePaths.ts`.
pub fn cap_path(cap: crate::node::LineCap, weight: f64) -> Option<(Vec<PathEl>, bool)> {
    use crate::node::LineCap::*;
    let s = (weight * 3.5).max(6.0);
    let h = s * 0.6;
    let half = weight.max(0.0) / 2.0;
    let p = Vec2::new;
    let poly = |pts: &[Vec2]| {
        let mut els = vec![PathEl::MoveTo(pts[0])];
        els.extend(pts[1..].iter().map(|q| PathEl::LineTo(*q)));
        els.push(PathEl::Close);
        els
    };
    let tri = h * 3f64.sqrt();
    Some(match cap {
        None => return Option::None,
        Arrow => (vec![PathEl::MoveTo(p(-s, -h)), PathEl::LineTo(p(0.0, 0.0)), PathEl::LineTo(p(-s, h))], false),
        TriangleArrow => (poly(&[p(0.0, -h), p(tri, 0.0), p(0.0, h)]), true),
        ReversedTriangle => (poly(&[p(tri, -h), p(tri, h), p(0.0, 0.0)]), true),
        CircleArrow => {
            let mut els = vec![PathEl::MoveTo(p(h, 0.0))];
            arc_els(p(0.0, 0.0), h, h, 0.0, std::f64::consts::TAU, &mut els);
            els.push(PathEl::Close);
            (els, true)
        }
        DiamondArrow => (poly(&[p(-h, 0.0), p(0.0, -h), p(h, 0.0), p(0.0, h)]), true),
        Round => {
            let mut els = vec![PathEl::MoveTo(p(0.0, -half))];
            arc_els(p(0.0, 0.0), half, half, -std::f64::consts::FRAC_PI_2, std::f64::consts::FRAC_PI_2, &mut els);
            els.push(PathEl::Close);
            (els, true)
        }
        Square => (poly(&[p(0.0, -half), p(half, -half), p(half, half), p(0.0, half)]), true),
    })
}

/// A rounded rectangle with a radius per corner (top-left, top-right, bottom-right, bottom-left),
/// each `[horizontal, vertical]` (both 0, or both positive).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RingRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub radii: [[f64; 2]; 4],
}

/// The area painted by per-side strokes of a `w`×`h` rectangle with corner `radius`: everything
/// inside `outer` and outside `inner` (`None` when the strokes fill the shape). Inside strokes
/// grow inward, outside ones outward, centered ones both ways by half. Corners follow CSS
/// borders: each way, the radius less the side the edge moves in by (more when it moves out),
/// so a corner between sides of different weights is elliptical, and a radius worn to 0 either
/// way leaves a square corner. Mirrors `strokeRing` in the web renderer.
pub fn stroke_ring(
    size: Size,
    radius: f64,
    w: crate::node::StrokeWeights,
    align: crate::node::StrokeAlign,
) -> (RingRect, Option<RingRect>) {
    use crate::node::StrokeAlign::*;
    let r = radius.max(0.0).min(size.w / 2.0).min(size.h / 2.0);
    let sides = [w.top, w.right, w.bottom, w.left];
    // Inward offsets (negative = outward) of the outer and inner edges.
    let (outer, inner): ([f64; 4], [f64; 4]) = match align {
        Inside => ([0.0; 4], sides),
        Outside => (sides.map(|v| -v), [0.0; 4]),
        Center => (sides.map(|v| -v / 2.0), sides.map(|v| v / 2.0)),
    };
    let rect = |o: [f64; 4]| {
        let [t, rt, b, l] = o;
        let (x, y) = (l, t);
        let (ww, hh) = (size.w - l - rt, size.h - t - b);
        // Corner k sits between a vertical side (its horizontal radius) and a horizontal one:
        // TL (left, top), TR (right, top), BR (right, bottom), BL (left, bottom).
        let corner = |side_x: f64, side_y: f64| {
            let rx = (r - side_x).max(0.0).min(ww.max(0.0) / 2.0);
            let ry = (r - side_y).max(0.0).min(hh.max(0.0) / 2.0);
            if r == 0.0 || rx == 0.0 || ry == 0.0 { [0.0, 0.0] } else { [rx, ry] }
        };
        let radii = [corner(l, t), corner(rt, t), corner(rt, b), corner(l, b)];
        RingRect { x, y, w: ww, h: hh, radii }
    };
    let o = rect(outer);
    let i = rect(inner);
    (o, (i.w > 0.0 && i.h > 0.0).then_some(i))
}

/// Dashed per-side strokes: each side's centre line inside the ring's `outer` rect (from
/// [`stroke_ring`]), across its full extent, with that side's weight — the renderer dashes each
/// and keeps the result inside the ring. Sides of weight 0 are left out. Order: top, right,
/// bottom, left. Mirrors `sideDashLines` in the web's `canvas/svg/shapes.ts`.
pub fn side_dash_lines(outer: &RingRect, w: &crate::node::StrokeWeights) -> Vec<(Vec2, Vec2, f64)> {
    let (x0, y0, x1, y1) = (outer.x, outer.y, outer.x + outer.w, outer.y + outer.h);
    [
        (Vec2::new(x0, y0 + w.top / 2.0), Vec2::new(x1, y0 + w.top / 2.0), w.top),
        (Vec2::new(x1 - w.right / 2.0, y0), Vec2::new(x1 - w.right / 2.0, y1), w.right),
        (Vec2::new(x1, y1 - w.bottom / 2.0), Vec2::new(x0, y1 - w.bottom / 2.0), w.bottom),
        (Vec2::new(x0 + w.left / 2.0, y1), Vec2::new(x0 + w.left / 2.0, y0), w.left),
    ]
    .into_iter()
    .filter(|l| l.2 > 0.0)
    .collect()
}

#[cfg(test)]
mod ring_tests {
    use super::*;
    use crate::node::{StrokeAlign, StrokeWeights};

    #[test]
    fn rings_follow_alignment_and_corners() {
        let w = StrokeWeights { top: 4.0, right: 0.0, bottom: 2.0, left: 0.0 };
        let (o, i) = stroke_ring(Size::new(100.0, 50.0), 10.0, w, StrokeAlign::Inside);
        assert_eq!((o.x, o.y, o.w, o.h, o.radii), (0.0, 0.0, 100.0, 50.0, [[10.0; 2]; 4]));
        let i = i.unwrap();
        assert_eq!((i.x, i.y, i.w, i.h), (0.0, 4.0, 100.0, 44.0));
        // A CSS border's inner edge: each way less its own side (no left or right side here).
        assert_eq!(i.radii, [[10.0, 6.0], [10.0, 6.0], [10.0, 8.0], [10.0, 8.0]]);
        let (o, i) = stroke_ring(Size::new(100.0, 50.0), 0.0, w, StrokeAlign::Outside);
        assert_eq!((o.x, o.y, o.w, o.h, o.radii), (0.0, -4.0, 100.0, 56.0, [[0.0; 2]; 4]));
        assert_eq!(i.unwrap().h, 50.0);
        let (o, i) = stroke_ring(Size::new(100.0, 50.0), 10.0, w, StrokeAlign::Center);
        assert_eq!((o.y, o.h, o.radii), (-2.0, 53.0, [[10.0, 12.0], [10.0, 12.0], [10.0, 11.0], [10.0, 11.0]]));
        assert_eq!(i.unwrap().radii, [[10.0, 8.0], [10.0, 8.0], [10.0, 9.0], [10.0, 9.0]]);
        // A side as thick as the radius wears the corner square.
        let left = StrokeWeights { top: 0.0, right: 0.0, bottom: 0.0, left: 10.0 };
        let (_, i) = stroke_ring(Size::new(100.0, 50.0), 10.0, left, StrokeAlign::Inside);
        assert_eq!(i.unwrap().radii, [[0.0; 2], [10.0, 10.0], [10.0, 10.0], [0.0; 2]]);
        // Strokes thicker than the shape fill it.
        let fat = StrokeWeights { top: 30.0, right: 0.0, bottom: 30.0, left: 0.0 };
        assert!(stroke_ring(Size::new(100.0, 50.0), 0.0, fat, StrokeAlign::Inside).1.is_none());
    }
}
