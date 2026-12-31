//! Evidence from the input revision. Keep placement for edited layers and
//! retain definitions and deleted subtrees only when an operation depends on them.
use super::*;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use vangogh_schema::{FractionalIndex, LibraryRef, Node, NodeKind};

mod layout;
mod overrides;

/// The same token or style can be moved to another slot while the layer
/// still refers to exactly the same set of definition IDs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
enum Binding {
    Component(NodeId),
    Source(NodeId),
    Variable(String, NodeId),
    Style(String, NodeId),
    Mode(NodeId, NodeId),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Reserved {
    bounds: vangogh_geometry::Rect,
    /// The automatic position was replaced by another edit on the new
    /// root. Keep its box in case only the creation is replayed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    relocated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    within: Option<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    // Copied selection and parent. Approved overlap is local to both.
    group: Option<(NodeId, NodeId)>,
    // A prior batch might be moving an obstacle out of the way. The locked
    // replay checks the actual slot even if only the copy is accepted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    cleared: Vec<NodeId>,
}

fn relocated(node: &Node, staged: &Doc) -> bool {
    staged.get(node.id).is_some_and(|n| {
        n.parent != node.parent
            || (n.transform.e - node.transform.e).abs() > crate::layout::EPS
            || (n.transform.f - node.transform.f).abs() > crate::layout::EPS
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Dependencies {
    /// Per layer, only the units an authorized command edited. Ownership is
    /// merged into today's instance when the corresponding property is picked.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    override_units: BTreeMap<NodeId, BTreeSet<String>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    placements: BTreeMap<NodeId, Reserved>,
    /// Conversions and conditional spacing edits read layout inputs they
    /// need not overwrite. Preserve only those measured dependencies.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    layouts: BTreeMap<String, Option<layout::LayoutInput>>,
    positions: BTreeMap<NodeId, (Option<NodeId>, FractionalIndex)>,
    /// Older proposals have no library evidence. For new proposals an empty
    /// map means the recorded layers had no library affiliation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    libraries: Option<BTreeMap<NodeId, LibraryRef>>,
    #[serde(default)]
    references: BTreeMap<NodeId, Vec<NodeId>>,
    /// Compare the links themselves as well as the definitions on the other
    /// end. A later binding can change a layer without changing its raw fill.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    links: Option<BTreeMap<NodeId, Vec<Binding>>>,
    /// An instance also depends on its main's children. Share the definition
    /// snapshot across all instances instead of copying every materialization.
    /// A proposed main has an empty original subtree. Accepting the main
    /// first promotes it to the usual definition snapshot in after_commit.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    components: BTreeMap<NodeId, Vec<NodeId>>,
    /// Deleting a frame before its children move into a new component
    /// would also delete the children the proposal meant to preserve.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    replacements: BTreeMap<NodeId, NodeId>,
    definitions: BTreeMap<NodeId, Arc<Node>>,
    deletions: BTreeMap<NodeId, Vec<Arc<Node>>>,
}

impl Dependencies {
    /// A restore can recreate a deleted main under its original ID. Only the
    /// surviving Create owns its reservation. Index the selected inputs so
    /// a partial decision and a cold replay have the same operation identity.
    pub(super) fn placement_owners<'a, I>(&self, inputs: I) -> impl Fn(usize, NodeId) -> bool + use<I>
    where
        I: Iterator<Item = &'a Op> + Clone,
    {
        let mut last = BTreeMap::new();
        if !self.placements.is_empty() && inputs.clone().any(|op| matches!(op, Op::Delete { .. })) {
            for (i, op) in inputs.enumerate() {
                if let Op::Create { node } = op
                    && self.placements.contains_key(&node.id)
                {
                    last.insert(node.id, i);
                }
            }
        }
        move |i, id| last.get(&id).is_none_or(|&index| index == i)
    }

    pub(super) fn reserve(
        &mut self,
        original: Option<&Doc>,
        staged: &Doc,
        placements: Vec<(NodeId, Option<NodeId>)>,
        group: Option<NodeId>,
    ) {
        let mut occupied = crate::doc::Occupied::default();
        for (id, within) in placements {
            let Some(node) = staged.get(id) else { continue };
            let bounds = staged.placement_bounds(node);
            let cleared = if let (Some(doc), Some(parent)) = (original, node.parent) {
                occupied.measure(doc, parent, within, |_| false);
                occupied.overlapping(bounds).filter(|&other| other != id).collect()
            } else {
                vec![]
            };
            self.placements
                .insert(id, Reserved { bounds, relocated: false, within, group: group.zip(node.parent), cleared });
        }
    }

    fn remeasure_batch(&mut self, original: Option<&Doc>, doc: &Doc, ops: &[Op], owns: impl Fn(usize, NodeId) -> bool) {
        let measured: Vec<_> = ops
            .iter()
            .enumerate()
            .filter_map(|(i, op)| {
                let Op::Create { node } = op else { return None };
                if !owns(i, node.id) {
                    return None;
                }
                let group = self.placements.get(&node.id)?.group;
                Some((node, group, doc.placement_bounds(doc.get(node.id)?)))
            })
            .collect();
        let mut before = crate::doc::Occupied::default();
        let mut now = crate::doc::Occupied::default();
        for &(node, group, bounds) in &measured {
            let area = self.placements.get_mut(&node.id).unwrap();
            if !area.bounds.contains_rect(&bounds) {
                // A shared translation preserves existing overlaps in a
                // copied selection, but cannot authorize new ones.
                if group.is_some()
                    && measured.iter().any(|&(other, peer, b)| {
                        if other.id == node.id || group != peer {
                            return false;
                        }
                        let overlap = bounds.intersection(&b);
                        overlap.w > 0. && overlap.h > 0. && !area.bounds.contains_rect(&overlap)
                    })
                {
                    continue;
                }
                // Growth may reach a slot cleared by an earlier edit. Only
                // ignore obstacles that really left that area in this view.
                if let (Some(base), Some(parent)) = (original, node.parent) {
                    before.measure(base, parent, area.within, |_| false);
                    area.cleared = before.overlapping(bounds).filter(|&id| id != node.id).collect();
                    if !area.cleared.is_empty() {
                        now.measure(doc, parent, area.within, |_| false);
                        area.cleared.retain(|id| !now.overlapping(bounds).any(|other| other == *id));
                    }
                }
            }
            area.bounds = bounds;
        }
    }

    fn accepted_peer(&self, doc: &Doc, group: (NodeId, NodeId), id: NodeId) -> bool {
        self.placements.get(&id).is_some_and(|p| {
            !p.relocated
                && p.group == Some(group)
                && doc.get(id).is_some_and(|n| n.parent == Some(group.1) && doc.placement_bounds(n) == p.bounds)
        })
    }

    pub(super) fn check_placements(
        &self,
        doc: &Doc,
        staged: &Doc,
        tx: &mut Transaction,
        owns: impl Fn(usize, NodeId) -> bool,
    ) {
        if self.placements.is_empty() {
            return;
        }
        let mut groups = BTreeSet::new();
        for (i, op) in tx.ops.iter().enumerate() {
            if let Op::Create { node } = op
                && owns(i, node.id)
                && let Some(area) = self.placements.get(&node.id)
            {
                let bounds = (!(area.relocated && relocated(node, staged))).then_some(area.bounds);
                tx.placements.insert(node.id, crate::Placement::check(bounds, area.within, area.group.is_some()));
                groups.extend(area.group);
            }
        }
        // A copied selection can deliberately overlap. Only keep that
        // permission for a peer still in its reviewed position.
        if !groups.is_empty() {
            for (&id, area) in &self.placements {
                if area.group.is_some_and(|g| groups.contains(&g) && self.accepted_peer(doc, g, id)) {
                    tx.placements.insert(id, crate::Placement::check(Some(area.bounds), area.within, true));
                }
            }
        }
    }

    // Cache each original path once. A move of a containing frame can change
    // the meaning of an edit without changing the edited layer at all.
    fn record_path(&mut self, original: &Doc, id: NodeId) {
        let libraries = self.libraries.get_or_insert_default();
        for key in std::iter::once(id).chain(original.ancestors(id)) {
            let Some(n) = original.get(key) else { break };
            let std::collections::btree_map::Entry::Vacant(slot) = self.positions.entry(key) else { break };
            slot.insert((n.parent, n.index.clone()));
            if let Some(library) = n.library.as_deref() {
                libraries.insert(key, library.clone());
            }
        }
    }

    fn path_changed(&self, live: &Doc, id: NodeId) -> bool {
        std::iter::once(id).chain(live.ancestors(id)).any(|key| {
            let Some((parent, index)) = self.positions.get(&key) else { return false };
            live.get(key).is_none_or(|n| {
                n.parent != *parent
                    || n.index != *index
                    || self.libraries.as_ref().is_some_and(|libs| n.library.as_deref() != libs.get(&key))
            })
        })
    }

    /// Include saved drafts from before proposed components were tracked.
    /// An absent legacy main, with no proposal to create it, remains editable.
    pub fn record_new_components(&mut self, ops: &[Op]) {
        for op in ops {
            if let Op::Create { node } = op
                && node.kind == NodeKind::Component
                && !self.deletions.contains_key(&node.id)
            {
                self.components.entry(node.id).or_default();
            } else if let Op::Move { id, parent, .. } = op
                && self.components.get(parent).is_some_and(Vec::is_empty)
                && let Some((Some(previous), _)) = self.positions.get(id)
                && self.deletions.contains_key(previous)
            {
                self.replacements.insert(*previous, *parent);
            }
        }
    }

    /// Creating or swapping an instance requires its proposed main. An
    /// unrelated edit on the instance can still be accepted by itself.
    pub fn required_main(&self, op: &Op) -> Option<NodeId> {
        if let Op::Delete { id } = op {
            return self.replacements.get(id).copied();
        }
        if self.components.is_empty() {
            return None;
        }
        let main = match op {
            Op::Create { node } => node.instance.as_ref()?.component_id,
            Op::Set { path, value, .. } if path == "instance" => value.get("componentId")?.as_str()?.parse().ok()?,
            Op::Set { path, value, .. } if path == "instance.componentId" => value.as_str()?.parse().ok()?,
            _ => return None,
        };
        self.components.get(&main).is_some_and(Vec::is_empty).then_some(main)
    }

    fn record(&mut self, original: &Doc, staged: &Doc, op: &Op) {
        let id = op.target();
        let parent = match op {
            Op::Move { parent, .. } => Some(*parent),
            Op::Create { node } => {
                if let Some(area) = self.placements.get_mut(&node.id) {
                    area.relocated = relocated(node, staged);
                }
                node.parent
            }
            _ => None,
        };
        for target in [Some(id), parent].into_iter().flatten() {
            self.record_path(original, target);
        }
        if matches!(op, Op::Delete { .. }) && original.get(id).is_some() {
            self.deletions.entry(id).or_insert_with(|| {
                original.subtree(id).into_iter().map(|child| original.document().nodes[&child].clone()).collect()
            });
        }
        let links = self.links.get_or_insert_default();
        if let Some(node) = original.get(id) {
            let ids = linked(original, node);
            if !ids.is_empty() {
                links.insert(id, ids);
            }
        }
        let refs = references(original, staged, id);
        if !refs.is_empty() {
            self.references.insert(id, refs.clone());
        }
        self.remember_definitions(original, refs);
    }

    fn related(&self, node: &Node, refs: &mut Vec<NodeId>) {
        if let Some(tree) = self.components.get(&node.id) {
            refs.extend(tree.iter().skip(1).copied());
        }
        refs.extend(crate::refs_of(node).iter().filter_map(crate::Ref::node));
        refs.extend(node.instance_source.iter().flatten().copied());
        if node.variable.is_some() {
            refs.extend(node.parent);
        }
    }

    fn remember_definitions(&mut self, original: &Doc, mut refs: Vec<NodeId>) {
        while let Some(key) = refs.pop() {
            if let std::collections::btree_map::Entry::Vacant(slot) = self.definitions.entry(key)
                && let Some(n) = original.document().nodes.get(&key)
            {
                slot.insert(n.clone());
                self.record_path(original, key);
                if n.kind == NodeKind::Component {
                    self.components.insert(key, original.subtree(key));
                }
                self.related(n, &mut refs);
            }
        }
    }

    /// Why acceptance could overwrite a structural change. Both the read-only
    /// review check and the final locked decision consult the same evidence.
    pub fn conflict(&self, live: &Doc, staged: &Doc, op: &Op) -> Option<&'static str> {
        self.conflict_checker(live, staged, &[], &[])(0, op)
    }

    /// IDs freed by a reviewed subtree deletion. Only use after checking
    /// the stored subtree still matches the live one.
    pub fn deleted_ids(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        self.deletions.get(&id).into_iter().flatten().map(|node| node.id)
    }

    /// Check a sequence of inputs against a single read-only snapshot.
    pub fn conflict_checker<'a>(
        &self,
        live: &Doc,
        staged: &Doc,
        inputs: impl IntoIterator<Item = &'a Op, IntoIter: Clone>,
        order_links: &[(usize, usize)],
    ) -> impl FnMut(usize, &Op) -> Option<&'static str> {
        let mut occupied = crate::doc::Occupied::default();
        let mut seen = BTreeMap::new();
        let owns = self.placement_owners(inputs.into_iter());
        move |i, op| {
            if (!matches!(op, Op::Set { path, .. } if path == "transform")
                || order_links.binary_search_by_key(&i, |&(child, _)| child).is_err())
                && self.layout_conflict(live, op, &mut seen)
            {
                return Some("The layers used by this layout have changed.");
            }
            if let Op::Create { node } = op
                && owns(i, node.id)
                && let Some(area) = self.placements.get(&node.id)
                && !area.relocated
                && let Some(parent) = node.parent
            {
                occupied.measure(live, parent, area.within, |_| false);
                if occupied.overlapping(area.bounds).any(|id| {
                    id != node.id
                        && !area.cleared.contains(&id)
                        && !area.group.is_some_and(|g| self.accepted_peer(live, g, id))
                }) {
                    return Some("The space chosen for this layer is occupied.");
                }
            }
            self.structural_conflict(live, staged, op)
        }
    }

    fn structural_conflict(&self, live: &Doc, staged: &Doc, op: &Op) -> Option<&'static str> {
        let id = op.target();
        let parent = match op {
            Op::Move { parent, .. } => Some(*parent),
            Op::Create { node } => node.parent,
            _ => None,
        };
        if [Some(id), parent].into_iter().flatten().any(|target| self.path_changed(live, target)) {
            return Some("The layer, a parent or its library changed.");
        }
        if self.positions.contains_key(&id)
            && let Some(links) = &self.links
            && let Some(node) = live.get(id)
            && linked(live, node).as_slice() != links.get(&id).map(Vec::as_slice).unwrap_or_default()
        {
            return Some("The component, variable or style links changed.");
        }
        if let Some(nodes) = self.deletions.get(&id)
            && matches!(op, Op::Delete { .. })
            && (live.get(id).is_none()
                || live.subtree(id).len() != nodes.len()
                || nodes.iter().any(|n| live.get(n.id) != Some(n.as_ref())))
        {
            return Some("The proposed deletion includes a layer edited since the suggestion.");
        }
        let mut refs = self.references.get(&id).cloned().unwrap_or_else(|| references(live, staged, id));
        let mut seen = BTreeSet::new();
        while let Some(key) = refs.pop() {
            if seen.insert(key)
                && let Some(n) = self.definitions.get(&key)
            {
                if live.get(key) != Some(n.as_ref()) || self.path_changed(live, key) {
                    return Some("A referenced component, variable, style or library changed.");
                }
                if self.components.get(&key).is_some_and(|children| &live.subtree(key) != children) {
                    return Some("The contents of a referenced component changed.");
                }
                self.related(n, &mut refs);
            }
        }
        None
    }

