//! Convert existing boxes into a flow. Measure in the frame's logical space so
//! the requested direction, ordering, alignment and padding all agree.
use super::{Add, Settings, detached_layout, reorder_children};
use crate::helpers::{frame_around, parent_space_bounds, top_level, wrap_stack};
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult};
use vangogh_doc::{Doc, Op, layout as dl};
use vangogh_geometry::{Affine, Rect};
use vangogh_schema::{
    AutoLayout, CrossAlign, LayoutDirection, LayoutItem, LayoutMode, MainAlign, Node, NodeId, NodeKind, Padding, Sizing,
};

use dl::EPS;

struct Child<'a> {
    node: &'a Node,
    rect: Rect,
    item: LayoutItem,
}

fn across(r: Rect, horizontal: bool) -> Rect {
    if horizontal { r } else { Rect::new(r.y, r.x, r.h, r.w) }
}

fn aligned(r: Rect, bounds: Rect, align: CrossAlign) -> bool {
    let y = |b: Rect| match align {
        CrossAlign::Start | CrossAlign::Baseline => b.y,
        CrossAlign::Center => b.center().y,
        CrossAlign::End => b.bottom(),
    };
    (y(r) - y(bounds)).abs() <= EPS
}

const ALIGNMENTS: [CrossAlign; 3] = [CrossAlign::Start, CrossAlign::Center, CrossAlign::End];

fn direction(items: &[Child], flow: &[usize], mode: Option<LayoutMode>) -> bool {
    if let Some(requested) = mode {
        // Grids fill a row before advancing vertically.
        return requested == LayoutMode::Horizontal;
    }
    // Prefer a shared cross alignment. Otherwise subtract the boxes
    // themselves from the span: a long indented line can spread centers
    // horizontally even when the only space between layers is vertical.
    let rank = |horizontal| {
        let mut boxes = flow.iter().map(|&i| across(items[i].rect, horizontal));
        let Some(first) = boxes.next() else { return (false, 0.0) };
        let mut shared = [true; 3];
        let (mut lo, mut hi, mut occupied) = (first.x, first.right(), first.w);
        for rect in boxes {
            for (same, align) in shared.iter_mut().zip(ALIGNMENTS) {
                *same &= aligned(rect, first, align);
            }
            lo = lo.min(rect.x);
            hi = hi.max(rect.right());
            occupied += rect.w;
        }
        (shared.contains(&true), hi - lo - occupied)
    };
    rank(true) > rank(false)
}

impl Settings {
    // Changing paint order alone does not authorize moving a layer.
    fn reflows(&self) -> bool {
        self.mode.is_some()
            || self.gap.is_some()
            || self.main_align.is_some()
            || self.cross_align.is_some()
            || self.padding.is_some()
            || self.padding_top.is_some()
            || self.padding_bottom.is_some()
            || self.padding_left.is_some()
            || self.padding_right.is_some()
            || self.strokes_in_layout == Some(true)
            || self.wrap == Some(true)
    }
}

fn infer_gap(flow: &[usize], items: &[Child], s: &Settings) -> Result<f64, CommandError> {
    if s.gap.is_some()
        || s.main_align == Some(MainAlign::SpaceBetween)
        || s.mode == Some(LayoutMode::Grid)
        || flow.len() < 2
    {
        return Ok(0.);
    }
    let at = |i: usize| items[i].rect;
    if s.mode.is_some() && flow.iter().all(|&i| at(i).x == at(flow[0]).x) {
        // Turning a row into a column, or vice versa. There is no observed spacing along this axis.
        return Ok(0.);
    }
    let gap = |w: &[usize]| at(w[1]).x - at(w[0]).right();
    let first = gap(&flow[..2]);
    if let Some(w) = flow.windows(2).find(|w| (gap(w) - first).abs() > EPS) {
        return Err(CommandError::invalid(format!(
            "{} and {} have a {} px gap. The first pair has {} px. Pass gap to make the spacing uniform, or convert each stack separately.",
            items[w[0]].node.id,
            items[w[1]].node.id,
            gap(w),
            first
        )));
    }
    Ok(first)
}

