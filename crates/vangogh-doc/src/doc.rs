mod placement;
pub(crate) use placement::Occupied;
pub use placement::Placement;

use crate::ids::IdMap;
use crate::ops::{Op, Transaction};
use crate::path;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use vangogh_geometry::{Affine, Rect, Size};
use vangogh_schema::{CowMap, Document, FractionalIndex, Node, NodeId, NodeKind, ROOT_ID};

/// Why a transaction (or loading a document) was rejected.
#[derive(Debug, Clone, PartialEq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
#[error("op #{op_index}: {message}")]
pub struct DocError {
    /// Index of the failing op within the transaction (0 for load errors).
    pub op_index: usize,
    pub code: String,
    pub message: String,
}

impl DocError {
    fn new(op_index: usize, code: &str, message: impl Into<String>) -> DocError {
        DocError { op_index, code: code.into(), message: message.into() }
    }
}

/// What a transaction changed, for invalidation (renderer, panels, sync, AI context).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSummary {
    pub created: Vec<NodeId>,
    pub deleted: Vec<NodeId>,
    /// Node → property paths that were set.
    pub updated: BTreeMap<NodeId, Vec<crate::PropPath>>,
    pub moved: Vec<NodeId>,
}

impl ChangeSummary {
    pub fn is_empty(&self) -> bool {
        self.created.is_empty() && self.deleted.is_empty() && self.updated.is_empty() && self.moved.is_empty()
    }
}

/// Result of a successful [`Doc::apply`].
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    pub tx: Transaction,
    /// Ops that exactly undo `tx` when applied in order.
    pub inverse: Vec<Op>,
    pub changes: ChangeSummary,
    /// Document version after this transaction.
    pub version: u64,
}

/// Version of the rules that derive geometry (auto layout, group boxes, text measurement). Bump
/// it when they change: documents stamped with older rules are normalized again when they load.
pub const DERIVE_RULES: u32 = 2;

/// A document plus the indexes needed to query and edit it.
///
/// Copy-on-write (P0.4.15): the node map and the child lists are [`CowMap`]s of shared values, so
/// a clone (a draft, a snapshot taken off the lock) copies a few hundred chunk pointers per 100k
/// layers, and the copies share everything until one of them changes it.
#[derive(Debug, Clone)]
pub struct Doc {
    doc: Document,
    /// Parent → children, sorted by `(index, id)`.
    children: CowMap<NodeId, Arc<Vec<NodeId>>>,
    /// Child lists the ops being applied have edited, brought up to date once, just before they
    /// are read ([`Doc::flush`]): bulk deletes and their undo stay linear (H1 R17). Empty
    /// between transactions.
    stale: IdMap<Stale>,
    /// The layout tree of the auto-layout chain edited last ([`crate::layout`]).
    layout: crate::layout::LayoutCache,
    /// Fonts and images → the layers using them ([`crate::refs`]).
    refs: crate::refs::RefIndex,
    version: u64,
}

/// What happened to one child list since it was last brought up to date.
#[derive(Debug, Clone, Default)]
struct Stale {
    added: Vec<NodeId>,
    removed: Vec<NodeId>,
}

/// What applying a transaction's ops so far did.
#[derive(Default)]
struct Log {
    /// The ops that undo the applied ops, op by op: op `i`'s are `inverse[starts[i]..starts[i + 1]]`
    /// (one flat list: a bulk edit doesn't allocate per op).
    inverse: Vec<Op>,
    starts: Vec<usize>,
    changes: ChangeSummary,
    /// Layers whose derived geometry the ops may have changed, in the order they were touched.
    dirty: Vec<NodeId>,
    /// Each touched node as it was before the transaction: the fallback that restores the
    /// document exactly if an inverse op ever fails to apply.
    before: IdMap<Before>,
    /// Original dimensions for explicit frame resizes or a bound size
    /// changed by variable resolution. Never populated by replayed results.
    resizes: HashMap<NodeId, Size>,
    /// Layers moved to where other variable modes apply ([`crate::resolve`]).
    moved_between_modes: Vec<NodeId>,
    /// Every layer an op created, set or moved, and the parents that gained or lost a layer, in
    /// order: where the instance pass looks for changed mains and instances.
    touched: Vec<NodeId>,
    /// Of those, the layers created or moved and the parents that gained or lost a layer: a main
    /// changed this way is copied anew (`crate::instances`), not just its properties. A list
    /// (repeats allowed), indexed only when the document has instances.
    structural: Vec<NodeId>,
    /// The created layers that have design-system links or are definitions
    /// ([`crate::links::has_links`]): what the link check and the variable pass read of the
    /// created, noted while each is at hand (a 100k-layer paste or undo shouldn't look every
    /// layer up again to find none).
    created_links: Vec<NodeId>,
}

impl Log {
    /// The rollback log already holds each touched layer as it was. A layout
    /// may reparent children, so compare boxes in page space, before publishing.
    fn check_geometry(&self, doc: &Doc, root: NodeId) -> Option<DocError> {
        let original = |id: NodeId| match self.before.get(&id) {
            Some(before) => before.node(&self.inverse).map(Arc::as_ref),
            None => doc.get(id),
        };
        for (&id, before) in &self.before {
            let (Some(old), Some(new)) = (before.node(&self.inverse), doc.get(id)) else { continue };
            if !old.kind.is_scene()
                || (old.parent == new.parent && old.transform == new.transform && old.size == new.size)
            {
                continue;
            }
            let a = world_transform_from(id, original).bounds_of(old.size);
            let b = doc.world_transform(id).bounds_of(new.size);
            let delta = [b.x - a.x, b.y - a.y, b.w - a.w, b.h - a.h];
            if delta.iter().any(|d| d.abs() > crate::layout::EPS) {
                let target =
                    if id == root || new.parent == Some(root) { id.to_string() } else { "a linked layer".into() };
                let [x, y, w, h] = delta;
                return Some(DocError::new(
                    0,
                    "invalid_args",
                    format!(
                        "Auto layout would move or resize {target} (Δx {x}, Δy {y}, Δw {w}, Δh {h} px). Convert adjacent layers or specify a mode to reflow.",
                    ),
                ));
            }
        }
        None
    }

    /// Record the inverse of a `Set` of property `KEYS[i]` of `id` (its old value `json`).
    fn inverse_start(&mut self, json: Arc<Value>, id: NodeId, i: usize) {
        self.starts.push(self.inverse.len());
        self.inverse.push(Op::set_shared(id, crate::fields::KEYS[i], json));
    }

    /// Each applied op's inverse ops, the last op's first.
    fn batches_rev(&self) -> impl Iterator<Item = &[Op]> {
        (0..self.starts.len()).rev().map(|i| {
            let end = self.starts.get(i + 1).copied().unwrap_or(self.inverse.len());
            &self.inverse[self.starts[i]..end]
        })
    }

    /// The ops that undo everything applied, in the order to apply them.
    fn take_inverse(&mut self) -> Vec<Op> {
        let mut out = Vec::with_capacity(self.inverse.len());
        while let Some(start) = self.starts.pop() {
            out.extend(self.inverse.drain(start..));
        }
        out
    }

    /// Note a delete whose inverse starts at `start` (it re-creates the subtree, its root first):
    /// the root's parent may change shape, and the inverse holds each layer as it was.
    fn deleted(&mut self, start: usize) {
        for (k, inv) in self.inverse[start..].iter().enumerate() {
            let Op::Create { node } = inv else { continue };
            if k == 0 {
                note_parent(&mut self.dirty, node.parent);
            }
            self.before.entry(node.id).or_insert(Before::Deleted(start + k));
        }
    }
}

/// A parent whose layout changes, once per run of creates or deletes in it (select all →
/// delete, and its undo).
fn note_parent(dirty: &mut Vec<NodeId>, parent: Option<NodeId>) {
    if parent.is_some() && dirty.last() != parent.as_ref() {
        dirty.extend(parent);
    }
}

