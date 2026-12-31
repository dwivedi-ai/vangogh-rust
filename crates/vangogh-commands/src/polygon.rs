//! Polygons and stars (Figma's shape tools): regular shapes stretched to fill their box, with a
//! corner/point count (3–60) and, for stars, an inner radius ratio.

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_doc::Op;
use vangogh_geometry::{Affine, Size};
use vangogh_schema::{NodeId, NodeKind, POLYGON_POINTS_MAX, POLYGON_POINTS_MIN, PolygonData, STAR_INNER_RADIUS};

pub fn register(r: &mut Registry) {
    r.register(
        "shape.createPolygon",
        "New polygon",
        "Create a regular polygon (default a triangle) stretched to fill its box.",
        |ctx, a: PolyArgs| create(ctx, a, NodeKind::Polygon),
    );
    r.register(
        "shape.createStar",
        "New star",
        "Create a star (default 5 points, inner radius 38.2%) stretched to fill its box.",
        |ctx, a: PolyArgs| create(ctx, a, NodeKind::Star),
    );
    r.register(
        "shape.setPolygon",
        "Polygon shape",
        "Set the corner count of polygons, or the point count and inner radius (0–1) of stars.",
        set_polygon,
    );
}

/// Validated polygon data for a `kind` node, starting from `current` (or the kind's defaults).
pub(crate) fn polygon_data(
    kind: NodeKind,
    current: Option<PolygonData>,
    point_count: Option<u32>,
    inner_radius: Option<f64>,
) -> Result<PolygonData, String> {
    let star = kind == NodeKind::Star;
    let mut d = current.unwrap_or(PolygonData {
        point_count: if star { 5 } else { 3 },
        inner_radius: star.then_some(STAR_INNER_RADIUS),
    });
    if let Some(n) = point_count {
        if !(POLYGON_POINTS_MIN..=POLYGON_POINTS_MAX).contains(&n) {
            return Err(format!("point count is {POLYGON_POINTS_MIN}–{POLYGON_POINTS_MAX} (got {n})"));
        }
        d.point_count = n;
    }
    if let Some(r) = inner_radius {
        if !star {
            return Err("innerRadius applies to stars only".into());
        }
        if !(r.is_finite() && r > 0.0 && r <= 1.0) {
            return Err(format!("innerRadius is a share of the outer radius, above 0 and at most 1 (got {r})"));
        }
        d.inner_radius = Some(r);
    }
    Ok(d)
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PolyArgs {
    /// Parent page, frame or group. Defaults to the first page.
    parent: Option<NodeId>,
    /// Layer name. Defaults to "Polygon N" / "Star N".
    name: Option<String>,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    /// Width (default 100).
    w: Option<f64>,
    /// Height (default 100).
    h: Option<f64>,
    /// Fill color as hex. Defaults to #D9D9D9; pass "" for no fill.
    fill: Option<String>,
    /// Corners (polygon, default 3) or points (star, default 5): 3–60.
    point_count: Option<u32>,
    /// Stars only: inner radius as a share of the outer one (default 0.382).
    inner_radius: Option<f64>,
    /// Position among the parent's children (0 = bottom; in auto layout, the start of the flow).
    /// Omit to place it on top (the end of the flow).
    position: Option<usize>,
}

fn create(ctx: &mut CommandCtx, a: PolyArgs, kind: NodeKind) -> CommandResult {
    let parent = parent_for(ctx, a.parent, kind)?;
    let (w, h) = (a.w.unwrap_or(100.0), a.h.unwrap_or(100.0));
    check_size(w, h)?;
    check_finite("x", a.x)?;
    check_finite("y", a.y)?;
    let data = polygon_data(kind, None, a.point_count, a.inner_radius).map_err(CommandError::invalid)?;
    let id = ctx.ids.next_id();
    let base = if kind == NodeKind::Star { "Star" } else { "Polygon" };
    let mut n = vangogh_schema::Node::new(
        id,
        kind,
        Some(parent),
        index_at(ctx.doc, parent, a.position),
        a.name.unwrap_or_else(|| unique_name(ctx.doc, parent, base)),
    );
    n.transform = Affine::translate(a.x, a.y);
    n.size = Size::new(w, h);
    n.polygon = Some(data);
    n.fills = match a.fill.as_deref() {
        Some("") => vec![],
        Some(hex) => vec![solid(hex)?],
        None => default_fills(kind, false),
    };
    Ok(CommandOutput::layer(ctx.doc, n))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SetPolygon {
    ids: Vec<NodeId>,
    /// Corners (polygons) or points (stars): 3–60.
    point_count: Option<u32>,
    /// Stars only: inner radius as a share of the outer one, above 0 and at most 1.
    inner_radius: Option<f64>,
}

fn set_polygon(ctx: &mut CommandCtx, a: SetPolygon) -> CommandResult {
    require_ids(&a.ids)?;
    if a.point_count.is_none() && a.inner_radius.is_none() {
        return Err(CommandError::invalid("give pointCount and/or innerRadius"));
    }
    let mut ops = vec![];
    for id in &a.ids {
        let n = scene_node(ctx.doc, *id)?;
        if !matches!(n.kind, NodeKind::Polygon | NodeKind::Star) {
            return Err(CommandError::invalid(format!("{id} is a {:?}, not a polygon or star", n.kind)));
        }
        let d = polygon_data(n.kind, n.polygon, a.point_count, a.inner_radius)
            .map_err(|m| CommandError::invalid(format!("{id}: {m}")))?;
        if Some(d) != n.polygon {
            ops.push(Op::set(*id, "polygon", d));
        }
    }
    Ok(CommandOutput::ops(ops))
}
