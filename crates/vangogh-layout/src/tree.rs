//! The layout tree: storage, the mutation API, dirty propagation, and the measure / arrange
//! drivers. The container algorithms live in [`crate::flex`] and [`crate::grid`].

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fmt;

use crate::constraints::{Rect, anchor_axis, apply_constraint_axis};
use crate::measure::{Measure, MeasureInput};
use crate::style::{Axes, Axis, LayoutMode, LayoutStyle, Sides, Size, Sizing};

/// Visit siblings back to front without reordering the underlying tree. Exactly one slice
/// is nonempty, so neither direction needs a copy or a per-child stacking check.
pub fn paint_order<T>(children: &[T], reverse_z: bool) -> impl DoubleEndedIterator<Item = &T> {
    let (first_on_top, last_on_top) = children.split_at(if reverse_z { children.len() } else { 0 });
    first_on_top.iter().rev().chain(last_on_top)
}

/// A node key. The document model maps its own ids to these (e.g. through an interner).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub u64);

impl From<u64> for NodeId {
    fn from(v: u64) -> Self {
        NodeId(v)
    }
}

impl fmt::Display for NodeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// An input node with its subtree, used to build a [`LayoutTree`] or insert into one.
#[derive(Debug, Clone)]
pub struct LayoutNode {
    /// Unique key.
    pub id: NodeId,
    /// Layout properties.
    pub style: LayoutStyle,
    /// Intrinsic size for leaves (text, images). Ignored on auto-layout containers.
    pub measure: Option<Measure>,
    /// Children in document order (the order auto layout flows them in).
    pub children: Vec<LayoutNode>,
}

impl LayoutNode {
    /// A node without children or measure.
    pub fn new(id: impl Into<NodeId>, style: LayoutStyle) -> Self {
        Self { id: id.into(), style, measure: None, children: Vec::new() }
    }

    /// Builder: set the children.
    pub fn with_children(mut self, children: Vec<LayoutNode>) -> Self {
        self.children = children;
        self
    }

    /// Builder: set the measure.
    pub fn with_measure(mut self, measure: Measure) -> Self {
        self.measure = Some(measure);
        self
    }
}

/// The computed layout of one node.
///
/// `x`/`y` are relative to the parent's top-left corner (its outer edge, not its content box);
/// for the root they are its stored position. Baselines are distances from this node's top edge.
/// Values are unrounded `f64` (see the crate docs for the rounding policy).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Layout {
    /// Left, relative to the parent.
    pub x: f64,
    /// Top, relative to the parent.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
    /// First baseline (from the first text descendant in flow order), if any.
    pub first_baseline: Option<f64>,
    /// Last baseline, if any.
    pub last_baseline: Option<f64>,
}

impl Layout {
    /// The rect (relative to the parent).
    pub fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.width, self.height)
    }
}

/// Errors from tree mutations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayoutError {
    /// The id is not in the tree.
    UnknownNode(NodeId),
    /// The id is already in the tree.
    DuplicateId(NodeId),
}

impl fmt::Display for LayoutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LayoutError::UnknownNode(id) => write!(f, "unknown layout node {id}"),
            LayoutError::DuplicateId(id) => write!(f, "duplicate layout node {id}"),
        }
    }
}

impl std::error::Error for LayoutError {}

/// Work done by one [`LayoutTree::compute`] call (for tests, benchmarks and the debug panel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LayoutStats {
    /// Nodes whose rect was (re)assigned and whose children were re-arranged.
    pub arranged: u32,
    /// Measure-cache misses (container passes or measure-callback calls to compute a size).
    pub measured: u32,
    /// Measure-cache hits.
    pub cache_hits: u32,
}

/// First and last baselines, relative to the node's top edge.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Baselines {
    pub first: Option<f64>,
    pub last: Option<f64>,
}

/// A child with its rect relative to the parent, produced by a layout pass.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Placed {
    pub child: usize,
    pub rect: Rect,
}

