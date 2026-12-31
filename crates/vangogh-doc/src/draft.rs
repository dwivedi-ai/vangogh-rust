mod dependencies;
use crate::doc::{Applied, ChangeSummary, Doc, DocError};
use crate::ops::{Actor, Op, Transaction};
pub use dependencies::Dependencies;
use std::collections::{BTreeMap, BTreeSet};
use vangogh_schema::{NodeId, NodeKind};

/// Property values before a draft changed them: node → path → value. Lets reviewers see when
/// someone edited the same property after the suggestion was made (a conflict).
pub type BaseValues = BTreeMap<NodeId, BTreeMap<String, serde_json::Value>>;

/// Part of a suggestion to accept or reject: a layer, optionally only some of its properties.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Pick {
    pub id: NodeId,
    /// Property paths (e.g. "fills", "size"); a path also selects its sub-paths ("size" → "size.w").
    /// None = every change to the layer.
    #[serde(default)]
    #[ts(optional = nullable)]
    pub paths: Option<Vec<String>>,
}

/// Split staged ops into (picked, rest), keeping their order. Changes the picked ones depend on
/// come along: picking a layer the draft created also picks the draft-created layers above it
/// (its parents must exist) and inside it (it is accepted whole).
pub fn pick_ops(ops: &[Op], picks: &[Pick]) -> (Vec<Op>, Vec<Op>) {
    ops.iter().cloned().partition(pick_filter(ops, picks))
}

fn pick_filter<'a>(ops: &[Op], picks: &'a [Pick]) -> impl Fn(&Op) -> bool + use<'a> {
    fn selected(paths: &[String], path: &str) -> bool {
        paths.iter().any(|p| path == p || path.strip_prefix(p).is_some_and(|s| s.starts_with('.')))
    }
    let created: BTreeMap<NodeId, Option<NodeId>> = ops
        .iter()
        .filter_map(|op| match op {
            Op::Create { node } => Some((node.id, node.parent)),
            _ => None,
        })
        .collect();
    let direct: BTreeMap<NodeId, Option<&Vec<String>>> = picks.iter().map(|p| (p.id, p.paths.as_ref())).collect();
    let matches = |op: &Op| match op {
        Op::Set { id, path, .. } => direct.get(id).is_some_and(|paths| paths.is_some_and(|p| selected(p, path))),
        _ => false,
    };
    let matched: BTreeSet<_> = ops.iter().filter(|op| matches(op)).map(Op::target).collect();
    // Only new trees are indivisible. Picking an existing frame's opacity
    // must not also pick a proposed child, or a deletion of that frame.
    let mut children = BTreeMap::<NodeId, Vec<NodeId>>::new();
    for (&child, &parent) in &created {
        if let Some(id) = parent {
            children.entry(id).or_default().push(child);
        }
    }
    let mut whole = BTreeSet::new();
    let mut todo: Vec<_> =
        direct.iter().filter_map(|(&id, paths)| (paths.is_none() || matched.contains(&id)).then_some(id)).collect();
    while let Some(id) = todo.pop() {
        if let Some(&parent) = created.get(&id)
            && whole.insert(id)
        {
            todo.extend(parent);
            todo.extend(children.get(&id).into_iter().flatten().copied());
        }
    }
    move |op: &Op| -> bool {
        let id = op.target();
        if whole.contains(&id) {
            return true;
        }
        match direct.get(&id) {
            None => false,
            Some(None) => true,
            Some(Some(paths)) => match op {
                Op::Set { path, .. } => selected(paths, path),
                Op::Move { .. } => matched.contains(&id),
                _ => false,
            },
        }
    }
}

/// Recover historical decisions without interpreting every derived edit as
/// an approval. Only an exact committed write can resolve a difference between
/// the direct pick and today's ownership. Count repeats, since a wrapper can
/// write the same transform as a separately picked position.
fn reconcile_links(input: &[Op], links: &mut Vec<(usize, usize)>, picked: impl Fn(&Op) -> bool, committed: &[Op]) {
    #[derive(Hash, Eq, PartialEq)]
    enum Edit<'a> {
        Move(NodeId, NodeId, &'a str),
        Set(NodeId, &'a str, &'a serde_json::Value),
    }
    fn edit(op: &Op) -> Option<Edit<'_>> {
        match op {
            Op::Move { id, parent, index } => Some(Edit::Move(*id, *parent, &index.0)),
            Op::Set { id, path, value, .. } => Some(Edit::Set(*id, path, value)),
            _ => None,
        }
    }
    let mut balance = std::collections::HashMap::new();
    for &(i, owner) in links.iter() {
        if picked(&input[i]) != picked(&input[owner])
            && let Some(key) = edit(&input[i])
        {
            balance.insert(key, 0_isize);
        }
    }
    if balance.is_empty() {
        return;
    }
    // Count committed occurrences minus those claimed by the current split.
    for key in committed.iter().filter_map(edit) {
        if let Some(count) = balance.get_mut(&key) {
            *count += 1;
        }
    }
    let mut owners = links.iter().peekable();
    for (i, op) in input.iter().enumerate() {
        let owner = owners.next_if(|&&(child, _)| child == i).map_or(i, |&(_, owner)| owner);
        if picked(&input[owner])
            && let Some(count) = edit(op).and_then(|key| balance.get_mut(&key))
        {
            *count -= 1;
        }
    }
    links.retain(|&(i, owner)| {
        let direct = picked(&input[i]);
        if direct != picked(&input[owner])
            && let Some(count) = edit(&input[i]).and_then(|key| balance.get_mut(&key))
            && *count != 0
            && direct == (*count > 0)
        {
            *count -= count.signum();
            return false;
        }
        true
    });
}

