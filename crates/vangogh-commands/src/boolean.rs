//! Boolean groups (P3.2): union, subtract, intersect and exclude shapes, live (the children stay
//! editable). Like a group, the boolean takes the place of its topmost layer and fits around its
//! children; it draws with the bottom layer's look (Figma), which it copies on creation.

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_doc::Op;
use vangogh_geometry::{Affine, Rect, Size};
use vangogh_schema::{BooleanData, BooleanOperation, Node, NodeId, NodeKind};

pub fn register(r: &mut Registry) {
    r.register(
        "boolean.create",
        "Boolean group",
        "Combine shapes (rectangles, ellipses, polygons, stars, vectors, boolean groups) that share a parent into a live \
         boolean group: union, subtract (the bottom shape minus the others), intersect or exclude.",
        create,
    );
    r.register("boolean.setOp", "Boolean operation", "Change the operation of boolean groups.", set_op);
}

pub(crate) fn op_name(op: BooleanOperation) -> &'static str {
    match op {
        BooleanOperation::Union => "Union",
        BooleanOperation::Subtract => "Subtract",
        BooleanOperation::Intersect => "Intersect",
        BooleanOperation::Exclude => "Exclude",
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Create {
    /// The shapes to combine (at least two; they must share a parent).
    ids: Vec<NodeId>,
    op: BooleanOperation,
    /// Layer name (default: the operation's name, e.g. "Union 1").
    name: Option<String>,
}

fn create(ctx: &mut CommandCtx, a: Create) -> CommandResult {
    let ids = paint_selection(ctx.doc, &a.ids)?;
    if ids.len() < 2 {
        return Err(CommandError::invalid("select at least two shapes to combine"));
    }
    let parent = ctx.doc.get(ids[0]).unwrap().parent.unwrap();
    if ids.iter().any(|id| ctx.doc.get(*id).unwrap().parent != Some(parent)) {
        return Err(CommandError::invalid("the shapes must share the same parent"));
    }
    if !node(ctx.doc, parent)?.kind.accepts_child(NodeKind::BooleanOp) {
        return Err(CommandError::invalid("a boolean group can't go there"));
    }
    for id in &ids {
        let n = ctx.doc.get(*id).unwrap();
        if !NodeKind::BooleanOp.accepts_child(n.kind) {
            return Err(CommandError::invalid(format!(
                "“{}” is a {:?}; booleans combine rectangles, ellipses, polygons, stars, vectors and other booleans",
                n.name, n.kind
            )));
        }
    }
    // Subtract keeps the bottom shape, which also supplies the group's appearance.
    let bottom = ctx.doc.get(ids[0]).unwrap();
    let top = ctx.doc.get(*ids.last().unwrap()).unwrap();
    let bounds = Rect::union_all(ids.iter().map(|id| parent_space_bounds(ctx.doc.get(*id).unwrap()))).unwrap();
    let bid = ctx.ids.next_id();
    let mut b = Node::new(
        bid,
        NodeKind::BooleanOp,
        Some(parent),
        top.index.clone(),
        a.name.filter(|n| !n.trim().is_empty()).unwrap_or_else(|| unique_name(ctx.doc, parent, op_name(a.op))),
    );
    b.boolean = Some(BooleanData { op: a.op });
    b.transform = Affine::translate(bounds.x, bounds.y);
    b.size = Size::new(bounds.w, bounds.h);
    b.fills = bottom.fills.clone();
    b.strokes = bottom.strokes.clone();
    b.stroke_weight = bottom.stroke_weight;
    b.stroke_style = bottom.stroke_style.clone();
    b.effects = bottom.effects.clone();
    b.opacity = bottom.opacity;
    b.blend_mode = bottom.blend_mode;
    let mut ops = vec![];
    wrap_stack(ctx.doc, b, &ids, &mut ops);
    Ok(CommandOutput::ops(ops).select(vec![bid]).label(op_name(a.op)))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetOp {
    ids: Vec<NodeId>,
    op: BooleanOperation,
}

fn set_op(ctx: &mut CommandCtx, a: SetOp) -> CommandResult {
    require_ids(&a.ids)?;
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        if n.kind != NodeKind::BooleanOp {
            return Err(CommandError::invalid(format!("{id} is a {:?}, not a boolean group", n.kind)));
        }
        if n.boolean.map(|b| b.op) != Some(a.op) {
            ops.push(Op::set(*id, "boolean", BooleanData { op: a.op }));
        }
    }
    Ok(CommandOutput::ops(ops).label(op_name(a.op)))
}
