use crate::doc::{Applied, Doc, DocError};
use crate::ops::{Actor, Op, Origin, Transaction};
use std::sync::Arc;
use vangogh_schema::NodeId;

mod guard;
pub use guard::undo_fingerprint;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Entry {
    label: String,
    /// Ops that revert this step (for the undo stack) or re-apply it (for the redo stack). Empty
    /// for a selection step (see [`History::record_selection`]).
    ops: Vec<Op>,
    /// Only for a guarded review step. Ordinary edits store no digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    guard: Option<Box<str>>,
    /// The undo group this step belongs to (see [`History::record_grouped`]).
    group: Option<String>,
    /// The editor's selection before the step (restored by undo) and when it was undone
    /// (restored by redo); see [`History::note_selection`].
    before: Option<Vec<NodeId>>,
    after: Option<Vec<NodeId>>,
}

impl Entry {
    fn new(label: String, ops: Vec<Op>, group: Option<String>) -> Entry {
        Entry { label, ops, group, guard: None, before: None, after: None }
    }

    // Each inverse is already in replay order. Undo newer transactions first.
    fn prepend(&mut self, applied: &Applied) {
        let mut ops = applied.inverse.clone();
        ops.append(&mut self.ops);
        self.ops = ops;
    }

    fn is_selection(&self) -> bool {
        self.ops.is_empty()
    }
}

/// What undoing or redoing one step did.
#[derive(Debug, Clone)]
pub struct Step {
    /// The transaction that reverted (or re-applied) the step's changes; None for a selection step.
    pub applied: Option<Applied>,
    /// The selection to put back, when the step has one.
    pub restore: Option<Vec<NodeId>>,
}

/// Consecutive changes with the same merge key this close together become one undo step.
pub const MERGE_WINDOW_MS: i64 = 1000;

/// Undo/redo stacks for one editing session.
///
/// Undo applies the recorded inverse as a *new* transaction (origin `Undo`), so it syncs and is
/// attributed like any other change. If someone else's later edit makes the inverse invalid,
/// an ordinary step is dropped. Review steps remain available after the conflict is resolved.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct History {
    // Saving a rollback point for a durable write shares unchanged entries,
    // including large AI edits. Only the entry being edited needs an owned copy.
    undo: Vec<Arc<Entry>>,
    redo: Vec<Arc<Entry>>,
    limit: usize,
    /// Merge key and time of the latest recorded step, while it is still the top of the undo
    /// stack (cleared by undo/redo and by steps without a key).
    last_merge: Option<(String, i64)>,
    /// The undo group still open on top of the undo stack (cleared by undo/redo and by any step
    /// outside the group).
    open_group: Option<String>,
    /// The top of the undo stack was pushed by the latest `record*` call (not merged into).
    fresh: bool,
}

impl History {
    pub fn new(limit: usize) -> History {
        History { undo: vec![], redo: vec![], limit: limit.max(1), last_merge: None, open_group: None, fresh: false }
    }

    /// Nodes retained by undo or redo after removal. A cut can still be pasted while the
    /// original layer and its image references only exist in the source file's history.
    pub fn restorable_nodes(&self) -> impl Iterator<Item = &vangogh_schema::Node> {
        self.undo.iter().chain(&self.redo).flat_map(|entry| &entry.ops).filter_map(|op| match op {
            Op::Create { node } => Some(node.as_ref()),
            _ => None,
        })
    }

    /// Record a locally made transaction. Clears the redo stack.
    pub fn record(&mut self, applied: &Applied) {
        self.record_merging(applied, None, 0);
    }

    /// One accepted review (or Undo run) may have an inverse that still
    /// applies after another tab edited the same layer. Protect its precise
    /// write set on each trip through undo and redo.
    pub fn record_review(&mut self, applied: &Applied, doc: &Doc) {
        if applied.inverse.is_empty() {
            return;
        }
        self.record(applied);
        if let Some(last) = self.undo.last_mut() {
            let entry = Arc::make_mut(last);
            entry.guard = Some(undo_fingerprint(doc, &entry.ops).into_boxed_str());
        }
    }

