//! Vectors (P3.1): create from a vector network or SVG path data, replace a vector's geometry
//! (what vector edit mode and the pen tool commit), and flatten shapes into vectors (⌘E).
//!
//! A vector's network is stored with its bounds at (0, 0) and the layer sized to them; every
//! command here re-normalizes, moving the layer so nothing shifts on the canvas.

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_doc::Op;
use vangogh_geometry::path::{PathEl, PathError, parse_svg_path_located};
use vangogh_geometry::{Affine, Size, Vec2};
use vangogh_schema::{
    HandleMirror, Node, NodeId, NodeKind, StrokeAlign, StrokeStyle, VectorNetwork, VectorSegment, WindingRule,
};

pub fn register(r: &mut Registry) {
    r.register(
        "shape.createVector",
        "New vector",
        "Create a vector layer from SVG path data (`path`, e.g. \"M0 0 L24 12 L0 24 Z\") or a vector network, in the \
         parent's coordinates offset by (x, y). The layer is sized to the path. Without fill and stroke it gets a \
         1 px black stroke, like the pen tool.",
        create_vector,
    );
    r.register(
        "vector.setNetwork",
        "Edit vector",
        "Replace a vector's geometry with SVG path data (`path`) or a vector network, in the layer's own coordinates \
         (0,0 = its top-left at its current size). The layer moves and resizes to fit the new geometry. A rectangle, \
         ellipse, polygon or star becomes a vector (same id and style), as editing its points does in Figma.",
        set_network,
    );
    r.register(
        "node.flatten",
        "Flatten",
        "Turn shapes (rectangles, ellipses, polygons, stars, lines, vectors, and groups of them) into one vector layer. \
         One layer keeps its id and style; several merge into a new vector with the bottom layer's style.",
        flatten,
    );
    r.register(
        "node.setCornerSmoothing",
        "Corner smoothing",
        "Smooth the rounded corners of rectangles and frames (Figma's corner smoothing, the iOS squircle): \
         `smoothing` 0–1 (0 = circular corners, 0.6 = iOS, 1 = fully smoothed). It shows only with a corner radius.",
        set_corner_smoothing,
    );
    r.register(
        "ellipse.setArc",
        "Arc",
        "Make ellipses pies or rings (Figma's arc): `startingAngle` and `endingAngle` in degrees, clockwise from \
         3 o'clock (sweep = end − start, ±360), and `innerRadius` 0–1 (the hole's share of the radius; 0 = solid). \
         Omitted values stay; start 0, end 360 and no hole is the whole ellipse.",
        set_arc,
    );
    r.register(
        "node.outlineStroke",
        "Outline stroke",
        "Turn layers' strokes into vector shapes filled with the stroke paints (exact: alignment, joins, caps, \
         dashes, per-side weights, arrowheads). A layer without fills becomes that vector (same id); one with fills \
         becomes a group of the fill shape and the outlined stroke.",
        outline_stroke,
    );
}

/// Parse SVG path data into a network (closed subpaths become one region with `rule`).
pub(crate) fn network_from_d(d: &str, rule: WindingRule) -> Result<VectorNetwork, PathError> {
    let els = parse_svg_path_located(d)?;
    let net = VectorNetwork::from_path(&els, rule);
    if net.segments.is_empty() {
        return Err(PathError {
            message: "the path draws nothing (it needs at least one line or curve)".into(),
            bytes: 0..d.len(),
        });
    }
    Ok(net)
}

fn checked(net: VectorNetwork) -> Result<VectorNetwork, CommandError> {
    net.validate().map_err(|m| CommandError::invalid(format!("invalid vector network: {m}")))?;
    if net.segments.is_empty() {
        return Err(CommandError::invalid("a vector needs at least one segment (delete the layer instead)"));
    }
    Ok(net)
}

