//! Derived geometry in the document: group boxes and auto layout (decision D15 in docs/02).
//!
//! Results are stored on the nodes (`transform`, `size`), like Figma's files. After the ops of a
//! transaction are applied, [`Doc::apply`] asks [`group_ops`] and [`layout_ops`] what the change
//! implies, applies those ops too and records them **in the same transaction** — so undo, drafts,
//! sync, the op log and every reader (renderers, export, hit testing, the AI) see the derived
//! geometry without deriving it.
//!
//! Groups and boolean groups are as big as what they hold ([`group_ops`]).
//!
//! Auto layout: each changed layer whose parent (or itself) has auto layout climbs to the top of
//! its chain of auto-layout ancestors (a size change only propagates through auto-layout parents;
//! a plain frame keeps its size whatever its children do). Groups are seen through: a change
//! inside one reaches the frame that places it. That subtree is laid out by `vangogh-layout` and
//! compared with what is stored.
//!
//! Text is measured by a function the process installs once ([`set_text_measurer`]; the command
//! registry installs Skia's). Without one, text keeps its stored size.

use crate::doc::Doc;
use crate::ops::Op;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};
use vangogh_geometry::{Affine, Rect, Size, Vec2};
use vangogh_layout as bl;
use vangogh_schema::{
    AutoLayout, Constraint, CrossAlign, GridLine, GridTrack, LayoutMode, MainAlign, Node, NodeId, NodeKind, Sizing,
    StrokeAlign, TextData, TextResize,
};

mod stack;
pub use stack::{FreeStack, SpacingCheck, spacing_locked};

/// A text layer's box and baselines: `(width, height, first baseline, last baseline)`.
/// `width = None` = natural width (auto width); `Some(w)` = wrapped at `w` (auto height).
pub type TextMeasurer = fn(&TextData, Option<f64>) -> (f64, f64, Option<f64>, Option<f64>);

/// How many lines a text layer `(width, height)` shows, truncation included.
pub type TextLines = fn(&TextData, f64, f64) -> usize;

static MEASURER: OnceLock<TextMeasurer> = OnceLock::new();
static LINES: OnceLock<TextLines> = OnceLock::new();
pub(crate) static PAINT_BOUNDS: OnceLock<fn(&Doc, &Node) -> Rect> = OnceLock::new();

/// Use the renderer for text layout, the lines a text shows, and comparison of sibling paint
/// extents during review. A fixed text box can change its ink as fonts load.
pub fn set_layer_measurers(text: TextMeasurer, lines: TextLines, paint_bounds: fn(&Doc, &Node) -> Rect) {
    set_text_measurer(text);
    let _ = LINES.set(lines);
    let _ = PAINT_BOUNDS.set(paint_bounds);
}

/// How many lines text layer `n` shows in its box, as the installed renderer lays it out
/// ([`set_layer_measurers`]); `None` for other layers or without a renderer.
pub fn text_lines_of(n: &Node) -> Option<usize> {
    let t = n.text.as_ref().filter(|_| n.kind == NodeKind::Text)?;
    Some(LINES.get()?(t, n.size.w, n.size.h))
}

/// Install the text measurer used by auto layout (once per process; later calls are ignored).
pub fn set_text_measurer(f: TextMeasurer) {
    let _ = MEASURER.set(f);
}

/// Differences below this are not written back (floating-point noise).
pub const EPS: f64 = 1e-7;

/// Alignment controlling a distributed stack gap. With wrapping the gap
/// still participates as a minimum. Without wrapping it is dormant.
pub fn gap_distribution(node: &Node, path: &str) -> Option<&'static str> {
    let al = node.auto_layout.as_ref().filter(|a| a.mode != LayoutMode::Grid)?;
    match path {
        "autoLayout.gap" if al.main_align == MainAlign::SpaceBetween => Some("autoLayout.mainAlign"),
        "autoLayout.crossGap" if al.wrap && al.wrap_align == MainAlign::SpaceBetween => Some("autoLayout.wrapAlign"),
        _ => None,
    }
}

/// Whether setting `path` can change derived geometry (a text's size, a group's box, auto
/// layout). Looks, names and flags can't: setting them skips the layout pass (H1 R16).
pub fn affects_geometry(path: &str) -> bool {
    let field = path.split('.').next().unwrap_or(path);
    !matches!(
        field,
        "name"
            | "locked"
            | "opacity"
            | "blendMode"
            | "fills"
            | "effects"
            | "exports"
            | "cornerRadius"
            | "clipsContent"
            | "page"
            | "screen"
            // Design-system links and metadata (their values land on geometry fields, if at all).
            | "component"
            | "instance"
            | "instanceSource"
            | "componentPropertyReferences"
            | "boundVariables"
            | "styles"
            | "explicitVariableModes"
            | "semantics"
            | "variableCollection"
            | "variable"
            | "style"
            | "library"
    )
}