/// A private working copy of a document where changes are staged as a suggestion
/// (e.g. by an AI run) before anyone accepts them.
///
/// The working copy shares every layer and child list it doesn't change with the document it was
/// made from ([`Doc`] is copy-on-write), so making one copies a few hundred chunk pointers per
/// 100k layers.
/// Accepting replays the suggestion's own ops (its input, not the geometry `Doc::apply`
/// derived from them, H1 R8) onto the live document as one transaction, so it is validated
/// against whatever the live document looks like *now* and laid out there.
#[derive(Debug, Clone)]
pub struct Draft {
    original: Option<std::sync::Arc<Doc>>,
    dependencies: Dependencies,
    doc: Doc,
    base_version: u64,
    /// The ops the suggestion was made of.
    input: Vec<Op>,
    batch_lengths: Vec<usize>,
    /// `input` plus the derived geometry ops `Doc::apply` added (what the view shows).
    ops: Vec<Op>,
    stamp: std::sync::OnceLock<Option<String>>,
    changes: ChangeSummary,
    base: BaseValues,
}

impl Draft {
    pub fn new(base: &Doc) -> Draft {
        Draft {
            original: None,
            dependencies: Dependencies::default(),
            doc: base.clone(),
            base_version: base.version(),
            input: vec![],
            batch_lengths: vec![],
            ops: vec![],
            stamp: Default::default(),
            changes: ChangeSummary::default(),
            base: BaseValues::new(),
        }
    }

    /// Resolve dependencies across the entire suggestion, then preserve each staging boundary.
    pub fn split(&self, picks: &[Pick]) -> (Vec<Vec<Op>>, Vec<Vec<Op>>) {
        Self::split_staged(&self.input, &self.batch_lengths, &self.ops, picks)
    }

    /// Select from stored inputs without applying unrelated, potentially
    /// conflicting edits to a document first. Batch lengths cover all inputs.
    pub fn split_inputs(input: &[Op], batch_lengths: &[usize], picks: &[Pick]) -> (Vec<Vec<Op>>, Vec<Vec<Op>>) {
        Self::split_staged(input, batch_lengths, input, picks)
    }