/// The JSON of properties the instance pass writes, kept for the next layer: 5k instances of
/// one main mostly change to (and from) the same value, serialized once and shared by their ops.
#[derive(Default)]
struct JsonMemo {
    /// Per property index, for new values and old ones: the last value serialized (held by a
    /// scratch layer, so no layer of the document is kept alive) and its JSON.
    last: HashMap<(usize, bool), (Box<Node>, Arc<Value>)>,
}

impl JsonMemo {
    fn json(&mut self, i: usize, n: &Node, new: bool) -> Arc<Value> {
        use crate::fields::{COPY, GET, SAME};
        if let Some((had, json)) = self.last.get(&(i, new))
            && SAME[i](had, n)
        {
            return json.clone();
        }
        let json = Arc::new(GET[i](n));
        let mut scratch = Box::new(Node::new(ROOT_ID, NodeKind::Frame, None, FractionalIndex::first(), ""));
        COPY[i](&mut scratch, n);
        self.last.insert((i, new), (scratch, Arc::clone(&json)));
        json
    }
}

/// A touched node before the transaction.
enum Before {
    Absent,
    Was(Arc<Node>),
    /// Its first touch was a delete. Keep the index of the inverse create
    /// so checking a whole rematerialized subtree stays linear.
    Deleted(usize),
}

impl Before {
    fn node<'a>(&'a self, inverse: &'a [Op]) -> Option<&'a Arc<Node>> {
        match self {
            Self::Absent => None,
            Self::Was(n) => Some(n),
            Self::Deleted(i) => match inverse.get(*i) {
                Some(Op::Create { node }) => Some(node),
                _ => None,
            },
        }
    }
}

fn world_transform_from<'a>(id: NodeId, get: impl Fn(NodeId) -> Option<&'a Node>) -> Affine {
    let chain: Vec<_> =
        std::iter::successors(get(id), |n| n.parent.and_then(&get)).take_while(|n| n.kind.is_scene()).collect();
    chain.iter().rev().fold(Affine::IDENTITY, |acc, n| acc.mul(&n.transform))
}

/// Children in their order on the parent: `(index, id)`.
fn in_order(nodes: &CowMap<NodeId, Arc<Node>>, list: &mut [NodeId]) {
    list.sort_by(|a, b| (&nodes[a].index, *a).cmp(&(&nodes[b].index, *b)));
}

/// The node an op acts on.
fn op_target(op: &Op) -> NodeId {
    match op {
        Op::Create { node } => node.id,
        Op::Delete { id } | Op::Set { id, .. } | Op::Move { id, .. } => *id,
    }
}

/// Deepest nesting allowed (ancestors of a node, counting the document and its page).
pub const MAX_TREE_DEPTH: usize = 128;

impl Doc {
    /// Index and fully validate a document (e.g. one loaded from disk).
    pub fn from_document(doc: Document) -> Result<Doc, DocError> {
        let d = Doc::indexed(doc);
        d.check_invariants().map_err(|m| DocError::new(0, "invalid_document", m))?;
        Ok(d)
    }

    /// Index a document for the geometry passes alone ([`crate::layout`]): its tree is checked
    /// and its layers' own values ([`Node::validate_scene`]), not the design system — what
    /// bindings, styles and instances point at may be missing (a subtree of a document, as the
    /// browser's layout preview sends it), and layout doesn't read them. So there is no index of
    /// them either: such a document is for layout, not for edits.
    pub fn for_layout(doc: Document) -> Result<Doc, DocError> {
        let mut d = Doc::unindexed(doc);
        d.rebuild_children();
        d.check_tree(Node::validate_scene).map_err(|m| DocError::new(0, "invalid_document", m))?;
        Ok(d)
    }

    /// A copy of a [`Doc::for_layout`] document with `layers` in place of the ones with their
    /// ids, checked as it checks them: what a preview makes of a few layers, laid out without
    /// indexing the rest again. A layer keeps its parent and kind; a new `index` places it
    /// among its siblings.
    pub fn with_layers(&self, layers: Vec<Node>) -> Result<Doc, String> {
        let mut d = self.clone();
        let mut reordered = vec![];
        for n in layers {
            let id = n.id;
            let old = d.doc.nodes.get(&id).ok_or_else(|| format!("node {id} is not in the document"))?;
            if (old.parent, old.kind) != (n.parent, n.kind) {
                return Err(format!("node {id}: a replaced layer keeps its parent and kind"));
            }
            n.validate_scene().map_err(|m| format!("node {id}: {m}"))?;
            reordered.extend(n.parent.filter(|_| old.index != n.index));
            d.doc.nodes.insert(id, Arc::new(n));
        }
        for p in reordered {
            let list = Arc::make_mut(d.children.get_mut(&p).expect("a parent has its list"));
            in_order(&d.doc.nodes, list);
        }
        Ok(d)
    }

    /// `doc` with its indexes built, unchecked.
    fn indexed(doc: Document) -> Doc {
        let mut d = Doc::unindexed(doc);
        d.rebuild_index();
        d
    }

    fn unindexed(doc: Document) -> Doc {
        Doc {
            doc,
            children: CowMap::new(),
            stale: IdMap::default(),
            layout: Default::default(),
            refs: Default::default(),
            version: 0,
        }
    }

    pub fn new_with_page(page_name: &str) -> Doc {
        let mut doc = Document::new_with_page(page_name);
        // Nothing to derive yet: it's current, and every edit keeps it so.
        doc.derived = Some(DERIVE_RULES);
        Doc::from_document(doc).expect("fresh document is valid")
    }

    pub(crate) fn layout_cache(&self) -> &crate::layout::LayoutCache {
        &self.layout
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    pub fn into_document(self) -> Document {
        self.doc
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn len(&self) -> usize {
        self.doc.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.doc.nodes.is_empty()
    }

    pub fn get(&self, id: NodeId) -> Option<&Node> {
        self.doc.nodes.get(&id).map(|n| &**n)
    }

    pub fn children(&self, id: NodeId) -> &[NodeId] {
        self.children.get(&id).map(|c| c.as_slice()).unwrap_or(&[])
    }

    /// The pages, in order. (The root's other child, `Definitions`, isn't one.)
    pub fn pages(&self) -> Vec<NodeId> {
        let all = self.children(ROOT_ID);
        all.iter().copied().filter(|p| self.get(*p).is_some_and(|n| n.kind == NodeKind::Page)).collect()
    }

    /// Whether the document has instances (also of mains since deleted). Without any, no layer
    /// is an instance or inside one: passes about instances can stop before looking at layers.
    pub fn has_instances(&self) -> bool {
        self.refs.has_instances()
    }

    pub(crate) fn refs_index(&self) -> &crate::refs::RefIndex {
        &self.refs
    }

    /// Ancestors from parent up to the root.
    pub fn ancestors(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.get(id).and_then(|n| n.parent), move |p| self.get(*p).and_then(|n| n.parent))
    }

    /// Is `a` a strict ancestor of `b`?
    pub fn is_ancestor(&self, a: NodeId, b: NodeId) -> bool {
        self.ancestors(b).any(|x| x == a)
    }

    /// The node and all its descendants in pre-order (parents before children).
    pub fn subtree(&self, id: NodeId) -> Vec<NodeId> {
        let mut out = vec![];
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            if self.doc.nodes.contains_key(&n) {
                out.push(n);
                stack.extend(self.children(n).iter().rev());
            }
        }
        out
    }

    pub fn page_of(&self, id: NodeId) -> Option<NodeId> {
        std::iter::once(id).chain(self.ancestors(id)).find(|n| self.get(*n).is_some_and(|n| n.kind == NodeKind::Page))
    }

    /// Top-level frames ("screens"): directly on a page, or directly in a section (Figma: sections
    /// hold top-level frames). `tests/fixtures/screens.json` is shared with the web's `DocMirror`.
    pub fn is_screen(&self, id: NodeId) -> bool {
        self.get(id).is_some_and(|n| {
            n.kind == NodeKind::Frame && n.parent.and_then(|p| self.get(p)).is_some_and(|p| p.kind.is_screen_parent())
        })
    }