    /// Record a transaction, folding it into the previous step when both carry `merge_key` and
    /// it comes within [`MERGE_WINDOW_MS`] of the last one (arrow-key nudges, slider keys): one
    /// undo then reverts the whole burst. Returns whether it was merged.
    pub fn record_merging(&mut self, applied: &Applied, merge_key: Option<&str>, now_ms: i64) -> bool {
        self.fresh = false;
        if applied.inverse.is_empty() {
            return false;
        }
        self.redo.clear();
        self.open_group = None;
        let mergeable = match (&self.last_merge, merge_key) {
            (Some((k, at)), Some(key)) => k == key && now_ms - at <= MERGE_WINDOW_MS && !self.undo.is_empty(),
            _ => false,
        };
        self.last_merge = merge_key.map(|k| (k.to_string(), now_ms));
        if mergeable && !self.undo.last().is_some_and(|e| e.is_selection()) {
            let top = self.undo.last_mut().unwrap();
            Arc::make_mut(top).prepend(applied);
            return true;
        }
        self.push(Entry::new(applied.tx.label.clone(), applied.inverse.clone(), None));
        false
    }

    /// Push a new edit step. A selection step on top (a selection change right before this edit)
    /// becomes part of it: one undo reverts the edit and puts back the selection from before both.
    fn push(&mut self, mut entry: Entry) {
        if !entry.is_selection() && self.undo.last().is_some_and(|e| e.is_selection()) {
            entry.before = self.undo.pop().and_then(|sel| Arc::unwrap_or_clone(sel).before);
        }
        // `note_selection` fills in the selection before the step unless it came with one.
        self.fresh = entry.before.is_none();
        self.undo.push(Arc::new(entry));
        if self.undo.len() > self.limit {
            self.undo.remove(0);
        }
    }

    /// Record a transaction that is part of one gesture made of several commands (creating a text
    /// layer and typing into it): steps with the same `group`, with nothing recorded in between,
    /// become one undo step whatever the time between them, named after the first. Returns whether
    /// it was merged.
    pub fn record_grouped(&mut self, applied: &Applied, group: &str) -> bool {
        self.fresh = false;
        if applied.inverse.is_empty() {
            return false;
        }
        self.redo.clear();
        self.last_merge = None;
        if self.open_group.as_deref() == Some(group)
            && let Some(top) = self.undo.last_mut()
            && top.group.as_deref() == Some(group)
        {
            Arc::make_mut(top).prepend(applied);
            return true;
        }
        self.open_group = Some(group.to_string());
        self.push(Entry::new(applied.tx.label.clone(), applied.inverse.clone(), Some(group.to_string())));
        false
    }

    /// Record a pure selection change as a step of its own (Figma): undo puts `before` back, redo
    /// `after`. An edit recorded right after it takes it in (no second ⌘Z for the selection).
    pub fn record_selection(&mut self, before: Vec<NodeId>, after: Vec<NodeId>) {
        if before == after {
            return;
        }
        self.redo.clear();
        self.last_merge = None;
        self.open_group = None;
        let mut entry = Entry::new("Select".into(), vec![], None);
        (entry.before, entry.after) = (Some(before), Some(after));
        self.push(entry);
        self.fresh = false;
    }

    /// Remember the editor's selection before the step the latest `record*` call pushed, for undo
    /// to restore (Figma puts the selection back with each undo). No-op when that call merged into
    /// an earlier step (its selection is the one before the whole step) or recorded nothing.
    pub fn note_selection(&mut self, before: Vec<NodeId>) {
        if self.fresh
            && let Some(top) = self.undo.last_mut()
        {
            Arc::make_mut(top).before = Some(before);
        }
        self.fresh = false;
    }