/// Size known on each axis (definite border-box size imposed from outside).
pub(crate) type Known = Axes<Option<f64>>;

const NONE_BITS: u64 = u64::MAX; // a NaN pattern; never produced by a sanitized length
const CACHE_CAP: usize = 6;

fn key(k: Known) -> [u64; 2] {
    [k.x.map_or(NONE_BITS, f64::to_bits), k.y.map_or(NONE_BITS, f64::to_bits)]
}

/// Per-node measure cache. Keyed by the known sizes; the node's content version is implicit:
/// invalidating a node clears its entries.
#[derive(Debug, Default)]
struct Cache {
    sizes: Vec<([u64; 2], Size)>,
    next: usize,
    baselines: Option<([u64; 2], Baselines)>,
}

impl Cache {
    fn clear(&mut self) {
        self.sizes.clear();
        self.next = 0;
        self.baselines = None;
    }
}

struct Slot {
    id: NodeId,
    style: LayoutStyle,
    measure: Option<Measure>,
    parent: Option<usize>,
    children: Vec<usize>,
    cache: RefCell<Cache>,
    layout: Layout,
    needs_arrange: bool,
}

/// What kind of layout a node does for its children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Flex,
    Grid,
    /// A leaf (or plain frame) with a measure.
    Measured,
    /// A plain frame / group / shape: children are positioned by constraints.
    Plain,
}

/// A child edited in the same transaction as an indirect resize of its
/// parent. Unedited axes still follow their original pins.
#[derive(Debug, Clone, Copy)]
pub struct ConstraintEdit {
    /// Child bounds before the edit, in its parent's coordinates.
    pub before: Rect,
    /// Axes with explicit positions, including unchanged values.
    pub position: Axes<bool>,
    /// Axes with explicit dimensions.
    pub size: Axes<bool>,
    /// If the layer is a resized frame, apply children's pins from its old size.
    pub children_from: Option<Size>,
}

/// A persistent layout tree with incremental relayout.
///
/// Build it from a [`LayoutNode`], call [`LayoutTree::compute`], read results with
/// [`LayoutTree::layout`]. Mutations ([`LayoutTree::set_style`], [`LayoutTree::set_measure`],
/// [`LayoutTree::set_constraint_edit`]) record what is dirty; the next `compute` redoes only the
/// affected part (see the crate docs, "Incremental relayout"). A structural change builds a new tree.
pub struct LayoutTree {
    slots: Vec<Slot>,
    index: HashMap<NodeId, usize>,
    root: usize,
    pending: Vec<usize>,
    constraint_edits: HashMap<usize, ConstraintEdit>,
    measured: Cell<u32>,
    cache_hits: Cell<u32>,
    arranged: u32,
}

impl fmt::Debug for LayoutTree {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayoutTree").field("nodes", &self.index.len()).field("root", &self.slots[self.root].id).finish()
    }
}

impl LayoutTree {
    /// Build a tree. Fails on duplicate ids.
    pub fn new(root: LayoutNode) -> Result<Self, LayoutError> {
        let mut t = LayoutTree {
            slots: Vec::new(),
            index: HashMap::new(),
            root: 0,
            pending: Vec::new(),
            constraint_edits: HashMap::new(),
            measured: Cell::new(0),
            cache_hits: Cell::new(0),
            arranged: 0,
        };
        let mut ids = Vec::new();
        collect_ids(&root, &mut ids);
        t.check_new_ids(&ids)?;
        t.root = t.build(root, None);
        t.pending.push(t.root);
        Ok(t)
    }

    // ---------------------------------------------------------------- queries

    /// The root's id.
    pub fn root(&self) -> NodeId {
        self.slots[self.root].id
    }

    /// The computed layout of `id` (as of the last [`LayoutTree::compute`]).
    pub fn layout(&self, id: NodeId) -> Option<&Layout> {
        self.index.get(&id).map(|&i| &self.slots[i].layout)
    }