    /// Transform from the node's local space to its page's space.
    pub fn world_transform(&self, id: NodeId) -> Affine {
        world_transform_from(id, |key| self.get(key))
    }

    /// Axis-aligned bounds in page space (geometry only; strokes and effects come later).
    pub fn world_bounds(&self, id: NodeId) -> Option<Rect> {
        let n = self.get(id)?;
        if !n.kind.is_scene() {
            return None;
        }
        Some(self.world_transform(id).bounds_of(n.size))
    }

    /// Fractional index that places a new child at the end of `parent`.
    pub fn index_for_append(&self, parent: NodeId) -> FractionalIndex {
        match self.children(parent).last().and_then(|c| self.get(*c)) {
            Some(last) => FractionalIndex::after(&last.index),
            None => FractionalIndex::first(),
        }
    }

    /// Apply a transaction atomically. On error the document is unchanged.
    ///
    /// Geometry derived from the changes is stored too (decision D15): auto-sizing text boxes,
    /// group boxes and auto layout. Their ops are applied after the transaction's own and appended
    /// to the returned transaction, in rounds until nothing moves (a text grows → its group
    /// refits → the auto layout around the group reflows → …).
    pub fn apply(&mut self, tx: Transaction) -> Result<Applied, DocError> {
        self.apply_inputs(tx, false).map(|(applied, _)| applied)
    }

    /// A draft replays authored instructions against the live document.
    /// Committed transactions and their inverses contain only stored results.
    /// Return the effective input prefix, which may shrink for a new copy.
    pub(crate) fn apply_inputs(&mut self, mut tx: Transaction, staged: bool) -> Result<(Applied, usize), DocError> {
        tx.recorded_overrides = None;
        tx.spacing = None;
        let mut input = tx.ops.len();
        let mut log = Log::default();
        for (i, op) in tx.ops.iter_mut().enumerate() {
            if let Op::Set { id, path, resize_children, .. } = op
                && *resize_children
            {
                if !matches!(&**path, "size" | "size.w" | "size.h") {
                    self.rollback(log);
                    return Err(DocError::new(i, "invalid_path", "resizeChildren requires a size edit"));
                }
                if let Some(n) = self.get(*id) {
                    log.resizes.entry(*id).or_insert(n.size);
                }
                *resize_children = staged;
            }
            if let Err((code, message)) = self.apply_logged(op, &mut log) {
                self.rollback(log);
                return Err(DocError::new(i, code, message));
            }
        }
        self.flush_all();
        if let Err((at, (code, message))) = self.check_links_of(&log.created_links, &log.changes) {
            // Name the last op that touched the offending node.
            let i = tx.ops.iter().rposition(|op| op_target(op) == at).unwrap_or(tx.ops.len().saturating_sub(1));
            self.rollback(log);
            return Err(DocError::new(i, code, message));
        }
        self.derive(&mut tx, &mut log)?;
        if let Err((at, (code, message))) = self.check_deleted_refs(&log.changes.deleted) {
            let i = tx.ops.iter().rposition(|op| op_target(op) == at).unwrap_or(tx.ops.len().saturating_sub(1));
            self.rollback(log);
            return Err(DocError::new(i, code, message));
        }
        if !tx.placements.is_empty()
            && let Err(error) = self.place(&mut tx)
        {
            self.rollback(log);
            return Err(error);
        }
        // A new copy has no live child geometry to consult at acceptance.
        // Reuse its final nodes once instead of sending the original boxes,
        // every transform and size adjustment, and all their inverses.
        let fold = !log.resizes.is_empty()
            && !log.changes.created.is_empty()
            && tx.preserve_geometry.is_none()
            && tx.ops.iter().enumerate().all(|(i, op)| match op {
                Op::Create { .. } => i < input,
                Op::Set { id, .. } => matches!(log.before.get(id), Some(Before::Absent)),
                _ => false,
            });
        if let Some(root) = tx.preserve_geometry.take()
            && let Some(error) = log.check_geometry(self, root)
        {
            self.rollback(log);
            return Err(error);
        }
        let mut applied = self.finish_change(tx, log);
        if fold {
            applied.tx.ops.retain_mut(|op| {
                let Op::Create { node } = op else { return false };
                *node = self.doc.nodes[&node.id].clone();
                true
            });
            input = applied.tx.ops.len();
            applied.inverse.retain(|op| matches!(op, Op::Delete { .. }));
            applied.changes.updated.clear();
        }
        Ok((applied, input))
    }

    fn finish_change(&mut self, tx: Transaction, mut log: Log) -> Applied {
        self.version += 1;
        let inverse = log.take_inverse();
        Applied { tx, inverse, changes: log.changes, version: self.version }
    }

    /// Reflow after a font change. Seed the normal geometry pass directly,
    /// so no text, styles or overrides are rewritten or added to history.
    /// None for `families` also covers changes to per-glyph fallback faces.
    pub fn remeasure_text(&mut self, families: Option<&[String]>) -> Result<Option<Applied>, DocError> {
        if families.is_some_and(<[_]>::is_empty) {
            return Ok(None);
        }
        let names = families
            .map(|fonts| fonts.iter().map(|f| f.to_ascii_lowercase()).collect::<std::collections::HashSet<_>>());
        let mut dirty = vec![];
        for (key, _) in self.refs() {
            if let crate::Ref::Font(family) = key
                && names.as_ref().is_none_or(|names| names.contains(&family.to_ascii_lowercase()))
            {
                dirty.extend(self.users_of(key));
            }
        }
        if dirty.is_empty() {
            return Ok(None);
        }
        dirty.sort_unstable();
        dirty.dedup();
        let mut log = Log { dirty, ..Default::default() };
        let mut tx = Transaction::new(vec![], crate::ops::Actor::System, "Measure text again (fonts changed)");
        self.derive(&mut tx, &mut log)?;
        Ok((!tx.ops.is_empty()).then(|| self.finish_change(tx, log)))
    }

    /// Replay staged transactions with a geometry pass between batches, publishing one version.
    /// Work on a copy so a conflict in a later batch leaves the live document untouched.
    pub(crate) fn apply_batches(
        &mut self,
        mut tx: Transaction,
        lengths: &[usize],
        mut configure: impl FnMut(&Doc, &mut Transaction) -> Result<(), DocError>,
    ) -> Result<Applied, DocError> {
        if lengths.len() <= 1 {
            configure(self, &mut tx)?;
            return self.apply(tx);
        }
        let mut working = self.clone();
        let mut input = std::mem::take(&mut tx.ops).into_iter();
        let mut inverses = Vec::with_capacity(lengths.len());
        let mut changes = ChangeSummary::default();
        let mut offset = 0;
        for &len in lengths {
            let mut batch = Transaction::new(input.by_ref().take(len).collect(), tx.actor.clone(), &tx.label);
            let part = configure(&working, &mut batch).and_then(|()| working.apply(batch)).map_err(|mut e| {
                e.op_index += offset;
                e
            })?;
            offset += len;
            tx.ops.extend(part.tx.ops);
            inverses.push(part.inverse);
            changes.created.extend(part.changes.created);
            changes.deleted.extend(part.changes.deleted);
            changes.moved.extend(part.changes.moved);
            for (id, paths) in part.changes.updated {
                changes.updated.entry(id).or_default().extend(paths);
            }
        }
        working.version = self.version + 1;
        *self = working;
        Ok(Applied { tx, inverse: inverses.into_iter().rev().flatten().collect(), changes, version: self.version })
    }

