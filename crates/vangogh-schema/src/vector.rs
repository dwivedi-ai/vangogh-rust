//! Vector networks (Figma's model): vertices joined by segments with tangent handles, plus
//! regions (closed loops of segments with a winding rule) that receive fills.
//!
//! Unlike SVG paths, a vertex may join any number of segments (branches). Coordinates are the
//! vector layer's local pixels. Vector commands keep the network's bounds at (0, 0)–size; when a
//! layer is resized by anything else the network is drawn stretched to fill its box (see
//! [`VectorNetwork::fitted`]), like polygons and stars.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vangogh_geometry::path::{CubicBez, PathEl, path_bounds, points_bounds, to_svg_d};
use vangogh_geometry::{Affine, Rect, Size, Vec2};

pub const MAX_VECTOR_VERTICES: usize = 10_000;
pub const MAX_VECTOR_SEGMENTS: usize = 20_000;

/// How a vertex's two handles move together while you drag one (Figma's mirroring).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum HandleMirror {
    /// Independent handles (a corner).
    #[default]
    None,
    /// Opposite directions, own lengths.
    Angle,
    /// Opposite directions, same length (a smooth point).
    AngleAndLength,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VectorVertex {
    pub x: f64,
    pub y: f64,
    /// Handle mirroring for editing; `None` (omitted) = independent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub mirror: Option<HandleMirror>,
    /// Corner radius at this point (px; Figma's per-point radius in vector edit mode). Rounds a
    /// corner between two straight segments; `None` = sharp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub corner_radius: Option<f64>,
    /// What an open path's end looks like here (Figma's start/end point, e.g. an arrowhead);
    /// only drawn on points with one segment. `None` = the stroke's cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub cap: Option<crate::node::LineCap>,
}

impl VectorVertex {
    pub fn new(x: f64, y: f64) -> Self {
        VectorVertex { x, y, mirror: None, corner_radius: None, cap: None }
    }
    pub fn pos(&self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }
}

/// A curve between two vertices. Tangents are handle offsets from their vertex; both zero =
/// a straight line.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VectorSegment {
    pub start: u32,
    pub end: u32,
    #[serde(default)]
    pub tangent_start: Vec2,
    #[serde(default)]
    pub tangent_end: Vec2,
}

impl VectorSegment {
    pub fn line(start: u32, end: u32) -> Self {
        VectorSegment { start, end, tangent_start: Vec2::ZERO, tangent_end: Vec2::ZERO }
    }
    pub fn is_straight(&self) -> bool {
        self.tangent_start == Vec2::ZERO && self.tangent_end == Vec2::ZERO
    }
}

/// Which areas of overlapping loops are inside (SVG `fill-rule`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum WindingRule {
    #[default]
    Nonzero,
    Evenodd,
}

/// A filled area: one or more closed loops of segment indices (holes are loops too).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VectorRegion {
    #[serde(default)]
    pub winding_rule: WindingRule,
    pub loops: Vec<Vec<u32>>,
    /// The region's own paints (Figma's region fills; the paint bucket sets `[]` to unfill an
    /// area). `None` = the layer's fills.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fills: Option<Vec<crate::paint::Paint>>,
}

impl VectorRegion {
    pub fn new(winding_rule: WindingRule, loops: Vec<Vec<u32>>) -> Self {
        VectorRegion { winding_rule, loops, fills: None }
    }

    /// Whether the region paints nothing (the paint bucket emptied it).
    pub fn unfilled(&self) -> bool {
        self.fills.as_ref().is_some_and(|f| f.iter().all(|p| !p.visible()))
    }
}

/// Largest per-point corner radius (px).
pub const MAX_VERTEX_RADIUS: f64 = 100_000.0;

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VectorNetwork {
    pub vertices: Vec<VectorVertex>,
    pub segments: Vec<VectorSegment>,
    /// Filled areas. Without regions, fills cover each open or closed chain (implicitly closed).
    #[serde(default)]
    pub regions: Vec<VectorRegion>,
}