/// The ops that bring the layers affected by a change of `dirty` to where auto layout puts them.
pub fn layout_ops(doc: &Doc, dirty: &[NodeId]) -> Vec<Op> {
    layout_after(doc, dirty, &HashMap::new(), &[], |_| None)
}

/// Resolve explicit, bound and layout-driven frame sizes in one pass.
/// Measure pins from the original bounds while preserving any child axes
/// authored in the same edit. Replay uses the same inputs on the live tree.
pub(crate) fn layout_after<'a>(
    doc: &Doc,
    dirty: &[NodeId],
    resizes: &HashMap<NodeId, Size>,
    input: &[Op],
    before: impl Fn(NodeId) -> Option<&'a Node>,
) -> Vec<Op> {
    let mut edits = HashMap::new();
    let edit = |n: &Node| {
        let b = parent_box(n);
        bl::ConstraintEdit {
            before: bl::Rect::new(b.x, b.y, b.w, b.h),
            position: bl::Axes::splat(false),
            size: bl::Axes::splat(false),
            children_from: None,
        }
    };
    for (&id, old) in resizes {
        let Some(n) = doc.get(id) else { continue };
        if n.size == *old || !n.kind.is_frame_like() || n.kind == NodeKind::Instance || n.instance_source.is_some() {
            continue;
        }
        // A plain frame with only left/top anchors has no child work.
        if n.auto_layout.is_none()
            && !doc.children(id).iter().any(|c| doc.get(*c).is_some_and(|c| c.constraints.is_some()))
        {
            continue;
        }
        let mut e = edit(before(id).unwrap_or(n));
        e.children_from = Some(bl::Size::new(old.w, old.h));
        edits.insert(id, e);
    }
    let roots = layout_roots(doc, dirty, edits.keys().copied());
    if !roots.is_empty() && input.len() > 1 {
        for op in input {
            match op {
                Op::Set { id, path, .. } => {
                    let Some(n) = doc.get(*id).filter(|n| n.constraints.is_some() || edits.contains_key(id)) else {
                        continue;
                    };
                    let Some(old) = before(*id).filter(|o| o.parent == n.parent) else { continue };
                    let e = edits.entry(*id).or_insert_with(|| edit(old));
                    match &**path {
                        "size" => e.size = bl::Axes::splat(true),
                        "size.w" => e.size.x = true,
                        "size.h" => e.size.y = true,
                        "transform" => e.position = bl::Axes::splat(true),
                        "transform.e" => e.position.x = true,
                        "transform.f" => e.position.y = true,
                        // Style and content edits can change the measured size.
                        // Retain the old box without overriding any pins.
                        _ => {}
                    }
                }
                // A new child in an existing frame is authored at the final
                // size. A duplicated subtree is resized from its copied state.
                Op::Create { node } if node.constraints.is_some() && node.parent.and_then(&before).is_some() => {
                    let mut e = edit(node);
                    e.size = bl::Axes::splat(true);
                    e.position = bl::Axes::splat(true);
                    edits.insert(node.id, e);
                }
                _ => {}
            }
        }
    }
    // A manual resize only needs pinned branches and paths to independent
    // edits. Once a flow is reached its entire subtree participates again.
    let mut required = HashSet::new();
    if dirty.len() > 1 && roots.iter().any(|r| !has_auto_layout(doc, *r)) {
        for &id in dirty {
            for ancestor in std::iter::once(id).chain(doc.ancestors(id)) {
                if !required.insert(ancestor) {
                    break;
                }
            }
        }
    }
    let mut ops = vec![];
    let mut cache = doc.layout_cache().lock();
    // A kept tree is only good while every change to its layers reaches it: drop it if this
    // change touches it but doesn't lay it out (e.g. its chain now starts higher up).
    if cache.as_ref().is_some_and(|c| !roots.contains(&c.root) && dirty.iter().any(|id| c.touched_by(doc, *id))) {
        *cache = None;
    }
    for root in roots {
        if let Some(c) = cache.as_mut().filter(|c| c.root == root)
            && c.update(doc, dirty)
        {
            c.relayout(doc, dirty, &edits, &mut ops);
            continue;
        }
        let pinned = (!has_auto_layout(doc, root)).then_some(&required);
        *cache = Cached::build(doc, root, &edits, pinned, &mut ops);
    }
    ops
}

/// The layout tree of the auto-layout chain laid out last, kept for its next edit: an edit then
/// re-lays out only what it touches (vangogh-layout's incremental relayout), not all of it (H1 R16).
/// Kept in sync with the document by [`layout_ops`]; [`Doc`] drops it whenever the document
/// changes another way (rollback, revert, a copy).
pub(crate) struct Cached {
    root: NodeId,
    tree: bl::LayoutTree,
    /// Layer of each layout key.
    ids: Vec<NodeId>,
    keys: HashMap<NodeId, u64>,
}

/// The kept layout tree, if any (one: the chain being edited).
#[derive(Default)]
pub(crate) struct LayoutCache(std::sync::Mutex<Option<Cached>>);

impl LayoutCache {
    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, Option<Cached>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn clear(&self) {
        *self.lock() = None;
    }
}