    /// Bring stored derived geometry up to date — group boxes and auto layout (and the text auto
    /// layout sizes) — as a normalization, not an edit: no history, no new version. For
    /// documents written before a rule existed or edited by hand; loading runs it. Returns how
    /// many properties changed; on error the document is unchanged.
    pub fn normalize(&mut self) -> Result<usize, DocError> {
        let mut log = Log::default();
        let derived =
            |n: &&Arc<Node>| n.auto_layout.is_some() || matches!(n.kind, NodeKind::Group | NodeKind::BooleanOp);
        log.dirty = self.doc.nodes.values().filter(derived).map(|n| n.id).collect();
        // Instances: every main counts as changed.
        log.touched = self.doc.nodes.values().filter(|n| n.kind == NodeKind::Component).map(|n| n.id).collect();
        // Bound and styled values too: a file written elsewhere may hold stale ones.
        log.created_links = self
            .doc
            .nodes
            .values()
            .filter(|n| n.bound_variables.is_some() || n.styles.is_some())
            .map(|n| n.id)
            .collect();
        let mut tx = Transaction::new(vec![], crate::ops::Actor::System, "normalize");
        self.derive(&mut tx, &mut log)?;
        self.doc.derived = Some(DERIVE_RULES);
        Ok(tx.ops.len())
    }

    /// [`Doc::normalize`] unless the document is stamped as current with [`DERIVE_RULES`] (vanGogh
    /// saved it, and every edit keeps derived geometry up to date). What loading runs.
    pub fn normalize_if_stale(&mut self) -> Result<usize, DocError> {
        if self.doc.derived == Some(DERIVE_RULES) {
            return Ok(0);
        }
        self.normalize()
    }

    /// Store the geometry derived from what `log` changed, appending its ops to `tx`.
    fn derive(&mut self, tx: &mut Transaction, log: &mut Log) -> Result<(), DocError> {
        // Derived ops set properties, except the instance pass's (which flushes after itself).
        self.flush_all();
        // Variables first: bound sizes, gaps and paddings feed the layout below (D29).
        let mut resolved = vec![];
        for id in self.resolve_targets(&log.created_links, &log.changes, &log.moved_between_modes) {
            self.resolve_ops(id, &mut resolved);
        }
        // Resized layers: a frame without auto layout in an instance places its layers by their
        // constraints, which only rebuilding the instance does.
        let resized: IdMap<()> = resolved
            .iter()
            .filter_map(|op| match op {
                Op::Set { id, path, .. } if path == "size" || path.starts_with("size.") => Some((*id, ())),
                _ => None,
            })
            .collect();
        for &id in resized.keys() {
            if let Some(n) = self.get(id)
                && n.kind.is_frame_like()
                && !matches!(log.before.get(&id), Some(Before::Absent))
            {
                log.resizes.entry(id).or_insert(n.size);
            }
        }
        let from = log.touched.len();
        self.apply_derived(resolved, tx, log)?;
        // A variable may change both the parent and a pinned child's size.
        // Keep the resolved axis as an explicit dimension for that solve.
        let input_len = tx.ops.len();
        // What else this resolved in an instance (outside mains) is what rebuilding it would
        // resolve: that doesn't make it stale (a mode set over 5k instances would rebuild them all).
        let resolved: Vec<NodeId> = log.touched.drain(from..).collect();
        for id in resolved {
            let places_layers = || {
                resized.contains_key(&id)
                    && self.get(id).is_some_and(|n| n.auto_layout.is_none())
                    && !self.children(id).is_empty()
            };
            if self.outer_instance(id).is_none() || self.enclosing_component(id).is_some() || places_layers() {
                log.touched.push(id);
            }
        }
        // Then instances, then layout; again while layout changes a main (a hugging main grew:
        // its instances follow) or resizes an instance (its layers' constraints place them).
        let mut seen = 0;
        // Each layout round derives from what changed in the round before. Auto layout leaves
        // the trees it lays out settled, so it doesn't see its own ops again (that would lay out
        // every edited tree twice; H1 R16).
        let (mut from, mut laid) = (0, 0..0);
        let (mut structural, mut indexed): (IdMap<()>, usize) = Default::default();
        for round in 0..MAX_TREE_DEPTH {
            let stale = if self.refs.has_instances() && seen < log.touched.len() {
                structural.extend(log.structural[indexed..].iter().map(|&id| (id, ())));
                indexed = log.structural.len();
                let touched = log.touched[seen..].to_vec();
                self.stale_instances(&touched, round > 0, &structural, &log.changes.updated)
            } else {
                vec![]
            };
            if round > 0 && stale.is_empty() {
                break;
            }
            let mut memo = JsonMemo::default();
            for (id, delta) in stale {
                // Only properties of its main's layers changed: those of its copies, if it can.
                let writes = match delta.and_then(|d| self.instance_delta_writes(id, &d)) {
                    Some(writes) => writes,
                    None => self.instance_writes(id),
                };
                if !writes.is_empty() {
                    self.apply_writes(writes, &mut memo, tx, log)?;
                    // It may have added, moved or removed layers: later instances read them.
                    self.flush_all();
                }
            }
            seen = log.touched.len();
            for _ in 0..MAX_TREE_DEPTH {
                let end = log.dirty.len();
                let text = crate::layout::text_ops(self, &log.dirty[from..]);
                self.apply_derived(text, tx, log)?;
                let groups = crate::layout::group_ops(self, &log.dirty[from..]);
                self.apply_derived(groups, tx, log)?;
                let fresh = [&log.dirty[from..laid.start], &log.dirty[laid.end..]].concat();
                let start = log.dirty.len();
                let layout = if round == 0 && from == 0 && (!log.resizes.is_empty() || log.changes.updated.len() > 1) {
                    crate::layout::layout_after(self, &fresh, &log.resizes, &tx.ops[..input_len], |id| {
                        log.before.get(&id)?.node(&log.inverse).map(AsRef::as_ref)
                    })
                } else {
                    crate::layout::layout_ops(self, &fresh)
                };
                self.apply_derived(layout, tx, log)?;
                if log.dirty.len() == end {
                    break;
                }
                (from, laid) = (end, start..log.dirty.len());
            }
            from = log.dirty.len();
            laid = from..from;
            if !self.refs.has_instances() {
                break;
            }
        }
        Ok(())
    }

    /// Apply derived ops and append them to `tx`; on error the whole transaction is rolled back.
    fn apply_derived(&mut self, ops: Vec<Op>, tx: &mut Transaction, log: &mut Log) -> Result<(), DocError> {
        for op in ops {
            if let Err((code, message)) = self.apply_logged(&op, log) {
                self.rollback(std::mem::take(log));
                return Err(DocError::new(tx.ops.len(), code, format!("derived geometry: {message}")));
            }
            tx.ops.push(op);
        }
        Ok(())
    }

    /// Apply what the instance pass writes ([`crate::instances::Write`]) and append its ops to
    /// `tx`: a rewritten layer is stored as built, with one `Set` per changed property in the
    /// transaction and its inverse — the ops `Doc::apply` would have made of those sets.
    fn apply_writes(
        &mut self,
        writes: Vec<crate::instances::Write>,
        memo: &mut JsonMemo,
        tx: &mut Transaction,
        log: &mut Log,
    ) -> Result<(), DocError> {
        use crate::fields::KEYS;
        for w in writes {
            let (node, keys) = match w {
                crate::instances::Write::Op(op) => {
                    self.apply_derived(vec![op], tx, log)?;
                    continue;
                }
                crate::instances::Write::Node(node, keys) => (*node, keys),
                crate::instances::Write::Copy { id, keys, from } => {
                    self.copy_props(id, &keys, from, memo, tx, log)?;
                    continue;
                }
            };
            let id = node.id;
            let old = self.doc.nodes.get(&id).cloned().expect("the pass rewrites layers that exist");
            if let Err(m) = node.validate() {
                self.rollback(std::mem::take(log));
                return Err(DocError::new(tx.ops.len(), "invalid_value", format!("derived instance layer: {m}")));
            }
            let node = Arc::new(node);
            for i in keys {
                let op = Op::set_shared(id, KEYS[i], memo.json(i, &node, true));
                self.note_dirty(&op, &mut log.dirty);
                self.remember(&op, &mut log.before);
                log.touched.push(id);
                log.starts.push(log.inverse.len());
                log.inverse.push(Op::set_shared(id, KEYS[i], memo.json(i, &old, false)));
                log.changes.updated.entry(id).or_default().push(KEYS[i].into());
                tx.ops.push(op);
            }
            self.refs.update(&old, &node);
            self.doc.nodes.insert(id, node);
        }
        Ok(())
    }