    /// Revert the open undo group's step and forget it, leaving nothing to undo or redo (a new
    /// text layer left empty when its editing ends). `None` when the top of the undo stack isn't
    /// that group, still open.
    pub fn discard_group(&mut self, doc: &mut Doc, actor: Actor, group: &str) -> Option<Result<Applied, DocError>> {
        if self.open_group.as_deref() != Some(group) || self.undo.last()?.group.as_deref() != Some(group) {
            return None;
        }
        self.open_group = None;
        self.last_merge = None;
        self.fresh = false;
        let entry = Arc::unwrap_or_clone(self.undo.pop()?);
        let tx = Transaction::new(entry.ops, actor, format!("Discard {}", entry.label)).with_origin(Origin::Undo);
        Some(doc.apply(tx))
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Undo the latest change to the document (and the selection steps above it).
    pub fn undo(&mut self, doc: &mut Doc, actor: Actor) -> Option<Result<Applied, DocError>> {
        loop {
            match self.undo_restoring(doc, actor.clone(), None)? {
                Ok(Step { applied: None, .. }) => continue,
                r => return Some(r.map(|s| s.applied.expect("an edit"))),
            }
        }
    }

    /// Redo the next change to the document (and the selection steps before it).
    pub fn redo(&mut self, doc: &mut Doc, actor: Actor) -> Option<Result<Applied, DocError>> {
        loop {
            match self.redo_restoring(doc, actor.clone())? {
                Ok(Step { applied: None, .. }) => continue,
                r => return Some(r.map(|s| s.applied.expect("an edit"))),
            }
        }
    }

    /// Undo the latest step, also returning the selection to restore (the one noted before the
    /// step), and keeping `current` (the selection now) for redo to restore. A selection step
    /// changes no layer: it only gives its selection back.
    pub fn undo_restoring(
        &mut self,
        doc: &mut Doc,
        actor: Actor,
        current: Option<Vec<NodeId>>,
    ) -> Option<Result<Step, DocError>> {
        self.step(doc, actor, Origin::Undo, current)
    }

    /// Redo the next step, also returning the selection to restore (the one when the step was
    /// undone; a selection step's own).
    pub fn redo_restoring(&mut self, doc: &mut Doc, actor: Actor) -> Option<Result<Step, DocError>> {
        self.step(doc, actor, Origin::Redo, None)
    }

    fn step(
        &mut self,
        doc: &mut Doc,
        actor: Actor,
        origin: Origin,
        current: Option<Vec<NodeId>>,
    ) -> Option<Result<Step, DocError>> {
        let undo = origin == Origin::Undo;
        let (from, to, verb) =
            if undo { (&mut self.undo, &mut self.redo, "Undo") } else { (&mut self.redo, &mut self.undo, "Redo") };
        let top = from.last()?;
        if let Some(expected) = top.guard.as_deref()
            && expected != undo_fingerprint(doc, &top.ops)
        {
            return Some(Err(DocError {
                code: "conflict".into(),
                op_index: 0,
                message: "This step would overwrite a newer edit. The review step is still available.".into(),
            }));
        }
        self.last_merge = None;
        self.open_group = None;
        self.fresh = false;
        let restore = if undo { top.before.clone() } else { top.after.clone() };
        if top.is_selection() {
            to.push(from.pop()?);
            return Some(Ok(Step { applied: None, restore }));
        }
        // Keep a guarded entry until the complete transaction succeeds. The
        // inverse may no longer fit, e.g. a parent slated for restore is gone.
        let guarded = top.guard.is_some();
        let mut entry = Arc::unwrap_or_clone(if guarded { top.clone() } else { from.pop()? });
        let tx = Transaction::new(std::mem::take(&mut entry.ops), actor, format!("{verb} {}", entry.label))
            .with_origin(origin);
        Some(doc.apply(tx).map(|applied| {
            entry.ops = applied.inverse.clone();
            entry.group = None;
            entry.after = current;
            if guarded {
                from.pop();
                entry.guard = Some(undo_fingerprint(doc, &entry.ops).into_boxed_str());
            }
            to.push(Arc::new(entry));
            Step { applied: Some(applied), restore }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::Op;
    use vangogh_geometry::Affine;
    use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};

    fn setup() -> (Doc, NodeId) {
        let mut doc = Doc::new_with_page("Page 1");
        let page = doc.pages()[0];
        let id: NodeId = "1:1".parse().unwrap();
        let n = Node::new(id, NodeKind::Rectangle, Some(page), FractionalIndex::first(), "R");
        doc.apply(Transaction::new(vec![Op::create(n)], Actor::System, "create")).unwrap();
        (doc, id)
    }

    fn nudge(doc: &mut Doc, h: &mut History, id: NodeId, key: Option<&str>, at: i64) -> bool {
        let x = doc.get(id).unwrap().transform.e + 1.0;
        let tx = Transaction::new(vec![Op::set(id, "transform", Affine::translate(x, 0.0))], Actor::System, "Nudge");
        let applied = doc.apply(tx).unwrap();
        h.record_merging(&applied, key, at)
    }

    #[test]
    fn snapshots_share_untouched_steps_and_isolate_merged_edits() {
        let (mut doc, id) = setup();
        let mut history = History::new(100);
        nudge(&mut doc, &mut history, id, None, 0);
        nudge(&mut doc, &mut history, id, Some("move"), 1);
        let saved = history.clone();
        assert!(Arc::ptr_eq(&history.undo[1], &saved.undo[1]));
        assert!(nudge(&mut doc, &mut history, id, Some("move"), 2));
        assert!(Arc::ptr_eq(&history.undo[0], &saved.undo[0]));
        assert_eq!(saved.undo[1].ops.len(), 1);
        assert_eq!(history.undo[1].ops.len(), 2);
    }

    #[test]
    fn merges_a_burst_with_the_same_key_into_one_step() {
        let (mut doc, id) = setup();
        let mut h = History::new(100);
        assert!(!nudge(&mut doc, &mut h, id, Some("nudge:1:1"), 0));
        assert!(nudge(&mut doc, &mut h, id, Some("nudge:1:1"), 400));
        assert!(nudge(&mut doc, &mut h, id, Some("nudge:1:1"), 1300), "the window runs from the latest step");
        assert!(!nudge(&mut doc, &mut h, id, Some("nudge:1:1"), 2400), "too late: a new step");
        assert!(!nudge(&mut doc, &mut h, id, Some("other"), 2500), "another key: a new step");
        assert_eq!(doc.get(id).unwrap().transform.e, 5.0);
        h.undo(&mut doc, Actor::System).unwrap().unwrap();
        h.undo(&mut doc, Actor::System).unwrap().unwrap();
        assert_eq!(doc.get(id).unwrap().transform.e, 3.0);
        h.undo(&mut doc, Actor::System).unwrap().unwrap();
        assert_eq!(doc.get(id).unwrap().transform.e, 0.0, "one undo reverts the merged burst");
        assert!(!h.can_undo());
        h.redo(&mut doc, Actor::System).unwrap().unwrap();
        assert_eq!(doc.get(id).unwrap().transform.e, 3.0, "and one redo re-applies it");
    }

    #[test]
    fn never_merges_across_undo_or_unkeyed_steps() {
        let (mut doc, id) = setup();
        let mut h = History::new(100);
        nudge(&mut doc, &mut h, id, Some("k"), 0);
        nudge(&mut doc, &mut h, id, Some("k"), 10);
        h.undo(&mut doc, Actor::System).unwrap().unwrap();
        assert!(!nudge(&mut doc, &mut h, id, Some("k"), 20), "after an undo the top is an older step");
        assert!(!nudge(&mut doc, &mut h, id, None, 30));
        assert!(!nudge(&mut doc, &mut h, id, Some("k"), 40), "an unkeyed step in between");
    }

    fn create(doc: &mut Doc, n: u32) -> Applied {
        let page = doc.pages()[0];
        let id: NodeId = format!("2:{n}").parse().unwrap();
        let node = Node::new(id, NodeKind::Text, Some(page), FractionalIndex::first(), "T");
        doc.apply(Transaction::new(vec![Op::create(node)], Actor::System, "Add text")).unwrap()
    }

    fn rename(doc: &mut Doc, id: &str, name: &str) -> Applied {
        let id: NodeId = id.parse().unwrap();
        doc.apply(Transaction::new(vec![Op::set(id, "name", name)], Actor::System, "Edit text")).unwrap()
    }

    #[test]
    fn reviews_of_the_same_property_undo_and_redo_in_order_after_a_stale_attempt() {
        let (mut doc, layer) = setup();
        let mut history = History::new(10);
        for name in ["First", "Second"] {
            let applied = rename(&mut doc, "1:1", name);
            history.record_review(&applied, &doc);
        }
        let saved = serde_json::to_vec(&history).unwrap();
        let mut history: History = serde_json::from_slice(&saved).unwrap();
        rename(&mut doc, "1:1", "Newer");
        let checkpoint = history.clone();
        assert_eq!(history.undo(&mut doc, Actor::System).unwrap().unwrap_err().code, "conflict");
        assert_eq!(history, checkpoint);
        assert_eq!(doc.get(layer).unwrap().name, "Newer");
        rename(&mut doc, "1:1", "Second");
        for expected in ["First", "R"] {
            history.undo(&mut doc, Actor::System).unwrap().unwrap();
            assert_eq!(doc.get(layer).unwrap().name, expected);
        }
        for expected in ["First", "Second"] {
            history.redo(&mut doc, Actor::System).unwrap().unwrap();
            assert_eq!(doc.get(layer).unwrap().name, expected);
        }
    }

    #[test]
    fn undo_of_a_multi_batch_creation_protects_a_new_descendant() {
        let (mut doc, _) = setup();
        let mut history = History::new(10);
        let frame = NodeId::new(7, 1);
        let child = NodeId::new(7, 2);
        let add = |id, parent, kind| Op::create(Node::new(id, kind, Some(parent), FractionalIndex::first(), "New"));
        let ops = vec![add(frame, doc.pages()[0], NodeKind::Frame), add(child, frame, NodeKind::Rectangle)];
        let review = doc.apply_batches(Transaction::new(ops, Actor::System, "Review"), &[1, 1], |_, _| Ok(())).unwrap();
        history.record_review(&review, &doc);
        let other = NodeId::new(8, 1);
        let manual = Transaction::new(vec![add(other, frame, NodeKind::Rectangle)], Actor::System, "Manual");
        let edit = doc.apply(manual).unwrap();
        assert_eq!(history.undo(&mut doc, Actor::System).unwrap().unwrap_err().code, "conflict");
        assert!(doc.get(other).is_some());
        doc.revert(edit).unwrap();
        history.undo(&mut doc, Actor::System).unwrap().unwrap();
        assert!(doc.get(frame).is_none());
        history.redo(&mut doc, Actor::System).unwrap().unwrap();
        assert!(doc.get(child).is_some());
    }

    #[test]
    fn a_group_is_one_undo_step_whatever_the_time() {
        let (mut doc, _) = setup();
        let mut h = History::new(100);
        let a = create(&mut doc, 1);
        assert!(!h.record_grouped(&a, "text:1"));
        let b = rename(&mut doc, "2:1", "Hello");
        assert!(h.record_grouped(&b, "text:1"), "merged, minutes later too: groups have no time window");
        assert_eq!(doc.get("2:1".parse().unwrap()).unwrap().name, "Hello");
        h.undo(&mut doc, Actor::System).unwrap().unwrap();
        assert!(doc.get("2:1".parse().unwrap()).is_none(), "one undo removes the layer and its edits");
        assert!(!h.can_undo());
        h.redo(&mut doc, Actor::System).unwrap().unwrap();
        assert_eq!(doc.get("2:1".parse().unwrap()).unwrap().name, "Hello", "one redo brings both back");
    }

    #[test]
    fn a_group_ends_with_any_other_step() {
        let (mut doc, id) = setup();
        let mut h = History::new(100);
        h.record_grouped(&create(&mut doc, 1), "g");
        nudge(&mut doc, &mut h, id, None, 0);
        assert!(!h.record_grouped(&rename(&mut doc, "2:1", "x"), "g"), "not merged across another step");
        h.record_grouped(&create(&mut doc, 2), "h");
        h.undo(&mut doc, Actor::System).unwrap().unwrap();
        h.undo(&mut doc, Actor::System).unwrap().unwrap();
        // "g"'s second step is on top again, but the group was closed by the undo.
        assert!(!h.record_grouped(&rename(&mut doc, "2:1", "y"), "g"));
    }

    #[test]
    fn discarding_a_group_reverts_it_and_leaves_no_step() {
        let (mut doc, id) = setup();
        let mut h = History::new(100);
        nudge(&mut doc, &mut h, id, None, 0);
        h.record_grouped(&create(&mut doc, 1), "text:1");
        h.record_grouped(&rename(&mut doc, "2:1", "Hello"), "text:1");
        assert!(h.discard_group(&mut doc, Actor::System, "other").is_none(), "only the open group");
        let d = h.discard_group(&mut doc, Actor::System, "text:1").unwrap().unwrap();
        assert_eq!(d.tx.origin, Origin::Undo);
        assert!(doc.get("2:1".parse().unwrap()).is_none());
        assert!(!h.can_redo(), "nothing to redo");
        assert!(h.can_undo(), "the earlier step is still there");
        assert!(h.discard_group(&mut doc, Actor::System, "text:1").is_none(), "once");
        h.undo(&mut doc, Actor::System).unwrap().unwrap();
        assert_eq!(doc.get(id).unwrap().transform.e, 0.0);
        assert!(!h.can_undo());
    }

    fn ids(v: &[&str]) -> Vec<NodeId> {
        v.iter().map(|s| s.parse().unwrap()).collect()
    }

    #[test]
    fn undo_and_redo_give_back_the_selection_of_each_step() {
        let (mut doc, id) = setup();
        let mut h = History::new(100);
        // Step 1 made with A selected; step 2 (a merged burst) with B; step 3 without a selection.
        nudge(&mut doc, &mut h, id, None, 0);
        h.note_selection(ids(&["1:1"]));
        nudge(&mut doc, &mut h, id, Some("k"), 10);
        h.note_selection(ids(&["2:1"]));
        nudge(&mut doc, &mut h, id, Some("k"), 20);
        h.note_selection(ids(&["2:9"])); // merged: the step keeps the selection from before it
        nudge(&mut doc, &mut h, id, None, 30);
        let s3 = h.undo_restoring(&mut doc, Actor::System, Some(ids(&["3:3"]))).unwrap().unwrap().restore;
        assert_eq!(s3, None, "a step recorded without a selection restores nothing");
        let s2 = h.undo_restoring(&mut doc, Actor::System, Some(ids(&["4:4"]))).unwrap().unwrap().restore;
        assert_eq!(s2, Some(ids(&["2:1"])));
        let s1 = h.undo_restoring(&mut doc, Actor::System, None).unwrap().unwrap().restore;
        assert_eq!(s1, Some(ids(&["1:1"])));
        let r1 = h.redo_restoring(&mut doc, Actor::System).unwrap().unwrap().restore;
        assert_eq!(r1, None, "undone with no selection given");
        let r2 = h.redo_restoring(&mut doc, Actor::System).unwrap().unwrap().restore;
        assert_eq!(r2, Some(ids(&["4:4"])), "redo restores the selection from when it was undone");
        let again = h.undo_restoring(&mut doc, Actor::System, None).unwrap().unwrap().restore;
        assert_eq!(again, Some(ids(&["2:1"])), "undoing it again restores the one before it");
        // Noting after an empty (unrecorded) change doesn't touch the step below.
        let before = h.undo.last().unwrap().before.clone();
        let empty = doc.apply(Transaction::new(vec![], Actor::System, "nothing")).unwrap();
        h.record(&empty);
        h.note_selection(ids(&["9:9"]));
        assert_eq!(h.undo.last().unwrap().before, before);
    }

    #[test]
    fn selection_changes_are_steps_and_an_edit_takes_in_the_one_before_it() {
        // UF2.24 (Figma): select A, select B, ⌘Z gives A back without touching a layer.
        let (mut doc, id) = setup();
        let mut h = History::new(100);
        let version = doc.version();
        h.record_selection(vec![], ids(&["1:1"]));
        h.record_selection(ids(&["1:1"]), ids(&["2:2"]));
        h.record_selection(ids(&["2:2"]), ids(&["2:2"]));
        let back = h.undo_restoring(&mut doc, Actor::System, Some(ids(&["2:2"]))).unwrap().unwrap();
        assert!(back.applied.is_none() && doc.version() == version, "no layer changes");
        assert_eq!(back.restore, Some(ids(&["1:1"])));
        assert_eq!(h.redo_restoring(&mut doc, Actor::System).unwrap().unwrap().restore, Some(ids(&["2:2"])));
        // A selection change then an edit: one step, which gives back the selection before both.
        h.record_selection(ids(&["2:2"]), ids(&["1:1"]));
        nudge(&mut doc, &mut h, id, None, 0);
        h.note_selection(ids(&["1:1"]));
        let step = h.undo_restoring(&mut doc, Actor::System, None).unwrap().unwrap();
        assert!(step.applied.is_some() && doc.get(id).unwrap().transform.e == 0.0);
        assert_eq!(step.restore, Some(ids(&["2:2"])), "no second ⌘Z for the selection");
        assert_eq!(h.undo_restoring(&mut doc, Actor::System, None).unwrap().unwrap().restore, Some(ids(&["1:1"])));
        // Document-only undo steps over selection steps to the change before them.
        h.redo(&mut doc, Actor::System).unwrap().unwrap();
        assert_eq!(doc.get(id).unwrap().transform.e, 1.0);
        h.record_selection(ids(&["1:1"]), vec![]);
        h.undo(&mut doc, Actor::System).unwrap().unwrap();
        assert_eq!(doc.get(id).unwrap().transform.e, 0.0);
    }
}