/// Close the current subpath; a final straight line back to the start is what `Z` draws anyway.
fn close_subpath(out: &mut Vec<PathEl>) {
    if matches!(out.last(), Some(PathEl::LineTo(_))) {
        out.pop();
    }
    out.push(PathEl::Close);
}

impl VectorNetwork {
    /// The segment as a cubic, oriented from its start vertex.
    pub fn cubic(&self, i: usize) -> CubicBez {
        let s = &self.segments[i];
        let a = self.vertices[s.start as usize].pos();
        let b = self.vertices[s.end as usize].pos();
        CubicBez::new(a, a + s.tangent_start, b + s.tangent_end, b)
    }

    /// Path element for traversing segment `i` away from vertex `from`.
    fn traverse(&self, i: usize, from: u32) -> (PathEl, u32) {
        let s = &self.segments[i];
        let (to, t_from, t_to) = if s.start == from {
            (s.end, s.tangent_start, s.tangent_end)
        } else {
            (s.start, s.tangent_end, s.tangent_start)
        };
        let a = self.vertices[from as usize].pos();
        let b = self.vertices[to as usize].pos();
        let el = if t_from == Vec2::ZERO && t_to == Vec2::ZERO {
            PathEl::LineTo(b)
        } else {
            PathEl::CubicTo(a + t_from, b + t_to, b)
        };
        (el, to)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.vertices.len() > MAX_VECTOR_VERTICES || self.segments.len() > MAX_VECTOR_SEGMENTS {
            return Err(format!(
                "a vector has at most {MAX_VECTOR_VERTICES} vertices and {MAX_VECTOR_SEGMENTS} segments"
            ));
        }
        if self.vertices.iter().any(|v| !(v.x.is_finite() && v.y.is_finite())) {
            return Err("vertex coordinates must be finite".into());
        }
        if self
            .vertices
            .iter()
            .any(|v| v.corner_radius.is_some_and(|r| !(r.is_finite() && (0.0..=MAX_VERTEX_RADIUS).contains(&r))))
        {
            return Err(format!("a point's corner radius is between 0 and {MAX_VERTEX_RADIUS} px"));
        }
        let n = self.vertices.len() as u32;
        for (i, s) in self.segments.iter().enumerate() {
            if s.start >= n || s.end >= n {
                return Err(format!("segment {i} refers to a vertex that does not exist"));
            }
            if s.start == s.end {
                return Err(format!("segment {i} starts and ends at the same vertex"));
            }
            if ![s.tangent_start, s.tangent_end].iter().all(|t| t.x.is_finite() && t.y.is_finite()) {
                return Err(format!("segment {i} has a non-finite tangent"));
            }
        }
        for (r, region) in self.regions.iter().enumerate() {
            if region.loops.is_empty() {
                return Err(format!("region {r} has no loops"));
            }
            for lp in &region.loops {
                self.loop_start(lp).ok_or_else(|| format!("region {r} has a loop that is not closed"))?;
            }
            if let Some(f) = &region.fills
                && (f.len() > crate::node::MAX_PAINTS || f.iter().any(|p| !p.is_valid()))
            {
                return Err(format!("region {r}: at most {} valid paints", crate::node::MAX_PAINTS));
            }
        }
        Ok(())
    }

    /// The vertex a closed loop of segments starts (and ends) at, or `None` if the segments
    /// don't form a closed chain.
    fn loop_start(&self, lp: &[u32]) -> Option<u32> {
        let seg = |i: u32| self.segments.get(i as usize);
        let s0 = seg(*lp.first()?)?;
        if lp.len() == 1 {
            return None;
        }
        let s1 = seg(lp[1])?;
        let start = if s0.end == s1.start || s0.end == s1.end { s0.start } else { s0.end };
        let mut cur = start;
        for &i in lp {
            let s = seg(i)?;
            cur = if s.start == cur {
                s.end
            } else if s.end == cur {
                s.start
            } else {
                return None;
            };
        }
        (cur == start).then_some(start)
    }