    /// Give layer `id` properties `keys` of layer `from`, in place (no copy of the layer when
    /// nothing else holds it), with one `Set` per property in the transaction and its inverse.
    /// What carries a main's look to 5k instances. (The inverse restores the layer exactly, so
    /// it isn't kept aside for a rollback.)
    fn copy_props(
        &mut self,
        id: NodeId,
        keys: &[usize],
        from: NodeId,
        memo: &mut JsonMemo,
        tx: &mut Transaction,
        log: &mut Log,
    ) -> Result<(), DocError> {
        use crate::fields::{COPY, KEYS};
        let src = Arc::clone(self.doc.nodes.get(&from).expect("a source layer"));
        let old = self.doc.nodes.get(&id).expect("a copy");
        let refs_before = crate::refs::refs_of(old);
        for &i in keys {
            log.inverse_start(memo.json(i, old, false), id, i);
        }
        let node = Arc::make_mut(self.doc.nodes.get_mut(&id).expect("a copy"));
        for &i in keys {
            COPY[i](node, &src);
        }
        let other_refs = crate::refs::refs_of(node) != refs_before;
        if let Err(m) = node.validate() {
            self.rollback(std::mem::take(log));
            return Err(DocError::new(tx.ops.len(), "invalid_value", format!("derived instance layer: {m}")));
        }
        if other_refs {
            self.refs.replace(id, &refs_before, &self.doc.nodes[&id]);
        }
        for &i in keys {
            let op = Op::set_shared(id, KEYS[i], memo.json(i, &src, true));
            self.note_dirty(&op, &mut log.dirty);
            log.touched.push(id);
            log.changes.updated.entry(id).or_default().push(KEYS[i].into());
            tx.ops.push(op);
        }
        Ok(())
    }

    /// Take back the transaction just applied (e.g. because it couldn't be persisted): the
    /// document *and its version* are as before, as if it never happened, so clients see no
    /// version gap. `applied` must be the latest transaction (`stale` otherwise); nothing is
    /// recorded anywhere. On error the document is unchanged.
    pub fn revert(&mut self, applied: Applied) -> Result<(), DocError> {
        self.layout.clear();
        if applied.version != self.version {
            let msg = format!("version {} is not the latest ({})", applied.version, self.version);
            return Err(DocError::new(0, "stale", msg));
        }
        let mut log = Log::default();
        for (i, op) in applied.inverse.iter().enumerate() {
            if let Err((code, message)) = self.apply_logged(op, &mut log) {
                self.rollback(log);
                return Err(DocError::new(i, code, message));
            }
        }
        self.flush_all();
        self.version -= 1;
        Ok(())
    }

    /// Apply one op, recording what rollback, undo and the derived-geometry pass need.
    fn apply_logged(&mut self, op: &Op, log: &mut Log) -> Result<(), (&'static str, String)> {
        self.settle(op);
        let start = log.inverse.len();
        match op {
            Op::Set { id, .. } => log.touched.push(*id),
            Op::Create { node } => {
                log.touched.push(node.id);
                log.structural.extend([node.id, node.parent.unwrap_or(ROOT_ID)]);
                if crate::links::has_links(node) {
                    log.created_links.push(node.id);
                }
            }
            Op::Delete { id } | Op::Move { id, .. } => {
                let parent = self.get(*id).and_then(|n| n.parent);
                log.touched.extend(parent);
                log.structural.extend(parent);
            }
        }
        if let Op::Move { id, parent, .. } = op {
            log.touched.extend([*id, *parent]);
            log.structural.extend([*id, *parent]);
        }
        if let Op::Delete { .. } = op {
            // What a delete removed is known once it's done (its inverse lists it).
            self.apply_op(op, &mut log.changes, &mut log.inverse)?;
            log.deleted(start);
        } else {
            self.note_dirty(op, &mut log.dirty);
            // Also a layer that leaves one moved earlier here: it is no longer below that one when values resolve.
            if let Op::Move { id, parent, .. } = op
                && (self.mode_context(self.get(*id).and_then(|n| n.parent)) != self.mode_context(Some(*parent))
                    || (!log.moved_between_modes.is_empty()
                        && self.ancestors(*id).any(|a| log.moved_between_modes.contains(&a))))
            {
                log.moved_between_modes.push(*id);
            }
            self.remember(op, &mut log.before);
            self.apply_op(op, &mut log.changes, &mut log.inverse)?;
        }
        log.starts.push(start);
        Ok(())
    }

    /// Record the node `op` touches as it is now (first touch wins; deletes: [`Log::deleted`]).
    fn remember(&self, op: &Op, before: &mut IdMap<Before>) {
        match op {
            Op::Create { node } => {
                before.entry(node.id).or_insert(Before::Absent);
            }
            Op::Delete { .. } => {}
            Op::Set { id, .. } | Op::Move { id, .. } => {
                before
                    .entry(*id)
                    .or_insert_with(|| self.doc.nodes.get(id).map_or(Before::Absent, |n| Before::Was(n.clone())));
            }
        }
    }

    /// Undo the ops applied so far. The inverse ops normally restore everything; should one fail
    /// (a bug), the recorded originals put the document back exactly instead of panicking with a
    /// half-applied document.
    fn rollback(&mut self, log: Log) {
        // The kept layout tree may have seen ops that are now undone.
        self.layout.clear();
        let mut scratch = vec![];
        for batch in log.batches_rev() {
            for inv in batch {
                self.settle(inv);
                scratch.clear();
                if let Err((code, message)) = self.apply_op(inv, &mut ChangeSummary::default(), &mut scratch) {
                    eprintln!(
                        "vangogh-doc: an inverse op failed to apply ({code}: {message}); restoring the touched nodes"
                    );
                    for (&id, before) in &log.before {
                        match before.node(&log.inverse) {
                            Some(n) => self.doc.nodes.insert(id, n.clone()),
                            None => self.doc.nodes.remove(&id),
                        };
                    }
                    self.rebuild_index();
                    return;
                }
            }
        }
        self.flush_all();
    }

    /// Layers whose layout an op can affect (checked before it is applied, so old parents are
    /// still known; deletes: [`Log::deleted`]).
    fn note_dirty(&self, op: &Op, dirty: &mut Vec<NodeId>) {
        match op {
            // A plain shape derives nothing itself: what it changes is its parent's (a group's
            // box, an auto layout). Text, frames and groups derive geometry of their own.
            Op::Create { node } if !node.kind.is_container() && node.text.is_none() => note_parent(dirty, node.parent),
            Op::Create { node } => dirty.push(node.id),
            Op::Delete { .. } => {}
            Op::Set { id, path, .. } if path.split('.').next() == Some("layoutDirection") => {
                dirty.push(*id);
                self.note_direction_change(*id, dirty);
            }
            // Even a same-value binding changes who controls this dimension
            // when the cached parent layout next resizes.
            Op::Set { id, path, value, .. } if path == "boundVariables" => {
                let old = self.get(*id).and_then(|n| n.bound_variables.as_ref());
                if ["size.w", "size.h"]
                    .iter()
                    .any(|k| old.is_some_and(|b| b.contains_key(*k)) != value.get(*k).is_some())
                {
                    dirty.push(*id);
                }
            }
            Op::Set { id, path, .. } if crate::layout::affects_geometry(path) => dirty.push(*id),
            Op::Set { .. } => {}
            Op::Move { id, parent, .. } => {
                dirty.push(*id);
                dirty.push(*parent);
                let node = self.get(*id);
                dirty.extend(node.and_then(|n| n.parent));
                // An inherited direction that changes reaches every auto layout inside.
                if node.is_some_and(|n| n.layout_direction.is_none())
                    && self.layout_direction(*parent) != self.layout_direction(*id)
                {
                    self.note_direction_change(*id, dirty);
                }
            }
        }
    }