    /// The style of `id`.
    pub fn style(&self, id: NodeId) -> Option<&LayoutStyle> {
        self.index.get(&id).map(|&i| &self.slots[i].style)
    }

    /// The children of `id` in document order.
    pub fn children(&self, id: NodeId) -> Vec<NodeId> {
        self.index
            .get(&id)
            .map(|&i| self.slots[i].children.iter().map(|&c| self.slots[c].id).collect())
            .unwrap_or_default()
    }

    /// The columns, rows and cells of grid container `id` as last computed (`None` for other nodes).
    pub fn grid_geometry(&self, id: NodeId) -> Option<crate::GridGeometry> {
        let &i = self.index.get(&id)?;
        if !matches!(self.kind(i), Kind::Grid) {
            return None;
        }
        let l = self.slots[i].layout;
        Some(crate::grid::geometry(self, i, Size::new(l.width, l.height)))
    }

    // ---------------------------------------------------------------- mutations

    /// Replace the style of `id`. The node and its parent's layout are marked dirty.
    pub fn set_style(&mut self, id: NodeId, mut style: LayoutStyle) -> Result<(), LayoutError> {
        let i = self.idx(id)?;
        style.sanitize();
        self.slots[i].style = style;
        self.style_changed(i);
        Ok(())
    }

    /// Replace the measure of `id` (a content change: e.g. new text).
    pub fn set_measure(&mut self, id: NodeId, measure: Option<Measure>) -> Result<(), LayoutError> {
        let i = self.idx(id)?;
        self.slots[i].measure = measure;
        self.style_changed(i); // may switch the node between hug-able and not
        Ok(())
    }

    /// Supply the original bounds and explicitly edited axes of a changed
    /// child for the next compute only. The document's stored styles stay current.
    pub fn set_constraint_edit(&mut self, id: NodeId, edit: ConstraintEdit) -> Result<(), LayoutError> {
        let i = self.idx(id)?;
        self.constraint_edits.insert(i, edit);
        if !self.slots[i].needs_arrange {
            self.style_changed(i);
        }
        Ok(())
    }

    /// Recompute everything that is dirty (everything, the first time).
    pub fn compute(&mut self) -> LayoutStats {
        self.measured.set(0);
        self.cache_hits.set(0);
        self.arranged = 0;
        // Deepest relayout root first: a boundary keeps its size, but its baselines can change,
        // and its ancestors' cached baselines must be invalidated before any of them is arranged.
        loop {
            let Some(k) = (0..self.pending.len()).max_by_key(|&k| (self.depth(self.pending[k]), self.pending[k]))
            else {
                break;
            };
            let r = self.pending.swap_remove(k);
            if !self.slots[r].needs_arrange {
                continue; // already arranged as part of an ancestor
            }
            let before = self.slots[r].layout;
            let rect = if r == self.root { self.root_rect() } else { before.rect() };
            self.arrange(r, rect, true);
            let after = self.slots[r].layout;
            if let Some(p) = self.slots[r].parent
                && (before.first_baseline != after.first_baseline || before.last_baseline != after.last_baseline)
            {
                self.invalidate_up(p);
            }
        }
        self.constraint_edits.clear();
        LayoutStats { arranged: self.arranged, measured: self.measured.get(), cache_hits: self.cache_hits.get() }
    }

    // ---------------------------------------------------------------- internals: storage

    fn idx(&self, id: NodeId) -> Result<usize, LayoutError> {
        self.index.get(&id).copied().ok_or(LayoutError::UnknownNode(id))
    }

    fn check_new_ids(&self, ids: &[NodeId]) -> Result<(), LayoutError> {
        let mut seen = std::collections::HashSet::with_capacity(ids.len());
        for &id in ids {
            if self.index.contains_key(&id) || !seen.insert(id) {
                return Err(LayoutError::DuplicateId(id));
            }
        }
        Ok(())
    }

