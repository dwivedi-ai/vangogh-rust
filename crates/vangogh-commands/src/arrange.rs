use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_doc::Op;
use vangogh_geometry::{Affine, Rect, Vec2};
use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};

mod spacing;

pub fn register(r: &mut Registry) {
    r.register(
        "node.move",
        "Move into",
        "Move layers into another parent (page, frame or group) at a position in its layer order \
         (0 = bottom; omitted = top). Positions on the canvas are kept.",
        move_into,
    );
    r.register(
        "node.organize",
        "Organize layers",
        "Move ordered rows into containers or reorder siblings across multiple lists in one transaction. Each group names the expected source parent and one destination. Preserves layer IDs and children.",
        organize,
    );
    r.register(
        "node.align",
        "Align",
        "Align layers to each other (2+ layers) or to their parent frame (1 layer).",
        align,
    );
    r.register("node.distribute", "Distribute", "Distribute 3+ layers so the gaps between them are equal.", distribute);
    r.register(
        "node.setStackGaps",
        "Set stack gaps",
        "Apply one or more measured spacing corrections from the design check. Combine gaps only for the \
         same start and order. Each correction moves the second layer and all following layers in the row or column.",
        spacing::set_stack_gaps,
    );
    r.register(
        "node.tidy",
        "Tidy up",
        "Arrange 2+ layers into a neat grid: rows and columns as they roughly are now, top/left aligned, \
         with even gaps (the average of the current ones).",
        tidy,
    );
    r.register("node.group", "Group", "Group layers that share a parent.", group);
    r.register(
        "node.frame",
        "Frame selection",
        "Wrap layers that share a parent in a new frame that fits them exactly (no fill, no clipping, \
         so nothing changes on the canvas). On a page it is a plain top-level frame, not a screen.",
        frame_selection,
    );
    r.register("node.ungroup", "Ungroup", "Ungroup groups, keeping children where they are.", ungroup);
    r.register("node.reorder", "Reorder", "Change layer order: forward/backward one step, or to front/back.", reorder);
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MoveInto {
    ids: Vec<NodeId>,
    /// New parent (page, frame or group).
    parent: NodeId,
    /// Position among the new parent's children (0 = bottom). Omit to place on top.
    position: Option<usize>,
}

fn move_into(ctx: &mut CommandCtx, a: MoveInto) -> CommandResult {
    let ids = top_level(ctx.doc, &a.ids)?;
    Ok(CommandOutput::ops(reparent_ops(ctx.doc, &ids, a.parent, a.position, Vec2::new(0.0, 0.0))?))
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Organize {
    /// One ordered block per destination, evaluated against the same original tree.
    groups: Vec<OrderedMove>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct OrderedMove {
    /// Layers in desired order, each occurring only once in the transaction.
    ids: Vec<NodeId>,
    /// Expected current parent of these layers.
    from: NodeId,
    /// Destination. Use the original parent to reorder only.
    parent: NodeId,
    /// Insert before the child at this index after all moving layers are removed. Defaults to append.
    position: Option<usize>,
}

fn organize(ctx: &mut CommandCtx, args: Organize) -> CommandResult {
    use std::collections::{HashMap, HashSet};
    use vangogh_doc::MAX_TREE_DEPTH;
    let doc = ctx.doc;
    let mut destinations = HashSet::new();
    let mut moving = HashSet::new();
    if args.groups.is_empty() {
        return Err(CommandError::invalid("Organize needs at least one group"));
    }
    for group in &args.groups {
        require_ids(&group.ids)?;
        if !destinations.insert(group.parent) {
            return Err(CommandError::invalid(format!("Combine the ordered IDs for destination {}", group.parent)));
        }
        for &id in &group.ids {
            if !moving.insert(id) {
                return Err(CommandError::invalid(format!("Layer {id} appears more than once")));
            }
            if scene_node(doc, id)?.parent != Some(group.from) {
                return Err(CommandError::new(
                    "conflict",
                    format!("Layer {id} no longer belongs to {}. Read its current parent.", group.from),
                ));
            }
        }
    }
    // Every layer keeps its place on the canvas, so a destination may move too. Only a loop in the
    // tree they end up in is wrong, and moving the outermost first never makes one on the way.
    let parents: HashMap<NodeId, NodeId> =
        args.groups.iter().flat_map(|g| g.ids.iter().map(|&id| (id, g.parent))).collect();
    let depth = |id: NodeId| {
        let above = |id: &NodeId| parents.get(id).copied().or_else(|| doc.get(*id)?.parent);
        std::iter::successors(Some(id), above).take(MAX_TREE_DEPTH + 1).count()
    };
    if let Some(group) = args.groups.iter().find(|g| depth(g.parent) > MAX_TREE_DEPTH) {
        return Err(CommandError::new("cycle", format!("{} would end up inside itself", group.parent)));
    }
    let mut groups = args.groups;
    groups.sort_by_key(|g| depth(g.parent));
    let mut ops = Vec::new();
    for group in groups {
        let still = Vec2::new(0.0, 0.0);
        ops.extend(reparent_excluding(doc, &group.ids, group.parent, group.position, still, &moving, true)?);
    }
    Ok(CommandOutput::ops(ops))
}

/// Ops that move `ids` into `parent` at `position` (None = on top), shifted by the page-space
/// `offset`, keeping them where they are (plus the offset) on the canvas.
pub(crate) fn reparent_ops(
    doc: &vangogh_doc::Doc,
    ids: &[NodeId],
    parent: NodeId,
    position: Option<usize>,
    offset: Vec2,
) -> Result<Vec<Op>, CommandError> {
    let moving = ids.iter().copied().collect();
    reparent_excluding(doc, ids, parent, position, offset, &moving, false)
}

fn reparent_excluding(
    doc: &vangogh_doc::Doc,
    ids: &[NodeId],
    parent: NodeId,
    position: Option<usize>,
    offset: Vec2,
    moving: &std::collections::HashSet<NodeId>,
    strict: bool,
) -> Result<Vec<Op>, CommandError> {
    let pn = node(doc, parent)?;
    if !pn.kind.is_container() || pn.kind == NodeKind::Document {
        return Err(CommandError::invalid(format!("{parent} is a {:?} and cannot contain layers", pn.kind)));
    }
    let shift = Affine { e: offset.x, f: offset.y, ..Affine::IDENTITY };
    let target_world = doc.world_transform(parent);
    let target_inv =
        target_world.invert().ok_or_else(|| CommandError::invalid("target parent has a degenerate transform"))?;
    // Indexes for the moved block, in order, at the requested position (ignoring moved nodes).
    let remaining: Vec<&Node> =
        doc.children(parent).iter().filter(|c| !moving.contains(c)).filter_map(|c| doc.get(*c)).collect();
    if strict && position.is_some_and(|pos| pos > remaining.len()) {
        return Err(CommandError::invalid(format!("Only {} children remain in {parent}", remaining.len())));
    }
    let pos = position.unwrap_or(remaining.len()).min(remaining.len());
    let lo = if pos == 0 { None } else { Some(&remaining[pos - 1].index) };
    let hi = remaining.get(pos).map(|n| &n.index);
    let indexes = FractionalIndex::n_between(lo, hi, ids.len());
    let mut ops = vec![];
    for (id, index) in ids.iter().zip(indexes) {
        if !strict && (*id == parent || doc.is_ancestor(*id, parent)) {
            return Err(CommandError::new("cycle", format!("cannot move {id} into itself or its own child")));
        }
        let n = doc.get(*id).unwrap();
        // Keep the layer visually in place: new local = inv(target world) × (offset × old world).
        let world = shift.mul(&doc.world_transform(*id));
        let local = target_inv.mul(&world);
        ops.push(Op::Move { id: *id, parent, index });
        if !local.approx_eq(&n.transform, 1e-9) {
            ops.push(Op::set(*id, "transform", local));
        }
    }
    Ok(ops)
}

#[derive(Deserialize, JsonSchema, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
enum Edge {
    Left,
    HorizontalCenter,
    Right,
    Top,
    VerticalCenter,
    Bottom,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Align {
    ids: Vec<NodeId>,
    edge: Edge,
    /// Align each layer to its parent (a frame or group) instead of to the selection's bounds
    /// (Figma: ⇧-click an align button). A single layer always aligns to its parent.
    #[serde(default)]
    to_parent: bool,
}

fn align(ctx: &mut CommandCtx, a: Align) -> CommandResult {
    let ids = top_level(ctx.doc, &a.ids)?;
    let bounds: Vec<Rect> = ids.iter().map(|id| ctx.doc.world_bounds(*id).unwrap()).collect();
    let parent_box = |id: NodeId| {
        let parent = ctx.doc.get(id).unwrap().parent.unwrap();
        ctx.doc.world_bounds(parent).ok_or_else(|| {
            CommandError::invalid("a layer can only be aligned inside a frame or group, not on the page")
        })
    };
    let selection = if ids.len() == 1 || a.to_parent { None } else { Rect::union_all(bounds.iter().copied()) };
    let mut ops = vec![];
    for (id, b) in ids.iter().zip(&bounds) {
        let target = match selection {
            Some(r) => r,
            None => parent_box(*id)?,
        };
        let d = match a.edge {
            Edge::Left => Vec2::new(target.x - b.x, 0.0),
            Edge::HorizontalCenter => Vec2::new(target.center().x - b.center().x, 0.0),
            Edge::Right => Vec2::new(target.right() - b.right(), 0.0),
            Edge::Top => Vec2::new(0.0, target.y - b.y),
            Edge::VerticalCenter => Vec2::new(0.0, target.center().y - b.center().y),
            Edge::Bottom => Vec2::new(0.0, target.bottom() - b.bottom()),
        };
        if d.x.abs() > 1e-9 || d.y.abs() > 1e-9 {
            let n = ctx.doc.get(*id).unwrap();
            ops.push(Op::set(*id, "transform", translated(&n.transform, world_delta_to_parent(ctx.doc, *id, d))));
        }
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "camelCase")]
enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Distribute {
    ids: Vec<NodeId>,
    axis: Axis,
}

fn distribute(ctx: &mut CommandCtx, a: Distribute) -> CommandResult {
    let ids = top_level(ctx.doc, &a.ids)?;
    if ids.len() < 3 {
        return Err(CommandError::invalid("distribute needs at least 3 layers"));
    }
    let horiz = matches!(a.axis, Axis::Horizontal);
    let mut items: Vec<(NodeId, Rect)> = ids.iter().map(|id| (*id, ctx.doc.world_bounds(*id).unwrap())).collect();
    items.sort_by(|x, y| {
        let (kx, ky) = if horiz { (x.1.x, y.1.x) } else { (x.1.y, y.1.y) };
        kx.total_cmp(&ky).then(x.0.cmp(&y.0))
    });
    let start = if horiz { items[0].1.x } else { items[0].1.y };
    let last = items.last().unwrap().1;
    let end = if horiz { last.right() } else { last.bottom() };
    let total: f64 = items.iter().map(|(_, r)| if horiz { r.w } else { r.h }).sum();
    let gap = (end - start - total) / (items.len() - 1) as f64;
    let mut cursor = start;
    let mut ops = vec![];
    for (id, r) in &items {
        let cur = if horiz { r.x } else { r.y };
        let delta = cursor - cur;
        if delta.abs() > 1e-9 {
            let d = if horiz { Vec2::new(delta, 0.0) } else { Vec2::new(0.0, delta) };
            let n = ctx.doc.get(*id).unwrap();
            ops.push(Op::set(*id, "transform", translated(&n.transform, world_delta_to_parent(ctx.doc, *id, d))));
        }
        cursor += (if horiz { r.w } else { r.h }) + gap;
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Tidy {
    ids: Vec<NodeId>,
}

/// Average of the gaps, never negative, rounded to whole pixels.
fn even_gap(gaps: &[f64]) -> f64 {
    let mean = if gaps.is_empty() { 0.0 } else { gaps.iter().sum::<f64>() / gaps.len() as f64 };
    vangogh_geometry::snap::round_to_grid(mean.max(0.0), vangogh_geometry::snap::PIXEL)
}

fn tidy(ctx: &mut CommandCtx, a: Tidy) -> CommandResult {
    let ids = top_level(ctx.doc, &a.ids)?;
    if ids.len() < 2 {
        return Err(CommandError::invalid("tidy up needs at least 2 layers"));
    }
    let mut items: Vec<(NodeId, Rect)> = ids.iter().map(|id| (*id, ctx.doc.world_bounds(*id).unwrap())).collect();
    items.sort_by(|x, y| x.1.center().y.total_cmp(&y.1.center().y).then(x.1.x.total_cmp(&y.1.x)).then(x.0.cmp(&y.0)));
    // Rows: a layer that starts above the current row's bottom belongs to it.
    let mut rows: Vec<Vec<(NodeId, Rect)>> = vec![];
    for it in items {
        match rows.last_mut() {
            Some(row) if it.1.y < row.iter().map(|(_, r)| r.bottom()).fold(f64::MIN, f64::max) => row.push(it),
            _ => rows.push(vec![it]),
        }
    }
    for row in &mut rows {
        row.sort_by(|x, y| x.1.x.total_cmp(&y.1.x).then(x.0.cmp(&y.0)));
    }
    let cols = rows.iter().map(Vec::len).max().unwrap();
    let mut col_w = vec![0.0f64; cols];
    let mut row_h = vec![0.0f64; rows.len()];
    let (mut gaps_x, mut gaps_y) = (vec![], vec![]);
    for (ri, row) in rows.iter().enumerate() {
        for (ci, (_, r)) in row.iter().enumerate() {
            col_w[ci] = col_w[ci].max(r.w);
            row_h[ri] = row_h[ri].max(r.h);
            if ci > 0 {
                gaps_x.push(r.x - row[ci - 1].1.right());
            }
        }
        if ri > 0 {
            let top = row.iter().map(|(_, r)| r.y).fold(f64::MAX, f64::min);
            let prev_bottom = rows[ri - 1].iter().map(|(_, r)| r.bottom()).fold(f64::MIN, f64::max);
            gaps_y.push(top - prev_bottom);
        }
    }
    let (gx, gy) = (even_gap(&gaps_x), even_gap(&gaps_y));
    let all = Rect::union_all(rows.iter().flatten().map(|(_, r)| *r)).unwrap();
    let mut ops = vec![];
    let mut y = all.y;
    for (ri, row) in rows.iter().enumerate() {
        let mut x = all.x;
        for (ci, (id, r)) in row.iter().enumerate() {
            let d = Vec2::new(x - r.x, y - r.y);
            if d.x.abs() > 1e-9 || d.y.abs() > 1e-9 {
                let n = ctx.doc.get(*id).unwrap();
                ops.push(Op::set(*id, "transform", translated(&n.transform, world_delta_to_parent(ctx.doc, *id, d))));
            }
            x += col_w[ci] + gx;
        }
        y += row_h[ri] + gy;
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Group {
    ids: Vec<NodeId>,
    /// Group name (default "Group N").
    name: Option<String>,
}

fn group(ctx: &mut CommandCtx, a: Group) -> CommandResult {
    let ids = paint_selection(ctx.doc, &a.ids)?;
    let parent = ctx.doc.get(ids[0]).unwrap().parent.unwrap();
    if ids.iter().any(|id| ctx.doc.get(*id).unwrap().parent != Some(parent)) {
        return Err(CommandError::invalid("layers must share the same parent to be grouped"));
    }
    let pkind = node(ctx.doc, parent)?.kind;
    if !pkind.accepts_child(NodeKind::Group) {
        return Err(CommandError::invalid(format!("a {pkind:?} cannot contain a group")));
    }
    let bounds = Rect::union_all(ids.iter().map(|id| parent_space_bounds(ctx.doc.get(*id).unwrap()))).unwrap();
    let gid = ctx.ids.next_id();
    // The group takes the place of the topmost grouped layer.
    let top = ids.last().unwrap();
    let mut g = Node::new(
        gid,
        NodeKind::Group,
        Some(parent),
        ctx.doc.get(*top).unwrap().index.clone(),
        a.name.unwrap_or_else(|| unique_name(ctx.doc, parent, "Group")),
    );
    g.transform = Affine::translate(bounds.x, bounds.y);
    g.size = vangogh_geometry::Size::new(bounds.w, bounds.h);
    let mut ops = vec![];
    wrap_stack(ctx.doc, g, &ids, &mut ops);
    Ok(CommandOutput::ops(ops).select(vec![gid]))
}

fn frame_selection(ctx: &mut CommandCtx, a: Group) -> CommandResult {
    let ids = paint_selection(ctx.doc, &a.ids)?;
    let (f, _) = frame_around(ctx, &ids, a.name, "be framed")?;
    let mut ops = vec![];
    let fid = wrap_stack(ctx.doc, f, &ids, &mut ops);
    Ok(CommandOutput::ops(ops).select(vec![fid]))
}

fn ungroup(ctx: &mut CommandCtx, a: super_ids::Ids) -> CommandResult {
    let ids = top_level(ctx.doc, &a.ids)?;
    let mut ops = vec![];
    let mut selected = vec![];
    for gid in ids {
        let g = ctx.doc.get(gid).unwrap();
        // Boolean groups ungroup too (Figma): their shapes come back as separate layers.
        if !matches!(g.kind, NodeKind::Group | NodeKind::BooleanOp) {
            return Err(CommandError::invalid(format!("{gid} is a {:?}, not a group", g.kind)));
        }
        let parent = g.parent.unwrap();
        let children = ctx.doc.children(gid);
        // Children take the group's slot in the parent's order: between the layer below it and
        // the group's own index (which leaves with it), so adjacent groups ungrouped together
        // keep their children apart (H1 R20).
        let sibs = ctx.doc.children(parent);
        let pos = sibs.iter().position(|s| *s == gid).unwrap();
        let lo = if pos == 0 { None } else { ctx.doc.get(sibs[pos - 1]).map(|n| &n.index) };
        let indexes = FractionalIndex::n_between(lo, Some(&g.index), children.len());
        // In a first-on-top parent, the group's bottom-to-top stack needs reversed indices.
        for (c, index) in vangogh_doc::layout::paint_children(node(ctx.doc, parent)?, children).zip(indexes) {
            let cn = ctx.doc.get(c).unwrap();
            ops.push(Op::Move { id: c, parent, index });
            ops.push(Op::set(c, "transform", g.transform.mul(&cn.transform)));
            selected.push(c);
        }
        ops.push(Op::Delete { id: gid });
    }
    Ok(CommandOutput::ops(ops).select(selected))
}

mod super_ids {
    use schemars::JsonSchema;
    use serde::Deserialize;
    use vangogh_schema::NodeId;

    #[derive(Deserialize, JsonSchema)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    pub struct Ids {
        pub ids: Vec<NodeId>,
    }
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "camelCase")]
enum Direction {
    Forward,
    Backward,
    Front,
    Back,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Reorder {
    ids: Vec<NodeId>,
    direction: Direction,
}

fn reorder(ctx: &mut CommandCtx, a: Reorder) -> CommandResult {
    let ids = top_level(ctx.doc, &a.ids)?;
    let mut ops = vec![];
    let parent_of = |id: &NodeId| ctx.doc.get(*id).unwrap().parent.unwrap();
    for mut selected in ids.chunk_by(|a, b| parent_of(a) == parent_of(b)) {
        let parent = parent_of(&selected[0]);
        let siblings = ctx.doc.children(parent);
        let toward_end = matches!(a.direction, Direction::Forward | Direction::Front)
            != vangogh_doc::layout::first_on_top(node(ctx.doc, parent)?);
        // Allocate fresh keys only for the selected block, at a gap in the original order.
        let mut place = |block: &[NodeId], gap: usize| {
            let key = |i: usize| siblings.get(i).map(|id| &ctx.doc.get(*id).unwrap().index);
            let indexes = FractionalIndex::n_between(gap.checked_sub(1).and_then(key), key(gap), block.len());
            ops.extend(block.iter().zip(indexes).map(|(&id, index)| Op::Move { id, parent, index }));
        };
        if matches!(a.direction, Direction::Front | Direction::Back) {
            if toward_end && !siblings.ends_with(selected) {
                place(selected, siblings.len());
            } else if !toward_end && !siblings.starts_with(selected) {
                place(selected, 0);
            }
            continue;
        }
        // Move each contiguous selection one place over its unselected neighbour.
        // At an edge the entire run stays put, so selected layers never leapfrog each other.
        for (i, id) in siblings.iter().enumerate() {
            if selected.first() != Some(id) {
                continue;
            }
            let len = siblings[i..].iter().zip(selected).take_while(|(a, b)| a == b).count();
            let (block, rest) = selected.split_at(len);
            if toward_end && i + len < siblings.len() {
                place(block, i + len + 1);
            } else if !toward_end && i > 0 {
                place(block, i - 1);
            }
            if rest.is_empty() {
                break;
            }
            selected = rest;
        }
    }
    Ok(CommandOutput::ops(ops))
}