    /// The auto-layout frames inside `id`, whose flow follows its direction.
    fn note_direction_change(&self, id: NodeId, dirty: &mut Vec<NodeId>) {
        dirty.extend(
            self.subtree(id).into_iter().skip(1).filter(|d| self.get(*d).is_some_and(|n| n.auto_layout.is_some())),
        );
    }

    /// Apply one op, appending the ops that undo it to `inverse` (nothing when it fails).
    fn apply_op(
        &mut self,
        op: &Op,
        changes: &mut ChangeSummary,
        inverse: &mut Vec<Op>,
    ) -> Result<(), (&'static str, String)> {
        match op {
            Op::Create { node } => {
                let parent =
                    node.parent.ok_or(("invalid_parent", "only the document root may lack a parent".into()))?;
                // (A layer that doesn't exist yet has nothing below it.)
                self.check_placement(node, parent, &node.index, 0)?;
                node.validate().map_err(|m| ("invalid_value", m))?;
                if !self.doc.nodes.insert_new(node.id, node.clone()) {
                    return Err(("duplicate_id", format!("node {} already exists", node.id)));
                }
                self.refs.add(node);
                self.insert_child(parent, node.id);
                changes.created.push(node.id);
                inverse.push(Op::Delete { id: node.id });
            }
            Op::Delete { id } => {
                if *id == ROOT_ID {
                    return Err(("forbidden", "the document root cannot be deleted".into()));
                }
                let node = self.get(*id).ok_or_else(|| ("not_found", format!("node {id} does not exist")))?;
                let (kind, parent) = (node.kind, node.parent.expect("non-root has a parent"));
                if kind == NodeKind::Page {
                    self.flush(ROOT_ID);
                    if self.pages().len() <= 1 {
                        return Err(("forbidden", "a document must keep at least one page".into()));
                    }
                }
                self.remove_child(parent, *id);
                // The subtree, parents before children (`settle` brought its lists up to date).
                let (mut next, mut below) = (Some(*id), vec![]);
                while let Some(n) = next.take().or_else(|| below.pop()) {
                    let node = self.doc.nodes.remove(&n).expect("in the subtree");
                    if let Some(kids) = self.children.remove(&n) {
                        below.extend(kids.iter().rev());
                    }
                    self.stale.remove(&n);
                    self.refs.remove(&node);
                    changes.deleted.push(n);
                    inverse.push(Op::Create { node });
                }
            }
            Op::Set { id, path, value, .. } => {
                if !Node::is_settable_path(path) {
                    return Err((
                        "invalid_path",
                        format!("{path:?} is not a property that can be set (structure changes by create/delete/move)"),
                    ));
                }
                let node = self.get(*id).ok_or_else(|| ("not_found", format!("node {id} does not exist")))?;
                // Only the property the path is in goes through JSON ([`crate::fields`]).
                let key = path.split('.').next().unwrap_or(path);
                let field = crate::fields::get(node, key).expect("settable paths start at a node property");
                let mut json = Value::Object(serde_json::Map::from_iter([(key.to_string(), field)]));
                // The inverse sets the shallowest absent (null) part of the path back to null, e.g.
                // `constraints` for `constraints.horizontal` on a node without constraints (setting
                // the leaf back to null would leave `Some(default)` behind, or fail). A key its
                // object doesn't have yet (a map entry: `variable.valuesByMode.<mode>`; a field
                // left out when empty) is undone by putting the object back as it was: null isn't
                // a value of every field.
                let (inv_path, old) = match path::shallowest_absent(&json, path) {
                    Some(p) => (p.to_string().into(), Value::Null),
                    None => match path.rsplit_once('.') {
                        Some((parent, leaf)) if path::get(&json, parent).get(leaf).is_none() => {
                            (parent.to_string().into(), path::get(&json, parent))
                        }
                        _ => (path.clone(), path::get(&json, path)),
                    },
                };
                path::set(&mut json, path, Value::clone(value)).map_err(|m| ("invalid_path", m))?;
                let mut updated = node.clone();
                let new = json.as_object_mut().and_then(|o| o.remove(key)).expect("set keeps the key");
                crate::fields::set(&mut updated, key, new)
                    .expect("listed above")
                    .map_err(|e| ("invalid_value", format!("invalid value for {path:?}: {e}")))?;
                updated.validate().map_err(|m| ("invalid_value", m))?;
                if updated.instance_source.is_some() != node.instance_source.is_some() {
                    return Err((
                        "forbidden",
                        "a layer becomes or stops being part of an instance only by being created or deleted \
                         (instanceSource can't be added or removed)"
                            .into(),
                    ));
                }
                if updated.kind == NodeKind::Document && path != "name" && path.split('.').next() != Some("document") {
                    return Err(("forbidden", "only the document's name and settings can be changed".into()));
                }
                if let Some(old) = self.doc.nodes.insert(*id, Arc::new(updated)) {
                    self.refs.update(&old, &self.doc.nodes[id]);
                }
                changes.updated.entry(*id).or_default().push(path.clone());
                inverse.push(Op::set_json(*id, inv_path, old));
            }
            Op::Move { id, parent, index } => {
                let node = self.get(*id).ok_or_else(|| ("not_found", format!("node {id} does not exist")))?;
                if *id == ROOT_ID {
                    return Err(("forbidden", "the document root cannot be moved".into()));
                }
                let (old_parent, old_index) = (node.parent.expect("non-root"), node.index.clone());
                if *parent == *id || self.is_ancestor(*id, *parent) {
                    return Err(("cycle", format!("cannot move {id} into itself or its descendant {parent}")));
                }
                self.check_placement(node, *parent, index, self.height(*id))?;
                self.remove_child(old_parent, *id);
                let n = Arc::make_mut(self.doc.nodes.get_mut(id).expect("checked above"));
                n.parent = Some(*parent);
                n.index = index.clone();
                self.insert_child(*parent, *id);
                changes.moved.push(*id);
                inverse.push(Op::Move { id: *id, parent: old_parent, index: old_index });
            }
        }
        Ok(())
    }

    /// `node` (as created, or as it is when moved with its subtree) placed under `parent`.
    fn check_placement(
        &self,
        node: &Node,
        parent: NodeId,
        index: &FractionalIndex,
        height: usize,
    ) -> Result<(), (&'static str, String)> {
        let (id, kind) = (node.id, node.kind);
        let p = self.get(parent).ok_or_else(|| ("invalid_parent", format!("parent {parent} does not exist")))?;
        if !p.kind.accepts_child(kind) {
            return Err(("invalid_parent", format!("a {:?} cannot contain a {:?} ({id})", p.kind, kind)));
        }
        self.check_structure(node, p)?;
        if !index.is_valid() {
            return Err(("invalid_index", format!("invalid fractional index {:?}", index.0)));
        }
        // Renderers, layout and export walk the tree recursively: keep it shallow enough for any
        // stack (a stack overflow can't be caught; H1 R2).
        let depth = self.depth(p) + 1 + height;
        if depth > MAX_TREE_DEPTH {
            return Err(("too_deep", format!("layers can be nested at most {MAX_TREE_DEPTH} levels deep")));
        }
        Ok(())
    }

    /// How many ancestors `n` has (the root none, a page one): `ancestors(n).count()` without
    /// looking up the root.
    fn depth(&self, n: &Node) -> usize {
        let (mut depth, mut n) = (0, n);
        loop {
            match n.kind {
                NodeKind::Document => return depth,
                NodeKind::Page => return depth + 1,
                _ => match n.parent.and_then(|p| self.get(p)) {
                    Some(parent) => (depth, n) = (depth + 1, parent),
                    None => return depth,
                },
            }
        }
    }

    /// Levels below `id` (0 for a leaf or a node that doesn't exist yet).
    fn height(&self, id: NodeId) -> usize {
        self.children(id).iter().map(|c| 1 + self.height(*c)).max().unwrap_or(0)
    }

    fn insert_child(&mut self, parent: NodeId, child: NodeId) {
        self.stale.entry(parent).or_default().added.push(child);
    }

    fn remove_child(&mut self, parent: NodeId, child: NodeId) {
        self.stale.entry(parent).or_default().removed.push(child);
    }