    fn build(&mut self, node: LayoutNode, parent: Option<usize>) -> usize {
        let LayoutNode { id, mut style, measure, children } = node;
        style.sanitize();
        let slot = Slot {
            id,
            style,
            measure,
            parent,
            children: Vec::new(),
            cache: RefCell::new(Cache::default()),
            layout: Layout::default(),
            needs_arrange: true,
        };
        self.slots.push(slot);
        let i = self.slots.len() - 1;
        self.index.insert(id, i);
        let kids: Vec<usize> = children.into_iter().map(|c| self.build(c, Some(i))).collect();
        self.slots[i].children = kids;
        i
    }

    fn depth(&self, mut i: usize) -> usize {
        let mut d = 0;
        while let Some(p) = self.slots[i].parent {
            d += 1;
            i = p;
        }
        d
    }

    // ---------------------------------------------------------------- internals: dirtiness

    /// The style of `i` changed: its own rect may change, so its parent re-arranges.
    fn style_changed(&mut self, i: usize) {
        self.slots[i].cache.get_mut().clear();
        self.slots[i].needs_arrange = true;
        match self.slots[i].parent {
            Some(p) => self.invalidate_up(p),
            None => self.pending.push(i),
        }
    }

    /// The content (subtree) of `i` changed. Clear caches up through ancestors whose size can
    /// depend on it; the first ancestor whose size cannot (a "boundary") becomes a relayout root.
    fn invalidate_up(&mut self, mut i: usize) {
        loop {
            self.slots[i].cache.get_mut().clear();
            self.slots[i].needs_arrange = true;
            match self.slots[i].parent {
                Some(p) if !self.is_boundary(i) => i = p,
                _ => {
                    self.pending.push(i);
                    return;
                }
            }
        }
    }

    /// Whether the size `i` gets from its parent (and any measurement the parent makes of it)
    /// is independent of `i`'s content. Baselines are handled dynamically in `compute`.
    fn is_boundary(&self, i: usize) -> bool {
        let s = &self.slots[i];
        let Some(p) = s.parent else { return true };
        if !s.style.visible {
            return false; // hidden nodes size themselves; let the parent recompute the rect
        }
        let ps = &self.slots[p].style;
        let content_sized = |axis: Axis| self.can_hug(i) && s.style.sizing.on(axis) != Sizing::Fixed;
        let al = match &ps.layout {
            Some(al) if !s.style.absolute => al,
            _ => {
                // Constraints: Fill acts like Fixed, Hug sizes to content.
                let hug = |axis: Axis| self.can_hug(i) && s.style.sizing.on(axis) == Sizing::Hug;
                return !hug(Axis::X) && !hug(Axis::Y);
            }
        };
        match al.mode {
            LayoutMode::Grid => !content_sized(Axis::X) && !content_sized(Axis::Y),
            LayoutMode::Horizontal | LayoutMode::Vertical => {
                let main = if al.mode == LayoutMode::Vertical { Axis::Y } else { Axis::X };
                [Axis::X, Axis::Y].into_iter().all(|axis| match s.style.sizing.on(axis) {
                    Sizing::Fixed => true,
                    Sizing::Hug => !self.can_hug(i),
                    Sizing::Fill => {
                        !self.can_hug(i) || (ps.sizing.on(axis) == Sizing::Fixed && (axis == main || !al.wrap))
                    }
                })
            }
        }
    }

    // ---------------------------------------------------------------- internals: solver

    pub(crate) fn index_of(&self, id: NodeId) -> Option<usize> {
        self.index.get(&id).copied()
    }

    pub(crate) fn id_of(&self, i: usize) -> NodeId {
        self.slots[i].id
    }

    pub(crate) fn parent_of(&self, i: usize) -> Option<usize> {
        self.slots[i].parent
    }

    pub(crate) fn measure_of(&self, i: usize) -> Option<&Measure> {
        self.slots[i].measure.as_ref()
    }

    pub(crate) fn style_of(&self, i: usize) -> &LayoutStyle {
        &self.slots[i].style
    }

