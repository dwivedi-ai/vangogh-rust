use crate::{CommandCtx, CommandError};
use std::collections::BTreeSet;
use vangogh_doc::{Doc, Op, layout::first_on_top};
use vangogh_geometry::{Affine, Rect, Vec2};
use vangogh_schema::{Color, FractionalIndex, Node, NodeId, NodeKind, Paint};

pub fn node(doc: &Doc, id: NodeId) -> Result<&Node, CommandError> {
    doc.get(id).ok_or_else(|| CommandError::not_found(id))
}

pub fn scene_node(doc: &Doc, id: NodeId) -> Result<&Node, CommandError> {
    let n = node(doc, id)?;
    if !n.kind.is_scene() {
        return Err(CommandError::invalid(format!("{id} is a {:?}, not a layer on the canvas", n.kind)));
    }
    Ok(n)
}

pub fn require_ids(ids: &[NodeId]) -> Result<(), CommandError> {
    if ids.is_empty() {
        return Err(CommandError::invalid("`ids` must contain at least one node id"));
    }
    Ok(())
}

/// Distinct scene nodes, dropping any whose ancestor is also listed, in document order
/// (by parent, then sibling order) so batch edits are deterministic.
pub fn top_level(doc: &Doc, ids: &[NodeId]) -> Result<Vec<NodeId>, CommandError> {
    selection(doc, ids, false)
}

/// Like `top_level`, but siblings are bottom to top for operations on the visible stack.
pub fn paint_selection(doc: &Doc, ids: &[NodeId]) -> Result<Vec<NodeId>, CommandError> {
    selection(doc, ids, true)
}

fn selection(doc: &Doc, ids: &[NodeId], paint: bool) -> Result<Vec<NodeId>, CommandError> {
    require_ids(ids)?;
    let set: BTreeSet<NodeId> = ids.iter().copied().collect();
    // Only listed layers with children can be listed ancestors (none, when 100k leaves are
    // deleted: no walks up the tree).
    let containers: BTreeSet<NodeId> = set.iter().copied().filter(|id| !doc.children(*id).is_empty()).collect();
    // In (parent, index, id) order, each node looked up once (H1 R17).
    let mut out = Vec::with_capacity(set.len());
    for &id in &set {
        let n = scene_node(doc, id)?;
        if containers.is_empty() || !doc.ancestors(id).any(|a| containers.contains(&a)) {
            out.push((n.parent, &n.index, id));
        }
    }
    out.sort_unstable();
    if paint {
        for siblings in out.chunk_by_mut(|a, b| a.0 == b.0) {
            if siblings[0].0.and_then(|p| doc.get(p)).is_some_and(first_on_top) {
                siblings.reverse();
            }
        }
    }
    Ok(out.into_iter().map(|k| k.2).collect())
}

/// Whether layer `id` of an instance keeps following its main in `unit` when a command also reaches that main
/// (`reached`): the instance pass copies the change, and writing it here too would make it an override.
pub fn follows_main(doc: &Doc, id: NodeId, unit: &str, reached: impl Fn(NodeId) -> bool) -> bool {
    doc.inherits(id, unit) && doc.outer_instance(id).and_then(|i| doc.main_component(i)).is_some_and(reached)
}

/// First page of the document (the default parent for new screens).
pub fn first_page(doc: &Doc) -> NodeId {
    doc.pages()[0]
}

/// Resolve an explicit parent or default to the first page; it must accept `kind`.
pub fn parent_for(ctx: &CommandCtx, parent: Option<NodeId>, kind: NodeKind) -> Result<NodeId, CommandError> {
    let p = parent.unwrap_or_else(|| first_page(ctx.doc));
    let pn = node(ctx.doc, p)?;
    if !pn.kind.accepts_child(kind) {
        return Err(CommandError::invalid(format!("a {:?} ({p}) cannot contain a {:?}", pn.kind, kind)));
    }
    Ok(p)
}

pub fn parse_color(hex: &str) -> Result<Color, CommandError> {
    Color::from_hex(hex)
        .ok_or_else(|| CommandError::invalid(format!("invalid color {hex:?}; use #RGB, #RRGGBB or #RRGGBBAA")))
}

pub fn solid(hex: &str) -> Result<Paint, CommandError> {
    Ok(Paint::solid(parse_color(hex)?))
}

/// The fills a new layer gets when its author gives none. Commands and markup share them, so both
/// creation paths agree. A shape, text, section or screen starts visible; a plain frame's look is
/// left to its author.
pub fn default_fills(kind: NodeKind, screen: bool) -> Vec<Paint> {
    let hex = match kind {
        NodeKind::Rectangle | NodeKind::Ellipse | NodeKind::Polygon | NodeKind::Star | NodeKind::BooleanOp => "#D9D9D9",
        NodeKind::Text => "#000000",
        NodeKind::Section => "#2C2C2C",
        NodeKind::Frame if screen => "#FFFFFF",
        _ => return vec![],
    };
    vec![Paint::solid(Color::from_hex(hex).expect("a valid default"))]
}