    /// Input index → the edit that owns it. A conversion can reverse
    /// the child indices and flip reverseZ together. Replaying either alone
    /// changes the picture. A new wrapper or component changes the coordinate
    /// space. A move into an existing parent belongs to the corresponding
    /// local position. Deleting a replaced frame is a separate decision.
    /// Keep this local to a command, including when it removes several stacks.
    pub fn order_links(input: &[Op], batch_lengths: &[usize]) -> Vec<(usize, usize)> {
        let mut links = vec![];
        let mut roles = BTreeMap::new();
        let mut end = 0;
        for &len in batch_lengths {
            let start = end;
            end += len;
            let batch = &input[start..end];
            if len < 2 || !batch.iter().any(|op| matches!(op, Op::Move { .. })) {
                continue;
            }
            let layouts: BTreeMap<_, _> = batch
                .iter()
                .enumerate()
                .filter_map(|(i, op)| match op {
                    Op::Set { id, path, .. } if path == "autoLayout" => Some((*id, i)),
                    Op::Create { node } => Some((node.id, i)),
                    _ => None,
                })
                .collect();
            let mut affected = BTreeMap::new();
            for (i, op) in batch.iter().enumerate() {
                match op {
                    Op::Move { id, parent, .. } => {
                        if let Some(&owner) = layouts.get(parent) {
                            affected.insert(*parent, owner);
                            affected.entry(*id).or_insert(owner);
                        } else if Self::writes_position(batch, i, *id) {
                            affected.insert(*id, i + 1);
                        }
                    }
                    // Dropping into a flow with Ignore auto layout on
                    // requires the flag even if local coordinates match.
                    Op::Set { id, path, value, .. } if path == "layout" && value["absolute"] == true => {
                        affected.entry(*id).or_insert(i);
                    }
                    _ => {}
                }
            }
            for (i, op) in batch.iter().enumerate() {
                let owner = match op {
                    Op::Move { id, parent, .. } => layouts.get(parent).or_else(|| affected.get(id)).copied(),
                    Op::Set { id, path, .. } if path == "layout" => affected.get(id).copied().filter(|&k| k != i),
                    Op::Set { id, path, .. } => {
                        let Some(&k) = affected.get(id) else { continue };
                        let Op::Create { node } = &batch[k] else { continue };
                        if node.id == *id {
                            continue;
                        }
                        // Only a role assigned by this wrapper belongs to it.
                        // A standalone mask or rename remains independent.
                        match (node.kind, path.as_ref()) {
                            (_, "transform") => Some(k),
                            (NodeKind::Group, "mask") | (NodeKind::ComponentSet, "name" | "component") => {
                                roles.insert((*id, path), start + k);
                                None
                            }
                            _ => None,
                        }
                    }
                    _ => None,
                };
                if let Some(owner) = owner {
                    links.push((start + i, start + owner));
                }
            }
        }
        if !roles.is_empty() {
            // A field is one review decision even when written again. A
            // later mask type alone could clip siblings outside its group.
            for (i, op) in input.iter().enumerate() {
                if let Op::Set { id, path, .. } = op
                    && let Some(&owner) = roles.get(&(*id, path))
                {
                    links.push((i, owner));
                }
            }
            links.sort_unstable();
        }
        links
    }

    fn writes_position(ops: &[Op], i: usize, id: NodeId) -> bool {
        matches!(ops.get(i + 1), Some(Op::Set { id: child, path, .. }) if child == &id && path == "transform")
    }