/// A shared cross-axis alignment is preferable. Mixed start, center and end
/// offsets need alignSelf and a fixed cross extent if no layer spans it.
fn align_children(
    al: &mut AutoLayout,
    items: &mut [Child],
    flow: &[usize],
    bounds: Rect,
    s: &Settings,
) -> Result<bool, CommandError> {
    if let Some(a) = ALIGNMENTS.into_iter().find(|&a| flow.iter().all(|&i| aligned(items[i].rect, bounds, a))) {
        al.cross_align = a;
        return Ok(true);
    }
    if s.cross_align.is_some()
        || s.mode == Some(LayoutMode::Grid)
        || (s.mode.is_some() && flow.iter().all(|&i| items[i].rect.x == bounds.x))
    {
        return Ok(true);
    }
    let mut hug = false;
    for &i in flow {
        let child = &mut items[i];
        hug |= (child.rect.h - bounds.h).abs() <= EPS;
        if let Some(a) = ALIGNMENTS.into_iter().find(|&a| aligned(child.rect, bounds, a)) {
            if a != al.cross_align && child.item.align_self.is_none() {
                child.item.align_self = Some(a);
            }
        } else if s.mode.is_none() {
            return Err(CommandError::invalid(format!(
                "{} is indented {} px. A single stack would move it. Pass crossAlign to realign the layers or convert them separately.",
                child.node.id,
                child.rect.y - bounds.y
            )));
        }
    }
    Ok(hug)
}

fn apply_sizing(frame: &mut Node, hug_width: bool, hug_height: bool) {
    if frame.screen.is_some() {
        return;
    }
    let bound = |path: &str| frame.bound_variables.as_ref().is_some_and(|vars| vars.contains_key(path));
    let old = frame.layout.unwrap_or_default();
    let mut layout = old;
    if hug_width && !bound("size.w") && old.sizing_h != Sizing::Fill {
        layout.sizing_h = Sizing::Hug;
    }
    if hug_height && !bound("size.h") && old.sizing_v != Sizing::Fill {
        layout.sizing_v = Sizing::Hug;
    }
    if layout != old {
        frame.layout = Some(layout);
    }
}

fn infer(
    doc: &Doc,
    frame: &mut Node,
    items: &mut [Child],
    s: &Settings,
    rtl: bool,
    reversed: bool,
) -> Result<Vec<usize>, CommandError> {
    let mut flow: Vec<_> = (0..items.len()).filter(|&i| items[i].node.visible && !items[i].item.absolute).collect();
    let preserve = !s.reflows();
    let horizontal = direction(items, &flow, s.mode);
    for child in items.iter_mut() {
        child.rect = across(child.rect, horizontal);
    }
    // During inference, x is the main axis and y the cross axis.
    flow.sort_by(|&a, &b| {
        let (a, b) = (items[a].rect, items[b].rect);
        let main = a.x.total_cmp(&b.x);
        // A row turning into a column keeps reading order. With no
        // requested reflow, ties retain their original stacking order.
        if s.mode.is_some() { main.then_with(|| a.y.total_cmp(&b.y)) } else { main }
    });
    if preserve {
        // A foreground layer completely over another along the flow axis
        // (e.g. a label on its button background) has no slot between them.
        let mut previous: Option<usize> = None;
        flow.retain(|&i| {
            let r = items[i].rect;
            if let Some(j) = previous {
                let prev = items[j].rect;
                if prev.right() > r.right() + EPS && prev.bottom() > r.y && r.bottom() > prev.y && (j < i) != reversed {
                    items[i].item.absolute = true;
                    return false;
                }
            }
            previous = Some(i);
            true
        });
    }
    let measured = Rect::union_all(flow.iter().map(|&i| items[i].rect));
    let mut al = match s.mode {
        // A grid isn't measured from a flow, and with nothing to measure a requested layout starts
        // from its defaults.
        Some(mode) if mode == LayoutMode::Grid || measured.is_none() => crate::layout::new_layout(mode, items.len()),
        _ => AutoLayout {
            mode: if horizontal { LayoutMode::Horizontal } else { LayoutMode::Vertical },
            ..Default::default()
        },
    };
    if let Some(bounds) = measured {
        let b = across(bounds, horizontal);
        al.padding = Padding {
            top: b.y.max(0.),
            left: b.x.max(0.),
            bottom: (frame.size.h - b.bottom()).max(0.),
            right: (frame.size.w - b.right()).max(0.),
        };
        // The solver expects physical padding even when start and end are reversed.
        if rtl {
            std::mem::swap(&mut al.padding.left, &mut al.padding.right);
        }
        al.gap = infer_gap(&flow, items, s)?;
        let hug_cross = align_children(&mut al, items, &flow, bounds, s)?;
        // Space-between distributes free space. Hugging this axis would erase it.
        let hug_main = s.main_align != Some(MainAlign::SpaceBetween);
        let (width, height) = if horizontal { (hug_main, hug_cross) } else { (hug_cross, hug_main) };
        apply_sizing(frame, width, height);
    }
    s.apply(&mut al, items.len())?;
    // Keep hidden slots even when the visible stack is reversed.
    let reverse = flow.len() > 1 && flow.windows(2).all(|w| w[0] > w[1]);
    let order = if flow.len() == items.len() {
        flow
    } else {
        let mut order: Vec<_> = (0..items.len()).collect();
        let slots = (0..items.len()).filter(|&i| items[i].node.visible && (reverse || !items[i].item.absolute));
        let mut backwards = slots.clone().rev();
        let mut forwards = flow.into_iter();
        for i in slots {
            order[i] = if reverse { backwards.next() } else { forwards.next() }.unwrap();
        }
        order
    };
    if s.reverse_z.is_none() && items.len() > 1 {
        let flip = if !preserve || reverse || order.is_sorted() {
            reverse
        } else {
            let painted = order.iter().map(|&i| (i, items[i].node.id));
            paint_reversal(doc, painted).ok_or_else(|| CommandError::invalid(
                "These overlapping layers would change paint order. Pass reverseZ to choose which end goes on top, or convert separate stacks.",
            ))?
        };
        al.reverse_z = reversed ^ flip;
    }
    frame.auto_layout = Some(al);
    Ok(order)
}

