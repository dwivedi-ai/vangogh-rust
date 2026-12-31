//! Lines and arrows (Figma's Line `L` and Arrow `⇧L`): a line runs from its local origin to
//! (size.w, 0); the transform places and turns it, so its two end points are what people edit.

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_doc::Op;
use vangogh_geometry::{Affine, Size};
use vangogh_schema::{LineCap, LineData, Node, NodeId, NodeKind};

pub fn register(r: &mut Registry) {
    r.register(
        "shape.createLine",
        "New line",
        "Create a straight line (or an arrow, with endCap \"arrow\") from (x1, y1) to (x2, y2) in the parent's coordinates.",
        create_line,
    );
    r.register("line.setPoints", "Move line ends", "Move a line's two end points (parent coordinates).", set_points);
    r.register("line.setCaps", "Line ends", "Set arrowheads at a line's start and/or end.", set_caps);
}

/// Placement of a line between two parent-space points: (transform, length).
pub(crate) fn line_geometry(x1: f64, y1: f64, x2: f64, y2: f64) -> (Affine, f64) {
    let (dx, dy) = (x2 - x1, y2 - y1);
    let len = dx.hypot(dy);
    let angle = if len > 0.0 { dy.atan2(dx) } else { 0.0 };
    (Affine::translate(x1, y1).mul(&Affine::rotate(angle)), len)
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateLine {
    /// Parent page, frame or group. Defaults to the first page.
    parent: Option<NodeId>,
    /// Layer name. Defaults to "Line N" / "Arrow N".
    name: Option<String>,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    /// Line color as hex (default #000000).
    stroke: Option<String>,
    /// Line thickness in px (default 1).
    stroke_weight: Option<f64>,
    /// Look of the start (default none).
    #[serde(default)]
    start_cap: LineCap,
    /// Look of the end (default none; "arrow" makes an arrow).
    #[serde(default)]
    end_cap: LineCap,
}

fn create_line(ctx: &mut CommandCtx, a: CreateLine) -> CommandResult {
    for (k, v) in [("x1", a.x1), ("y1", a.y1), ("x2", a.x2), ("y2", a.y2)] {
        check_finite(k, v)?;
    }
    let parent = parent_for(ctx, a.parent, NodeKind::Line)?;
    let weight = a.stroke_weight.unwrap_or(1.0);
    if !(weight.is_finite() && weight > 0.0) {
        return Err(CommandError::invalid("strokeWeight must be greater than 0"));
    }
    let (transform, len) = line_geometry(a.x1, a.y1, a.x2, a.y2);
    let id = ctx.ids.next_id();
    let base = if a.end_cap == LineCap::Arrow || a.start_cap == LineCap::Arrow { "Arrow" } else { "Line" };
    let mut n = Node::new(
        id,
        NodeKind::Line,
        Some(parent),
        ctx.doc.index_for_append(parent),
        a.name.unwrap_or_else(|| unique_name(ctx.doc, parent, base)),
    );
    n.transform = transform;
    n.size = Size::new(len, 0.0);
    n.strokes = vec![match a.stroke.as_deref() {
        Some(hex) => solid(hex)?,
        None => default_stroke(),
    }];
    n.stroke_weight = weight;
    n.line = Some(LineData { start_cap: a.start_cap, end_cap: a.end_cap });
    Ok(CommandOutput::layer(ctx.doc, n))
}

fn line_node(ctx: &CommandCtx, id: NodeId) -> Result<Node, CommandError> {
    let n = scene_node(ctx.doc, id)?;
    if n.kind != NodeKind::Line {
        return Err(CommandError::invalid(format!("{id} is a {:?}, not a line", n.kind)));
    }
    Ok(n.clone())
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetPoints {
    id: NodeId,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

fn set_points(ctx: &mut CommandCtx, a: SetPoints) -> CommandResult {
    for (k, v) in [("x1", a.x1), ("y1", a.y1), ("x2", a.x2), ("y2", a.y2)] {
        check_finite(k, v)?;
    }
    let n = line_node(ctx, a.id)?;
    let (transform, len) = line_geometry(a.x1, a.y1, a.x2, a.y2);
    let mut ops = vec![];
    if !transform.approx_eq(&n.transform, 1e-9) {
        ops.push(Op::set(a.id, "transform", transform));
    }
    if (len - n.size.w).abs() > 1e-9 || n.size.h != 0.0 {
        ops.push(Op::set(a.id, "size", Size::new(len, 0.0)));
    }
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "the line already has those end points"));
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetCaps {
    ids: Vec<NodeId>,
    start_cap: Option<LineCap>,
    end_cap: Option<LineCap>,
}

fn set_caps(ctx: &mut CommandCtx, a: SetCaps) -> CommandResult {
    require_ids(&a.ids)?;
    let mut ops = vec![];
    for id in &a.ids {
        let n = line_node(ctx, *id)?;
        let cur = n.line.unwrap_or_default();
        let next =
            LineData { start_cap: a.start_cap.unwrap_or(cur.start_cap), end_cap: a.end_cap.unwrap_or(cur.end_cap) };
        if next != cur {
            ops.push(Op::set(*id, "line", next));
        }
    }
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "the line ends are already like that"));
    }
    Ok(CommandOutput::ops(ops))
}

/// The two end points of a line in its parent's coordinates.
#[cfg(test)]
pub fn endpoints(n: &Node) -> (vangogh_geometry::Vec2, vangogh_geometry::Vec2) {
    use vangogh_geometry::Vec2;
    (n.transform.apply(Vec2::new(0.0, 0.0)), n.transform.apply(Vec2::new(n.size.w, 0.0)))
}