    /// Move the baseline only across a confirmed part of this proposal. Never
    /// replace stale evidence with somebody else's edit to the same node.
    pub fn after_commit(&mut self, before: &Doc, after: &Doc) {
        self.replacements.retain(|_, main| before.get(*main).is_some() || after.get(*main).is_none());
        self.advance_layouts(before, after);
        for (&id, position) in &mut self.positions {
            let (Some(old), Some(new)) = (before.get(id), after.get(id)) else { continue };
            if let Some(links) = &mut self.links
                && (!std::ptr::eq(old, new) || links.contains_key(&id))
                && linked(before, old).as_slice() == links.get(&id).map(Vec::as_slice).unwrap_or_default()
            {
                let updated = linked(after, new);
                if updated.is_empty() {
                    links.remove(&id);
                } else {
                    links.insert(id, updated);
                }
            }
            if std::ptr::eq(old, new) {
                continue;
            }
            if old.parent == position.0 && old.index == position.1 {
                *position = (new.parent, new.index.clone());
            }
            if let Some(libraries) = &mut self.libraries
                && old.library.as_deref() == libraries.get(&id)
            {
                if let Some(lib) = new.library.as_deref() {
                    libraries.insert(id, lib.clone());
                } else {
                    libraries.remove(&id);
                }
            }
            if let Some(value) = self.definitions.get_mut(&id)
                && value.as_ref() == old
            {
                *value = after.document().nodes[&id].clone();
            }
        }
        let mut added: Vec<_> = self
            .references
            .values()
            .flatten()
            .filter(|id| before.get(**id).is_none() && after.get(**id).is_some())
            .copied()
            .collect();
        for (&id, children) in &mut self.components {
            if before.subtree(id) == *children {
                *children = after.subtree(id);
                added.extend(children.iter().filter(|id| before.get(**id).is_none()).copied());
            }
        }
        self.remember_definitions(after, added);
        for (&id, nodes) in &mut self.deletions {
            // One accepted operation may have removed a child of a pending
            // deletion. An already changed subtree must remain a conflict.
            if before.subtree(id).len() == nodes.len() && nodes.iter().all(|n| before.get(n.id) == Some(n.as_ref())) {
                *nodes = after.subtree(id).into_iter().map(|child| after.document().nodes[&child].clone()).collect();
            }
        }
    }