/// For an ambiguous permutation, an overlapping pair constrains reverseZ.
/// Sweep the renderer’s actual paint bounds (strokes, shadows and overflow
/// can cross a positive gap). Conflicting pairs cannot share a stack.
fn paint_reversal(doc: &Doc, order: impl Iterator<Item = (usize, NodeId)>) -> Option<bool> {
    let mut layers = Vec::new();
    for (new, (old, id)) in order.enumerate() {
        let node = doc.get(id)?;
        if !node.visible {
            continue;
        }
        if node.mask.is_some() {
            return None;
        }
        layers.push((vangogh_render::paint_bounds(doc, node), old, new));
    }
    if Rect::union_all(layers.iter().map(|t| t.0)).is_some_and(|r| r.h > r.w) {
        for (rect, _, _) in &mut layers {
            *rect = across(*rect, false);
        }
    }
    layers.sort_unstable_by(|a, b| a.0.x.total_cmp(&b.0.x));
    let mut required = None;
    for (i, &(a, from, to)) in layers.iter().enumerate() {
        for &(b, old, new) in &layers[i + 1..] {
            if b.x >= a.right() {
                break;
            }
            if a.y < b.bottom() && b.y < a.bottom() {
                let flip = (from < old) != (to < new);
                if required.replace(flip).is_some_and(|other| other != flip) {
                    return None;
                }
            }
        }
    }
    Some(required.unwrap_or(false))
}

// A selected mask must stay with every layer it clips. A mask inside a
// wrapper can no longer end the scope of a previous mask outside it.
fn check_masks(doc: &Doc, parent: &Node, ids: &[NodeId]) -> Result<(), CommandError> {
    let mut selection = dl::paint_children(parent, ids).peekable();
    let mut outer_mask = false;
    let mut inner_mask = false;
    for id in dl::paint_children(parent, doc.children(parent.id)) {
        let selected = selection.next_if_eq(&id).is_some();
        let n = doc.get(id).unwrap();
        if !n.visible {
            continue;
        }
        if n.mask.is_some() {
            inner_mask = selected;
            outer_mask |= !selected;
        }
        if inner_mask && (!selected || outer_mask) {
            return Err(CommandError::invalid(
                "Wrapping this selection would change a mask. Select the entire masked stack or convert its parent.",
            ));
        }
    }
    Ok(())
}