    /// Build a network from path elements: each subpath becomes a chain; closed subpaths share
    /// their first vertex and become loops of one region with `rule`.
    pub fn from_path(els: &[PathEl], rule: WindingRule) -> VectorNetwork {
        let mut net = VectorNetwork::default();
        let mut loops = vec![];
        let mut first: Option<u32> = None;
        let mut sub_segments: Vec<u32> = vec![];
        let close_eps = 1e-6;
        let finish_open = |net: &mut VectorNetwork, first: Option<u32>, segs: &[u32]| {
            // A lone move-to draws nothing.
            if let Some(f) = first
                && segs.is_empty()
                && f as usize == net.vertices.len() - 1
            {
                net.vertices.pop();
            }
        };
        for el in els {
            let last = net.vertices.len() as u32;
            match *el {
                PathEl::MoveTo(p) => {
                    finish_open(&mut net, first, &sub_segments);
                    net.vertices.push(VectorVertex::new(p.x, p.y));
                    first = Some(net.vertices.len() as u32 - 1);
                    sub_segments.clear();
                }
                PathEl::LineTo(p) | PathEl::CubicTo(_, _, p) => {
                    let Some(_) = first else { continue };
                    let prev = last - 1;
                    let a = net.vertices[prev as usize].pos();
                    let seg = match *el {
                        PathEl::CubicTo(c1, c2, _) => {
                            VectorSegment { start: prev, end: last, tangent_start: c1 - a, tangent_end: c2 - p }
                        }
                        _ => {
                            if (p.x - a.x).abs() < close_eps && (p.y - a.y).abs() < close_eps {
                                continue;
                            }
                            VectorSegment::line(prev, last)
                        }
                    };
                    net.vertices.push(VectorVertex::new(p.x, p.y));
                    net.segments.push(seg);
                    sub_segments.push(net.segments.len() as u32 - 1);
                }
                PathEl::Close => {
                    let Some(f) = first else { continue };
                    if sub_segments.is_empty() {
                        continue;
                    }
                    let lastv = last - 1;
                    let fp = net.vertices[f as usize].pos();
                    let lp = net.vertices[lastv as usize].pos();
                    let segs_here = sub_segments.len();
                    if lastv != f
                        && (fp.x - lp.x).abs() < close_eps
                        && (fp.y - lp.y).abs() < close_eps
                        && segs_here >= 2
                    {
                        // The path returned to its start: merge the end vertex into the first.
                        net.vertices.pop();
                        let s = net.segments.last_mut().expect("has segments");
                        s.end = f;
                    } else if lastv != f {
                        net.segments.push(VectorSegment::line(lastv, f));
                        sub_segments.push(net.segments.len() as u32 - 1);
                    }
                    if sub_segments.len() >= 2 {
                        loops.push(sub_segments.clone());
                    }
                    // A new subpath without M starts at the same point: SVG semantics.
                    net.vertices.push(VectorVertex::new(fp.x, fp.y));
                    first = Some(net.vertices.len() as u32 - 1);
                    sub_segments.clear();
                }
            }
        }
        finish_open(&mut net, first, &sub_segments);
        if !loops.is_empty() {
            net.regions.push(VectorRegion::new(rule, loops));
        }
        net
    }