/// The stroke a new line, or a vector without paint, gets when its author gives none.
pub fn default_stroke() -> Paint {
    Paint::solid(Color::BLACK)
}

/// Bounds of a node in its parent's coordinate space.
pub fn parent_space_bounds(n: &Node) -> Rect {
    n.transform.bounds_of(n.size)
}

/// Finish a newly drawn layer, noting any constraints inferred from its position. Pasting,
/// duplicating and restoring layers use Op::create directly to retain the author's constraints.
pub fn create_layer(doc: &Doc, mut n: Node, notes: &mut Vec<String>) -> Op {
    if let Some(parent) = n.parent.and_then(|id| doc.get(id))
        && let Some(c) = crate::layout::ParentLayout::of(parent).infer(&mut n)
    {
        notes.extend(crate::layout::inferred_note(&[(n.id, c)]));
    }
    Op::create(n)
}

/// Convert a page-space displacement into the parent space of `id` (handles rotated/scaled parents).
pub fn world_delta_to_parent(doc: &Doc, id: NodeId, d: Vec2) -> Vec2 {
    let parent = doc.get(id).and_then(|n| n.parent);
    let pw = parent.map(|p| doc.world_transform(p)).unwrap_or(Affine::IDENTITY);
    let linear = Affine { e: 0.0, f: 0.0, ..pw };
    match linear.invert() {
        Some(inv) => inv.apply(d),
        None => d,
    }
}

pub fn translated(t: &Affine, d: Vec2) -> Affine {
    Affine { e: t.e + d.x, f: t.f + d.y, ..*t }
}

pub fn check_finite(name: &str, v: f64) -> Result<(), CommandError> {
    if !v.is_finite() {
        return Err(CommandError::invalid(format!("`{name}` must be a finite number")));
    }
    Ok(())
}

pub fn check_size(w: f64, h: f64) -> Result<(), CommandError> {
    if !(w.is_finite() && h.is_finite()) || w < 0.0 || h < 0.0 {
        return Err(CommandError::invalid("width and height must be finite and non-negative"));
    }
    Ok(())
}

/// Default name "<base> N" for a new layer in `parent` (Figma, UF2.36): numbering is per page and
/// goes on from the highest "<base> N" anywhere on that page, whatever its parent — with "Frame 1"
/// and "Frame 2" on the page, a frame drawn inside Frame 1 is "Frame 3"; after one is renamed
/// "Frame 50" the next is "Frame 51"; a new page starts at 1. Pages (the root's children) number
/// across the file the same way.
pub fn unique_name(doc: &Doc, parent: NodeId, base: &str) -> String {
    let scope = match doc.page_of(parent) {
        Some(page) => doc.subtree(page),
        None => doc.children(parent).to_vec(),
    };
    let highest = scope.iter().filter_map(|id| doc.get(*id)).filter_map(|n| numbered(&n.name, base)).max().unwrap_or(0);
    format!("{base} {}", highest.saturating_add(1))
}

