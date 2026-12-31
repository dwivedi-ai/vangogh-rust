use super::*;
use std::collections::HashMap;
use vangogh_doc::layout::{EPS, FreeStack, SpacingCheck};

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct SetStackGaps {
    /// First sibling in the checked part of the stack.
    start: NodeId,
    /// Sibling order from the spacing finding. Recheck if the stack changed.
    order: String,
    gaps: Vec<GapEdit>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GapEdit {
    before: NodeId,
    after: NodeId,
    /// Measured gap in page pixels.
    from: f64,
    /// Desired gap in page pixels.
    to: f64,
}

pub(super) fn set_stack_gaps(ctx: &mut CommandCtx, args: SetStackGaps) -> CommandResult {
    if args.gaps.is_empty() {
        return Err(CommandError::invalid("Provide at least one measured gap."));
    }
    let mut edits = HashMap::with_capacity(args.gaps.len());
    for edit in args.gaps {
        if edit.from < 0. || edit.to < 0. || !edit.from.is_finite() || !edit.to.is_finite() {
            return Err(CommandError::invalid("Stack gaps must be finite and non-negative."));
        }
        if edits.insert(edit.after, edit).is_some() {
            return Err(CommandError::invalid("Provide one edit per gap."));
        }
    }
    let changed = || CommandError::new("conflict", "The stack or gap changed. Check spacing again.");
    let doc = ctx.doc;
    let parent = scene_node(doc, args.start)?.parent.ok_or_else(changed)?;
    let stack = FreeStack::current(doc, parent).ok_or_else(changed)?;
    let start = stack.items.iter().position(|c| c.0 == args.start).ok_or_else(changed)?;
    if stack.order(start) != args.order {
        return Err(changed());
    }
    let locked = || CommandError::new("forbidden", "The spacing edit would move a locked layer.");
    if vangogh_doc::layout::spacing_locked(doc, parent) {
        return Err(locked());
    }
    // One page-space displacement per layer, even when several gaps change.
    let unit = stack.unit.ok_or_else(changed)?;
    let mut delta = 0.;
    let mut ops = Vec::new();
    for i in start..stack.items.len() - 1 {
        let after = stack.items[i + 1].0;
        if let Some(edit) = edits.remove(&after) {
            let gap = stack.gap(i);
            if edit.before != stack.items[i].0 || (gap - edit.from).abs() > EPS {
                return Err(changed());
            }
            delta += edit.to - gap;
        }
        if delta.abs() > EPS {
            let n = node(doc, after)?;
            if n.locked {
                return Err(locked());
            }
            let t = translated(&n.transform, Vec2::new(unit.x * delta, unit.y * delta));
            ops.push(Op::set(after, "transform", t));
        }
    }
    if !edits.is_empty() {
        return Err(changed());
    }
    let mut out = CommandOutput::ops(ops);
    out.spacing = Some(SpacingCheck::Stack { parent, start: args.start });
    Ok(out)
}
