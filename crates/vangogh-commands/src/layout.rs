//! Auto layout, resizing and constraints (TODO P4.1–P4.4; docs/07, Figma's model).
//!
//! Layout results are stored: `Doc::apply` re-lays out affected auto-layout frames in the same
//! transaction (vangogh_doc::layout), including constraints on children of a resized frame.
//! Groups fit their children, so a group scale edits the children directly.

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::{Deserialize, Deserializer};
use std::collections::BTreeMap;
use vangogh_doc::{Doc, Op, layout as dl};
use vangogh_geometry::{Affine, Size};
use vangogh_schema::{
    AutoLayout, Constraint, Constraints, CrossAlign, Device, FractionalIndex, GridLine, GridTrack, GridTracks,
    LayoutItem, LayoutMode, MainAlign, Node, NodeId, NodeKind, Padding, Sizing, TextResize,
};

mod add;

pub fn register(r: &mut Registry) {
    r.register(
        "autoLayout.add",
        "Add auto layout",
        "Add auto layout (Figma's Shift+A). One frame without auto layout gets it; anything else (several layers, \
         a shape, an auto-layout frame) is wrapped in a new auto-layout frame. Direction, gap, padding and \
         alignment are inferred from the existing boxes. Pass `gap` to normalize spacing or `mode` \
         (horizontal | vertical | grid) to reflow. Without overrides, incompatible arrangements are left unchanged.",
        add::add,
    );
    r.register(
        "autoLayout.remove",
        "Remove auto layout",
        "Remove auto layout from frames. Children stay where they are; Hug and Fill sizes become fixed.",
        remove,
    );
    r.register(
        "autoLayout.set",
        "Auto layout",
        "Change auto-layout settings of frames that have it: mode (horizontal | vertical | grid), wrap, gap \
         (px between children), crossGap (between wrapped lines), padding (one number, [vertical, horizontal] or \
         [top, right, bottom, left]) or a single side, mainAlign (start | center | end | spaceBetween = gap Auto), \
         crossAlign (start | center | end | baseline for horizontal stacks), wrapAlign (wrapped stacks), \
         strokesInLayout and reverseZ (first child on top). Grid: columns, rows, columnGap, rowGap \
         and start | center | end cell alignment. Set gap for both grid axes.",
        set,
    );
    r.register(
        "node.setLayout",
        "Resizing",
        "How layers size themselves and sit in their parent's auto layout: sizingH / sizingV (fixed | hug | fill: \
         hug = fit the content, only auto-layout frames and text; fill = take the parent's free space, only inside \
         auto layout), min/max width and height (null clears), absolute (ignore the auto layout and keep its \
         position), alignSelf, and grid placement (justifySelf, gridColumn / gridRow: {start, span}).",
        set_layout,
    );
    r.register(
        "node.setConstraints",
        "Constraints",
        "How layers follow their parent frame when it is resized: horizontal min (left) | max (right) | stretch \
         (left & right) | center | scale, vertical min (top) | max (bottom) | stretch | center | scale. Applies to \
         layers in frames without auto layout and to absolute layers.",
        set_constraints,
    );
}

/// `Some(v)` for a present field (v may be null), `None` for an absent one.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

// ------------------------------------------------------------------ resize effects (constraints)

/// A new layer follows its authored coordinates unless it belongs directly to
/// a device screen with free layout. A custom screen may be any canvas size.
#[derive(Clone, Copy, Default)]
pub(crate) struct ParentLayout {
    pub mode: Option<LayoutMode>,
    device_size: Option<Size>,
}

impl ParentLayout {
    pub fn of(n: &Node) -> Self {
        Self {
            mode: n.auto_layout.as_ref().filter(|_| n.kind.is_frame_like()).map(|a| a.mode),
            device_size: (vangogh_schema::display_device(n.screen.as_ref(), n.size.w) != Device::Custom)
                .then_some(n.size),
        }
    }

    /// Set the constraints a new layer's position suggests; returns them when they differ from
    /// the default (left, top).
    pub fn infer(self, child: &mut Node) -> Option<Constraints> {
        let size = self.device_size.filter(|_| self.mode.is_none())?;
        if child.constraints.is_some() || matches!(child.kind, NodeKind::Group | NodeKind::BooleanOp) {
            return None; // groups and booleans are fitted to their children after creation
        }
        let c = crate::layout_markup::infer_constraints(
            size,
            parent_space_bounds(child),
            child.text.as_ref().map(|t| t.resize),
        );
        child.constraints = (c != Constraints::default()).then_some(c);
        child.constraints
    }
}