/// A copy of a document starts without one.
impl Clone for LayoutCache {
    fn clone(&self) -> LayoutCache {
        LayoutCache::default()
    }
}

impl std::fmt::Debug for LayoutCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LayoutCache")
    }
}

impl Cached {
    /// Lay out the chain from `root` from scratch, writing back every layer, and keep its tree.
    fn build(
        doc: &Doc,
        root: NodeId,
        edits: &HashMap<NodeId, bl::ConstraintEdit>,
        pinned: Option<&HashSet<NodeId>>,
        ops: &mut Vec<Op>,
    ) -> Option<Cached> {
        let mut keys = Keys::default();
        let tree_root = build(doc, root, true, None, pinned, &mut keys)?;
        let tree = bl::LayoutTree::new(tree_root).ok()?;
        let mut c = Cached {
            root,
            ids: keys.nodes.iter().map(|n| n.id).collect(),
            keys: keys.nodes.iter().enumerate().map(|(k, n)| (n.id, k as u64)).collect(),
            tree,
        };
        c.compute(edits);
        for (k, n) in keys.nodes.iter().enumerate() {
            c.write_back(n, k as u64, ops);
        }
        // A partial tree cannot service an unrelated later edit.
        (!keys.partial).then_some(c)
    }

    /// Whether a change of `id` can change this tree: one of its layers, or a layer added to or
    /// moved into one of its frames.
    fn touched_by(&self, doc: &Doc, id: NodeId) -> bool {
        self.keys.contains_key(&id)
            || doc.get(id).and_then(|n| n.parent).is_some_and(|p| self.keys.contains_key(&p) && is_frame(doc, p))
    }

    /// Bring the tree's styles and text up to date with the changed layers in `dirty`; `false`
    /// when its structure changed (layers added, removed or reordered): build it again.
    fn update(&mut self, doc: &Doc, dirty: &[NodeId]) -> bool {
        for &id in dirty {
            let Some(&k) = self.keys.get(&id) else {
                if self.touched_by(doc, id) {
                    return false;
                }
                continue;
            };
            let Some(n) = doc.get(id) else { return false };
            let direction = direction_of(doc.layout_direction(id));
            if n.kind.is_frame_like() {
                // A new direction reaches the layers inside, whose styles carry it: rebuild.
                if self.tree.style(bl::NodeId(k)).is_some_and(|s| s.direction != direction) {
                    return false;
                }
                let kids = doc.children(id).iter().filter(|c| doc.get(**c).is_some_and(|c| c.kind.is_scene()));
                let built = self.tree.children(bl::NodeId(k));
                if !kids.copied().eq(built.iter().map(|b| self.ids[b.0 as usize])) {
                    return false;
                }
            }
            let measure = n.text.as_ref().map(|t| text_measure(t, n.size));
            let _ = self.tree.set_style(bl::NodeId(k), tree_style(n, id == self.root, direction));
            let _ = self.tree.set_measure(bl::NodeId(k), measure);
        }
        true
    }

    /// Lay out what changed and write back the layers that moved, plus the changed layers
    /// themselves (whose stored geometry may differ from where layout keeps them).
    fn relayout(
        &mut self,
        doc: &Doc,
        dirty: &[NodeId],
        edits: &HashMap<NodeId, bl::ConstraintEdit>,
        ops: &mut Vec<Op>,
    ) {
        let before: Vec<bl::Layout> =
            (0..self.ids.len() as u64).map(|k| self.tree.layout(bl::NodeId(k)).copied().unwrap_or_default()).collect();
        self.compute(edits);
        let changed: Vec<u64> = (0..self.ids.len() as u64)
            .filter(|k| self.tree.layout(bl::NodeId(*k)) != Some(&before[*k as usize]))
            .chain(dirty.iter().filter_map(|id| self.keys.get(id).copied()))
            .collect::<BTreeSet<u64>>()
            .into_iter()
            .collect();
        for k in changed {
            if let Some(n) = doc.get(self.ids[k as usize]) {
                self.write_back(n, k, ops);
            }
        }
    }

    fn compute(&mut self, edits: &HashMap<NodeId, bl::ConstraintEdit>) {
        if !edits.is_empty() {
            for (k, id) in self.ids.iter().enumerate() {
                if let Some(&edit) = edits.get(id) {
                    let _ = self.tree.set_constraint_edit(bl::NodeId(k as u64), edit);
                }
            }
        }
        self.tree.compute();
    }

    /// Write back layer `n` (key `k`), and keep its style as it will be stored, like a fresh
    /// build would read it.
    fn write_back(&mut self, n: &Node, k: u64, ops: &mut Vec<Op>) {
        let Some(l) = self.tree.layout(bl::NodeId(k)).copied() else { return };
        if let Some(stored) = write_back(n, &l, n.id == self.root, ops) {
            let direction = self.tree.style(bl::NodeId(k)).map_or(bl::Direction::Ltr, |s| s.direction);
            let _ = self.tree.set_style(bl::NodeId(k), tree_style(&stored, n.id == self.root, direction));
        }
    }
}