    /// Keep the original evidence reachable from unresolved inputs, including
    /// paths that no longer exist in the live document. A settled deletion's
    /// potentially large subtree already lives in its inverse.
    pub(super) fn retain_for(&mut self, inputs: &[Op], batches: &[usize]) {
        self.retain_layouts(inputs, batches);
        let mut paths: BTreeSet<_> = inputs.iter().map(Op::target).collect();
        self.override_units.retain(|id, _| paths.contains(id));
        if !self.placements.is_empty() {
            let groups: BTreeSet<_> = paths.iter().filter_map(|id| self.placements.get(id)?.group).collect();
            self.placements.retain(|id, p| paths.contains(id) || p.group.is_some_and(|g| groups.contains(&g)));
        }
        self.deletions.retain(|id, _| paths.contains(id));
        self.replacements.retain(|id, _| paths.contains(id));
        if let Some(links) = &mut self.links {
            links.retain(|id, _| paths.contains(id));
        }
        // Old proposals without a reference index must keep all definitions.
        if !self.references.is_empty() {
            self.references.retain(|id, _| paths.contains(id));
            let mut needed = BTreeSet::new();
            let mut refs: Vec<_> = self.references.values().flatten().copied().collect();
            while let Some(id) = refs.pop() {
                if needed.insert(id)
                    && let Some(node) = self.definitions.get(&id)
                {
                    self.related(node, &mut refs);
                }
            }
            self.definitions.retain(|id, _| needed.contains(id));
            self.components.retain(|id, _| needed.contains(id));
        }
        paths.extend(self.definitions.keys().copied());
        paths.extend(inputs.iter().filter_map(|op| match op {
            Op::Move { parent, .. } => Some(*parent),
            Op::Create { node } => node.parent,
            _ => None,
        }));
        let mut todo: Vec<_> = paths.iter().copied().collect();
        while let Some(id) = todo.pop() {
            if let Some(&(Some(parent), _)) = self.positions.get(&id)
                && paths.insert(parent)
            {
                todo.push(parent);
            }
        }
        for area in self.placements.values_mut() {
            area.cleared.retain(|id| paths.contains(id));
        }
        self.positions.retain(|id, _| paths.contains(id));
        if let Some(libraries) = &mut self.libraries {
            libraries.retain(|id, _| paths.contains(id));
        }
    }
}