/// Tells the agent which constraints were inferred, since the outline shows them like authored ones.
pub(crate) fn inferred_note(inferred: &[(NodeId, Constraints)]) -> Option<String> {
    let list: Vec<String> =
        inferred.iter().map(|(id, c)| format!("{id} {}", crate::layout_markup::constraints_text(c))).collect();
    (!list.is_empty()).then(|| {
        format!(
            "Inferred resize constraints from position (they apply when the screen is resized): {}. \
             Set constraints to change them.",
            list.join(", ")
        )
    })
}

/// A new width wraps auto-sizing text. A new height fixes the box.
pub(crate) fn resized_text(current: TextResize, old: Size, new: Size) -> TextResize {
    if current == TextResize::Fixed || old == new {
        current
    } else if (old.h - new.h).abs() > 1e-9 {
        TextResize::Fixed
    } else {
        TextResize::AutoHeight
    }
}

/// Manual dimensions fix an axis that used to hug or fill. Markup handles
/// sizing in layout_attrs because the same element can set an explicit mode.
pub(crate) fn resize_modes(n: &Node, new: Size, ops: &mut Vec<Op>) {
    let old = n.size;
    if let Some(t) = n.text.as_ref() {
        let resize = resized_text(t.resize, old, new);
        if resize != t.resize {
            ops.push(Op::set(n.id, "text.resize", resize));
        }
    }
    if let Some(item) = n.layout {
        let mut item2 = item;
        if (old.w - new.w).abs() > 1e-9 && item.sizing_h != Sizing::Fixed {
            item2.sizing_h = Sizing::Fixed;
        }
        if (old.h - new.h).abs() > 1e-9 && item.sizing_v != Sizing::Fixed {
            item2.sizing_v = Sizing::Fixed;
        }
        if item2 != item {
            ops.push(Op::set(n.id, "layout", item2));
        }
    }
}

/// An authored field wins over a parent resize, even when it echoes the old value.
/// Keep the pending coordinates separate from the old box used by the constraint solver.
pub(crate) struct GeometryEdit {
    pub transform: Affine,
    pub size: Size,
    pub x: bool,
    pub y: bool,
    pub w: bool,
    pub h: bool,
    pub constraints: Constraints,
}

impl GeometryEdit {
    pub fn of(n: &Node) -> Self {
        Self {
            transform: n.transform,
            size: n.size,
            x: false,
            y: false,
            w: false,
            h: false,
            constraints: n.constraints.unwrap_or_default(),
        }
    }
}

/// Input axes stay separate while their ancestor is being resized. In
/// particular, an explicit unchanged width is different from an omitted one.
pub(crate) fn resize_edits(
    doc: &Doc,
    mut edits: BTreeMap<NodeId, GeometryEdit>,
    ignore_constraints: bool,
    ops: &mut Vec<Op>,
) {
    let mut groups = vec![];
    // Padding, a sibling's size or a new variable can resize a filling
    // ancestor just as surely as a direct edit to that ancestor.
    let mut reflow = !edits.is_empty()
        && ops.iter().any(|op| match op {
            Op::Set { path, .. } => dl::affects_geometry(path) || path == "boundVariables",
            _ => true,
        });
    for (id, edit) in &edits {
        let Some(n) = doc.get(*id).filter(|n| n.size != edit.size) else { continue };
        reflow |= edits.len() > 1;
        if matches!(n.kind, NodeKind::Group | NodeKind::BooleanOp) {
            groups.push(n);
        }
    }
    groups.sort_by_cached_key(|n| doc.ancestors(n.id).count());
    for n in groups {
        if let Some(e) = edits.get(&n.id) {
            scale_contents(doc, n, e.size, &mut edits);
        }
    }
    for (id, e) in edits {
        let Some(n) = doc.get(id) else { continue };
        // Groups scale both axes directly. Pins only participate in a frame's solve.
        let nested = reflow
            && !ignore_constraints
            && e.constraints != Constraints::default()
            && n.parent.and_then(|id| doc.get(id)).is_some_and(|parent| parent.kind.is_frame_like());
        if e.transform != n.transform || (nested && (e.x || e.y)) {
            let linear_changed = e.transform.with_translation(n.transform.translation()) != n.transform;
            ops.push(match (e.x, e.y, nested && !linear_changed) {
                (true, false, true) => Op::set(id, "transform.e", e.transform.e),
                (false, true, true) => Op::set(id, "transform.f", e.transform.f),
                _ => Op::set(id, "transform", e.transform),
            });
        }
        if e.size != n.size || (nested && (e.w || e.h)) {
            let resize = !ignore_constraints
                && n.kind.is_frame_like()
                && n.kind != NodeKind::Instance
                && n.instance_source.is_none();
            ops.push(match (e.w, e.h, nested, resize) {
                (true, false, true, true) => Op::resize(id, "size.w", e.size.w),
                (false, true, true, true) => Op::resize(id, "size.h", e.size.h),
                (true, false, true, false) => Op::set(id, "size.w", e.size.w),
                (false, true, true, false) => Op::set(id, "size.h", e.size.h),
                (_, _, _, true) => Op::resize(id, "size", e.size),
                _ => Op::set(id, "size", e.size),
            });
        }
    }
}