fn is_frame(doc: &Doc, id: NodeId) -> bool {
    doc.get(id).is_some_and(|n| n.kind.is_frame_like())
}

fn has_auto_layout(doc: &Doc, id: NodeId) -> bool {
    doc.get(id).is_some_and(|n| n.auto_layout.is_some() && n.kind.is_frame_like())
}

/// The frame that places `id`: its parent, seen through groups and boolean groups (which are
/// sized by their contents, so a change inside one is a change of the group's box).
fn placing_frame(doc: &Doc, id: NodeId) -> Option<NodeId> {
    doc.ancestors(id).find(|a| doc.get(*a).is_some_and(|n| !is_group(n)))
}

/// The tops of the auto-layout chains `dirty` belongs to, outermost first, without nesting.
fn layout_roots(doc: &Doc, dirty: &[NodeId], resizes: impl Iterator<Item = NodeId>) -> Vec<NodeId> {
    let mut roots: BTreeSet<NodeId> = resizes.collect();
    // Up the chain of auto-layout parents (one layout tree; a group ends it: what changes inside
    // the group reaches the frame around it in the next round, see `Doc::apply`).
    let top = |mut r: NodeId| {
        while let Some(p) = doc.get(r).and_then(|n| n.parent).filter(|p| has_auto_layout(doc, *p)) {
            r = p;
        }
        r
    };
    // The chain a layer joins depends on its parent only: once per parent (siblings share it).
    let mut by_parent: HashMap<NodeId, Option<NodeId>> = HashMap::new();
    for &id in dirty {
        let Some(n) = doc.get(id) else { continue };
        let root = if has_auto_layout(doc, id) {
            Some(top(id))
        } else {
            let Some(p) = n.parent else { continue };
            *by_parent.entry(p).or_insert_with(|| placing_frame(doc, id).filter(|f| has_auto_layout(doc, *f)).map(top))
        };
        roots.extend(root);
    }
    // Drop roots inside other roots' trees (laid out with them; trees stop at groups).
    let all: Vec<NodeId> = roots.iter().copied().collect();
    let in_tree = |a: &NodeId| doc.get(*a).is_some_and(|n| !is_group(n));
    all.into_iter().filter(|r| !doc.ancestors(*r).take_while(in_tree).any(|a| roots.contains(&a))).collect()
}

/// Columns, rows and cells of a grid auto-layout frame as laid out (the canvas draws its track
/// and gap handles and reorders cells with it). Edges are in the frame's own space, from its
/// top-left corner (padding included).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GridGeometry {
    /// `[left, width]` of each column.
    pub columns: Vec<[f64; 2]>,
    /// `[top, height]` of each row.
    pub rows: Vec<[f64; 2]>,
    pub column_gap: f64,
    pub row_gap: f64,
    /// Each flow child's cell area (0-based tracks), in placement order.
    pub cells: Vec<GridCell>,
}

/// Where one child of a grid sits: 0-based start track and span per axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GridCell {
    pub id: NodeId,
    pub column: usize,
    pub column_span: usize,
    pub row: usize,
    pub row_span: usize,
}

/// The grid geometry of frame `id` (`None` unless it is a grid auto-layout frame): the same
/// placement and track sizing as [`layout_ops`], from a fresh tree of its chain.
pub fn grid_geometry(doc: &Doc, id: NodeId) -> Option<GridGeometry> {
    if !doc.get(id).and_then(|n| n.auto_layout.as_ref()).is_some_and(|al| al.mode == LayoutMode::Grid) {
        return None;
    }
    let mut root = id;
    while let Some(p) = doc.get(root).and_then(|n| n.parent).filter(|p| has_auto_layout(doc, *p)) {
        root = p;
    }
    let mut keys = Keys::default();
    let tree_root = build(doc, root, true, None, None, &mut keys)?;
    let mut tree = bl::LayoutTree::new(tree_root).ok()?;
    tree.compute();
    let key = keys.nodes.iter().position(|n| n.id == id)? as u64;
    let g = tree.grid_geometry(bl::NodeId(key))?;
    Some(GridGeometry {
        columns: g.columns.iter().map(|&(a, b)| [a, b]).collect(),
        rows: g.rows.iter().map(|&(a, b)| [a, b]).collect(),
        column_gap: g.column_gap,
        row_gap: g.row_gap,
        cells: g
            .cells
            .iter()
            .map(|c| GridCell {
                id: keys.nodes[c.child.0 as usize].id,
                column: c.column,
                column_span: c.column_span,
                row: c.row,
                row_span: c.row_span,
            })
            .collect(),
    })
}

/// The layers of one layout tree; a layer's key is its position here.
#[derive(Default)]
struct Keys<'d> {
    nodes: Vec<&'d Node>,
    partial: bool,
}

impl<'d> Keys<'d> {
    fn key(&mut self, n: &'d Node) -> u64 {
        self.nodes.push(n);
        (self.nodes.len() - 1) as u64
    }
}