fn linked(doc: &Doc, node: &Node) -> Vec<Binding> {
    let mut out = Vec::new();
    if let Some(instance) = &node.instance {
        out.push(Binding::Component(instance.component_id));
    }
    out.extend(node.instance_source.iter().flatten().map(|id| Binding::Source(*id)));
    out.extend(node.bound_variables.iter().flatten().map(|(path, id)| Binding::Variable(path.clone(), *id)));
    if let Some(styles) = &node.styles {
        out.extend(styles.links().map(|(slot, id, _)| Binding::Style(slot.into(), id)));
    }
    if !out.is_empty() || node.explicit_variable_modes.is_some() {
        out.extend(doc.mode_context(Some(node.id)).into_iter().map(|(col, mode)| Binding::Mode(col, mode)));
    }
    out
}

fn references(base: &Doc, staged: &Doc, id: NodeId) -> Vec<NodeId> {
    let mut refs = BTreeSet::new();
    for node in [base, staged].into_iter().filter_map(|d| d.get(id)) {
        refs.extend(crate::refs_of(node).iter().filter_map(crate::Ref::node));
        refs.extend(node.instance_source.iter().flatten().copied());
    }
    refs.into_iter().collect()
}

impl Draft {
    /// Measure the reservation at the command that placed it. A subsequent
    /// explicit resize or text override is a separate review decision.
    pub(super) fn remeasure_placements(&mut self) {
        if self.dependencies.placements.is_empty() {
            return;
        }
        // Appending free instances cannot affect boards already on the page.
        // They and the last command before them share the final measurement.
        let mut end = self.input.len();
        for &len in self.batch_lengths.iter().rev() {
            end -= len;
            if !self.input[end..end + len].iter().all(|op| {
                matches!(op, Op::Create { node }
                if node.kind == NodeKind::Instance && self.dependencies.placements.contains_key(&node.id))
            }) {
                break;
            }
        }
        let (earlier, recent) = self.input.split_at(end);
        let original = self.original.as_deref();
        let owns = self.dependencies.placement_owners(self.input.iter());
        self.dependencies.remeasure_batch(original, &self.doc, recent, |i, id| owns(end + i, id));
        // Reconstruct earlier boxes only on font changes with intervening
        // edits. Replaying inputs never searches for a different location.
        let Some(original) = original else { return };
        let Some(last) = earlier.iter().rposition(|op| {
            matches!(op,
            Op::Create { node } if self.dependencies.placements.contains_key(&node.id))
        }) else {
            return;
        };
        let mut view = original.clone();
        let mut offset = 0;
        for &len in &self.batch_lengths {
            let batch = &self.input[offset..offset + len];
            let mut tx = Transaction::new(batch.to_vec(), Actor::System, "Refresh placement");
            self.dependencies.apply_overrides(&view, &mut tx);
            if view.apply(tx).is_err() {
                // Keep the original proof if the prefix can no longer be solved.
                break;
            }
            self.dependencies.remeasure_batch(Some(original), &view, batch, |i, id| owns(offset + i, id));
            offset += len;
            if offset > last {
                break;
            }
        }
    }