    pub(crate) fn children_of(&self, i: usize) -> &[usize] {
        &self.slots[i].children
    }

    pub(crate) fn kind(&self, i: usize) -> Kind {
        let s = &self.slots[i];
        match &s.style.layout {
            Some(al) if al.mode == LayoutMode::Grid => Kind::Grid,
            Some(_) => Kind::Flex,
            None if s.measure.is_some() => Kind::Measured,
            None => Kind::Plain,
        }
    }

    /// Whether Hug can mean anything for this node (auto-layout container or measured leaf).
    pub(crate) fn can_hug(&self, i: usize) -> bool {
        let s = &self.slots[i];
        s.style.layout.is_some() || s.measure.is_some()
    }

    /// The size on `axis` when nothing is imposed from outside: `Some` for Fixed axes (and for
    /// nodes that cannot hug), `None` when it comes from content (Hug, or Fill without a parent
    /// to fill).
    pub(crate) fn own_size(&self, i: usize, axis: Axis) -> Option<f64> {
        let s = &self.slots[i].style;
        if s.sizing.on(axis) == Sizing::Fixed || !self.can_hug(i) { Some(s.clamp(axis, s.size.on(axis))) } else { None }
    }

    /// Insets of a container's content box: padding plus, with strokes in layout, the inside part
    /// of its own stroke.
    pub(crate) fn insets(&self, i: usize) -> Sides<f64> {
        let s = &self.slots[i].style;
        match &s.layout {
            Some(al) if al.strokes_in_layout => al.padding.add(&s.stroke.inside()),
            Some(al) => al.padding,
            None => Sides::default(),
        }
    }

    /// Margins of an in-flow child of `parent` (the outside part of its stroke when the parent
    /// has strokes in layout).
    pub(crate) fn margins(&self, parent: usize, child: usize) -> Sides<f64> {
        match &self.slots[parent].style.layout {
            Some(al) if al.strokes_in_layout => self.slots[child].style.stroke.outside(),
            _ => Sides::default(),
        }
    }

    /// The border-box size of `i` given sizes imposed from outside (`known`).
    pub(crate) fn measure(&self, i: usize, known: Known) -> Size {
        let outer =
            Axes::new(known.x.or_else(|| self.own_size(i, Axis::X)), known.y.or_else(|| self.own_size(i, Axis::Y)));
        if let (Some(w), Some(h)) = (outer.x, outer.y) {
            return Size::new(w, h);
        }
        let k = key(outer);
        {
            let c = self.slots[i].cache.borrow();
            if let Some((_, s)) = c.sizes.iter().find(|(kk, _)| *kk == k) {
                self.cache_hits.set(self.cache_hits.get() + 1);
                return *s;
            }
        }
        self.measured.set(self.measured.get() + 1);
        let s = &self.slots[i].style;
        let size = match self.kind(i) {
            Kind::Flex => crate::flex::run(self, i, outer, false).size,
            Kind::Grid => crate::grid::run(self, i, outer, false).size,
            Kind::Measured => {
                let m = self.slots[i]
                    .measure
                    .as_ref()
                    .expect("measured kind")
                    .call(MeasureInput { width: outer.x, height: outer.y });
                Size::new(
                    outer.x.unwrap_or_else(|| s.clamp(Axis::X, m.size.width)),
                    outer.y.unwrap_or_else(|| s.clamp(Axis::Y, m.size.height)),
                )
            }
            Kind::Plain => unreachable!("plain nodes always have both own sizes"),
        };
        let mut c = self.slots[i].cache.borrow_mut();
        if c.sizes.len() < CACHE_CAP {
            c.sizes.push((k, size));
        } else {
            let n = c.next;
            c.sizes[n] = (k, size);
            c.next = (n + 1) % CACHE_CAP;
        }
        size
    }