fn network_arg(
    path: Option<String>,
    network: Option<VectorNetwork>,
    rule: Option<WindingRule>,
) -> Result<VectorNetwork, CommandError> {
    match (path, network) {
        (Some(d), None) => {
            network_from_d(&d, rule.unwrap_or_default()).map_err(|e| CommandError::invalid(format!("path: {e}")))
        }
        (None, Some(mut n)) => {
            if let Some(r) = rule {
                n.regions.iter_mut().for_each(|g| g.winding_rule = r);
            }
            checked(n)
        }
        _ => Err(CommandError::invalid("give exactly one of `path` (SVG path data) or `network`")),
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateVector {
    /// Parent page, frame or group. Defaults to the first page.
    parent: Option<NodeId>,
    /// Layer name. Defaults to "Vector N".
    name: Option<String>,
    /// Offset added to the path's coordinates (parent space).
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    /// SVG path data (M, L, H, V, C, S, Q, T, A, Z; absolute or relative).
    path: Option<String>,
    /// A vector network instead of `path`.
    network: Option<VectorNetwork>,
    /// How overlapping closed subpaths fill (default nonzero; "evenodd" punches holes).
    fill_rule: Option<WindingRule>,
    /// Fill color as hex. Omit it for no fill (the default).
    fill: Option<String>,
    /// Stroke color as hex. Omitted, a vector without a fill gets a black stroke; "none" for
    /// no stroke.
    stroke: Option<String>,
    /// Stroke weight in px (default 1).
    stroke_weight: Option<f64>,
}

fn create_vector(ctx: &mut CommandCtx, a: CreateVector) -> CommandResult {
    check_finite("x", a.x)?;
    check_finite("y", a.y)?;
    let parent = parent_for(ctx, a.parent, NodeKind::Vector)?;
    let net = network_arg(a.path, a.network, a.fill_rule)?;
    let (net, b) = net.normalized();
    let id = ctx.ids.next_id();
    let mut n = Node::new(
        id,
        NodeKind::Vector,
        Some(parent),
        ctx.doc.index_for_append(parent),
        a.name.unwrap_or_else(|| unique_name(ctx.doc, parent, "Vector")),
    );
    n.transform = Affine::translate(a.x + b.x, a.y + b.y);
    n.size = Size::new(b.w, b.h);
    n.vector = Some(net);
    // "none" (and "", the old form) mean none.
    n.fills = match a.fill.as_deref() {
        None | Some("" | "none") => vec![],
        Some(hex) => vec![solid(hex)?],
    };
    let stroke = match a.stroke.as_deref() {
        Some("" | "none") => None,
        Some(hex) => Some(solid(hex)?),
        None if n.fills.is_empty() => Some(default_stroke()),
        None => None,
    };
    if let Some(paint) = stroke {
        let w = a.stroke_weight.unwrap_or(1.0);
        if !(w.is_finite() && w > 0.0) {
            return Err(CommandError::invalid("strokeWeight must be greater than 0"));
        }
        n.strokes = vec![paint];
        n.stroke_weight = w;
    }
    Ok(CommandOutput::layer(ctx.doc, n))
}

/// Ops that give vector `n` the network `net` (in its local coordinates at its current size).
pub(crate) fn set_network_ops(n: &Node, net: VectorNetwork) -> Vec<Op> {
    let (net, b) = net.normalized();
    let mut ops = vec![];
    if n.vector.as_ref() != Some(&net) {
        ops.push(Op::set(n.id, "vector", &net));
    }
    let size = Size::new(b.w, b.h);
    if (size.w - n.size.w).abs() > 1e-9 || (size.h - n.size.h).abs() > 1e-9 {
        ops.push(Op::set(n.id, "size", size));
    }
    let t = n.transform.mul(&Affine::translate(b.x, b.y));
    if !t.approx_eq(&n.transform, 1e-9) {
        ops.push(Op::set(n.id, "transform", t));
    }
    ops
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetNetwork {
    id: NodeId,
    /// SVG path data in the layer's own coordinates.
    path: Option<String>,
    /// A vector network in the layer's own coordinates, instead of `path`.
    network: Option<VectorNetwork>,
    /// With `path`: how overlapping closed subpaths fill (default nonzero).
    fill_rule: Option<WindingRule>,
}

fn set_network(ctx: &mut CommandCtx, a: SetNetwork) -> CommandResult {
    let n = scene_node(ctx.doc, a.id)?;
    let net = network_arg(a.path, a.network, a.fill_rule)?;
    if matches!(n.kind, NodeKind::Rectangle | NodeKind::Ellipse | NodeKind::Polygon | NodeKind::Star) {
        // Editing a shape's points makes it a vector in place (one step; undo brings the shape back).
        let v = vector_like(n, n.id, net, n.transform);
        return Ok(CommandOutput::ops(vec![Op::Delete { id: n.id }, Op::create(v)]));
    }
    if n.kind != NodeKind::Vector {
        return Err(CommandError::invalid(format!("{} is a {:?}, not a vector (flatten it first)", a.id, n.kind)));
    }
    let ops = set_network_ops(n, net);
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "the vector already has that geometry"));
    }
    Ok(CommandOutput::ops(ops))
}