    /// Keep a shared input snapshot only while the worker is staging batches.
    pub fn tracked(base: &Doc) -> Self {
        let mut d = Self::new(base);
        d.original = Some(Arc::new(base.clone()));
        d
    }

    pub fn finish_staging(&mut self) {
        let Some(original) = self.original.take() else { return };
        for op in &self.input {
            self.dependencies.record(&original, &self.doc, op);
        }
        self.dependencies.record_new_components(&self.input);
        // Different property paths may overlap. Always compare to the original,
        // never to an earlier batch of this proposal.
        for (id, paths) in &mut self.base {
            if let Some(node) = original.get(*id) {
                let value = serde_json::to_value(node).expect("node serializes");
                for (path, v) in paths {
                    *v = crate::path::get(&value, path);
                }
            }
        }
    }

    pub fn dependencies(&self) -> &Dependencies {
        &self.dependencies
    }

    /// Restore after replay or partial review. A replay over today's design
    /// cannot establish what the user had when the suggestion was made.
    pub fn restore_evidence(&mut self, base: &BaseValues, dependencies: Dependencies) {
        self.dependencies = dependencies;
        for (id, paths) in &mut self.base {
            for (path, v) in paths {
                if let Some(original) = base.get(id).and_then(|m| m.get(path)) {
                    v.clone_from(original);
                }
            }
        }
    }