    /// The strokes as path elements: chains between end points and junctions, then closed cycles.
    pub fn stroke_path(&self) -> Vec<PathEl> {
        let n = self.vertices.len();
        let mut adj: Vec<Vec<usize>> = vec![vec![]; n];
        for (i, s) in self.segments.iter().enumerate() {
            adj[s.start as usize].push(i);
            adj[s.end as usize].push(i);
        }
        let mut used = vec![false; self.segments.len()];
        let mut out = vec![];
        let walk = |from: u32, first_seg: usize, used: &mut Vec<bool>, out: &mut Vec<PathEl>| {
            out.push(PathEl::MoveTo(self.vertices[from as usize].pos()));
            let (mut cur, mut s) = (from, first_seg);
            loop {
                used[s] = true;
                let (el, to) = self.traverse(s, cur);
                out.push(el);
                cur = to;
                if adj[cur as usize].len() != 2 {
                    break;
                }
                match adj[cur as usize].iter().find(|&&k| !used[k]) {
                    Some(&k) => s = k,
                    None => {
                        if cur == from {
                            close_subpath(out);
                        }
                        break;
                    }
                }
            }
        };
        for (v, segs) in adj.iter().enumerate() {
            if segs.len() == 2 {
                continue;
            }
            for &s in segs {
                if !used[s] {
                    walk(v as u32, s, &mut used, &mut out);
                }
            }
        }
        for s in 0..self.segments.len() {
            if !used[s] {
                walk(self.segments[s].start, s, &mut used, &mut out);
            }
        }
        out
    }

    /// The fills: one path per region with its winding rule; without regions, every chain
    /// (implicitly closed) with the nonzero rule.
    pub fn fill_paths(&self) -> Vec<(WindingRule, Vec<PathEl>)> {
        if self.regions.is_empty() {
            let p = self.stroke_path();
            return if p.is_empty() { vec![] } else { vec![(WindingRule::Nonzero, p)] };
        }
        self.regions
            .iter()
            .map(|r| {
                let mut out = vec![];
                for lp in &r.loops {
                    let Some(start) = self.loop_start(lp) else { continue };
                    out.push(PathEl::MoveTo(self.vertices[start as usize].pos()));
                    let mut cur = start;
                    for &i in lp {
                        let (el, to) = self.traverse(i as usize, cur);
                        out.push(el);
                        cur = to;
                    }
                    close_subpath(&mut out);
                }
                (r.winding_rule, out)
            })
            .collect()
    }

    /// SVG path data of the strokes (and, for networks without regions, the fills).
    pub fn to_svg_d(&self) -> String {
        to_svg_d(&self.stroke_path())
    }

    /// Tight bounds of the drawn geometry (`None` for an empty network).
    pub fn bounds(&self) -> Option<Rect> {
        let pts: Vec<Vec2> = self.vertices.iter().map(VectorVertex::pos).collect();
        let mut b = points_bounds(&pts)?;
        for i in 0..self.segments.len() {
            if !self.segments[i].is_straight() {
                b = b.union(&self.cubic(i).bounds());
            }
        }
        Some(b)
    }

    /// The network with every point mapped by `t` (handles by its linear part).
    pub fn transformed(&self, t: &Affine) -> VectorNetwork {
        let lin = Affine { e: 0.0, f: 0.0, ..*t };
        VectorNetwork {
            vertices: self
                .vertices
                .iter()
                .map(|v| {
                    let p = t.apply(v.pos());
                    VectorVertex { x: p.x, y: p.y, ..*v }
                })
                .collect(),
            segments: self
                .segments
                .iter()
                .map(|s| VectorSegment {
                    tangent_start: lin.apply(s.tangent_start),
                    tangent_end: lin.apply(s.tangent_end),
                    ..*s
                })
                .collect(),
            regions: self.regions.clone(),
        }
    }

    /// The map that stretches the network's bounds onto (0, 0)–`size` (a flat axis keeps scale 1).
    pub fn fit_transform(&self, size: Size) -> Affine {
        let Some(b) = self.bounds() else { return Affine::IDENTITY };
        let sx = if b.w > 1e-9 { size.w / b.w } else { 1.0 };
        let sy = if b.h > 1e-9 { size.h / b.h } else { 1.0 };
        Affine { a: sx, b: 0.0, c: 0.0, d: sy, e: -b.x * sx, f: -b.y * sy }
    }

    /// The network as drawn in a layer of `size` (see the module docs).
    pub fn fitted(&self, size: Size) -> VectorNetwork {
        let t = self.fit_transform(size);
        if t.approx_eq(&Affine::IDENTITY, 1e-12) { self.clone() } else { self.transformed(&t) }
    }