/// The ops that re-measure the auto-sizing text layers in `dirty`, whatever changed them (auto
/// width: both sides; auto height: the height at the current width). Text that auto layout
/// sizes (a flow child of an auto-layout frame) is measured by [`layout_ops`] instead.
pub fn text_ops(doc: &Doc, dirty: &[NodeId]) -> Vec<Op> {
    let Some(measure) = MEASURER.get() else { return vec![] };
    let texts: BTreeSet<NodeId> =
        dirty.iter().copied().filter(|id| doc.get(*id).is_some_and(|n| n.text.is_some())).collect();
    let mut ops = vec![];
    for id in &texts {
        let Some(n) = doc.get(*id) else { continue };
        let Some(t) = &n.text else { continue };
        let in_flow = n.visible
            && resizable(n)
            && !n.layout.is_some_and(|l| l.absolute)
            && n.parent.is_some_and(|p| has_auto_layout(doc, p));
        let size = match t.resize {
            _ if in_flow => continue,
            TextResize::AutoWidth => {
                let (w, h, ..) = measure(t, None);
                Size::new(w, h)
            }
            TextResize::AutoHeight => Size::new(n.size.w, measure(t, Some(n.size.w)).1),
            TextResize::Fixed => continue,
        };
        if (size.w - n.size.w).abs() > EPS || (size.h - n.size.h).abs() > EPS {
            ops.push(Op::set(n.id, "size", size));
        }
    }
    ops
}

/// Whether the first logical child is the top layer on the canvas.
pub fn first_on_top(parent: &Node) -> bool {
    parent.auto_layout.as_ref().is_some_and(|al| al.reverse_z)
}

/// Siblings in canvas order, bottom first. Pass the effective parent so previews use their
/// own stacking setting. Document order remains the source for layout and tree operations.
pub fn paint_children<'a>(parent: &'a Node, children: &'a [NodeId]) -> impl DoubleEndedIterator<Item = NodeId> + 'a {
    bl::paint_order(children, first_on_top(parent)).copied()
}

/// The children of `id` whose boxes bound what it shows: layers above a mask show only inside
/// it, so the mask's box stands for them (Figma).
pub fn bounding_children(doc: &Doc, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
    let mut masked = false;
    let children = doc.children(id);
    doc.get(id).into_iter().flat_map(move |n| paint_children(n, children)).filter(move |c| {
        let mask = doc.get(*c).is_some_and(|n| n.visible && n.mask.is_some());
        masked |= mask;
        mask || !masked
    })
}

fn is_group(n: &Node) -> bool {
    matches!(n.kind, NodeKind::Group | NodeKind::BooleanOp)
}

/// The ops that fit the groups and boolean groups that are or contain `dirty` to their contents.
///
/// A group's box is the union of its children's boxes in its own space (layers above a mask count
/// through the mask), stored like any box:
/// its transform and size are set so the box starts at its origin, and its children shift the
/// other way, so nothing moves on the page. Every reader (bounds, align, export, layout, the
/// web) then takes a group's box from its `transform` and `size` (H1 R10).
pub fn group_ops(doc: &Doc, dirty: &[NodeId]) -> Vec<Op> {
    let group = |id: &NodeId| doc.get(*id).is_some_and(is_group);
    // Each dirty group and the groups around each dirty layer (each parent climbed once).
    let (mut found, mut climbed) = (BTreeSet::new(), HashSet::new());
    for &id in dirty {
        let Some(n) = doc.get(id) else { continue };
        if is_group(n) {
            found.insert(id);
        }
        let mut up = n.parent;
        while let Some(p) = up.filter(|p| climbed.insert(*p) && group(p)) {
            found.insert(p);
            up = doc.get(p).and_then(|g| g.parent);
        }
    }
    let mut groups: Vec<(usize, NodeId)> = found.into_iter().map(|g| (doc.ancestors(g).count(), g)).collect();
    // Innermost first, so outer groups see their inner groups' new boxes.
    groups.sort_by(|a, b| b.cmp(a));
    let mut fitted: BTreeMap<NodeId, (Affine, Size)> = BTreeMap::new();
    let current = |fitted: &BTreeMap<NodeId, (Affine, Size)>, id: NodeId| {
        fitted.get(&id).copied().unwrap_or_else(|| doc.get(id).map(|n| (n.transform, n.size)).expect("in the doc"))
    };
    for (_, g) in groups {
        let kids = doc.children(g);
        let Some(u) = Rect::union_all(bounding_children(doc, g).map(|c| {
            let (t, s) = current(&fitted, c);
            t.bounds_of(s)
        })) else {
            continue; // an empty group keeps its box
        };
        let (t, s) = current(&fitted, g);
        if u.x.abs() <= EPS && u.y.abs() <= EPS && (u.w - s.w).abs() <= EPS && (u.h - s.h).abs() <= EPS {
            continue;
        }
        let shift = Affine::translate(-u.x, -u.y);
        for c in kids {
            let (ct, cs) = current(&fitted, *c);
            fitted.insert(*c, (shift.mul(&ct), cs));
        }
        fitted.insert(g, (t.mul(&Affine::translate(u.x, u.y)), Size::new(u.w, u.h)));
    }
    let mut ops = vec![];
    for (id, (t, s)) in fitted {
        let n = doc.get(id).expect("in the doc");
        if !t.approx_eq(&n.transform, EPS) {
            ops.push(Op::set(id, "transform", t));
        }
        if (s.w - n.size.w).abs() > EPS || (s.h - n.size.h).abs() > EPS {
            ops.push(Op::set(id, "size", s));
        }
    }
    ops
}