    /// Baselines of `i` laid out at `size` (cached for the last size asked).
    pub(crate) fn baselines(&self, i: usize, size: Size) -> Baselines {
        let k = key(Axes::new(Some(size.width), Some(size.height)));
        if let Some((kk, b)) = self.slots[i].cache.borrow().baselines
            && kk == k
        {
            self.cache_hits.set(self.cache_hits.get() + 1);
            return b;
        }
        let b = self.layout_pass(i, size, false).1;
        self.slots[i].cache.borrow_mut().baselines = Some((k, b));
        b
    }

    /// Lay out the children of `i` at `size`. Returns the placements (when `place`) and `i`'s
    /// baselines.
    fn layout_pass(&self, i: usize, size: Size, place: bool) -> (Vec<Placed>, Baselines) {
        let s = &self.slots[i];
        let outer = Axes::new(Some(size.width), Some(size.height));
        let (mut placed, baselines) = match self.kind(i) {
            Kind::Flex => {
                let r = crate::flex::run(self, i, outer, true);
                (r.placed, r.baselines)
            }
            Kind::Grid => {
                let r = crate::grid::run(self, i, outer, true);
                (r.placed, r.baselines)
            }
            Kind::Measured => {
                let m = s
                    .measure
                    .as_ref()
                    .expect("measured kind")
                    .call(MeasureInput { width: Some(size.width), height: Some(size.height) });
                (Vec::new(), Baselines { first: m.first_baseline, last: m.last_baseline })
            }
            Kind::Plain => (Vec::new(), Baselines::default()),
        };
        // Children outside the flow: hidden, absolute, and all children of non-auto-layout nodes.
        let flow = matches!(self.kind(i), Kind::Flex | Kind::Grid);
        let old = self.constraints_from(i);
        for &c in &s.children {
            let cs = &self.slots[c].style;
            if !place {
                break; // only baselines are wanted; plain frames compute theirs below
            }
            if (cs.absolute || !flow) && (cs.visible || old != size) {
                placed.push(Placed { child: c, rect: self.constraint_rect(c, old, size) });
            } else if !cs.visible {
                placed.push(Placed { child: c, rect: self.hidden_rect(c) });
            }
        }
        let mut baselines = baselines;
        if self.kind(i) == Kind::Plain {
            // Plain frames report the first / last baseline among their visible children in
            // document order (Figma: the first text descendant).
            baselines.first = s.children.iter().find_map(|&c| self.plain_child_baseline(i, c, size, true));
            baselines.last = s.children.iter().rev().find_map(|&c| self.plain_child_baseline(i, c, size, false));
        }
        (placed, baselines)
    }

    fn constraints_from(&self, parent: usize) -> Size {
        self.constraint_edits.get(&parent).and_then(|e| e.children_from).unwrap_or(self.slots[parent].style.size)
    }

    fn plain_child_baseline(&self, parent: usize, c: usize, size: Size, first: bool) -> Option<f64> {
        let cs = &self.slots[c].style;
        if !cs.visible {
            return None;
        }
        let r = self.constraint_rect(c, self.constraints_from(parent), size);
        let b = self.baselines(c, Size::new(r.width, r.height));
        (if first { b.first } else { b.last }).map(|v| r.y + v)
    }

    /// Rect of a hidden child: stored position, own size.
    fn hidden_rect(&self, c: usize) -> Rect {
        let s = &self.slots[c].style;
        let fill = |axis: Axis| (s.sizing.on(axis) == Sizing::Fill).then(|| s.clamp(axis, s.size.on(axis)));
        let size = self.measure(c, Axes::new(fill(Axis::X), fill(Axis::Y)));
        Rect::new(s.position.x, s.position.y, size.width, size.height)
    }

