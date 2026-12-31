//! The order of modes and variables (Figma parity: `docs/research/figma-design-system-parity.md`
//! § 7: mode columns drag or "Move column left/right"; variable rows drag). The left-most mode is
//! the collection's default, so a reorder that changes the first column changes the default too —
//! like `variable.setDefaultMode`, which moves its mode to the front.

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_doc::Op;
use vangogh_schema::{FractionalIndex, ModeId, NodeId};

pub fn register(r: &mut Registry) {
    r.register(
        "variable.reorderModes",
        "Reorder modes",
        "Put a collection's modes (columns) in the order given: `modes` lists every mode id once. The first one \
         becomes the default mode.",
        reorder_modes,
    );
    r.register(
        "variable.reorder",
        "Move variable",
        "Move a variable to `position` among its collection's variables (0 = first; the order of the variables \
         table and pickers). Renaming moves it between groups.",
        reorder,
    );
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReorderModes {
    collection: NodeId,
    /// Every mode id of the collection, once, in the new order.
    modes: Vec<ModeId>,
}

fn reorder_modes(ctx: &mut CommandCtx, a: ReorderModes) -> CommandResult {
    let n = node(ctx.doc, a.collection)?;
    let c = n.variable_collection.as_deref().ok_or_else(|| {
        CommandError::invalid(format!("{} is a {:?}, not a variable collection", a.collection, n.kind))
    })?;
    let mut sorted = a.modes.clone();
    sorted.sort();
    sorted.dedup();
    let mut have: Vec<ModeId> = c.modes.iter().map(|m| m.mode_id).collect();
    have.sort();
    if sorted.len() != a.modes.len() || sorted != have {
        return Err(CommandError::invalid(format!(
            "`modes` must list each of collection {}'s {} modes once",
            a.collection,
            c.modes.len()
        )));
    }
    if c.modes.iter().map(|m| m.mode_id).eq(a.modes.iter().copied()) {
        return Ok(CommandOutput::default());
    }
    let mut data = c.clone();
    data.modes = a.modes.iter().map(|id| c.modes.iter().find(|m| m.mode_id == *id).expect("checked").clone()).collect();
    data.default_mode_id = a.modes[0];
    Ok(CommandOutput::ops(vec![Op::set(a.collection, "variableCollection", data)]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reorder {
    id: NodeId,
    /// 0 = first of its collection.
    position: usize,
}

fn reorder(ctx: &mut CommandCtx, a: Reorder) -> CommandResult {
    let n = node(ctx.doc, a.id)?;
    if n.variable.is_none() {
        return Err(CommandError::invalid(format!("{} is a {:?}, not a variable", a.id, n.kind)));
    }
    let col = n.parent.expect("variables live in a collection");
    let siblings = ctx.doc.children(col);
    let others: Vec<NodeId> = siblings.iter().copied().filter(|c| *c != a.id).collect();
    let pos = a.position.min(others.len());
    if siblings.iter().position(|c| *c == a.id) == Some(pos) {
        return Ok(CommandOutput::default());
    }
    let index_of = |id: NodeId| ctx.doc.get(id).map(|n| &n.index).expect("listed children exist");
    let lo = pos.checked_sub(1).map(|i| index_of(others[i]));
    let hi = others.get(pos).map(|id| index_of(*id));
    let index = FractionalIndex::n_between(lo, hi, 1).remove(0);
    Ok(CommandOutput::ops(vec![Op::Move { id: a.id, parent: col, index }]))
}