/// The node's box in its parent's space (groups store theirs, see [`group_ops`]).
fn parent_box(n: &Node) -> Rect {
    n.transform.bounds_of(n.size)
}

/// Axis-aligned with a ±1 scale (no rotation, no skew): such layers can be resized by layout.
pub fn axis_aligned(t: &Affine) -> bool {
    t.b.abs() < 1e-9 && t.c.abs() < 1e-9 && (t.a.abs() - 1.0).abs() < 1e-9 && (t.d.abs() - 1.0).abs() < 1e-9
}

/// Whether auto layout and constraints may resize `n` (axis-aligned, not a group).
pub fn resizable(n: &Node) -> bool {
    axis_aligned(&n.transform) && !is_group(n)
}

pub(crate) fn sizing_of(n: &Node) -> (Sizing, Sizing) {
    let item = n.layout.unwrap_or_default();
    if !resizable(n) {
        return (Sizing::Fixed, Sizing::Fixed);
    }
    let (mut h, mut v) = (item.sizing_h, item.sizing_v);
    if let Some(t) = &n.text {
        // Text hugs per its resize mode; Fill wins on its axis.
        let (th, tv) = match t.resize {
            TextResize::AutoWidth => (Sizing::Hug, Sizing::Hug),
            TextResize::AutoHeight => (Sizing::Fixed, Sizing::Hug),
            TextResize::Fixed => (Sizing::Fixed, Sizing::Fixed),
        };
        if h != Sizing::Fill {
            h = th;
        }
        if v != Sizing::Fill {
            v = tv;
        }
    }
    (h, v)
}

fn constraint(c: Constraint) -> bl::Constraint {
    match c {
        Constraint::Min => bl::Constraint::Min,
        Constraint::Max => bl::Constraint::Max,
        Constraint::Stretch => bl::Constraint::MinMax,
        Constraint::Center => bl::Constraint::Center,
        Constraint::Scale => bl::Constraint::Scale,
    }
}

fn cross(a: CrossAlign) -> bl::Align {
    match a {
        CrossAlign::Start => bl::Align::Start,
        CrossAlign::Center => bl::Align::Center,
        CrossAlign::End => bl::Align::End,
        CrossAlign::Baseline => bl::Align::Baseline,
    }
}

fn main_align(a: MainAlign) -> bl::MainAlign {
    match a {
        MainAlign::Start => bl::MainAlign::Start,
        MainAlign::Center => bl::MainAlign::Center,
        MainAlign::End => bl::MainAlign::End,
        MainAlign::SpaceBetween => bl::MainAlign::SpaceBetween,
    }
}

fn sizing(s: Sizing) -> bl::Sizing {
    match s {
        Sizing::Fixed => bl::Sizing::Fixed,
        Sizing::Hug => bl::Sizing::Hug,
        Sizing::Fill => bl::Sizing::Fill,
    }
}

fn grid_line(g: Option<GridLine>) -> bl::GridLine {
    g.map(|g| bl::GridLine { start: g.start, span: g.span.max(1) }).unwrap_or_default()
}

fn track(t: &GridTrack) -> bl::Track {
    match *t {
        GridTrack::Fixed { size } => bl::Track::Fixed(size),
        GridTrack::Fr { fr } => bl::Track::Fr(fr),
        GridTrack::Hug => bl::Track::Hug,
    }
}

fn auto_layout(al: &AutoLayout) -> bl::AutoLayout {
    let grid = al.grid.as_ref().map(|g| bl::GridTracks {
        columns: g.columns.iter().map(track).collect(),
        rows: g.rows.iter().map(track).collect(),
        column_gap: g.column_gap,
        row_gap: g.row_gap,
    });
    bl::AutoLayout {
        mode: match al.mode {
            LayoutMode::Horizontal => bl::LayoutMode::Horizontal,
            LayoutMode::Vertical => bl::LayoutMode::Vertical,
            LayoutMode::Grid => bl::LayoutMode::Grid,
        },
        wrap: al.wrap && al.mode != LayoutMode::Grid,
        // Non-wrapping space-between shares all free space. Keep the stored
        // value (or binding) available for wrapping or switching back.
        gap: if al.mode != LayoutMode::Grid && !al.wrap && al.main_align == MainAlign::SpaceBetween {
            bl::Gap::Auto
        } else {
            bl::Gap::Fixed(al.gap)
        },
        cross_gap: al.cross_gap,
        padding: bl::Sides {
            top: al.padding.top,
            right: al.padding.right,
            bottom: al.padding.bottom,
            left: al.padding.left,
        },
        main_align: main_align(al.main_align),
        cross_align: cross(al.cross_align),
        wrap_content_align: main_align(al.wrap_align),
        strokes_in_layout: al.strokes_in_layout,
        reverse_z: al.reverse_z,
        grid: grid.unwrap_or_default(),
    }
}