/// Magic number for quarter circles as cubics.
const KAPPA: f64 = 0.552_284_749_830_793_4;

/// The geometry of a shape as a network in its local coordinates (`None` for kinds that can't
/// be flattened here: text, frames, groups).
pub(crate) fn shape_network(doc: &vangogh_doc::Doc, n: &Node) -> Option<VectorNetwork> {
    let (w, h) = (n.size.w, n.size.h);
    let p = Vec2::new;
    let els: Vec<PathEl> = match n.kind {
        NodeKind::Rectangle => {
            let s = n.corner_smoothing.unwrap_or(0.0);
            if let Some(els) = vangogh_schema::smooth_rect_path(n.size, n.corner_radius, s) {
                els
            } else {
                // Four corners; a radius stays on them as Figma's per-point radius (still editable).
                let mut net = VectorNetwork::from_path(
                    &[
                        PathEl::MoveTo(p(0.0, 0.0)),
                        PathEl::LineTo(p(w, 0.0)),
                        PathEl::LineTo(p(w, h)),
                        PathEl::LineTo(p(0.0, h)),
                        PathEl::Close,
                    ],
                    WindingRule::Nonzero,
                );
                let r = n.corner_radius.clamp(0.0, w.min(h) / 2.0);
                if r > 0.0 {
                    net.vertices.iter_mut().for_each(|v| v.corner_radius = Some(r));
                }
                return Some(net);
            }
        }
        NodeKind::Ellipse if n.arc.is_some_and(|a| !a.is_full()) => {
            vangogh_schema::ellipse_arc_path(n.size, n.arc.as_ref().expect("checked"))?
        }
        NodeKind::Ellipse => {
            let (rx, ry) = (w / 2.0, h / 2.0);
            let (kx, ky) = (rx * KAPPA, ry * KAPPA);
            vec![
                PathEl::MoveTo(p(rx, 0.0)),
                PathEl::CubicTo(p(rx + kx, 0.0), p(w, ry - ky), p(w, ry)),
                PathEl::CubicTo(p(w, ry + ky), p(rx + kx, h), p(rx, h)),
                PathEl::CubicTo(p(rx - kx, h), p(0.0, ry + ky), p(0.0, ry)),
                PathEl::CubicTo(p(0.0, ry - ky), p(rx - kx, 0.0), p(rx, 0.0)),
                PathEl::Close,
            ]
        }
        NodeKind::Polygon | NodeKind::Star => {
            let pts = vangogh_schema::polygon_points(n.kind, n.polygon, n.size);
            let mut els = vec![PathEl::MoveTo(pts[0])];
            els.extend(pts[1..].iter().map(|q| PathEl::LineTo(*q)));
            els.push(PathEl::Close);
            els
        }
        NodeKind::Line => vec![PathEl::MoveTo(p(0.0, 0.0)), PathEl::LineTo(p(w, 0.0))],
        NodeKind::Vector => return n.vector.as_ref().map(|v| v.drawn(n.size)),
        NodeKind::BooleanOp => {
            // The live result, computed exactly with path ops (curves stay curves).
            let (els, evenodd) = vangogh_render::booleans::path_els(&vangogh_render::booleans::outline(doc, n.id)?);
            let rule = if evenodd { WindingRule::Evenodd } else { WindingRule::Nonzero };
            return Some(VectorNetwork::from_path(&els, rule));
        }
        _ => return None,
    };
    let mut net = VectorNetwork::from_path(&els, WindingRule::Nonzero);
    if n.kind == NodeKind::Ellipse {
        net.vertices.iter_mut().for_each(|v| v.mirror = Some(HandleMirror::AngleAndLength));
    }
    Some(net)
}