    /// Rect of a child positioned by constraints against its parent frame, whose stored size is
    /// `old` and whose computed size is `new`.
    pub(crate) fn constraint_rect(&self, c: usize, old: Size, new: Size) -> Rect {
        let s = &self.slots[c].style;
        let hug = |axis: Axis| self.can_hug(c) && s.sizing.on(axis) == Sizing::Hug;
        let edit = if old != new { self.constraint_edits.get(&c) } else { None };
        let free = self.slots[c].parent.is_some_and(|p| self.slots[p].style.layout.is_none());
        let reference =
            edit.map_or_else(|| Rect::new(s.position.x, s.position.y, s.size.width, s.size.height), |e| e.before);
        let mut known: Known = Axes::splat(None);
        for axis in [Axis::X, Axis::Y] {
            if hug(axis) {
                continue;
            }
            let requested = if edit.is_some_and(|e| e.size.on(axis)) {
                s.size.on(axis)
            } else {
                apply_constraint_axis(
                    0.,
                    old.on(axis),
                    0.,
                    new.on(axis),
                    reference.start(axis),
                    reference.extent(axis),
                    s.constraints.on(axis),
                )
                .1
            };
            // Limits are dormant on untouched axes in a free frame.
            let size = if free && requested == s.size.on(axis) { requested } else { s.clamp(axis, requested) };
            *known.get_mut(axis) = Some(size);
        }
        let size = self.measure(c, known);
        let mut pos = [0.; 2];
        for (k, axis) in [Axis::X, Axis::Y].into_iter().enumerate() {
            pos[k] = if edit.is_some_and(|e| e.position.on(axis)) {
                s.position.on(axis)
            } else {
                anchor_axis(
                    old.on(axis),
                    new.on(axis),
                    reference.start(axis),
                    reference.extent(axis),
                    size.on(axis),
                    s.constraints.on(axis),
                )
            };
        }
        Rect::new(pos[0], pos[1], size.width, size.height)
    }

    fn root_rect(&self) -> Rect {
        let r = self.root;
        let s = &self.slots[r].style;
        let fill = |axis: Axis| (s.sizing.on(axis) == Sizing::Fill).then(|| s.clamp(axis, s.size.on(axis)));
        let size = self.measure(r, Axes::new(fill(Axis::X), fill(Axis::Y)));
        Rect::new(s.position.x, s.position.y, size.width, size.height)
    }

    /// Assign `rect` to `i` and re-arrange its children if needed. Children whose size did not
    /// change and that are not dirty keep their (still valid) subtree layouts.
    fn arrange(&mut self, i: usize, rect: Rect, force: bool) {
        let old = self.slots[i].layout;
        {
            let l = &mut self.slots[i].layout;
            l.x = rect.x;
            l.y = rect.y;
            l.width = rect.width;
            l.height = rect.height;
        }
        if !force && !self.slots[i].needs_arrange && old.width == rect.width && old.height == rect.height {
            return;
        }
        self.arranged += 1;
        let size = Size::new(rect.width, rect.height);
        let (placed, b) = self.layout_pass(i, size, true);
        {
            let s = &mut self.slots[i];
            s.layout.first_baseline = b.first;
            s.layout.last_baseline = b.last;
            s.needs_arrange = false;
            s.cache.get_mut().baselines = Some((key(Axes::new(Some(size.width), Some(size.height))), b));
        }
        for p in placed {
            self.arrange(p.child, p.rect, false);
        }
    }
}

fn collect_ids(n: &LayoutNode, out: &mut Vec<NodeId>) {
    out.push(n.id);
    for c in &n.children {
        collect_ids(c, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_ids_are_rejected() {
        let n = LayoutNode::new(1, LayoutStyle::fixed(10.0, 10.0)).with_children(vec![
            LayoutNode::new(2, LayoutStyle::default()),
            LayoutNode::new(2, LayoutStyle::default()),
        ]);
        assert_eq!(LayoutTree::new(n).unwrap_err(), LayoutError::DuplicateId(NodeId(2)));
    }

    #[test]
    fn sanitize_replaces_nan() {
        let mut s = LayoutStyle::fixed(f64::NAN, -5.0);
        s.min.x = Some(f64::INFINITY);
        s.sanitize();
        assert_eq!(s.size, Size::new(0.0, 0.0));
        assert_eq!(s.min.x, None);
    }
}