    /// Bring the child lists `op` reads up to date: a deleted or moved layer's subtree (deleting
    /// a page also reads the pages, flushed there).
    fn settle(&mut self, op: &Op) {
        if self.stale.is_empty() {
            return;
        }
        if let Op::Delete { id } | Op::Move { id, .. } = op {
            // (A leaf with an up-to-date list, the common case, has nothing to walk.)
            if self.stale.contains_key(id) || !self.children(*id).is_empty() {
                let mut stack = vec![*id];
                while let Some(n) = stack.pop() {
                    self.flush(n);
                    stack.extend_from_slice(self.children(n));
                }
            }
        }
    }

    fn flush_all(&mut self) {
        let parents: Vec<NodeId> = self.stale.keys().copied().collect();
        for p in parents {
            self.flush(p);
        }
    }

    /// Apply the recorded edits of `parent`'s child list in one pass: drop the removed, then
    /// merge in the added that are still its children, in `(index, id)` order. O(n + k log n)
    /// for k edits of an n-child list, however many ops made them.
    fn flush(&mut self, parent: NodeId) {
        let Some(Stale { added, mut removed }) = self.stale.remove(&parent) else { return };
        let nodes = &self.doc.nodes;
        if !self.children.contains_key(&parent) {
            self.children.insert(parent, Arc::default());
        }
        let list = Arc::make_mut(self.children.get_mut(&parent).expect("just made"));
        if !removed.is_empty() {
            removed.sort_unstable();
            list.retain(|c| removed.binary_search(c).is_err());
        }
        // Added then removed or moved on (or added twice) in the same transaction: keep the
        // layers that are its children now, once.
        let mut added: Vec<(&FractionalIndex, NodeId)> = added
            .into_iter()
            .filter_map(|c| nodes.get(&c).filter(|n| n.parent == Some(parent)).map(|n| (&n.index, c)))
            .collect();
        if added.is_empty() {
            return;
        }
        added.sort_unstable();
        added.dedup();
        let mut merged = Vec::with_capacity(list.len() + added.len());
        let mut from = 0;
        for (index, id) in added {
            let at = from + list[from..].partition_point(|c| (&nodes[c].index, *c) < (index, id));
            merged.extend_from_slice(&list[from..at]);
            merged.push(id);
            from = at;
        }
        merged.extend_from_slice(&list[from..]);
        *list = merged;
    }

    fn rebuild_index(&mut self) {
        self.stale.clear();
        self.refs = crate::refs::RefIndex::build(self.doc.nodes.values().map(|n| &**n));
        self.rebuild_children();
    }

    fn rebuild_children(&mut self) {
        let mut children: IdMap<Vec<NodeId>> = IdMap::default();
        for n in self.doc.nodes.values() {
            if let Some(p) = n.parent {
                children.entry(p).or_default().push(n.id);
            }
        }
        for list in children.values_mut() {
            in_order(&self.doc.nodes, list);
        }
        self.children = children.into_iter().map(|(p, list)| (p, Arc::new(list))).collect::<CowMap<_, _>>();
    }

    /// Validate each node and traverse the child index once to verify order, depth and reachability.
    pub fn check_invariants(&self) -> Result<(), String> {
        self.check_tree(Node::validate)?;
        if self.refs != crate::refs::RefIndex::build(self.doc.nodes.values().map(|n| &**n)) {
            return Err("reference index out of date".into());
        }
        self.check_all_links()
    }

    /// The tree and its indexes, each layer checked by `validate`.
    fn check_tree(&self, validate: fn(&Node) -> Result<(), String>) -> Result<(), String> {
        let root = self.doc.nodes.get(&ROOT_ID).ok_or("missing document root 0:0")?;
        if root.kind != NodeKind::Document || root.parent.is_some() {
            return Err("node 0:0 must be the document root".into());
        }
        if self.pages().is_empty() {
            return Err("document has no pages".into());
        }
        for (id, n) in &self.doc.nodes {
            if *id != n.id {
                return Err(format!("node keyed {id} has id {}", n.id));
            }
            validate(n).map_err(|m| format!("node {id}: {m}"))?;
            if let Some(p) = n.parent {
                let parent = self.doc.nodes.get(&p).ok_or_else(|| format!("node {id}: parent {p} missing"))?;
                if !parent.kind.accepts_child(n.kind) {
                    return Err(format!("node {id}: {:?} cannot be inside {:?}", n.kind, parent.kind));
                }
            } else if *id != ROOT_ID {
                return Err(format!("node {id} has no parent"));
            }
            if n.kind == NodeKind::Document && *id != ROOT_ID {
                return Err(format!("node {id}: extra document root"));
            }
        }
        let indexed: usize = self.children.values().map(|c| c.len()).sum();
        if indexed + 1 != self.doc.nodes.len() {
            return Err(format!("children index has {indexed} entries for {} nodes", self.doc.nodes.len()));
        }
        // Each child has a single parent and occurs in strictly sorted order.
        // A disconnected cycle cannot be reached from the root and fails the count.
        let mut visited = 1;
        let mut parents = vec![(ROOT_ID, 0usize)];
        while let Some((parent, depth)) = parents.pop() {
            let mut previous = None;
            for &id in self.children(parent) {
                let child = self.get(id).ok_or_else(|| format!("unknown indexed child {id}"))?;
                let key = (&child.index, id);
                if child.parent != Some(parent) || previous.is_some_and(|p| p >= key) {
                    return Err(format!("invalid children index of {parent} at {id}"));
                }
                if depth >= MAX_TREE_DEPTH {
                    return Err(format!("node {id}: nested more than {MAX_TREE_DEPTH} levels deep"));
                }
                previous = Some(key);
                visited += 1;
                if !self.children(id).is_empty() {
                    parents.push((id, depth + 1));
                }
            }
        }
        if visited != self.len() {
            return Err("disconnected nodes or cycle in ancestors".into());
        }
        Ok(())
    }

    /// The design-system links of what a transaction changed ([`crate::links`]).
    /// (`created`: the created layers with links, [`Log::created_links`]; the others have none.)
    fn check_links_of(&self, created: &[NodeId], c: &ChangeSummary) -> Result<(), (NodeId, (&'static str, String))> {
        let touched: Vec<NodeId> = created.iter().chain(c.updated.keys()).chain(&c.moved).copied().collect();
        self.check_touched_links(&touched, created, &c.moved)
    }

    /// The layers using `r` (a font family, an image blob), in no particular order.
    pub fn users_of(&self, r: &crate::Ref) -> impl Iterator<Item = NodeId> + use<'_> {
        self.refs.users(r).into_iter().flatten().copied()
    }