/// A fitted group has no independently resizable box. Scale in its own
/// coordinates, then let the store refit it around the resulting contents.
fn scale_contents(doc: &Doc, n: &Node, new: Size, edits: &mut BTreeMap<NodeId, GeometryEdit>) {
    if n.size.w <= 0. || n.size.h <= 0. || n.size == new {
        return;
    }
    let scale = Constraints { horizontal: Constraint::Scale, vertical: Constraint::Scale };
    for c in doc.children(n.id).iter().filter_map(|id| doc.get(*id)) {
        let e = edits.entry(c.id).or_insert_with(|| GeometryEdit::of(c));
        let target = dl::constrained_box(n.size, new, parent_space_bounds(c), scale);
        let inner = matches!(c.kind, NodeKind::Group | NodeKind::BooleanOp) && e.transform.is_translation_only();
        let bound = |path: &str| c.bound_variables.as_ref().is_some_and(|b| b.contains_key(path));
        if inner || dl::resizable(c) {
            if !e.w && !bound("size.w") {
                e.size.w = target.w;
            }
            if !e.h && !bound("size.h") {
                e.size.h = target.h;
            }
        }
        let visible = e.transform.bounds_of(e.size);
        if !e.x {
            e.transform.e += target.x - visible.x;
        }
        if !e.y {
            e.transform.f += target.y - visible.y;
        }
        if inner {
            let size = e.size;
            e.size = c.size;
            scale_contents(doc, c, size, edits);
        }
    }
}

// ------------------------------------------------------------------ autoLayout.add / remove / set

#[derive(Deserialize, JsonSchema, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Settings {
    mode: Option<LayoutMode>,
    wrap: Option<bool>,
    /// Fixed gap. On a grid this sets both track gaps, before columnGap/rowGap overrides.
    gap: Option<f64>,
    /// Fixed distance between wrapped lines, or their minimum with explicit wrapAlign=spaceBetween.
    cross_gap: Option<f64>,
    /// One number (all sides), [vertical, horizontal] or [top, right, bottom, left].
    padding: Option<PaddingArg>,
    padding_top: Option<f64>,
    padding_right: Option<f64>,
    padding_bottom: Option<f64>,
    padding_left: Option<f64>,
    main_align: Option<MainAlign>,
    cross_align: Option<CrossAlign>,
    wrap_align: Option<MainAlign>,
    strokes_in_layout: Option<bool>,
    reverse_z: Option<bool>,
    /// Patch grid tracks or gaps. Omitted fields stay unchanged. An empty list resets that axis to implicit tracks.
    grid: Option<GridPatch>,
    /// Grid shorthand: this many equal (1fr) columns.
    columns: Option<u32>,
    /// Grid shorthand: this many rows that hug their content.
    rows: Option<u32>,
    /// Grid shorthand: the space between columns (keeps the tracks).
    column_gap: Option<f64>,
    /// Grid shorthand: the space between rows (keeps the tracks).
    row_gap: Option<f64>,
}

// A stored GridTracks defaults missing fields to empty/zero. Command input
// needs to distinguish an omitted field from that explicit reset.
#[derive(Deserialize, JsonSchema, Default, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GridPatch {
    columns: Option<Vec<GridTrack>>,
    rows: Option<Vec<GridTrack>>,
    column_gap: Option<f64>,
    row_gap: Option<f64>,
}

