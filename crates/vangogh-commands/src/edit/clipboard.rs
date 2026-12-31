use super::*;

pub(super) fn register(r: &mut Registry) {
    r.register(
        "node.paste",
        "Paste",
        "Paste copied layers (with their children) into a parent, on top, offset by (dx, dy) in page space. \
         Top-level layers in `nodes` carry page-space transforms; new ids are assigned.",
        paste,
    );
    r.register(
        "node.duplicate",
        "Duplicate",
        "Duplicate layers with their children. Use dx and dy for an offset or beside for adjacent frames.",
        duplicate,
    );
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Duplicate {
    ids: Vec<NodeId>,
    /// Horizontal page-space offset (default 0).
    dx: Option<f64>,
    /// Vertical page-space offset (default 0).
    dy: Option<f64>,
    /// Find room to the right for a selection of top-level frames. Keeps siblings together.
    #[serde(default)]
    beside: bool,
}

fn duplicate(ctx: &mut CommandCtx, a: Duplicate) -> CommandResult {
    let delta = Vec2::new(a.dx.unwrap_or_default(), a.dy.unwrap_or_default());
    check_finite("dx", delta.x)?;
    check_finite("dy", delta.y)?;
    let ids = top_level(ctx.doc, &a.ids)?;
    let mut groups = BTreeMap::new();
    if a.beside {
        if a.dx.is_some() || a.dy.is_some() {
            return Err(CommandError::invalid("Use beside without dx or dy."));
        }
        for &id in &ids {
            if !ctx.doc.is_screen(id) {
                return Err(CommandError::invalid("beside needs frames on a page or section."));
            }
            let n = ctx.doc.get(id).unwrap();
            let bounds = vangogh_render::paint_bounds(ctx.doc, n);
            groups
                .entry(n.parent.unwrap())
                .and_modify(|r: &mut vangogh_geometry::Rect| *r = r.union(&bounds))
                .or_insert(bounds);
        }
    }
    let mut out = CommandOutput::default();
    let mut created = vec![];
    for id in ids {
        let original = ctx.doc.get(id).unwrap();
        let parent = original.parent.expect("scene nodes have parents");
        let index = index_above(ctx, id);
        let offset = world_delta_to_parent(ctx.doc, id, delta);
        let root_copy = copy_subtree(ctx, id, parent, index, offset, &mut out.ops);
        if let Some(&bounds) = groups.get(&parent) {
            out.placements.insert(root_copy, vangogh_doc::Placement::selection(bounds, crate::screen::FRAME_GAP));
        }
        created.push(root_copy);
    }
    Ok(out.select(created))
}

/// A fresh index directly above `id` among its siblings.
fn index_above(ctx: &CommandCtx, id: NodeId) -> FractionalIndex {
    let n = ctx.doc.get(id).unwrap();
    let sibs = ctx.doc.children(n.parent.unwrap());
    let pos = sibs.iter().position(|s| *s == id).unwrap();
    let next = sibs.get(pos + 1).and_then(|s| ctx.doc.get(*s)).map(|s| &s.index);
    FractionalIndex::between(Some(&n.index), next)
}

/// Emit a deep copy of `id` under `parent` and return its new root id.
pub(crate) fn copy_subtree(
    ctx: &mut CommandCtx,
    id: NodeId,
    parent: NodeId,
    index: FractionalIndex,
    offset: Vec2,
    ops: &mut Vec<Op>,
) -> NodeId {
    let tree = ctx.doc.subtree(id);
    let mut map = HashMap::with_capacity(tree.len());
    ops.reserve(tree.len());
    for (i, src) in tree.into_iter().enumerate() {
        let new_id = ctx.ids.next_id();
        map.insert(src, new_id);
        let mut n: Node = ctx.doc.get(src).unwrap().clone();
        n.id = new_id;
        if i == 0 {
            n.parent = Some(parent);
            n.index = index.clone();
            n.transform = Affine { e: n.transform.e + offset.x, f: n.transform.f + offset.y, ..n.transform };
        } else {
            n.parent = n.parent.map(|p| map[&p]);
        }
        ops.push(Op::create(n));
    }
    map[&id]
}

/// Most layers one paste may create.
const MAX_PASTE: usize = 10_000;

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Paste {
    /// The copied layers and all their descendants. Ids only need to be unique within this list.
    /// Layers whose parent is not in the list are the pasted top-level layers; their
    /// `transform` is in page space.
    nodes: Vec<Node>,
    /// Where to paste (page, frame or group). Pasted layers go on top of its layers.
    parent: NodeId,
    /// Horizontal page-space offset (px).
    #[serde(default)]
    dx: f64,
    /// Vertical page-space offset (px).
    #[serde(default)]
    dy: f64,
    /// Position among the parent's layers (0 = bottom). Omit to paste on top.
    position: Option<usize>,
    /// Layers copied from another file: that file and the definitions the layers use there
    /// (what its `definitionsClosure` gives). Those this file doesn't have are copied into its
    /// Definitions and the layers point at the copies. Omit within one file.
    from: Option<crate::library::From>,
}

fn paste(ctx: &mut CommandCtx, a: Paste) -> CommandResult {
    check_finite("dx", a.dx)?;
    check_finite("dy", a.dy)?;
    if a.nodes.is_empty() {
        return Err(CommandError::invalid("there is nothing to paste"));
    }
    if a.nodes.len() > MAX_PASTE {
        return Err(CommandError::invalid(format!("a paste can create at most {MAX_PASTE} layers")));
    }
    let pn = node(ctx.doc, a.parent)?;
    if !pn.kind.is_container() || pn.kind == vangogh_schema::NodeKind::Document {
        return Err(CommandError::invalid(format!("{} is a {:?} and cannot contain layers", a.parent, pn.kind)));
    }
    let parent_kind = pn.kind;
    let by_id: HashMap<NodeId, &Node> = a.nodes.iter().map(|n| (n.id, n)).collect();
    if by_id.len() != a.nodes.len() {
        return Err(CommandError::invalid("pasted layers must have unique ids"));
    }
    let mut kids: HashMap<NodeId, Vec<&Node>> = HashMap::new();
    let mut roots: Vec<&Node> = vec![];
    for n in &a.nodes {
        match n.parent.filter(|p| by_id.contains_key(p)) {
            Some(p) => kids.entry(p).or_default().push(n),
            None => roots.push(n),
        }
    }
    for r in &roots {
        if !parent_kind.accepts_child(r.kind) {
            return Err(CommandError::invalid(format!("a {:?} can't be pasted into a {:?}", r.kind, parent_kind)));
        }
    }
    let shift = Affine { e: a.dx, f: a.dy, ..Affine::IDENTITY };
    let inv = ctx
        .doc
        .world_transform(a.parent)
        .invert()
        .ok_or_else(|| CommandError::invalid("the target parent has a degenerate transform"))?;
    let siblings = ctx.doc.children(a.parent);
    let pos = a.position.unwrap_or(siblings.len()).min(siblings.len());
    let lo = pos.checked_sub(1).and_then(|i| ctx.doc.get(siblings[i])).map(|n| n.index.clone());
    let hi = siblings.get(pos).and_then(|c| ctx.doc.get(*c)).map(|n| n.index.clone());
    let indexes = FractionalIndex::n_between(lo.as_ref(), hi.as_ref(), roots.len());
    let on_page = parent_kind == vangogh_schema::NodeKind::Page;
    let mut ops = vec![];
    // From another file: its definitions here, by their ids there.
    let defs = match &a.from {
        Some(f) => f.import(ctx, &mut ops)?,
        None => HashMap::new(),
    };
    // The other file's definitions by their ids there (what its instances' property values name).
    let from_nodes: HashMap<NodeId, &Node> =
        a.from.iter().flat_map(|f| f.definitions.iter()).map(|n| (n.id, n)).collect();
    let mut select = vec![];
    let mut map: HashMap<NodeId, NodeId> = HashMap::new();
    // Layers copied out of an instance (not with it) paste as plain layers, Figma's way; a
    // nested instance among them becomes an instance placed by hand that looks as it did: its
    // layers come along relative to it, and what the instances around it overrode in it
    // becomes its own overrides (`instances::keep_looks`).
    let in_instance = |n: &Node| {
        n.instance_source.is_some()
            && !std::iter::successors(n.parent, |p| by_id.get(p).and_then(|x| x.parent)).any(|p| {
                by_id
                    .get(&p)
                    .is_some_and(|x| x.kind == vangogh_schema::NodeKind::Instance && x.instance_source.is_none())
            })
    };
    // Parents before children; siblings in their stacking order. With each layer: the path of
    // the loose instance it is inside (its own path in the instance it was copied out of).
    type Queued<'a> = (&'a Node, Option<FractionalIndex>, Option<Vec<NodeId>>);
    let mut queue: std::collections::VecDeque<Queued> =
        roots.iter().zip(indexes).map(|(n, i)| (*n, Some(i), None)).collect();
    let mut loose_instances = vec![];
    while let Some((src, root_index, inside)) = queue.pop_front() {
        let new_id = ctx.ids.next_id();
        map.insert(src.id, new_id);
        let mut n = src.clone();
        n.id = new_id;
        let swap = crate::library::swap_keys(src, &|id| from_nodes.get(&id).copied());
        n.remap_ids(&|id| defs.get(&id).copied().unwrap_or(id), &swap);
        // From another file, "detached from" a main this file doesn't have says nothing here.
        if a.from.is_some() && src.detached_from.as_ref().is_some_and(|d| !defs.contains_key(&d.component_id)) {
            n.detached_from = None;
        }
        let mut below = inside.clone();
        match &inside {
            // Inside a loose instance: a copy relative to it (slot content stays its own).
            Some(prefix) => {
                n.instance_source = src
                    .instance_source
                    .as_ref()
                    .and_then(|p| p.strip_prefix(prefix.as_slice()))
                    .map(<[NodeId]>::to_vec);
            }
            None if in_instance(src) => {
                n.instance_source = None;
                n.component_property_references = None;
                if n.kind == vangogh_schema::NodeKind::Instance {
                    below = src.instance_source.clone();
                    loose_instances.push(new_id);
                }
            }
            None => {}
        }
        match root_index {
            Some(index) => {
                n.parent = Some(a.parent);
                n.index = index;
                n.transform = inv.mul(&shift.mul(&src.transform));
                // Only layers directly on a page are screens.
                if !on_page {
                    n.screen = None;
                }
                select.push(new_id);
            }
            None => n.parent = src.parent.map(|p| map[&p]),
        }
        ops.push(Op::create(n));
        let mut children = kids.get(&src.id).cloned().unwrap_or_default();
        children.sort_by(|x, y| x.index.cmp(&y.index).then(x.id.cmp(&y.id)));
        queue.extend(children.into_iter().map(|c| (c, None, below.clone())));
    }
    crate::instances::keep_looks(ctx.doc, &mut ops, &loose_instances)?;
    Ok(CommandOutput::ops(ops).select(select))
}