// A wrapper takes the last selected slot. Moving a layer across an overlapping
// sibling changes the painting even if the solver leaves every box untouched.
fn check_stack(doc: &Doc, parent: NodeId, ids: &[NodeId], preserve: bool) -> Result<(), CommandError> {
    let siblings = doc.children(parent);
    if ids.len() < 2 || ids.len() == siblings.len() {
        return Ok(());
    }
    let start = siblings.iter().position(|&id| id == ids[0]).unwrap();
    if siblings[start + ids.len() - 1] == *ids.last().unwrap() {
        return Ok(());
    }
    let mut selected = Vec::with_capacity(ids.len());
    let mut between = Vec::new();
    for (i, &id) in siblings[start..].iter().enumerate() {
        if id == ids[selected.len()] {
            selected.push((i, id));
            if selected.len() == ids.len() {
                break;
            }
        } else {
            let n = doc.get(id).unwrap();
            if n.visible && n.mask.is_some() {
                return Err(CommandError::invalid(
                    "These layers are on different sides of a mask. Wrap each masked stack separately.",
                ));
            }
            between.push((i, id));
        }
    }
    if preserve && paint_reversal(doc, between.into_iter().chain(selected)) != Some(false) {
        return Err(CommandError::invalid(
            "Wrapping these layers would change paint order over an intervening layer. Select adjacent layers or include the overlapping layer.",
        ));
    }
    Ok(())
}

pub(super) fn add(ctx: &mut CommandCtx, a: Add) -> CommandResult {
    let ids = top_level(ctx.doc, &a.ids)?;
    let single = (ids.len() == 1).then(|| ctx.doc.get(ids[0]).unwrap());
    let existing = single.filter(|n| n.kind.is_frame_like() && n.kind != NodeKind::Instance && n.auto_layout.is_none());
    let (mut frame, children) = if let Some(f) = existing {
        (f.clone(), ctx.doc.children(f.id))
    } else {
        (frame_around(ctx, &ids, a.name, "get auto layout")?.0, ids.as_slice())
    };
    let id = frame.id;
    let wrapping = existing.is_none();
    let parent = if wrapping { frame.parent.unwrap() } else { id };
    let rtl = ctx.doc.layout_direction(parent) == LayoutDirection::Rtl;
    let parent_node = ctx.doc.get(parent).unwrap();
    let reversed = dl::first_on_top(parent_node);
    let mut items: Vec<_> = children
        .iter()
        .map(|&c| {
            let node = ctx.doc.get(c).unwrap();
            let item = if wrapping { detached_layout(node).or(node.layout) } else { node.layout };
            Child { node, rect: parent_space_bounds(node), item: item.unwrap_or_default() }
        })
        .collect();
    let mut offset = Affine::IDENTITY;
    if wrapping {
        if items.iter().any(|c| c.node.visible && c.node.mask.is_some()) {
            check_masks(ctx.doc, parent_node, children)?;
        }
        check_stack(ctx.doc, parent, children, !a.settings.reflows())?;
        // A hidden layer must keep its position without adding invisible padding.
        if items.iter().any(|c| !c.node.visible)
            && let Some(b) = Rect::union_all(items.iter().filter(|c| c.node.visible).map(|c| c.rect))
        {
            frame.transform = Affine::translate(b.x, b.y);
            frame.size.w = b.w.max(0.01);
            frame.size.h = b.h.max(0.01);
        }
        offset = Affine::translate(-frame.transform.e, -frame.transform.f);
    }
    for c in &mut items {
        c.rect.x += offset.e;
        c.rect.y += offset.f;
        if rtl {
            c.rect.x = frame.size.w - c.rect.right();
        }
    }
    let order = infer(ctx.doc, &mut frame, &mut items, &a.settings, rtl, reversed)?;
    let mut ops = vec![];
    if let Some(f) = existing {
        ops.push(Op::set(id, "autoLayout", frame.auto_layout));
        if frame.layout != f.layout {
            ops.push(Op::set(id, "layout", frame.layout));
        }
        if !order.is_sorted() {
            reorder_children(ctx.doc, id, order.into_iter().map(|i| children[i]), &mut ops);
        }
    } else {
        let sorted: Vec<_> = order.into_iter().map(|i| children[i]).collect();
        wrap_stack(ctx.doc, frame, &sorted, &mut ops);
    }
    let mut overlays = 0;
    for child in items {
        if child.item.absolute && !child.node.layout.is_some_and(|l| l.absolute) {
            overlays += 1;
        }
        if child.item != child.node.layout.unwrap_or_default() {
            ops.push(Op::set(child.node.id, "layout", super::clean(child.item)));
        }
    }
    let mut out = CommandOutput::ops(ops).select(vec![id]);
    if !a.settings.reflows() {
        out.preserve_geometry = Some(id);
    }
    if overlays > 0 {
        let noun = if overlays == 1 { "layer" } else { "layers" };
        out.warnings.push(format!("Kept {overlays} overlapping {noun} in place using absolute positioning."));
    }
    Ok(out)
}