#[derive(Deserialize, JsonSchema, Clone)]
#[serde(untagged)]
enum PaddingArg {
    All(f64),
    Sides(Vec<f64>),
}

impl PaddingArg {
    fn resolve(&self) -> Result<Padding, CommandError> {
        Ok(match self {
            PaddingArg::All(v) => Padding::all(*v),
            PaddingArg::Sides(v) => match v.as_slice() {
                [a] => Padding::all(*a),
                [v, h] => Padding::symmetric(*v, *h),
                [t, r, b, l] => Padding { top: *t, right: *r, bottom: *b, left: *l },
                _ => return Err(CommandError::invalid("padding is one number, [vertical, horizontal] or 4 sides")),
            },
        })
    }
}

impl Settings {
    fn apply(&self, al: &mut AutoLayout, child_count: usize) -> Result<(), CommandError> {
        if let Some(mode) = self.mode {
            set_mode(al, mode, child_count);
        }
        if let Some(p) = &self.padding {
            al.padding = p.resolve()?;
        }
        assign(&mut al.padding.top, self.padding_top);
        assign(&mut al.padding.right, self.padding_right);
        assign(&mut al.padding.bottom, self.padding_bottom);
        assign(&mut al.padding.left, self.padding_left);
        assign(&mut al.strokes_in_layout, self.strokes_in_layout);
        assign(&mut al.reverse_z, self.reverse_z);
        if let Some(gap) = self.gap {
            fixed_gap(al, gap);
        }
        alignment(al, self.wrap, self.cross_gap, self.main_align, self.cross_align, self.wrap_align)
            .map_err(|(_, message)| CommandError::invalid(message))?;
        let grid_fields = [
            ("grid", self.grid.as_ref().is_some_and(|g| g != &GridPatch::default())),
            ("columns", self.columns.is_some()),
            ("rows", self.rows.is_some()),
            ("columnGap", self.column_gap.is_some()),
            ("rowGap", self.row_gap.is_some()),
        ];
        if let Some((name, _)) = grid_fields.into_iter().find(|(_, supplied)| *supplied) {
            use crate::layout_markup::repeated_tracks;
            if al.mode != LayoutMode::Grid {
                return Err(CommandError::invalid(format!("{name} requires mode grid")));
            }
            let g = al.grid.get_or_insert_default();
            if let Some(patch) = &self.grid {
                if let Some(columns) = &patch.columns {
                    g.columns.clone_from(columns);
                }
                if let Some(rows) = &patch.rows {
                    g.rows.clone_from(rows);
                }
                assign(&mut g.column_gap, patch.column_gap);
                assign(&mut g.row_gap, patch.row_gap);
            }
            if let Some(c) = self.columns {
                g.columns = repeated_tracks("columns", c, GridTrack::Fr { fr: 1.0 }).map_err(CommandError::invalid)?;
            }
            if let Some(r) = self.rows {
                g.rows = repeated_tracks("rows", r, GridTrack::Hug).map_err(CommandError::invalid)?;
            }
            assign(&mut g.column_gap, self.column_gap);
            assign(&mut g.row_gap, self.row_gap);
        }
        al.validate().map_err(CommandError::invalid)
    }
}

pub(crate) fn set_mode(al: &mut AutoLayout, mode: LayoutMode, children: usize) {
    if mode == al.mode {
        return;
    }
    if mode == LayoutMode::Grid {
        let gaps = carried_gaps(al);
        al.grid.get_or_insert_with(|| default_grid(children, gaps));
    } else if al.mode == LayoutMode::Grid {
        // Older grids without a tracks object use implicit tracks. Retain
        // that choice so a round trip doesn't infer a fresh grid.
        al.grid.get_or_insert_default();
    }
    al.mode = mode;
}