    /// Every font family and image the document uses, with how many layers use it.
    pub fn refs(&self) -> impl Iterator<Item = (&crate::Ref, usize)> + '_ {
        self.refs.iter().map(|(r, users)| (r, users.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::{Actor, Transaction};
    use vangogh_schema::{Color, Paint, Size};

    fn tx(ops: Vec<Op>) -> Transaction {
        Transaction::new(ops, Actor::System, "test")
    }

    fn page(d: &Doc) -> NodeId {
        d.pages()[0]
    }

    fn rect(d: &Doc, id: NodeId, parent: NodeId) -> Node {
        let mut n = Node::new(id, NodeKind::Rectangle, Some(parent), d.index_for_append(parent), "Rect");
        n.size = Size::new(100.0, 50.0);
        n
    }

    #[test]
    fn an_indexed_cycle_disconnected_from_the_page_is_invalid() {
        let mut doc = Document::new_with_page("Page");
        let a = NodeId::new(1, 1);
        let b = NodeId::new(1, 2);
        for (id, parent) in [(a, b), (b, a)] {
            doc.nodes
                .insert(id, Arc::new(Node::new(id, NodeKind::Frame, Some(parent), FractionalIndex::first(), "Frame")));
        }
        assert!(Doc::from_document(doc).unwrap_err().message.contains("cycle"));
    }

    #[test]
    fn a_copy_with_replaced_layers_reorders_them_and_leaves_the_original_alone() {
        let mut d = Doc::new_with_page("Page 1");
        let p = page(&d);
        let ids: Vec<NodeId> = (1..=3).map(|i| NodeId::new(1, i)).collect();
        for id in &ids {
            let r = rect(&d, *id, p);
            d.apply(tx(vec![Op::create(r)])).unwrap();
        }
        let d = Doc::for_layout(d.document().clone()).unwrap();
        // The first rect goes last and gets wider; the others stay as they are.
        let mut first = d.get(ids[0]).unwrap().clone();
        first.index = d.index_for_append(p);
        first.size.w = 300.0;
        let copy = d.with_layers(vec![first]).unwrap();
        assert_eq!(copy.children(p), &[ids[1], ids[2], ids[0]]);
        assert_eq!(copy.get(ids[0]).unwrap().size.w, 300.0);
        copy.check_invariants().unwrap();
        assert_eq!(d.children(p), &ids[..]);
        assert_eq!(d.get(ids[0]).unwrap().size.w, 100.0);
        // A layer can't change parent here, or be a value its kind can't hold.
        let mut moved = d.get(ids[1]).unwrap().clone();
        moved.parent = Some(ids[2]);
        assert!(d.with_layers(vec![moved]).is_err());
        let mut bad = d.get(ids[1]).unwrap().clone();
        bad.opacity = 2.0;
        assert!(d.with_layers(vec![bad]).is_err());
    }

    #[test]
    fn create_set_move_delete_and_undo() {
        let mut d = Doc::new_with_page("Page 1");
        let original = d.document().clone();
        let p = page(&d);
        let mut frame = Node::new(NodeId::new(1, 1), NodeKind::Frame, Some(p), d.index_for_append(p), "Screen");
        frame.size = Size::new(390.0, 844.0);
        let r = rect(&d, NodeId::new(1, 2), p);
        let a1 = d.apply(tx(vec![Op::create(frame), Op::create(r)])).unwrap();
        assert_eq!(d.children(p), &[NodeId::new(1, 1), NodeId::new(1, 2)]);

        let idx = d.index_for_append(NodeId::new(1, 1));
        let a2 = d
            .apply(tx(vec![
                Op::set(NodeId::new(1, 2), "fills", vec![Paint::solid(Color::from_hex("#1473E6").unwrap())]),
                Op::set(NodeId::new(1, 2), "size.w", 120.0),
                Op::Move { id: NodeId::new(1, 2), parent: NodeId::new(1, 1), index: idx },
            ]))
            .unwrap();
        assert_eq!(d.get(NodeId::new(1, 2)).unwrap().size.w, 120.0);
        assert_eq!(d.children(NodeId::new(1, 1)), &[NodeId::new(1, 2)]);
        assert_eq!(a2.changes.moved, vec![NodeId::new(1, 2)]);

        let a3 = d.apply(tx(vec![Op::Delete { id: NodeId::new(1, 1) }])).unwrap();
        assert_eq!(a3.changes.deleted.len(), 2);
        assert!(d.get(NodeId::new(1, 2)).is_none());
        d.check_invariants().unwrap();

        for a in [a3, a2, a1] {
            d.apply(tx(a.inverse)).unwrap();
            d.check_invariants().unwrap();
        }
        assert_eq!(d.document(), &original);
    }

    #[test]
    fn failed_transaction_rolls_back_completely() {
        let mut d = Doc::new_with_page("Page 1");
        let p = page(&d);
        let before = d.document().clone();
        let r = rect(&d, NodeId::new(1, 1), p);
        let err = d
            .apply(tx(vec![
                Op::create(r),
                Op::set(NodeId::new(1, 1), "opacity", 0.5),
                Op::set(NodeId::new(1, 1), "opacity", 7.0),
            ]))
            .unwrap_err();
        assert_eq!(err.op_index, 2);
        assert_eq!(err.code, "invalid_value");
        assert_eq!(d.document(), &before);
        assert_eq!(d.version(), 0);
    }

    #[test]
    fn revert_restores_the_state_and_the_version() {
        let mut d = Doc::new_with_page("Page 1");
        let p = page(&d);
        d.apply(tx(vec![Op::create(rect(&d, NodeId::new(1, 1), p))])).unwrap();
        let (before, v) = (d.document().clone(), d.version());
        let a = d
            .apply(tx(vec![
                Op::set(NodeId::new(1, 1), "constraints.horizontal", "max"),
                Op::Delete { id: NodeId::new(1, 1) },
            ]))
            .unwrap();
        d.revert(a).unwrap();
        assert_eq!((d.document(), d.version()), (&before, v));
        d.check_invariants().unwrap();
        // Only the latest transaction can be taken back.
        let a1 = d.apply(tx(vec![Op::set(NodeId::new(1, 1), "opacity", 0.5)])).unwrap();
        d.apply(tx(vec![Op::set(NodeId::new(1, 1), "opacity", 0.2)])).unwrap();
        let (after, v2) = (d.document().clone(), d.version());
        assert_eq!(d.revert(a1).unwrap_err().code, "stale");
        assert_eq!((d.document(), d.version()), (&after, v2));
    }

    #[test]
    fn rejects_cycles_bad_parents_and_structural_sets() {
        let mut d = Doc::new_with_page("Page 1");
        let p = page(&d);
        let f1 = Node::new(NodeId::new(1, 1), NodeKind::Frame, Some(p), d.index_for_append(p), "A");
        d.apply(tx(vec![Op::create(f1)])).unwrap();
        let f2 = Node::new(NodeId::new(1, 2), NodeKind::Frame, Some(NodeId::new(1, 1)), FractionalIndex::first(), "B");
        d.apply(tx(vec![Op::create(f2)])).unwrap();

        let cyc = Op::Move { id: NodeId::new(1, 1), parent: NodeId::new(1, 2), index: FractionalIndex::first() };
        assert_eq!(d.apply(tx(vec![cyc])).unwrap_err().code, "cycle");

        let r = rect(&d, NodeId::new(1, 3), p);
        d.apply(tx(vec![Op::create(r)])).unwrap();
        let into_rect = Op::Move { id: NodeId::new(1, 2), parent: NodeId::new(1, 3), index: FractionalIndex::first() };
        assert_eq!(d.apply(tx(vec![into_rect])).unwrap_err().code, "invalid_parent");

        assert_eq!(d.apply(tx(vec![Op::set(NodeId::new(1, 3), "parent", "0:1")])).unwrap_err().code, "invalid_path");
        assert_eq!(
            d.apply(tx(vec![Op::set(NodeId::new(1, 3), "text", serde_json::json!({}))])).unwrap_err().code,
            "invalid_value"
        );
        assert_eq!(d.apply(tx(vec![Op::Delete { id: p }])).unwrap_err().code, "forbidden");
        assert_eq!(d.apply(tx(vec![Op::Delete { id: ROOT_ID }])).unwrap_err().code, "forbidden");
        d.check_invariants().unwrap();
    }

    #[test]
    fn world_transform_and_bounds_compose_through_frames() {
        let mut d = Doc::new_with_page("Page 1");
        let p = page(&d);
        let mut f = Node::new(NodeId::new(1, 1), NodeKind::Frame, Some(p), d.index_for_append(p), "F");
        f.transform = Affine::translate(100.0, 200.0);
        f.size = Size::new(400.0, 400.0);
        let mut r =
            Node::new(NodeId::new(1, 2), NodeKind::Rectangle, Some(NodeId::new(1, 1)), FractionalIndex::first(), "R");
        r.transform = Affine::translate(10.0, 20.0);
        r.size = Size::new(30.0, 40.0);
        d.apply(tx(vec![Op::create(f), Op::create(r)])).unwrap();
        assert_eq!(d.world_bounds(NodeId::new(1, 2)).unwrap(), Rect::new(110.0, 220.0, 30.0, 40.0));
        assert!(d.is_screen(NodeId::new(1, 1)));
        assert!(!d.is_screen(NodeId::new(1, 2)));
        assert_eq!(d.page_of(NodeId::new(1, 2)), Some(p));
    }
}