    pub fn check_inputs<'a>(
        &self,
        live: &Doc,
        ops: impl IntoIterator<Item = &'a Op, IntoIter: Clone>,
    ) -> Result<(), DocError> {
        let ops = ops.into_iter();
        let links =
            if self.changes.moved.is_empty() { vec![] } else { Self::order_links(&self.input, &self.batch_lengths) };
        let mut conflict = self.dependencies.conflict_checker(live, &self.doc, ops.clone(), &links);
        let mut mains = BTreeSet::new();
        let mut required = vec![];
        for (i, op) in ops.enumerate() {
            let id = op.target();
            if let Op::Create { node } = op
                && node.kind == NodeKind::Component
            {
                mains.insert(id);
            }
            if let Some(main) = self.dependencies.required_main(op) {
                required.push((i, id, main));
            }
            let changed = if let Op::Set { path, value: requested, .. } = op
                && let Some(value) = self.base.get(&id).and_then(|m| m.get(path.as_ref()))
            {
                let Some(node) = live.get(id) else {
                    return Err(DocError {
                        code: "not_found".into(),
                        op_index: i,
                        message: format!("layer {id} was removed"),
                    });
                };
                if self.lost_instance_edit(node, path, requested, value) {
                    return Err(DocError {
                        code: "conflict".into(),
                        op_index: i,
                        message: format!("Layer {id} needs its instance property change. Include both in review."),
                    });
                }
                crate::path::get(&serde_json::to_value(node).expect("node serializes"), path) != *value
            } else {
                false
            };
            let problem = conflict(i, op);
            if changed || problem.is_some() {
                return Err(DocError {
                    code: "conflict".into(),
                    op_index: i,
                    message: format!("layer {id}: {}", problem.unwrap_or("A suggested property has changed.")),
                });
            }
        }
        // Inputs within a single transaction may use forward references.
        for (op_index, layer, main) in required {
            if !mains.contains(&main) {
                return Err(DocError {
                    code: "conflict".into(),
                    op_index,
                    message: format!(
                        "Layer {layer} needs component {main}. Accept the component first or include both."
                    ),
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