/// Check explicit requests against the final mode. A mode change alone keeps inactive
/// settings and their bindings so switching back restores the previous layout.
pub(crate) fn alignment(
    al: &mut AutoLayout,
    wrap: Option<bool>,
    cross_gap: Option<f64>,
    main: Option<MainAlign>,
    cross: Option<CrossAlign>,
    lines: Option<MainAlign>,
) -> Result<(), (&'static str, &'static str)> {
    if al.mode == LayoutMode::Grid {
        if wrap.is_some() {
            return Err(("wrap", "A grid uses rows and columns. Use wrap on a horizontal or vertical stack."));
        }
        if cross_gap.is_some() {
            return Err(("crossGap", "Use rowGap or columnGap instead of crossGap on a grid."));
        }
        if lines.is_some() {
            return Err(("wrapAlign", "Use mainAlign and crossAlign instead of wrapAlign on a grid."));
        }
        if main == Some(MainAlign::SpaceBetween) {
            return Err(("mainAlign", "Grid mainAlign takes start, center or end. Set columnGap between columns."));
        }
    } else if !wrap.unwrap_or(al.wrap) {
        if cross_gap.is_some() {
            return Err(("crossGap", "crossGap sets spacing between wrapped lines. Enable wrap first."));
        }
        if lines.is_some() {
            return Err(("wrapAlign", "wrapAlign aligns wrapped lines. Enable wrap first."));
        }
    }
    if cross == Some(CrossAlign::Baseline) && al.mode != LayoutMode::Horizontal {
        return Err(("crossAlign", "Only horizontal stacks support crossAlign baseline. Use start, center or end."));
    }
    assign(&mut al.wrap, wrap);
    if cross_gap.is_some() && al.wrap_align == MainAlign::SpaceBetween {
        al.wrap_align = MainAlign::Start;
    }
    assign(&mut al.cross_gap, cross_gap);
    assign(&mut al.main_align, main);
    assign(&mut al.cross_align, cross);
    assign(&mut al.wrap_align, lines);
    Ok(())
}

/// Numeric gap is a shorthand for the active layout. Apply explicit
/// alignment and individual track gaps afterwards, independent of input order.
pub(crate) fn fixed_gap(al: &mut AutoLayout, gap: f64) {
    if al.mode == LayoutMode::Grid {
        let grid = al.grid.get_or_insert_default();
        grid.column_gap = gap;
        grid.row_gap = gap;
    } else {
        al.gap = gap;
        if al.main_align == MainAlign::SpaceBetween {
            al.main_align = MainAlign::Start;
        }
    }
}

/// A grid that fits `n` children: ⌈√n⌉ equal columns, hugging rows, `gaps` (column, row) apart.
fn default_grid(n: usize, (column_gap, row_gap): (f64, f64)) -> GridTracks {
    let cols = (n.max(1) as f64).sqrt().ceil() as usize;
    let rows = n.max(1).div_ceil(cols);
    GridTracks { columns: vec![GridTrack::Fr { fr: 1.0 }; cols], rows: vec![GridTrack::Hug; rows], column_gap, row_gap }
}

/// A new grid's gaps when nothing local gives them.
pub(crate) const NEW_GRID_GAP: f64 = 8.0;

/// A stack's (column, row) spacing for a grid: `(along, across)` are its gap between items and
/// between wrapped lines; without wrapping the item gap applies both ways.
fn stack_gaps<T: Copy>(al: &AutoLayout, (along, across): (T, T)) -> (T, T) {
    let across = if al.wrap { across } else { along };
    if al.mode == LayoutMode::Horizontal { (along, across) } else { (across, along) }
}

/// Whether a stack's item gap is in effect: space-between ignores it unless it wraps (then it is
/// the minimum). A negative gap isn't one a grid can keep.
fn item_gap_kept(al: &AutoLayout) -> bool {
    (al.main_align != MainAlign::SpaceBetween || al.wrap) && al.gap >= 0.0
}

/// The grid gaps (column, row) a stack's spacing becomes.
fn carried_gaps(al: &AutoLayout) -> (f64, f64) {
    let along = if item_gap_kept(al) {
        al.gap
    } else if al.gap < 0.0 {
        0.0
    } else {
        NEW_GRID_GAP
    };
    stack_gaps(al, (along, al.cross_gap))
}