/// The stroke as layout sees it (only used with "strokes in layout").
pub(crate) fn stroke(n: &Node) -> bl::Stroke {
    let visible = n.strokes.iter().any(|p| p.visible());
    if !visible || n.stroke_weight <= 0.0 {
        return bl::Stroke::default();
    }
    let style = n.stroke_style.as_ref();
    let widths = match style.and_then(|s| s.weights) {
        Some(w) => bl::Sides { top: w.top, right: w.right, bottom: w.bottom, left: w.left },
        None => bl::Sides::all(n.stroke_weight),
    };
    let default_align = match n.kind {
        NodeKind::Line | NodeKind::Vector => StrokeAlign::Center,
        _ => StrokeAlign::Inside,
    };
    let align = match style.and_then(|s| s.align).unwrap_or(default_align) {
        StrokeAlign::Inside => bl::StrokeAlign::Inside,
        StrokeAlign::Center => bl::StrokeAlign::Center,
        StrokeAlign::Outside => bl::StrokeAlign::Outside,
    };
    bl::Stroke { widths, align }
}

/// How auto layout sees layer `n` as a child of its frame: its box in the parent's space,
/// sizing (text hugs per its resize mode; rotated layers and groups are fixed), min/max,
/// absolute position, constraints, self alignment, grid placement, stroke (for "strokes in
/// layout") and, for frames, their auto layout. This is the mapping the layout pass uses, for
/// other models of the document (codegen, lint) to lay it out the same way. Text content is
/// measured separately (a [`vangogh_layout::Measure`]; see [`set_text_measurer`]).
pub fn layout_style(n: &Node) -> bl::LayoutStyle {
    let item = n.layout.unwrap_or_default();
    let bx = parent_box(n);
    let (sh, sv) = sizing_of(n);
    let c = n.constraints.unwrap_or_default();
    let al = n.kind.is_frame_like().then_some(n.auto_layout.as_ref()).flatten();
    bl::LayoutStyle {
        visible: n.visible,
        position: bl::Point::new(bx.x, bx.y),
        size: if resizable(n) { bl::Size::new(n.size.w, n.size.h) } else { bl::Size::new(bx.w, bx.h) },
        sizing: bl::Axes::new(sizing(sh), sizing(sv)),
        min: bl::Axes::new(item.min_w, item.min_h),
        max: bl::Axes::new(item.max_w, item.max_h),
        absolute: item.absolute,
        constraints: bl::Axes::new(constraint(c.horizontal), constraint(c.vertical)),
        align_self: item.align_self.map(cross),
        justify_self: item.justify_self.map(cross),
        grid: bl::GridPlacement { column: grid_line(item.grid_column), row: grid_line(item.grid_row) },
        stroke: stroke(n),
        layout: al.map(auto_layout),
        // Its own direction; a tree resolves an inherited one (`tree_style`).
        direction: direction_of(n.layout_direction.unwrap_or_default()),
    }
}

fn direction_of(d: vangogh_schema::LayoutDirection) -> bl::Direction {
    match d {
        vangogh_schema::LayoutDirection::Ltr => bl::Direction::Ltr,
        vangogh_schema::LayoutDirection::Rtl => bl::Direction::Rtl,
    }
}

/// [`layout_style`], or for the root of a tree, its own space: at the origin, at its size.
fn tree_style(n: &Node, is_root: bool, direction: bl::Direction) -> bl::LayoutStyle {
    let mut style = bl::LayoutStyle { direction, ..layout_style(n) };
    if is_root {
        style.position = bl::Point::new(0.0, 0.0);
        style.size = bl::Size::new(n.size.w, n.size.h);
        if n.auto_layout.is_none() {
            // A manual frame's own size is an input. Dormant layout limits
            // cannot clamp that size just because a child has active pins.
            style.min = bl::Axes::splat(None);
            style.max = bl::Axes::splat(None);
        }
    }
    // A dimension owned by a variable is already resolved when layout runs.
    // Keep its position responsive without stretching that dimension again.
    if !resizable(n) {
        style.min = bl::Axes::new(Some(style.size.width), Some(style.size.height));
        style.max = style.min;
    } else if let Some(bindings) = &n.bound_variables {
        if bindings.contains_key("size.w") {
            style.min.x = Some(style.size.width);
            style.max.x = style.min.x;
        }
        if bindings.contains_key("size.h") {
            style.min.y = Some(style.size.height);
            style.max.y = style.min.y;
        }
    }
    style
}

