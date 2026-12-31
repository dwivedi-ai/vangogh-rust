//! Guides and layout grids (P4.5a, P4.5b): a page's or frame's guide list and a frame's layout
//! grids, each replaced as a whole (what dragging a guide or editing a grid commits).

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_doc::Op;
use vangogh_schema::{Guide, LayoutGrid, MAX_GUIDES, MAX_LAYOUT_GRIDS, NodeId, NodeKind};

pub fn register(r: &mut Registry) {
    r.register(
        "node.setGuides",
        "Guides",
        "Replace a page's or frame's guides (the rulers' lines): each `{axis: \"x\" | \"y\", offset}`, x = a vertical \
         line at x = offset from the page's origin or the frame's top-left. An empty list removes them.",
        set_guides,
    );
    r.register(
        "node.setLayoutGrids",
        "Layout grid",
        "Replace frames' layout grids: Figma's alignment guides, shown over the frame only in the editor \
         and snapped to, never drawn in exports, previews or code (a grid that should be seen is artwork: \
         draw it as layers). Each `{pattern: grid|columns|rows, count?, align: stretch|start|center|end, size, \
         gutter, margin, color, visible}`. Omit `count` for Auto. An empty list removes them.",
        set_layout_grids,
    );
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetGuides {
    /// The page or frame.
    id: NodeId,
    guides: Vec<Guide>,
}

fn set_guides(ctx: &mut CommandCtx, a: SetGuides) -> CommandResult {
    let n = node(ctx.doc, a.id)?;
    if a.guides.len() > MAX_GUIDES || !a.guides.iter().all(Guide::is_valid) {
        return Err(CommandError::invalid(format!("at most {MAX_GUIDES} guides, at finite offsets")));
    }
    let value = (!a.guides.is_empty()).then_some(a.guides);
    let (path, current) = match n.kind {
        NodeKind::Page => ("page.guides", n.page.as_ref().and_then(|p| p.guides.clone())),
        k if k.is_frame_like() && k != NodeKind::Instance => ("guides", n.guides.clone()),
        k => return Err(CommandError::invalid(format!("“{}” is a {k:?}; guides belong to pages and frames", n.name))),
    };
    if current == value {
        return Err(CommandError::new("no_op", "those are the guides already"));
    }
    Ok(CommandOutput::ops(vec![Op::set(a.id, path, value)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetLayoutGrids {
    ids: Vec<NodeId>,
    /// The grids, bottom to top.
    grids: Vec<LayoutGrid>,
}

fn set_layout_grids(ctx: &mut CommandCtx, a: SetLayoutGrids) -> CommandResult {
    require_ids(&a.ids)?;
    if a.grids.len() > MAX_LAYOUT_GRIDS {
        return Err(CommandError::invalid(format!("at most {MAX_LAYOUT_GRIDS} layout grids per frame")));
    }
    if let Some(p) = a.grids.iter().find_map(LayoutGrid::problem) {
        return Err(CommandError::invalid(p));
    }
    let value = (!a.grids.is_empty()).then_some(a.grids);
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        if !n.kind.is_frame_like() {
            return Err(CommandError::invalid(format!("“{}” is a {:?}; layout grids are for frames", n.name, n.kind)));
        }
        if n.layout_grids != value {
            ops.push(Op::set(*id, "layoutGrids", &value));
        }
    }
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "the frames already have those layout grids"));
    }
    Ok(CommandOutput::ops(ops))
}