/// A stack that became a grid (`before` → `after`) hands the variables its gaps were bound to
/// over to the grid gaps that took their values. The complete bindings of `after` (those that
/// survive its other changes, as `bindings::carry` decides), or `None` when nothing is handed over.
pub(crate) fn grid_gap_bindings(before: &Node, after: &Node) -> Option<BTreeMap<String, NodeId>> {
    let (old, new) = (before.auto_layout.as_ref()?, after.auto_layout.as_ref()?);
    let bound = before.bound_variables.as_ref()?;
    let grid = new.grid.as_ref().filter(|_| old.mode != LayoutMode::Grid && new.mode == LayoutMode::Grid)?;
    if old.grid.is_some() {
        return None; // an earlier grid came back with its own gaps
    }
    // An item gap the grid didn't keep doesn't hand over its variable.
    let along = bound.get("autoLayout.gap").filter(|_| item_gap_kept(old));
    let (column, row) = stack_gaps(old, (along, bound.get("autoLayout.crossGap")));
    let (want_column, want_row) = carried_gaps(old);
    let handed: Vec<(&str, NodeId)> = [
        ("autoLayout.grid.columnGap", column.filter(|_| grid.column_gap == want_column)),
        ("autoLayout.grid.rowGap", row.filter(|_| grid.row_gap == want_row)),
    ]
    .into_iter()
    .filter_map(|(path, var)| Some((path, *var?)))
    .collect();
    if handed.is_empty() {
        return None;
    }
    let json = |n: &Node| serde_json::to_value(n).expect("nodes serialize");
    let mut out = crate::bindings::carry(bound, &json(before), &json(after));
    for (path, var) in handed {
        out.entry(path.to_owned()).or_insert(var);
    }
    Some(out)
}

/// A new layout in `mode` for a frame that had none.
pub(crate) fn new_layout(mode: LayoutMode, children: usize) -> AutoLayout {
    let mut al = AutoLayout { mode, ..AutoLayout::default() };
    if mode == LayoutMode::Grid {
        al.grid = Some(default_grid(children, (NEW_GRID_GAP, NEW_GRID_GAP)));
    }
    al
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Add {
    ids: Vec<NodeId>,
    /// Name of a new wrapping frame (default "Frame N").
    name: Option<String>,
    #[serde(flatten)]
    settings: Settings,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Ids {
    ids: Vec<NodeId>,
}

/// Reuse the current slots and leave unaffected siblings untouched. Equal
/// fractional keys (concurrent inserts) need fresh slots to break their tie.
fn reorder_children(doc: &Doc, parent: NodeId, order: impl Iterator<Item = NodeId>, ops: &mut Vec<Op>) {
    let mut slots: Vec<_> = doc.children(parent).iter().map(|&id| doc.get(id).unwrap().index.clone()).collect();
    if slots.windows(2).any(|w| w[0] == w[1]) {
        slots = FractionalIndex::n_between(None, None, slots.len());
    }
    for (id, index) in order.zip(slots) {
        if doc.get(id).unwrap().index != index {
            ops.push(Op::Move { id, parent, index });
        }
    }
}

fn remove(ctx: &mut CommandCtx, a: Ids) -> CommandResult {
    require_ids(&a.ids)?;
    let mut ops = vec![];
    for id in &a.ids {
        let f = scene_node(ctx.doc, *id)?;
        if f.auto_layout.is_none() {
            continue;
        }
        // Outside a flow the child indices themselves determine paint order.
        if dl::first_on_top(f) {
            reorder_children(ctx.doc, *id, dl::paint_children(f, ctx.doc.children(*id)), &mut ops);
        }
        ops.push(Op::set(*id, "autoLayout", None::<AutoLayout>));
        if let Some(item) = f.layout.filter(|l| l.sizing_h == Sizing::Hug || l.sizing_v == Sizing::Hug) {
            let fixed = |s: Sizing| if s == Sizing::Hug { Sizing::Fixed } else { s };
            ops.push(Op::set(
                *id,
                "layout",
                clean(LayoutItem { sizing_h: fixed(item.sizing_h), sizing_v: fixed(item.sizing_v), ..item }),
            ));
        }
        ops.extend(detached_children(ctx.doc, *id).map(|(id, layout)| Op::set(id, "layout", layout)));
    }
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "none of these frames has auto layout"));
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Set {
    ids: Vec<NodeId>,
    #[serde(flatten)]
    settings: Settings,
}

fn set(ctx: &mut CommandCtx, a: Set) -> CommandResult {
    require_ids(&a.ids)?;
    let mut ops = vec![];
    for id in &a.ids {
        let f = scene_node(ctx.doc, *id)?;
        let Some(al) = &f.auto_layout else {
            return Err(CommandError::invalid(format!("{id} has no auto layout; add it with autoLayout.add")));
        };
        let mut next = al.clone();
        a.settings.apply(&mut next, ctx.doc.children(*id).len())?;
        if next != *al {
            ops.push(Op::set(*id, "autoLayout", &next));
            let after = Node { auto_layout: Some(next), ..f.clone() };
            if let Some(kept) = grid_gap_bindings(f, &after) {
                ops.push(Op::set(*id, "boundVariables", (!kept.is_empty()).then_some(kept)));
            }
        }
    }
    Ok(CommandOutput::ops(ops))
}

// ------------------------------------------------------------------ node.setLayout

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetLayout {
    ids: Vec<NodeId>,
    sizing_h: Option<Sizing>,
    sizing_v: Option<Sizing>,
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "Option<f64>")]
    min_w: Option<Option<f64>>,
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "Option<f64>")]
    max_w: Option<Option<f64>>,
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "Option<f64>")]
    min_h: Option<Option<f64>>,
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "Option<f64>")]
    max_h: Option<Option<f64>>,
    absolute: Option<bool>,
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "Option<CrossAlign>")]
    align_self: Option<Option<CrossAlign>>,
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "Option<CrossAlign>")]
    justify_self: Option<Option<CrossAlign>>,
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "Option<GridLine>")]
    grid_column: Option<Option<GridLine>>,
    #[serde(default, deserialize_with = "present")]
    #[schemars(with = "Option<GridLine>")]
    grid_row: Option<Option<GridLine>>,
}

