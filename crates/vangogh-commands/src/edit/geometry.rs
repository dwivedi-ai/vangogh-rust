use super::*;
use crate::layout::GeometryEdit;

pub(super) fn register(r: &mut Registry) {
    r.register(
        "node.translate",
        "Move",
        "Move layers by a page-space offset (dx, dy), optionally into another parent (dropping into a frame).",
        translate,
    );
    r.register(
        "node.rotate",
        "Rotate",
        "Rotate layers by `degrees` (counter-clockwise is positive, like Figma's rotation field) around \
         `pivot` (page space), or each layer around its own center when no pivot is given.",
        rotate,
    );
    r.register(
        "node.flip",
        "Flip",
        "Mirror layers horizontally (left ↔ right) or vertically (top ↔ bottom) across the center of \
         their combined bounds, like Figma's Flip horizontal (Shift+H) / Flip vertical (Shift+V).",
        flip,
    );
    r.register(
        "node.setRotation",
        "Set rotation",
        "Set layers' rotation to `degrees` (counter-clockwise is positive, relative to their parent), \
         turning each around its center.",
        set_rotation,
    );
    r.register(
        "node.setGeometry",
        "Resize layers",
        "Set several layers' transform and/or size at once (one undo step), e.g. after resizing a \
         multi-selection. Transforms are relative to each layer's parent.",
        set_geometry,
    );
    r.register("node.setPosition", "Set position", "Set a layer's x/y in its parent's coordinates.", set_position);
    r.register("node.resize", "Resize", "Set a layer's width and/or height (top-left stays fixed).", resize);
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Translate {
    ids: Vec<NodeId>,
    /// Horizontal offset in page space (px).
    #[serde(default)]
    dx: f64,
    /// Vertical offset in page space (px).
    #[serde(default)]
    dy: f64,
    /// Also move the layers into this parent (page, frame or group), on top of its layers.
    /// Layers already in it just move.
    parent: Option<NodeId>,
    /// With `parent` an auto-layout frame: the layers join it with Ignore auto layout on and stay
    /// where they are dropped, outside its flow (Figma: ⌃ / S held while dropping).
    #[serde(default)]
    absolute: bool,
}

fn translate(ctx: &mut CommandCtx, a: Translate) -> CommandResult {
    check_finite("dx", a.dx)?;
    check_finite("dy", a.dy)?;
    let ids = top_level(ctx.doc, &a.ids)?;
    if let Some(parent) = a.parent {
        let outside: Vec<NodeId> =
            ids.iter().copied().filter(|id| ctx.doc.get(*id).unwrap().parent != Some(parent)).collect();
        let inside: Vec<NodeId> = ids.iter().copied().filter(|id| !outside.contains(id)).collect();
        let mut ops = crate::arrange::reparent_ops(ctx.doc, &outside, parent, None, Vec2::new(a.dx, a.dy))?;
        ops.extend(inside.iter().map(|id| {
            let n = ctx.doc.get(*id).unwrap();
            let d = world_delta_to_parent(ctx.doc, *id, Vec2::new(a.dx, a.dy));
            Op::set(*id, "transform", translated(&n.transform, d))
        }));
        // In the same transaction, so the layout pass that follows leaves them where they land.
        if a.absolute && ctx.doc.get(parent).is_some_and(|p| p.auto_layout.is_some()) {
            for id in &ids {
                let mut item = ctx.doc.get(*id).unwrap().layout.unwrap_or_default();
                if !item.absolute {
                    item.absolute = true;
                    ops.push(Op::set(*id, "layout", crate::layout::clean(item)));
                }
            }
        }
        return Ok(CommandOutput::ops(ops));
    }
    let ops = ids
        .iter()
        .map(|id| {
            let n = ctx.doc.get(*id).unwrap();
            let d = world_delta_to_parent(ctx.doc, *id, Vec2::new(a.dx, a.dy));
            Op::set(*id, "transform", translated(&n.transform, d))
        })
        .collect();
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetPosition {
    id: NodeId,
    /// New x in the parent's coordinates (keeps current if omitted).
    x: Option<f64>,
    /// New y in the parent's coordinates (keeps current if omitted).
    y: Option<f64>,
}

fn set_position(ctx: &mut CommandCtx, a: SetPosition) -> CommandResult {
    let n = scene_node(ctx.doc, a.id)?;
    let x = a.x.unwrap_or(n.transform.e);
    let y = a.y.unwrap_or(n.transform.f);
    check_finite("x", x)?;
    check_finite("y", y)?;
    Ok(CommandOutput::ops(vec![Op::set(a.id, "transform", n.transform.with_translation(Vec2::new(x, y)))]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Resize {
    ids: Vec<NodeId>,
    /// New width (keeps current if omitted).
    w: Option<f64>,
    /// New height (keeps current if omitted).
    h: Option<f64>,
    /// Don't move or resize the children of resized frames by their constraints (Figma: hold ⌘).
    #[serde(default)]
    ignore_constraints: bool,
}

fn resize(ctx: &mut CommandCtx, a: Resize) -> CommandResult {
    require_ids(&a.ids)?;
    let mut edits = BTreeMap::new();
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        let size = Size::new(a.w.unwrap_or(n.size.w), a.h.unwrap_or(n.size.h));
        check_size(size.w, size.h)?;
        edits.insert(*id, GeometryEdit { size, w: a.w.is_some(), h: a.h.is_some(), ..GeometryEdit::of(n) });
    }
    apply_geometry(ctx, edits, a.ignore_constraints)
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(deny_unknown_fields)]
struct PagePoint {
    x: f64,
    y: f64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Rotate {
    ids: Vec<NodeId>,
    /// Angle in degrees; counter-clockwise is positive.
    degrees: f64,
    /// Page-space point to turn around (e.g. the center of a multi-selection). Default: each
    /// layer's own center.
    pivot: Option<PagePoint>,
}

/// The layer's center in page space.
fn center(doc: &vangogh_doc::Doc, id: NodeId) -> Vec2 {
    let n = doc.get(id).unwrap();
    doc.world_transform(id).apply(Vec2::new(n.size.w / 2.0, n.size.h / 2.0))
}

/// Turn one layer by `ccw_degrees` around a page-space pivot, keeping it in its parent.
fn rotate_op(doc: &vangogh_doc::Doc, id: NodeId, ccw_degrees: f64, pivot: Vec2) -> Result<Op, CommandError> {
    // Screen space is y-down, so counter-clockwise is a negative angle.
    world_op(doc, id, Affine::rotate_about(-ccw_degrees.to_radians(), pivot))
}

/// Apply a page-space transform `m` to one layer, keeping it in its parent.
fn world_op(doc: &vangogh_doc::Doc, id: NodeId, m: Affine) -> Result<Op, CommandError> {
    let n = doc.get(id).unwrap();
    let world = m.mul(&doc.world_transform(id));
    let parent_inv = match n.parent {
        Some(p) => doc
            .world_transform(p)
            .invert()
            .ok_or_else(|| CommandError::invalid("the parent has a degenerate transform"))?,
        None => Affine::IDENTITY,
    };
    Ok(Op::set(id, "transform", parent_inv.mul(&world)))
}

fn rotate(ctx: &mut CommandCtx, a: Rotate) -> CommandResult {
    check_finite("degrees", a.degrees)?;
    if let Some(p) = a.pivot {
        check_finite("pivot.x", p.x)?;
        check_finite("pivot.y", p.y)?;
    }
    if a.degrees.rem_euclid(360.0) == 0.0 {
        return Err(CommandError::new("no_op", "a rotation of 0° changes nothing"));
    }
    let ids = top_level(ctx.doc, &a.ids)?;
    let ops = ids
        .iter()
        .map(|id| {
            rotate_op(
                ctx.doc,
                *id,
                a.degrees,
                a.pivot.map(|p| Vec2::new(p.x, p.y)).unwrap_or_else(|| center(ctx.doc, *id)),
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema, Clone, Copy)]
#[serde(rename_all = "camelCase")]
enum FlipAxis {
    /// Mirror left ↔ right.
    Horizontal,
    /// Mirror top ↔ bottom.
    Vertical,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Flip {
    ids: Vec<NodeId>,
    axis: FlipAxis,
}

fn flip(ctx: &mut CommandCtx, a: Flip) -> CommandResult {
    let ids = top_level(ctx.doc, &a.ids)?;
    let bounds = vangogh_geometry::Rect::union_all(ids.iter().filter_map(|id| ctx.doc.world_bounds(*id)))
        .ok_or_else(|| CommandError::invalid("nothing to flip"))?;
    let c = bounds.center();
    // A mirror across the vertical (or horizontal) line through the selection's center.
    let m = match a.axis {
        FlipAxis::Horizontal => Affine { a: -1.0, b: 0.0, c: 0.0, d: 1.0, e: 2.0 * c.x, f: 0.0 },
        FlipAxis::Vertical => Affine { a: 1.0, b: 0.0, c: 0.0, d: -1.0, e: 0.0, f: 2.0 * c.y },
    };
    let ops = ids.iter().map(|id| world_op(ctx.doc, *id, m)).collect::<Result<Vec<_>, _>>()?;
    let label = match a.axis {
        FlipAxis::Horizontal => "Flip horizontal",
        FlipAxis::Vertical => "Flip vertical",
    };
    Ok(CommandOutput::ops(ops).label(label))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetRotation {
    ids: Vec<NodeId>,
    /// Rotation in degrees relative to the parent; counter-clockwise is positive.
    degrees: f64,
}

/// A layer's rotation as the panel shows it: degrees, counter-clockwise positive, in (-180, 180].
pub(crate) fn rotation_degrees(t: &Affine) -> f64 {
    let d = -t.rotation().to_degrees();
    if d <= -180.0 { d + 360.0 } else { d }
}

fn set_rotation(ctx: &mut CommandCtx, a: SetRotation) -> CommandResult {
    check_finite("degrees", a.degrees)?;
    let ids = top_level(ctx.doc, &a.ids)?;
    let mut ops = vec![];
    for id in ids {
        let current = rotation_degrees(&ctx.doc.get(id).unwrap().transform);
        let delta = a.degrees - current;
        if delta.rem_euclid(360.0).min(360.0 - delta.rem_euclid(360.0)) < 1e-9 {
            continue;
        }
        ops.push(rotate_op(ctx.doc, id, delta, center(ctx.doc, id))?);
    }
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "the layers already have that rotation"));
    }
    Ok(CommandOutput::ops(ops))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GeometryItem {
    id: NodeId,
    /// New transform relative to the parent.
    transform: Option<Affine>,
    /// New size in px.
    size: Option<Size>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetGeometry {
    items: Vec<GeometryItem>,
    /// Don't move or resize the children of resized frames by their constraints (Figma: hold ⌘).
    #[serde(default)]
    ignore_constraints: bool,
}

fn set_geometry(ctx: &mut CommandCtx, a: SetGeometry) -> CommandResult {
    if a.items.is_empty() {
        return Err(CommandError::invalid("items must not be empty"));
    }
    let mut edits = BTreeMap::new();
    for item in &a.items {
        let n = scene_node(ctx.doc, item.id)?;
        let edit = edits.entry(item.id).or_insert_with(|| GeometryEdit::of(n));
        if let Some(t) = item.transform {
            for (k, v) in [("a", t.a), ("b", t.b), ("c", t.c), ("d", t.d), ("e", t.e), ("f", t.f)] {
                check_finite(&format!("transform.{k}"), v)?;
            }
            if t.determinant().abs() < 1e-12 {
                return Err(CommandError::invalid(format!("the transform for {} is degenerate", item.id)));
            }
            edit.transform = if t.approx_eq(&n.transform, 1e-12) { n.transform } else { t };
            edit.x = true;
            edit.y = true;
        }
        if let Some(size) = item.size {
            check_size(size.w, size.h)?;
            edit.size = size;
            edit.w = true;
            edit.h = true;
        }
    }
    apply_geometry(ctx, edits, a.ignore_constraints)
}

fn apply_geometry(ctx: &CommandCtx, edits: BTreeMap<NodeId, GeometryEdit>, ignore_constraints: bool) -> CommandResult {
    let mut ops = vec![];
    for (id, edit) in &edits {
        crate::layout::resize_modes(node(ctx.doc, *id)?, edit.size, &mut ops);
    }
    crate::layout::resize_edits(ctx.doc, edits, ignore_constraints, &mut ops);
    if ops.is_empty() {
        return Err(CommandError::new("no_op", "nothing changes"));
    }
    Ok(CommandOutput::ops(ops))
}