/// The layout tree of `id`'s subtree. `inherited`: the direction around it (`None` at the top:
/// resolved from its ancestors).
fn build<'d>(
    doc: &'d Doc,
    id: NodeId,
    is_root: bool,
    inherited: Option<vangogh_schema::LayoutDirection>,
    pinned: Option<&HashSet<NodeId>>,
    keys: &mut Keys<'d>,
) -> Option<bl::LayoutNode> {
    let n = doc.get(id)?;
    if !n.kind.is_scene() {
        return None;
    }
    if !is_root && n.constraints.is_none() && pinned.is_some_and(|required| !required.contains(&id)) {
        keys.partial = true;
        return None;
    }
    let key = keys.key(n);
    let dir = match (n.layout_direction, inherited) {
        (Some(d), _) | (None, Some(d)) => d,
        (None, None) => doc.layout_direction(id),
    };
    let mut node = bl::LayoutNode::new(key, tree_style(n, is_root, direction_of(dir)));
    if let Some(t) = &n.text {
        node = node.with_measure(text_measure(t, n.size));
    }
    // Frames lay out their children (by auto layout, or by constraints when they are resized);
    // everything else is one box.
    if n.kind.is_frame_like() {
        let pinned = pinned.filter(|_| n.auto_layout.is_none());
        let kids: Vec<bl::LayoutNode> =
            doc.children(id).iter().filter_map(|c| build(doc, *c, false, Some(dir), pinned, keys)).collect();
        node = node.with_children(kids);
    }
    Some(node)
}

/// How auto layout measures text layer `n` (`None` for other layers): with the installed text
/// measurer ([`set_text_measurer`]), else its stored size. Pairs with [`layout_style`].
pub fn text_measure_of(n: &Node) -> Option<bl::Measure> {
    n.text.as_ref().filter(|_| n.kind == NodeKind::Text).map(|t| text_measure(t, n.size))
}

fn text_measure(t: &TextData, stored: Size) -> bl::Measure {
    match MEASURER.get() {
        Some(f) => {
            let f = *f;
            let t = Arc::new(t.clone());
            bl::Measure::func(move |input| {
                let (w, h, first, last) = f(&t, input.width);
                bl::Measured { size: bl::Size::new(w, h), first_baseline: first, last_baseline: last }
            })
        }
        None => bl::Measure::Static(bl::Measured::size(stored.w, stored.h)),
    }
}

/// Where a child box (in its frame's space) goes when the frame is resized from `old` to `new`,
/// per its constraints (the pure resize math of `vangogh_layout::apply_constraints`).
pub fn constrained_box(old: Size, new: Size, child: Rect, c: vangogh_schema::Constraints) -> Rect {
    let r = |x: f64, y: f64, w: f64, h: f64| bl::Rect { x, y, width: w, height: h };
    let out = bl::apply_constraints(
        r(0.0, 0.0, old.w, old.h),
        r(0.0, 0.0, new.w, new.h),
        r(child.x, child.y, child.w, child.h),
        bl::Axes::new(constraint(c.horizontal), constraint(c.vertical)),
    );
    Rect::new(out.x, out.y, out.width, out.height)
}

/// The transform and size that put `n` (whose parent-space box is `bx`) at `to`: resizable
/// layers take the new size; others (rotated, groups) only move.
pub fn placed(n: &Node, bx: Rect, to: Rect) -> (Affine, Size) {
    let t = n.transform;
    if resizable(n) {
        let size = Size::new(to.w.max(0.0), to.h.max(0.0));
        let e = if t.a > 0.0 { to.x } else { to.x + size.w };
        let f = if t.d > 0.0 { to.y } else { to.y + size.h };
        (t.with_translation(Vec2::new(e, f)), size)
    } else {
        let tr = t.translation();
        (t.with_translation(Vec2::new(tr.x + to.x - bx.x, tr.y + to.y - bx.y)), n.size)
    }
}

/// Ops that move/resize `n` to its computed layout `l` (relative to its parent's top-left);
/// the layer as they leave it, when they change it.
fn write_back(n: &Node, l: &bl::Layout, is_root: bool, ops: &mut Vec<Op>) -> Option<Node> {
    let new_size = Size::new(l.width.max(0.0), l.height.max(0.0));
    let size_changed = |s: &Size| (s.w - new_size.w).abs() > EPS || (s.h - new_size.h).abs() > EPS;
    let (transform, size) = if is_root {
        (n.transform, if resizable(n) && size_changed(&n.size) { new_size } else { n.size })
    } else {
        let (t, s) = placed(n, parent_box(n), Rect::new(l.x, l.y, new_size.w, new_size.h));
        (if t.approx_eq(&n.transform, EPS) { n.transform } else { t }, if size_changed(&n.size) { s } else { n.size })
    };
    if transform == n.transform && size == n.size {
        return None;
    }
    if transform != n.transform {
        ops.push(Op::set(n.id, "transform", transform));
    }
    if size != n.size {
        ops.push(Op::set(n.id, "size", size));
    }
    Some(Node { transform, size, ..n.clone() })
}