/// Append `src` to `dst`, renumbering its vertices and segments.
fn append(dst: &mut VectorNetwork, src: VectorNetwork) {
    let (vo, so) = (dst.vertices.len() as u32, dst.segments.len() as u32);
    dst.vertices.extend(src.vertices);
    dst.segments.extend(src.segments.into_iter().map(|s| VectorSegment { start: s.start + vo, end: s.end + vo, ..s }));
    dst.regions.extend(src.regions.into_iter().map(|mut r| {
        r.loops.iter_mut().for_each(|l| l.iter_mut().for_each(|i| *i += so));
        r
    }));
}

/// Shapes inside `id` (itself if it is one), bottom to top; groups are opened.
fn leaves(ctx: &CommandCtx, id: NodeId, out: &mut Vec<NodeId>) -> Result<(), CommandError> {
    let n = node(ctx.doc, id)?;
    match n.kind {
        NodeKind::Group => {
            for c in ctx.doc.children(id) {
                leaves(ctx, *c, out)?;
            }
            Ok(())
        }
        NodeKind::Rectangle
        | NodeKind::Ellipse
        | NodeKind::Polygon
        | NodeKind::Star
        | NodeKind::Line
        | NodeKind::Vector
        | NodeKind::BooleanOp => {
            out.push(id);
            Ok(())
        }
        k => Err(CommandError::invalid(format!(
            "“{}” is a {k:?}; only shapes, lines, vectors and groups of them can be flattened",
            n.name
        ))),
    }
}

/// Closed shapes stroke inside by default but vectors stroke centered: keep the look.
fn kept_stroke_style(n: &Node) -> Option<StrokeStyle> {
    let closed = matches!(
        n.kind,
        NodeKind::Rectangle | NodeKind::Ellipse | NodeKind::Polygon | NodeKind::Star | NodeKind::BooleanOp
    );
    match &n.stroke_style {
        Some(s) if s.align.is_some() || !closed => Some(s.clone()),
        Some(s) => Some(StrokeStyle { align: Some(StrokeAlign::Inside), ..s.clone() }),
        None if closed && !n.strokes.is_empty() => {
            Some(StrokeStyle { align: Some(StrokeAlign::Inside), ..Default::default() })
        }
        None => None,
    }
}