    /// Keep structural edits and independently pickable properties. Positions
    /// in a wrapper's new coordinate space belong to the wrapper itself.
    pub fn direct_inputs<'a>(input: &'a [Op], batches: &[usize]) -> impl Iterator<Item = (usize, &'a Op)> + use<'a> {
        let mut links = Self::order_links(input, batches).into_iter().peekable();
        input
            .iter()
            .enumerate()
            .filter(move |(i, op)| links.next_if(|(child, _)| child == i).is_none() || !matches!(op, Op::Set { .. }))
    }

    /// The preview supplies the creation graph, including children a
    /// component instance materialized before a later batch edited them.
    /// Only original inputs are replayed. Derived geometry is recalculated.
    pub fn split_staged(
        input: &[Op],
        batch_lengths: &[usize],
        preview: &[Op],
        picks: &[Pick],
    ) -> (Vec<Vec<Op>>, Vec<Vec<Op>>) {
        Self::split_decision(input, batch_lengths, preview, picks, None)
    }

    /// A journal replay may be recovering picks made before wrapper positions
    /// and moves were linked. Only that replay has an authoritative commit.
    pub fn split_decision(
        input: &[Op],
        batch_lengths: &[usize],
        preview: &[Op],
        picks: &[Pick],
        committed: Option<&[Op]>,
    ) -> (Vec<Vec<Op>>, Vec<Vec<Op>>) {
        let selected = pick_filter(preview, picks);
        let mut links = Self::order_links(input, batch_lengths);
        if let Some(committed) = committed
            && !links.is_empty()
        {
            reconcile_links(input, &mut links, &selected, committed);
        }
        let mut links = links.into_iter().peekable();
        let mut ops = input.iter().enumerate();
        let (mut picked, mut rest) = (vec![], vec![]);
        for &len in batch_lengths {
            let (mut a, mut b) = (vec![], vec![]);
            for (i, op) in ops.by_ref().take(len) {
                let owner = links.next_if(|&(child, _)| child == i).map_or(i, |(_, owner)| owner);
                if selected(&input[owner]) {
                    a.push(op.clone());
                } else {
                    b.push(op.clone());
                }
            }
            if !a.is_empty() {
                picked.push(a);
            }
            if !b.is_empty() {
                rest.push(b);
            }
        }
        (picked, rest)
    }

    /// Rebase a flat list of independent edits, skipping those that no longer apply.
    pub fn rebase(live: &Doc, ops: &[Op], keep: &BaseValues) -> (Draft, usize) {
        Self::rebase_batches(live, ops.iter().cloned().map(|op| vec![op]), keep)
    }

    /// Re-stage the remaining batches after a review. Only split a batch into individual
    /// operations if it conflicts, so unrelated changes in that batch remain reviewable.
    pub fn rebase_batches(live: &Doc, batches: impl IntoIterator<Item = Vec<Op>>, keep: &BaseValues) -> (Draft, usize) {
        Self::rebuild(live, batches, keep, None)
    }

    /// A review must retain unresolved inputs even when their target has
    /// disappeared. Keep those rows in the staged preview for explicit
    /// rejection or retargeting. Only valid operations affect the private view.
    pub fn restage(
        live: &Doc,
        batches: Vec<Vec<Op>>,
        keep: &BaseValues,
        evidence: &Dependencies,
        before_commit: Option<&Doc>,
    ) -> (Draft, usize) {
        if batches.is_empty() {
            return (Self::new(live), 0);
        }
        let mut dependencies = evidence.clone();
        if let Some(before) = before_commit {
            dependencies.after_commit(before, live);
        }
        let (mut draft, unresolved) = Self::rebuild(live, batches, keep, Some(dependencies));
        // A wrapper's local coordinates and an independent move can write
        // the same field. Advance it only across our own confirmed edit.
        if let Some(before) = before_commit {
            let moving: BTreeSet<_> = draft.changes.moved.iter().copied().collect();
            for (&id, paths) in &mut draft.base {
                if let Some(base) = paths.get_mut("transform")
                    && let (Some(was), Some(now)) = (before.get(id), live.get(id))
                    && (was.parent != now.parent || moving.contains(&id))
                    && was.transform != now.transform
                    && serde_json::to_value(was.transform).expect("valid transform") == *base
                {
                    *base = serde_json::to_value(now.transform).expect("valid transform");
                }
            }
        }
        (draft, unresolved)
    }

    fn rebuild(
        live: &Doc,
        batches: impl IntoIterator<Item = Vec<Op>>,
        keep: &BaseValues,
        mut evidence: Option<Dependencies>,
    ) -> (Draft, usize) {
        let mut d = evidence.as_ref().map_or_else(|| Draft::new(live), |e| Draft::reviewing(live, e));
        let mut dropped = 0;
        let retain = evidence.is_some();
        let mut seen = BTreeMap::new();
        for batch in batches {
            if let Some(prior) = &mut evidence {
                prior.restage_layouts(d.view(), &batch, &mut seen);
            }
            if batch.len() > 1 && d.apply(Transaction::new(batch.clone(), Actor::System, "rebase")).is_ok() {
                continue;
            }
            let start = d.batch_lengths.len();
            let count = batch.len();
            for op in batch {
                if d.apply(Transaction::new(vec![op.clone()], Actor::System, "rebase")).is_err() {
                    dropped += 1;
                    if retain {
                        if let Op::Set { id, path, .. } = &op
                            && let Some(value) = keep.get(id).and_then(|m| m.get(path.as_ref()))
                        {
                            d.base.entry(*id).or_default().insert(path.to_string(), value.clone());
                        }
                        d.input.push(op.clone());
                        d.ops.push(op);
                    }
                }
            }
            if retain && count > 0 {
                d.batch_lengths.truncate(start);
                d.batch_lengths.push(count);
            }
        }
        for (id, paths) in keep {
            for (path, v) in paths {
                if let Some(entry) = d.base.get_mut(id).and_then(|m| m.get_mut(path)) {
                    *entry = v.clone();
                }
            }
        }
        if let Some(mut prior) = evidence {
            prior.retain_for(&d.input, &d.batch_lengths);
            d.dependencies = prior;
        }
        (d, dropped)
    }

    /// Values the staged `set` ops replaced, as they were when first changed.
    pub fn base_values(&self) -> &BaseValues {
        &self.base
    }

    /// The draft's view of the document (base + staged changes).
    pub fn view(&self) -> &Doc {
        &self.doc
    }

    pub fn base_version(&self) -> u64 {
        self.base_version
    }

    /// Stable identity of this preview within its source file. Only the
    /// rendered changes matter, including derived geometry. Repeated reads
    /// should not serialize an unchanged draft.
    pub fn stamp(&self) -> Option<&str> {
        self.stamp.get_or_init(|| Self::stamp_for(self.base_version, &self.ops)).as_deref()
    }

    /// Also used when checking a detached preview against the live base.
    pub fn stamp_for(version: u64, ops: &[Op]) -> Option<String> {
        use sha2::{Digest, Sha256};
        let mut hash = std::io::BufWriter::new(Sha256::new());
        serde_json::to_writer(&mut hash, &(version, ops)).ok()?;
        Some(format!("{:x}", hash.into_inner().ok()?.finalize()))
    }

    fn append_preview(&mut self, ops: &[Op]) {
        self.stamp.take();
        self.ops.extend_from_slice(ops);
    }

    /// Everything staged: the suggestion's ops and the geometry derived from them in the draft
    /// (applied to the base document, they give the draft's view).
    pub fn staged_ops(&self) -> &[Op] {
        &self.ops
    }

    /// The suggestion's own ops (what accepting replays; derived geometry is recomputed).
    pub fn input_ops(&self) -> &[Op] {
        &self.input
    }

    /// Input operations per transaction, in staging order.
    pub fn batch_lengths(&self) -> &[usize] {
        &self.batch_lengths
    }

    /// Everything the suggestion changed so far (for highlighting suggestions); layers that only
    /// moved because of derived geometry (auto layout, group boxes, text boxes) aren't listed.
    pub fn changes(&self) -> &ChangeSummary {
        &self.changes
    }

    pub fn is_empty(&self) -> bool {
        self.input.is_empty()
    }

    pub fn apply(&mut self, mut tx: Transaction) -> Result<Applied, DocError> {
        // Only the command planner knows which writes are generated metadata.
        // Recreate them for the selected properties when replaying a draft.
        let (authored, recorded) = tx.recorded_overrides.take().unwrap_or_else(|| {
            let len = tx.ops.len();
            self.dependencies.apply_overrides(&self.doc, &mut tx);
            (len, BTreeMap::new())
        });
        let mut layouts = vec![];
        let group = tx.placement_group();
        let placements: Vec<_> = tx.placements.iter().map(|(&id, p)| (id, p.within)).collect();
        // The values the suggestion's sets replace (layers it created have none); the first
        // one per property is kept.
        let mut replaced = vec![];
        for (i, op) in tx.ops.iter().take(authored).enumerate() {
            if Dependencies::layout_input(self.original.as_deref(), &self.doc, &tx, i, op) {
                layouts.push(i);
            }
            if let Op::Set { id, path, .. } = op
                && !self.changes.created.contains(id)
                && let Some(node) = self.doc.get(*id)
            {
                let value = serde_json::to_value(node).expect("nodes serialize");
                replaced.push((*id, path.to_string(), crate::path::get(&value, path)));
            }
        }
        // A previous batch might have made this conversion safe. The first
        // batch already shares its exact input document with the draft.
        let spacing = tx.spacing;
        let before = (!layouts.is_empty()
            && self.original.as_ref().map_or(spacing.is_some(), |_| !self.input.is_empty()))
        .then(|| self.doc.clone());
        let (applied, len) = self.doc.apply_inputs(tx, true)?;
        self.dependencies.remember_overrides(recorded);
        // The input prefix now contains the exact positions that will be
        // previewed. The derived suffix stays out of the replay inputs.
        let input = &applied.tx.ops[..authored.min(len)];
        if !placements.is_empty() {
            self.dependencies.reserve(self.original.as_deref(), &self.doc, placements, group);
        }
        // A wrapper can reparent a whole selection. Index prior moves and
        // independent positions once, without counting wrapper coordinates.
        let mut moved = BTreeMap::new();
        let mut positions = BTreeMap::new();
        if !self.changes.moved.is_empty() && !layouts.is_empty() {
            for (_, op) in Self::direct_inputs(&self.input, &self.batch_lengths) {
                match op {
                    Op::Move { id, parent, index } => *moved.entry((id, parent, index)).or_default() += 1,
                    Op::Set { id, path, .. } if path == "transform" => *positions.entry(*id).or_default() += 1,
                    _ => {}
                }
            }
        }
        for i in layouts {
            let op = &input[i];
            // Most conversions are a frame's first layout edit. Only look
            // back through earlier batches if that frame was already edited.
            let prior = match op {
                Op::Move { id, parent, index } => moved.get(&(id, parent, index)).copied().unwrap_or_default(),
                _ if !self.changes.updated.contains_key(&op.target()) => 0,
                Op::Set { id, path, .. } if path == "transform" && !self.changes.moved.is_empty() => {
                    positions.get(id).copied().unwrap_or_default()
                }
                Op::Set { id, path, .. } if spacing.is_some() => {
                    self.changes.updated[id].iter().filter(|p| *p == path).count()
                }
                _ => self.input.iter().filter(|p| *p == op).count(),
            };
            let original = self.original.as_deref().or(before.as_ref());
            self.dependencies.preserve_layout(original, before.as_ref(), &self.doc, op, prior, spacing);
        }
        for (id, path, value) in replaced {
            self.base.entry(id).or_default().entry(path).or_insert(value);
        }
        // Derived geometry only sets properties, so it adds nothing but `updated` entries.
        let c = &applied.changes;
        self.changes.created.extend(&c.created);
        self.changes.deleted.extend(&c.deleted);
        self.changes.moved.extend(&c.moved);
        for op in input {
            if let Op::Set { id, path, .. } = op {
                self.changes.updated.entry(*id).or_default().push(path.clone());
            }
        }
        self.append_preview(&applied.tx.ops);
        if !input.is_empty() {
            self.batch_lengths.push(input.len());
        }
        self.input.extend_from_slice(input);
        Ok(applied)
    }

    /// Refresh only the view and the derived suffix sent to reviewers.
    /// Acceptance and undo still replay just the authored input batches.
    pub fn remeasure_text(&mut self) -> Result<Vec<Op>, DocError> {
        let applied = self.doc.remeasure_text(None)?;
        // Glyph ink can change outside a fixed box even without a size edit.
        self.remeasure_placements();
        let Some(applied) = applied else { return Ok(vec![]) };
        if self.is_empty() {
            // A read-only run must never publish a draft.
            return Ok(vec![]);
        }
        self.append_preview(&applied.tx.ops);
        Ok(applied.tx.ops)
    }

    /// Commit the suggestion to `live` as a single transaction (laid out there).
    pub fn accept(&self, live: &mut Doc, actor: Actor, label: impl Into<String>) -> Result<Applied, DocError> {
        self.check_inputs(live, &self.input)?;
        let base = live.version();
        let mut seen = BTreeMap::new();
        let owns = self.dependencies.placement_owners(self.input.iter());
        let mut offset = 0;
        live.apply_batches(Transaction::new(self.input.clone(), actor, label), &self.batch_lengths, |doc, tx| {
            self.dependencies.check_placements(doc, &self.doc, tx, |i, id| owns(offset + i, id));
            offset += tx.ops.len();
            self.dependencies.apply_overrides(doc, tx);
            self.dependencies.check_layouts(doc, tx, doc.version() != base, &mut seen)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::History;
    use vangogh_schema::{Node, NodeId, NodeKind};

    #[test]
    fn draft_is_isolated_until_accepted() {
        let mut live = Doc::new_with_page("Page 1");
        let p = live.pages()[0];
        let mut draft = Draft::new(&live);
        let n = Node::new(NodeId::new(9, 1), NodeKind::Rectangle, Some(p), draft.view().index_for_append(p), "AI box");
        draft.apply(Transaction::new(vec![Op::create(n)], Actor::Agent { run_id: "r1".into() }, "stage")).unwrap();
        assert!(live.get(NodeId::new(9, 1)).is_none());
        assert!(draft.view().get(NodeId::new(9, 1)).is_some());
        assert_eq!(draft.changes().created, vec![NodeId::new(9, 1)]);

        let applied = draft.accept(&mut live, Actor::Agent { run_id: "r1".into() }, "Accept suggestion").unwrap();
        assert!(live.get(NodeId::new(9, 1)).is_some());
        let mut h = History::new(100);
        h.record(&applied);
        h.undo(&mut live, Actor::System).unwrap().unwrap();
        assert!(live.get(NodeId::new(9, 1)).is_none());
        h.redo(&mut live, Actor::System).unwrap().unwrap();
        assert!(live.get(NodeId::new(9, 1)).is_some());
    }

    #[test]
    fn a_draft_shares_what_it_does_not_change() {
        // P0.4.15: a draft shares the document's storage (a full copy was 38 ms at 100k layers).
        let mut live = Doc::new_with_page("Page 1");
        let p = live.pages()[0];
        let (a, b) = (NodeId::new(1, 1), NodeId::new(1, 2));
        let ops = vec![
            Op::create(Node::new(a, NodeKind::Rectangle, Some(p), live.index_for_append(p), "A")),
            Op::create(Node::new(b, NodeKind::Rectangle, Some(p), vangogh_schema::FractionalIndex("k".into()), "B")),
        ];
        live.apply(Transaction::new(ops, Actor::System, "seed")).unwrap();
        let same = |d: &Draft, id| std::ptr::eq(d.view().get(id).unwrap(), live.get(id).unwrap());
        let mut draft = Draft::new(&live);
        assert!(same(&draft, a) && same(&draft, b), "layers are shared");
        // Not even one pointer per layer: the node map's chunks are shared whole.
        let refs = |id| std::sync::Arc::strong_count(&live.document().nodes[&id]);
        assert_eq!((refs(a), refs(b)), (1, 1));
        assert!(std::ptr::eq(draft.view().children(p), live.children(p)), "child lists are shared");
        draft.apply(Transaction::new(vec![Op::set(a, "name", "A2")], Actor::System, "rename")).unwrap();
        assert!(!same(&draft, a) && same(&draft, b), "only the changed layer is copied");
        let c = Node::new(NodeId::new(1, 3), NodeKind::Rectangle, Some(p), draft.view().index_for_append(p), "C");
        draft.apply(Transaction::new(vec![Op::create(c)], Actor::System, "add")).unwrap();
        assert_eq!((live.children(p).len(), draft.view().children(p).len()), (2, 3), "and the list it changes");
        assert_eq!(live.get(a).unwrap().name, "A");
        live.check_invariants().unwrap();
        draft.view().check_invariants().unwrap();
    }

    #[test]
    fn accept_fails_cleanly_when_live_doc_diverged() {
        let mut live = Doc::new_with_page("Page 1");
        let p = live.pages()[0];
        let n = Node::new(NodeId::new(1, 1), NodeKind::Frame, Some(p), live.index_for_append(p), "Screen");
        live.apply(Transaction::new(vec![Op::create(n)], Actor::System, "add")).unwrap();
        let mut draft = Draft::new(&live);
        draft.apply(Transaction::new(vec![Op::set(p, "name", "Changed")], Actor::System, "first")).unwrap();
        draft
            .apply(Transaction::new(vec![Op::set(NodeId::new(1, 1), "name", "Renamed by AI")], Actor::System, "rename"))
            .unwrap();
        live.apply(Transaction::new(vec![Op::Delete { id: NodeId::new(1, 1) }], Actor::System, "user deleted"))
            .unwrap();
        let before = live.document().clone();
        let version = live.version();
        let err = draft.accept(&mut live, Actor::System, "accept").unwrap_err();
        assert_eq!(err.code, "not_found");
        assert_eq!(err.op_index, 1);
        assert_eq!(live.version(), version);
        assert_eq!(live.document(), &before);
    }
}

#[cfg(test)]
mod derived_tests {
    use super::*;
    use vangogh_geometry::{Affine, Size};
    use vangogh_schema::{AutoLayout, Node, NodeKind};

    /// A row (auto layout, gap 10) holding A and B (40×20 each).
    fn row() -> (Doc, NodeId, NodeId) {
        let mut live = Doc::new_with_page("P");
        let p = live.pages()[0];
        let mut f = Node::new(NodeId::new(1, 1), NodeKind::Frame, Some(p), live.index_for_append(p), "Row");
        f.size = Size::new(400.0, 20.0);
        f.auto_layout = Some(AutoLayout { gap: 10.0, ..Default::default() });
        let kids = vangogh_schema::FractionalIndex::n_between(None, None, 2);
        let rect = |id, index| {
            let mut n = Node::new(NodeId::new(1, id), NodeKind::Rectangle, Some(f.id), index, "R");
            n.size = Size::new(40.0, 20.0);
            Op::create(n)
        };
        let (a, b) = (rect(2, kids[0].clone()), rect(3, kids[1].clone()));
        let ops = vec![Op::create(f), a, b];
        live.apply(Transaction::new(ops, Actor::System, "seed")).unwrap();
        (live, NodeId::new(1, 2), NodeId::new(1, 3))
    }

    #[test]
    fn drafts_stage_their_own_ops_and_lay_out_on_accept() {
        // H1 R8: drafts staged the layout ops computed in the draft (B moving along), so a
        // suggestion about A failed to accept once B was deleted, and B showed as changed.
        let (mut live, a, b) = row();
        assert_eq!(live.get(b).unwrap().transform, Affine::translate(50.0, 0.0));
        let mut d = Draft::new(&live);
        d.apply(Transaction::new(vec![Op::set(a, "size.w", 100.0)], Actor::System, "widen")).unwrap();
        assert_eq!(d.view().get(b).unwrap().transform, Affine::translate(110.0, 0.0), "the view is laid out");
        assert_eq!(d.input_ops(), &[Op::set(a, "size.w", 100.0)]);
        assert!(d.staged_ops().iter().any(|op| op.target() == b), "the staged view includes B moving");
        assert!(!d.changes().updated.contains_key(&b) && !d.base_values().contains_key(&b));
        assert_eq!(d.base_values()[&a]["size.w"], serde_json::json!(40.0));
        // The user deletes B meanwhile: the suggestion still applies, laid out on what's there.
        live.apply(Transaction::new(vec![Op::Delete { id: b }], Actor::System, "user")).unwrap();
        let (re, dropped) = Draft::rebase(&live, d.input_ops(), d.base_values());
        assert_eq!((dropped, re.input_ops().len()), (0, 1));
        let applied = d.accept(&mut live, Actor::System, "accept").unwrap();
        assert_eq!(live.get(a).unwrap().size.w, 100.0);
        assert_eq!(applied.tx.ops.len(), 1, "nothing else to lay out");
    }
}

#[cfg(test)]
mod pick_tests {
    use super::*;
    use serde_json::json;
    use vangogh_schema::{Node, NodeKind};

    fn setup() -> (Doc, NodeId) {
        let mut live = Doc::new_with_page("P");
        let p = live.pages()[0];
        let r = Node::new(NodeId::new(1, 1), NodeKind::Rectangle, Some(p), live.index_for_append(p), "Box");
        live.apply(Transaction::new(vec![Op::create(r)], Actor::System, "seed")).unwrap();
        (live, p)
    }

    #[test]
    fn picks_layers_properties_and_their_dependencies() {
        let (live, p) = setup();
        let r = NodeId::new(1, 1);
        let mut d = Draft::new(&live);
        let frame = Node::new(NodeId::new(9, 1), NodeKind::Frame, Some(p), d.view().index_for_append(p), "Card");
        let child = Node::new(
            NodeId::new(9, 2),
            NodeKind::Rectangle,
            Some(frame.id),
            vangogh_schema::FractionalIndex::first(),
            "Inner",
        );
        d.apply(Transaction::new(
            vec![
                Op::set(r, "opacity", 0.5),
                Op::set(r, "name", "Hero"),
                Op::create(frame),
                Op::create(child),
                Op::set(NodeId::new(9, 2), "opacity", 0.2),
            ],
            Actor::System,
            "stage",
        ))
        .unwrap();
        let ops = d.staged_ops().to_vec();
        // Only the box's opacity.
        let (a, b) = pick_ops(&ops, &[Pick { id: r, paths: Some(vec!["opacity".into()]) }]);
        assert_eq!((a.len(), b.len()), (1, 4));
        // The inner rectangle drags its created parent along (and its own set).
        let (a, _) = pick_ops(&ops, &[Pick { id: NodeId::new(9, 2), paths: None }]);
        let targets: Vec<_> = a.iter().map(Op::target).collect();
        assert_eq!(targets, vec![NodeId::new(9, 1), NodeId::new(9, 2), NodeId::new(9, 2)]);
        // The created frame comes with what's inside it.
        let (a, _) = pick_ops(&ops, &[Pick { id: NodeId::new(9, 1), paths: None }]);
        assert_eq!(a.len(), 3);
        // Base values: what the box had before (created layers have none).
        assert_eq!(d.base_values()[&r]["opacity"], json!(1.0));
        assert_eq!(d.base_values()[&r]["name"], json!("Box"));
        assert!(!d.base_values().contains_key(&NodeId::new(9, 2)));
    }

    #[test]
    fn property_selection_does_not_authorize_other_layers_or_deletion() {
        let (_, p) = setup();
        let child =
            Node::new(NodeId::new(9, 1), NodeKind::Rectangle, Some(p), vangogh_schema::FractionalIndex::first(), "New");
        let ops = vec![Op::set(p, "name", "Summary"), Op::create(child), Op::Delete { id: p }];
        let (a, b) = pick_ops(&ops, &[Pick { id: p, paths: Some(vec!["name".into()]) }]);
        assert_eq!(a, ops[..1]);
        assert_eq!(b, ops[1..]);
        let edits = vec![
            Op::set(p, "size.w", 12),
            Op::Move { id: p, parent: p, index: vangogh_schema::FractionalIndex::first() },
        ];
        let selected = |path: &str| pick_ops(&edits, &[Pick { id: p, paths: Some(vec![path.into()]) }]).0;
        assert!(selected("name").is_empty());
        assert_eq!(selected("size"), edits);
    }

    #[test]
    fn rebase_skips_ops_that_no_longer_fit_and_keeps_base_values() {
        let (mut live, _) = setup();
        let r = NodeId::new(1, 1);
        let mut d = Draft::new(&live);
        d.apply(Transaction::new(vec![Op::set(r, "opacity", 0.5)], Actor::System, "s")).unwrap();
        // Someone edits the same property meanwhile.
        live.apply(Transaction::new(vec![Op::set(r, "opacity", 0.8)], Actor::System, "human")).unwrap();
        let (re, dropped) = Draft::rebase(&live, d.staged_ops(), d.base_values());
        assert_eq!(dropped, 0);
        assert_eq!(re.base_values()[&r]["opacity"], json!(1.0), "the original base value survives the rebase");
        // Ops on a deleted layer are dropped.
        live.apply(Transaction::new(vec![Op::Delete { id: r }], Actor::System, "del")).unwrap();
        let (re, dropped) = Draft::rebase(&live, d.staged_ops(), d.base_values());
        assert_eq!((dropped, re.is_empty()), (1, true));
    }
}
