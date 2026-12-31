//! Masks (TODO P3.5, Figma's model): any layer can be a mask. A mask isn't drawn; it masks the
//! layers above it in its parent, up to the next mask — by its opacity (alpha), its outline
//! (vector) or its brightness (luminance). "Use as mask" on several layers groups them into a
//! "Mask group" with the bottom one as the mask.

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_doc::Op;
use vangogh_geometry::Affine;
use vangogh_schema::{MaskType, Node, NodeId, NodeKind};

pub fn register(r: &mut Registry) {
    r.register(
        "node.setMask",
        "Mask",
        "Turn layers into masks or back into plain layers. A mask isn't drawn: it shows the layers above it in its \
         parent (up to the next mask) only where the mask is — by its opacity (alpha), its shape outline (vector) or \
         its brightness (luminance).",
        set_mask,
    );
    r.register(
        "node.useAsMask",
        "Use as mask",
        "Mask layers with the bottom one: several layers (sharing a parent) are grouped into a \"Mask group\" whose \
         bottom layer becomes an alpha mask; a single layer toggles being a mask for the layers above it.",
        use_as_mask,
    );
}

fn parse_mask(v: &str) -> Result<Option<MaskType>, CommandError> {
    Ok(match v {
        "alpha" => Some(MaskType::Alpha),
        "vector" => Some(MaskType::Vector),
        "luminance" => Some(MaskType::Luminance),
        "none" => None,
        other => {
            return Err(CommandError::invalid(format!("mask is alpha, vector, luminance or none (not {other:?})")));
        }
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetMask {
    ids: Vec<NodeId>,
    /// alpha | vector | luminance | none.
    mask: String,
}

fn set_mask(ctx: &mut CommandCtx, a: SetMask) -> CommandResult {
    require_ids(&a.ids)?;
    let mask = parse_mask(&a.mask)?;
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        if n.mask != mask {
            ops.push(Op::set(*id, "mask", mask));
        }
    }
    let label = if mask.is_some() { "Use as mask" } else { "Remove mask" };
    Ok(CommandOutput::ops(ops).label(label))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UseAsMask {
    ids: Vec<NodeId>,
}

fn use_as_mask(ctx: &mut CommandCtx, a: UseAsMask) -> CommandResult {
    let ids = paint_selection(ctx.doc, &a.ids)?;
    if ids.len() == 1 {
        let n = ctx.doc.get(ids[0]).unwrap();
        let next = if n.mask.is_some() { None } else { Some(MaskType::Alpha) };
        let label = if next.is_some() { "Use as mask" } else { "Remove mask" };
        return Ok(CommandOutput::ops(vec![Op::set(ids[0], "mask", next)]).label(label));
    }
    let parent = ctx.doc.get(ids[0]).unwrap().parent.unwrap();
    if ids.iter().any(|id| ctx.doc.get(*id).unwrap().parent != Some(parent)) {
        return Err(CommandError::invalid("layers must share the same parent to be masked together"));
    }
    let pkind = node(ctx.doc, parent)?.kind;
    if !pkind.accepts_child(NodeKind::Group) {
        return Err(CommandError::invalid(format!("a {pkind:?} cannot contain a mask group")));
    }
    let top = ctx.doc.get(*ids.last().unwrap()).unwrap();
    // Only the bottom layer's box contributes to the mask group's bounds.
    let bounds = parent_space_bounds(ctx.doc.get(ids[0]).unwrap());
    let gid = ctx.ids.next_id();
    // Figma names every one "Mask group" (no number).
    let mut g = Node::new(gid, NodeKind::Group, Some(parent), top.index.clone(), "Mask group");
    g.transform = Affine::translate(bounds.x, bounds.y);
    g.size = vangogh_geometry::Size::new(bounds.w, bounds.h);
    let mut ops = vec![];
    wrap_stack(ctx.doc, g, &ids, &mut ops);
    for (i, id) in ids.iter().enumerate() {
        let n = ctx.doc.get(*id).unwrap();
        let mask = if i == 0 { Some(MaskType::Alpha) } else { None };
        if n.mask != mask {
            ops.push(Op::set(*id, "mask", mask));
        }
    }
    Ok(CommandOutput::ops(ops).select(vec![gid]).label("Use as mask"))
}