/// A vector made from `style` (its paints and effects) with `net` placed by `transform`.
fn vector_like(style: &Node, id: NodeId, net: VectorNetwork, transform: Affine) -> Node {
    let (net, b) = net.normalized();
    let mut v = style.clone();
    v.id = id;
    v.kind = NodeKind::Vector;
    v.detached_from = None;
    v.transform = transform.mul(&Affine::translate(b.x, b.y));
    v.size = Size::new(b.w, b.h);
    v.stroke_style = kept_stroke_style(style);
    v.vector = Some(net);
    v.polygon = None;
    v.line = None;
    v.corner_radius = 0.0;
    v.corner_smoothing = None;
    v.arc = None;
    v.screen = None;
    v.boolean = None;
    v.clips_content = false;
    v
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Flatten {
    ids: Vec<NodeId>,
}

fn flatten(ctx: &mut CommandCtx, a: Flatten) -> CommandResult {
    let ids = paint_selection(ctx.doc, &a.ids)?;
    let mut shapes = vec![];
    for id in &ids {
        leaves(ctx, *id, &mut shapes)?;
    }
    if shapes.is_empty() {
        return Err(CommandError::invalid("nothing to flatten (the groups are empty)"));
    }
    // One shape (not inside a group): convert it in place, keeping its id and transform.
    if ids.len() == 1 && shapes == ids {
        let n = node(ctx.doc, ids[0])?;
        if n.kind == NodeKind::Vector {
            return Err(CommandError::new("no_op", "that layer is already a vector"));
        }
        let net = shape_network(ctx.doc, n).ok_or_else(|| CommandError::invalid("that boolean group is empty"))?;
        let v = vector_like(n, n.id, net, n.transform);
        return Ok(CommandOutput::ops(vec![Op::Delete { id: n.id }, Op::create(v)]).select(vec![n.id]));
    }
    // Several: bake each shape into the top layer's parent space and merge.
    let top = node(ctx.doc, *ids.last().expect("non-empty"))?;
    let parent = top.parent.expect("scene nodes have parents");
    let to_parent = ctx.doc.world_transform(parent).invert().unwrap_or(Affine::IDENTITY);
    let mut net = VectorNetwork::default();
    for id in &shapes {
        let n = node(ctx.doc, *id)?;
        let m = to_parent.mul(&ctx.doc.world_transform(*id));
        if let Some(part) = shape_network(ctx.doc, n) {
            append(&mut net, part.transformed(&m));
        }
    }
    let style = node(ctx.doc, shapes[0])?;
    let id = ctx.ids.next_id();
    let mut v = vector_like(style, id, net, Affine::IDENTITY);
    v.parent = Some(parent);
    v.index = top.index.clone();
    v.name = unique_name(ctx.doc, parent, "Vector");
    let mut ops: Vec<Op> = ids.iter().map(|id| Op::Delete { id: *id }).collect();
    ops.push(Op::create(v));
    Ok(CommandOutput::ops(ops).select(vec![id]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetCornerSmoothing {
    ids: Vec<NodeId>,
    /// 0–1 (0.6 = iOS).
    smoothing: f64,
}

fn set_corner_smoothing(ctx: &mut CommandCtx, a: SetCornerSmoothing) -> CommandResult {
    require_ids(&a.ids)?;
    if !(a.smoothing.is_finite() && (0.0..=1.0).contains(&a.smoothing)) {
        return Err(CommandError::invalid("smoothing is between 0 and 1 (0.6 = iOS)"));
    }
    let value = (a.smoothing > 0.0).then_some(a.smoothing);
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        if !n.kind.is_rect_like() {
            return Err(CommandError::invalid(format!(
                "“{}” is a {:?}; corner smoothing is for rectangles and frames",
                n.name, n.kind
            )));
        }
        if n.corner_smoothing != value {
            ops.push(Op::set(*id, "cornerSmoothing", value));
        }
    }
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "the corners already have that smoothing"));
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetArc {
    ids: Vec<NodeId>,
    /// Where the arc starts, degrees clockwise from 3 o'clock.
    starting_angle: Option<f64>,
    /// Where it ends, degrees (end − start = the sweep, at most ±360).
    ending_angle: Option<f64>,
    /// The hole's share of the radius, 0 (solid) to below 1.
    inner_radius: Option<f64>,
}

fn set_arc(ctx: &mut CommandCtx, a: SetArc) -> CommandResult {
    require_ids(&a.ids)?;
    for (name, v) in [("startingAngle", a.starting_angle), ("endingAngle", a.ending_angle)] {
        if v.is_some_and(|v| !(v.is_finite() && v.abs() <= 3600.0)) {
            return Err(CommandError::invalid(format!("{name} is in degrees")));
        }
    }
    if a.inner_radius.is_some_and(|r| !(r.is_finite() && (0.0..1.0).contains(&r))) {
        return Err(CommandError::invalid("innerRadius is at least 0 and below 1"));
    }
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        if n.kind != NodeKind::Ellipse {
            return Err(CommandError::invalid(format!("“{}” is a {:?}; arcs are for ellipses", n.name, n.kind)));
        }
        let cur = n.arc.unwrap_or(vangogh_schema::ArcData {
            starting_angle: 0.0,
            ending_angle: std::f64::consts::TAU,
            inner_radius: 0.0,
        });
        let start = a.starting_angle.map_or(cur.starting_angle, f64::to_radians);
        let mut end = a.ending_angle.map_or(cur.ending_angle, f64::to_radians);
        // The sweep is at most one turn either way.
        let tau = std::f64::consts::TAU;
        end = start + (end - start).clamp(-tau, tau);
        let next = vangogh_schema::ArcData {
            starting_angle: start,
            ending_angle: end,
            inner_radius: a.inner_radius.unwrap_or(cur.inner_radius),
        };
        // The whole ellipse needs no arc (a full sweep from any start draws the same).
        let value = (!next.is_full()).then_some(next);
        if n.arc != value {
            ops.push(Op::set(*id, "arc", value));
        }
    }
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "the ellipses already have that arc"));
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct OutlineStroke {
    ids: Vec<NodeId>,
}