/// N when `name` is exactly "<base> N" (N plain digits).
fn numbered(name: &str, base: &str) -> Option<u64> {
    let digits = name.strip_prefix(base)?.strip_prefix(' ')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The name of a frame made from a preset (Figma, UF2.27): "<preset> - N", N the first number no
/// sibling named "<preset> - N" has — three iPhone 16 presets give "iPhone 16 - 1/2/3".
pub fn preset_frame_name(doc: &Doc, parent: NodeId, preset: &str) -> String {
    let names: BTreeSet<&str> =
        doc.children(parent).iter().filter_map(|c| doc.get(*c)).map(|n| n.name.as_str()).collect();
    (1..).map(|i| format!("{preset} - {i}")).find(|n| !names.contains(n.as_str())).expect("infinite range")
}

/// A new frame at the bounds of siblings sharing a parent that can hold a frame.
/// It occupies the final selected slot. Pass `top_level` order to wrap a layout flow,
/// or `paint_selection` order to replace the top layer of a visual stack.
/// Returns it with those bounds; the caller moves the layers in.
pub fn frame_around(
    ctx: &mut CommandCtx,
    ids: &[NodeId],
    name: Option<String>,
    what: &str,
) -> Result<(Node, Rect), CommandError> {
    let parent = ctx
        .doc
        .get(ids[0])
        .and_then(|n| n.parent)
        .ok_or_else(|| CommandError::invalid("layers to frame need a parent"))?;
    if ids.iter().any(|id| ctx.doc.get(*id).and_then(|n| n.parent) != Some(parent)) {
        return Err(CommandError::invalid(format!("layers must share the same parent to {what}")));
    }
    let pkind = node(ctx.doc, parent)?.kind;
    if !pkind.accepts_child(NodeKind::Frame) {
        return Err(CommandError::invalid(format!("a {pkind:?} cannot contain a frame")));
    }
    let bounds = Rect::union_all(ids.iter().map(|id| parent_space_bounds(ctx.doc.get(*id).unwrap()))).unwrap();
    let index = ctx.doc.get(*ids.last().unwrap()).unwrap().index.clone();
    let name = name.unwrap_or_else(|| unique_name(ctx.doc, parent, "Frame"));
    let mut f = Node::new(ctx.ids.next_id(), NodeKind::Frame, Some(parent), index, name);
    f.transform = Affine::translate(bounds.x, bounds.y);
    f.size = vangogh_geometry::Size::new(bounds.w.max(0.01), bounds.h.max(0.01));
    // On a page it is a plain top-level frame, as in Figma (screens come from device presets).
    Ok((f, bounds))
}

/// Create a translated wrapper and move children into its local space in the supplied
/// order (bottom to top for a plain wrapper, flow order for an auto-layout frame).
pub fn wrap_stack(doc: &Doc, wrapper: Node, ids: &[NodeId], ops: &mut Vec<Op>) -> NodeId {
    let parent = wrapper.id;
    let local = Affine::translate(-wrapper.transform.e, -wrapper.transform.f);
    ops.push(Op::create(wrapper));
    for (&id, index) in ids.iter().zip(FractionalIndex::n_between(None, None, ids.len())) {
        let child = doc.get(id).unwrap();
        ops.push(Op::Move { id, parent, index });
        ops.push(Op::set(id, "transform", local.mul(&child.transform)));
    }
    parent
}

/// Sibling index at `position` in document order. Zero starts an auto-layout flow,
/// `None` or past the end appends to it, regardless of the parent's stacking order.
pub fn index_at(doc: &Doc, parent: NodeId, position: Option<usize>) -> vangogh_schema::FractionalIndex {
    let kids = doc.children(parent);
    let Some(pos) = position.filter(|p| *p < kids.len()) else {
        return doc.index_for_append(parent);
    };
    let lo = pos.checked_sub(1).and_then(|i| doc.get(kids[i])).map(|n| &n.index);
    let hi = doc.get(kids[pos]).map(|n| &n.index);
    vangogh_schema::FractionalIndex::n_between(lo, hi, 1).remove(0)
}

/// Apply a partial update. For nullable fields, Some(None) clears the value.
pub(crate) fn assign<T>(field: &mut T, update: Option<T>) {
    if let Some(value) = update {
        *field = value;
    }
}

/// Both markup and direct edits store the largest side as the stroke weight.
/// Uniform sides need no per-side data.
pub(crate) fn stroke_weights(style: &mut vangogh_schema::StrokeStyle, weight: &mut f64, sides: &[f64]) {
    style.weights = match sides {
        [top, right, bottom, left] => {
            let sw = vangogh_schema::StrokeWeights { top: *top, right: *right, bottom: *bottom, left: *left };
            *weight = sw.max();
            (!sw.is_uniform()).then_some(sw)
        }
        _ => None,
    }
}

/// Omit default settings from the document. Lines have centered strokes.
pub(crate) fn compact_stroke(kind: NodeKind, st: vangogh_schema::StrokeStyle) -> Option<vangogh_schema::StrokeStyle> {
    use vangogh_schema::{StrokeAlign, StrokeCap, StrokeJoin};
    let default_align = st.align.is_none() || (st.align == Some(StrokeAlign::Inside) && kind != NodeKind::Line);
    let plain =
        st.dashes.is_empty() && st.join == StrokeJoin::Miter && st.cap == StrokeCap::None && st.weights.is_none();
    (!(default_align && plain)).then_some(st)
}

/// Accumulate changes in command order. Compare typed fields first so echoing an
/// outline doesn't serialize every layer's text, paints and vector geometry twice.
pub(crate) struct Changes<'a> {
    pub id: NodeId,
    pub ops: &'a mut Vec<vangogh_doc::Op>,
}

impl Changes<'_> {
    pub fn set<T: serde::Serialize + PartialEq>(&mut self, path: &'static str, current: &T, next: &T) {
        if current != next {
            // Distinct Rust values can still have the same wire representation.
            let value = serde_json::json!(next);
            if value != serde_json::json!(current) {
                self.ops.push(vangogh_doc::Op::set_json(self.id, path, value));
            }
        }
    }
}