    /// Shift the network so its bounds start at (0, 0). Returns it with its bounds (in the
    /// original coordinates) — the caller moves the layer by `bounds.x/y` and sizes it to `w/h`.
    pub fn normalized(&self) -> (VectorNetwork, Rect) {
        let b = self.bounds().unwrap_or_default();
        let net =
            if b.x == 0.0 && b.y == 0.0 { self.clone() } else { self.transformed(&Affine::translate(-b.x, -b.y)) };
        (net, b)
    }

    /// The network as drawn: [`fitted`](Self::fitted) to the layer's box, with its per-point corner
    /// radii applied ([`rounded`](Self::rounded)).
    pub fn drawn(&self, size: Size) -> VectorNetwork {
        self.fitted(size).rounded()
    }

    /// The network with each rounded corner made an arc (Figma's per-point radius): a point with
    /// a radius between exactly two straight segments moves back along the first and gains a twin
    /// along the second, joined by a circular arc (one cubic) tangent to both. The radius shrinks
    /// so a corner uses at most half of each segment (neighbours never overlap). Loops through the
    /// corner take the arc. Mirrored by `roundedNetwork` in the web's `doc/vector.ts`.
    pub fn rounded(&self) -> VectorNetwork {
        let scale = |v: Vec2, k: f64| Vec2::new(v.x * k, v.y * k);
        let mut adj: Vec<Vec<usize>> = vec![vec![]; self.vertices.len()];
        for (i, s) in self.segments.iter().enumerate() {
            adj[s.start as usize].push(i);
            adj[s.end as usize].push(i);
        }
        // Computed from the original points first, so neighbouring corners don't see each other's edits.
        let mut corners = vec![];
        for (v, vx) in self.vertices.iter().enumerate() {
            let Some(r) = vx.corner_radius.filter(|r| *r > 0.0) else { continue };
            let [s1, s2] = adj[v][..] else { continue };
            if !(self.segments[s1].is_straight() && self.segments[s2].is_straight()) {
                continue;
            }
            let other = |s: usize| {
                let g = &self.segments[s];
                self.vertices[if g.start as usize == v { g.end } else { g.start } as usize].pos()
            };
            let p = vx.pos();
            let (a, b) = (other(s1) - p, other(s2) - p);
            let (la, lb) = (a.x.hypot(a.y), b.x.hypot(b.y));
            if la < 1e-9 || lb < 1e-9 {
                continue;
            }
            let (da, db) = (scale(a, 1.0 / la), scale(b, 1.0 / lb));
            // The angle between the segments; the arc meets each at distance t from the point.
            let phi = (da.x * db.x + da.y * db.y).clamp(-1.0, 1.0).acos();
            if !(1e-6..std::f64::consts::PI - 1e-6).contains(&phi) {
                continue;
            }
            let half = (phi / 2.0).tan();
            let t = (r / half).min(la / 2.0).min(lb / 2.0);
            let k = 4.0 / 3.0 * ((std::f64::consts::PI - phi) / 4.0).tan() * t * half;
            corners.push((v, s1, s2, p + scale(da, t), p + scale(db, t), scale(da, -k), scale(db, -k)));
        }
        if corners.is_empty() {
            return self.clone();
        }
        let mut net = self.clone();
        for (v, s1, s2, p1, p2, t1, t2) in corners {
            let twin = net.vertices.len() as u32;
            net.vertices[v] = VectorVertex { x: p1.x, y: p1.y, corner_radius: None, ..net.vertices[v] };
            net.vertices.push(VectorVertex::new(p2.x, p2.y));
            let g = &mut net.segments[s2];
            if g.start as usize == v {
                g.start = twin;
            } else {
                g.end = twin;
            }
            let arc = net.segments.len() as u32;
            net.segments.push(VectorSegment { start: v as u32, end: twin, tangent_start: t1, tangent_end: t2 });
            // A loop through the corner uses its two segments one after the other: the arc goes between.
            let (s1, s2) = (s1 as u32, s2 as u32);
            for lp in net.regions.iter_mut().flat_map(|r| r.loops.iter_mut()) {
                let n = lp.len();
                if let Some(i) = (0..n).find(|&i| {
                    let (x, y) = (lp[i], lp[(i + 1) % n]);
                    (x == s1 && y == s2) || (x == s2 && y == s1)
                }) {
                    lp.insert(i + 1, arc);
                }
            }
        }
        net
    }