pub(crate) use crate::layout_markup::clean_item as clean;

/// Resolve the request against the final parent. A reset (null / auto) can
/// also clear an inactive value left by an earlier layout.
pub(crate) fn item_placement(
    item: &mut LayoutItem,
    parent: Option<LayoutMode>,
    align: Option<Option<CrossAlign>>,
    justify: Option<Option<CrossAlign>>,
    column: Option<Option<GridLine>>,
    row: Option<Option<GridLine>>,
) -> Result<(), (&'static str, &'static str)> {
    if parent != Some(LayoutMode::Grid) {
        if column.flatten().is_some() {
            return Err(("gridColumn", "gridColumn requires a grid parent."));
        }
        if row.flatten().is_some() {
            return Err(("gridRow", "gridRow requires a grid parent."));
        }
        if justify.flatten().is_some() {
            return Err(("justifySelf", "justifySelf aligns a layer horizontally in a grid cell. Use a grid parent."));
        }
    }
    if justify.flatten() == Some(CrossAlign::Baseline) {
        return Err(("justifySelf", "Grid justifySelf takes start, center or end."));
    }
    if align.flatten() == Some(CrossAlign::Baseline) && parent != Some(LayoutMode::Horizontal) {
        return Err(("alignSelf", "Only a horizontal stack supports alignSelf baseline. Use start, center or end."));
    }
    assign(&mut item.align_self, align);
    assign(&mut item.justify_self, justify);
    assign(&mut item.grid_column, column);
    assign(&mut item.grid_row, row);
    Ok(())
}

/// A child leaving its old auto layout keeps its size and position.
fn detached_layout(n: &Node) -> Option<LayoutItem> {
    let item = n.layout?;
    let fixed = |s: Sizing| if s == Sizing::Fill { Sizing::Fixed } else { s };
    let next = LayoutItem { sizing_h: fixed(item.sizing_h), sizing_v: fixed(item.sizing_v), absolute: false, ..item };
    (next != item).then_some(next)
}

pub(crate) fn detached_children(doc: &Doc, parent: NodeId) -> impl Iterator<Item = (NodeId, Option<LayoutItem>)> + '_ {
    doc.children(parent).iter().filter_map(|&id| {
        let next = detached_layout(doc.get(id)?)?;
        Some((id, clean(next)))
    })
}