fn outline_stroke(ctx: &mut CommandCtx, a: OutlineStroke) -> CommandResult {
    let ids = top_level(ctx.doc, &a.ids)?;
    let mut ops = vec![];
    let mut select = vec![];
    for id in &ids {
        let n = node(ctx.doc, *id)?;
        if matches!(n.kind, NodeKind::Text | NodeKind::Group) || n.kind.is_frame_like() {
            return Err(CommandError::invalid(format!(
                "“{}” is a {:?}: only shapes, lines and vectors have outlinable strokes",
                n.name, n.kind
            )));
        }
        let paints: Vec<_> = n.strokes.iter().filter(|p| p.visible()).cloned().collect();
        let area = (!paints.is_empty()).then(|| vangogh_render::stroke_area(ctx.doc, n)).flatten();
        let Some(area) = area else {
            return Err(CommandError::new("no_match", format!("“{}” has no visible stroke", n.name)));
        };
        let (els, evenodd) = vangogh_render::booleans::path_els(&area);
        let net = VectorNetwork::from_path(&els, if evenodd { WindingRule::Evenodd } else { WindingRule::Nonzero });
        if net.segments.is_empty() {
            return Err(CommandError::new("no_match", format!("“{}”'s stroke covers nothing", n.name)));
        }
        let has_fill = n.fills.iter().any(|p| p.visible());
        let vid = if has_fill { ctx.ids.next_id() } else { *id };
        let mut v = vector_like(n, vid, net, n.transform);
        v.fills = paints;
        v.strokes = vec![];
        v.stroke_weight = 0.0;
        v.stroke_style = None;
        v.mask = None;
        if !has_fill {
            ops.push(Op::Delete { id: *id });
            ops.push(Op::create(v));
            select.push(*id);
            continue;
        }
        // Fill and stroke: a group of the shape (without its stroke) and the outlined stroke above it.
        let parent = n.parent.expect("scene nodes have parents");
        let bounds = parent_space_bounds(n).union(&parent_space_bounds(&v));
        let gid = ctx.ids.next_id();
        let mut g = Node::new(gid, NodeKind::Group, Some(parent), n.index.clone(), n.name.clone());
        g.transform = Affine::translate(bounds.x, bounds.y);
        g.size = Size::new(bounds.w, bounds.h);
        let to_group = Affine::translate(-bounds.x, -bounds.y);
        let [i0, i1]: [vangogh_schema::FractionalIndex; 2] =
            vangogh_schema::FractionalIndex::n_between(None, None, 2).try_into().expect("two indexes");
        v.parent = Some(gid);
        v.index = i1;
        v.transform = to_group.mul(&v.transform);
        v.name = format!("{} stroke", n.name);
        ops.push(Op::create(g));
        ops.push(Op::Move { id: *id, parent: gid, index: i0 });
        ops.push(Op::set(*id, "transform", to_group.mul(&n.transform)));
        ops.push(Op::set(*id, "strokes", Vec::<vangogh_schema::Paint>::new()));
        ops.push(Op::create(v));
        select.push(gid);
    }
    Ok(CommandOutput::ops(ops).select(select))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_rect_network_has_curved_corners_and_one_region() {
        let mut n = Node::new(
            NodeId::new(1, 1),
            NodeKind::Rectangle,
            Some(NodeId::new(0, 1)),
            vangogh_schema::FractionalIndex::first(),
            "R",
        );
        n.size = Size::new(100.0, 50.0);
        n.corner_radius = 10.0;
        let doc = vangogh_doc::Doc::new_with_page("P");
        let net = shape_network(&doc, &n).unwrap();
        // Four corners keeping the radius as per-point radii; drawn, they are 4 arcs.
        assert_eq!(net.vertices.len(), 4);
        assert!(net.vertices.iter().all(|v| v.corner_radius == Some(10.0)));
        assert_eq!(net.regions.len(), 1);
        let drawn = net.rounded();
        assert_eq!((drawn.vertices.len(), drawn.segments.len()), (8, 8));
        assert_eq!(drawn.segments.iter().filter(|s| !s.is_straight()).count(), 4);
        let b = drawn.bounds().unwrap();
        assert!((b.w - 100.0).abs() < 1e-9 && (b.h - 50.0).abs() < 1e-9 && b.x.abs() < 1e-9, "{b:?}");
        // A pill: the radius is clamped to half the short side.
        n.corner_radius = 999.0;
        assert_eq!(shape_network(&doc, &n).unwrap().vertices[0].corner_radius, Some(25.0));
        // Smoothed corners are baked into curves.
        n.corner_radius = 10.0;
        n.corner_smoothing = Some(0.6);
        assert!(shape_network(&doc, &n).unwrap().vertices.len() > 8);
    }
}