    /// The capped open ends (points on one segment with a `cap`): where each is, the unit
    /// direction the path leaves it in, and its cap. Mirrors `endCaps` in the web's `doc/vector.ts`.
    pub fn end_caps(&self) -> Vec<(Vec2, Vec2, crate::node::LineCap)> {
        self.capped_vertices().map(|(_, p, d, c)| (p, d, c)).collect()
    }

    /// Keep the original vertex index so an end can be identified after
    /// changing another cap. Rounded corners only append new vertices.
    pub(crate) fn capped_vertices(&self) -> impl Iterator<Item = (usize, Vec2, Vec2, crate::LineCap)> + '_ {
        let mut incident = vec![(0u32, 0usize); self.vertices.len()];
        for (i, segment) in self.segments.iter().enumerate() {
            for v in [segment.start, segment.end] {
                let (degree, last) = &mut incident[v as usize];
                *degree += 1;
                *last = i;
            }
        }
        self.vertices.iter().enumerate().filter_map(move |(v, vx)| {
            let cap = vx.cap.filter(|c| *c != crate::LineCap::None)?;
            let (1, i) = incident[v] else { return None };
            let s = &self.segments[i];
            let (handle, far, far_handle) = if s.start as usize == v {
                (s.tangent_start, s.end, s.tangent_end)
            } else {
                (s.tangent_end, s.start, s.tangent_start)
            };
            let p = vx.pos();
            // Out of the path: away from the handle, or from the far end's control point.
            let inward = if handle != Vec2::ZERO { handle } else { self.vertices[far as usize].pos() + far_handle - p };
            let len = inward.x.hypot(inward.y);
            if len < 1e-12 {
                return None;
            }
            Some((v, p, Vec2::new(-inward.x / len, -inward.y / len), cap))
        })
    }

    /// Bounds of the strokes path (same as [`bounds`](Self::bounds) for connected networks).
    pub fn path_bounds(&self) -> Option<Rect> {
        path_bounds(&self.stroke_path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_geometry::path::parse_svg_path;

    fn net(d: &str) -> VectorNetwork {
        VectorNetwork::from_path(&parse_svg_path(d).unwrap(), WindingRule::Nonzero)
    }

    #[test]
    fn closed_subpaths_share_their_first_vertex_and_make_a_region() {
        let n = net("M0 0 L10 0 L10 10 Z");
        assert_eq!(n.vertices.len(), 3);
        assert_eq!(n.segments.len(), 3);
        assert_eq!(n.segments[2], VectorSegment::line(2, 0));
        assert_eq!(n.regions, vec![VectorRegion::new(WindingRule::Nonzero, vec![vec![0, 1, 2]])]);
        n.validate().unwrap();
        // Returning to the start explicitly merges the end vertex instead of adding a segment.
        let m = net("M0 0 L10 0 L10 10 L0 0 Z");
        assert_eq!((m.vertices.len(), m.segments.len()), (3, 3));
        assert_eq!(m.segments[2].end, 0);
        assert_eq!(n.to_svg_d(), "M0 0 L10 0 L10 10 Z");
    }

    #[test]
    fn open_paths_have_no_regions_and_fill_their_chain() {
        let n = net("M0 0 C0 -10 20 -10 20 0");
        assert!(n.regions.is_empty());
        assert_eq!(n.to_svg_d(), "M0 0 C0 -10 20 -10 20 0");
        let fills = n.fill_paths();
        assert_eq!(fills.len(), 1);
        let b = n.bounds().unwrap();
        assert!((b.y + 7.5).abs() < 1e-9, "tight bounds, not the control points: {b:?}");
    }

    #[test]
    fn branches_stroke_as_separate_chains() {
        // A "T": vertex 1 joins three segments.
        let n = VectorNetwork {
            vertices: vec![
                VectorVertex::new(0.0, 0.0),
                VectorVertex::new(10.0, 0.0),
                VectorVertex::new(20.0, 0.0),
                VectorVertex::new(10.0, 10.0),
            ],
            segments: vec![VectorSegment::line(0, 1), VectorSegment::line(1, 2), VectorSegment::line(1, 3)],
            regions: vec![],
        };
        n.validate().unwrap();
        assert_eq!(n.to_svg_d(), "M0 0 L10 0 M10 0 L20 0 M10 0 L10 10");
    }

    #[test]
    fn regions_with_holes_keep_their_rule() {
        let n = VectorNetwork::from_path(
            &parse_svg_path("M0 0 H30 V30 H0 Z M10 10 H20 V20 H10 Z").unwrap(),
            WindingRule::Evenodd,
        );
        assert_eq!(n.regions.len(), 1);
        assert_eq!(n.regions[0].loops.len(), 2);
        let fills = n.fill_paths();
        assert_eq!(fills[0].0, WindingRule::Evenodd);
        assert_eq!(to_svg_d(&fills[0].1), "M0 0 L30 0 L30 30 L0 30 Z M10 10 L20 10 L20 20 L10 20 Z");
    }

    #[test]
    fn validation_catches_bad_indices_and_open_loops() {
        let mut n = net("M0 0 L10 0 L10 10 Z");
        n.segments[0].end = 9;
        assert!(n.validate().is_err());
        let mut n = net("M0 0 L10 0 L10 10 Z");
        n.regions[0].loops[0].pop();
        assert!(n.validate().unwrap_err().contains("not closed"));
        let mut n = net("M0 0 L10 0");
        n.segments[0].end = 0;
        assert!(n.validate().is_err());
        n.segments[0].end = 1;
        n.vertices[0].x = f64::NAN;
        assert!(n.validate().is_err());
    }

    #[test]
    fn fitted_stretches_to_the_box_and_normalized_moves_to_origin() {
        let n = net("M10 20 L30 20 L30 60");
        let (z, b) = n.normalized();
        assert_eq!((b.x, b.y, b.w, b.h), (10.0, 20.0, 20.0, 40.0));
        assert_eq!(z.vertices[0].pos(), Vec2::new(0.0, 0.0));
        let f = z.fitted(Size::new(40.0, 20.0));
        assert_eq!(f.vertices[2].pos(), Vec2::new(40.0, 20.0));
        // A horizontal line keeps its flat axis.
        let h = net("M0 0 L10 0").fitted(Size::new(20.0, 0.0));
        assert_eq!(h.vertices[1].pos(), Vec2::new(20.0, 0.0));
    }

    #[test]
    fn lone_moves_and_zero_length_lines_are_dropped() {
        let n = net("M5 5 M0 0 L0 0 L10 0 M3 3");
        assert_eq!(n.vertices.len(), 2);
        assert_eq!(n.segments.len(), 1);
    }

    #[test]
    fn json_shape() {
        let n = net("M0 0 L10 0");
        let v = serde_json::to_value(&n).unwrap();
        assert_eq!(v["segments"][0]["tangentStart"], serde_json::json!({"x": 0.0, "y": 0.0}));
        assert!(v["vertices"][0].get("mirror").is_none());
        let back: VectorNetwork = serde_json::from_value(serde_json::json!({
            "vertices": [{"x": 0, "y": 0}, {"x": 1, "y": 1, "mirror": "angleAndLength"}],
            "segments": [{"start": 0, "end": 1}]
        }))
        .unwrap();
        assert_eq!(back.vertices[1].mirror, Some(HandleMirror::AngleAndLength));
        assert!(back.segments[0].is_straight());
    }
}