fn set_layout(ctx: &mut CommandCtx, a: SetLayout) -> CommandResult {
    require_ids(&a.ids)?;
    let mut ops = vec![];
    // Parents that must stop hugging on an axis because a child now fills it.
    let mut unhug: Vec<(NodeId, bool)> = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        let parent = n.parent.and_then(|p| ctx.doc.get(p));
        let in_auto_layout = parent.is_some_and(|p| p.auto_layout.is_some());
        let old = n.layout.unwrap_or_default();
        let mut item = old;
        // Text keeps Hug / Fixed in its resize mode: start from the effective sizing.
        (item.sizing_h, item.sizing_v) = crate::layout_markup::effective_sizing(n);
        for (want, horizontal) in [(a.sizing_h, true), (a.sizing_v, false)] {
            let Some(s) = want else { continue };
            match s {
                Sizing::Fill if !in_auto_layout => {
                    return Err(CommandError::invalid(format!(
                        "{id} isn't inside auto layout, so it can't fill its parent"
                    )));
                }
                Sizing::Hug if !(n.auto_layout.is_some() || n.kind == NodeKind::Text) => {
                    return Err(CommandError::invalid(format!(
                        "{id} can't hug: only auto-layout frames and text size to their content"
                    )));
                }
                _ => {}
            }
            // Fill on the parent's main axis while it hugs that axis makes the parent fixed there
            // (Figma); on the cross axis Fill stretches to what the other children size it to.
            if s == Sizing::Fill
                && let Some(p) = parent
                && let Some(al) = &p.auto_layout
            {
                let main_h = match al.mode {
                    LayoutMode::Horizontal => Some(true),
                    LayoutMode::Vertical => Some(false),
                    LayoutMode::Grid => None,
                };
                let ps = p.layout.unwrap_or_default();
                let hugs = if horizontal { ps.sizing_h } else { ps.sizing_v } == Sizing::Hug;
                if main_h == Some(horizontal) && hugs {
                    unhug.push((p.id, horizontal));
                }
            }
            if horizontal { item.sizing_h = s } else { item.sizing_v = s }
        }
        assign(&mut item.min_w, a.min_w);
        assign(&mut item.max_w, a.max_w);
        assign(&mut item.min_h, a.min_h);
        assign(&mut item.max_h, a.max_h);
        assign(&mut item.absolute, a.absolute);
        let mode = parent.and_then(|p| p.auto_layout.as_ref()).map(|al| al.mode);
        item_placement(&mut item, mode, a.align_self, a.justify_self, a.grid_column, a.grid_row)
            .map_err(|(_, message)| CommandError::invalid(message))?;
        if let (Some(lo), Some(hi)) = (item.min_w, item.max_w)
            && lo > hi
        {
            return Err(CommandError::invalid("minW is larger than maxW"));
        }
        if let (Some(lo), Some(hi)) = (item.min_h, item.max_h)
            && lo > hi
        {
            return Err(CommandError::invalid("minH is larger than maxH"));
        }
        item.validate().map_err(CommandError::invalid)?;
        // Text: Hug / Fixed are its resize mode.
        if let Some(t) = &n.text {
            let (resize, h, v) = crate::layout_markup::text_resize_for(item.sizing_h, item.sizing_v);
            if resize != t.resize {
                ops.push(Op::set(*id, "text.resize", resize));
            }
            (item.sizing_h, item.sizing_v) = (h, v);
        }
        if item != old {
            ops.push(Op::set(*id, "layout", clean(item)));
        }
    }
    for (p, horizontal) in unhug {
        let pn = ctx.doc.get(p).unwrap();
        let mut item = pn.layout.unwrap_or_default();
        if horizontal {
            item.sizing_h = Sizing::Fixed
        } else {
            item.sizing_v = Sizing::Fixed
        }
        if !ops.iter().any(|o| matches!(o, Op::Set { id, path, .. } if *id == p && path == "layout")) {
            ops.push(Op::set(p, "layout", clean(item)));
        }
    }
    Ok(CommandOutput::ops(ops))
}

/// A text layer's Hug / Fixed sizing per its resize mode (auto width hugs both axes).
pub(crate) fn text_sizing(r: TextResize) -> (Sizing, Sizing) {
    match r {
        TextResize::AutoWidth => (Sizing::Hug, Sizing::Hug),
        TextResize::AutoHeight => (Sizing::Fixed, Sizing::Hug),
        TextResize::Fixed => (Sizing::Fixed, Sizing::Fixed),
    }
}

// ------------------------------------------------------------------ node.setConstraints

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetConstraints {
    ids: Vec<NodeId>,
    horizontal: Option<Constraint>,
    vertical: Option<Constraint>,
}

fn set_constraints(ctx: &mut CommandCtx, a: SetConstraints) -> CommandResult {
    require_ids(&a.ids)?;
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        let old = n.constraints.unwrap_or_default();
        let next = Constraints {
            horizontal: a.horizontal.unwrap_or(old.horizontal),
            vertical: a.vertical.unwrap_or(old.vertical),
        };
        if Some(next) != n.constraints {
            ops.push(Op::set(*id, "constraints", (next != Constraints::default()).then_some(next)));
        }
    }
    Ok(CommandOutput::ops(ops))
}
