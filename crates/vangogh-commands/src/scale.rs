//! `node.scale` (TODO P3.8, Figma's Scale tool K): scale layers *and their properties* — sizes,
//! positions inside them, stroke weights and dashes, corner radii, effects, text sizes and
//! spacing, image tile sizes, auto-layout spacing and min/max sizes — by one factor about a page-space origin. The web mirrors the rules
//! for its live preview (`apps/web/src/editor/doc/scale.ts`, same test numbers).

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_doc::Op;
use vangogh_geometry::{Affine, Vec2};
use vangogh_schema::{
    Effect, GridTrack, MAX_EFFECT_PX, MAX_LAYOUT_PX, Node, NodeId, Paint,
    node::MAX_STROKE_PX,
    paint::{MAX_TILE_SCALE, MIN_TILE_SCALE},
    text::MAX_FONT_SIZE,
};

pub fn register(r: &mut Registry) {
    r.register(
        "node.scale",
        "Scale",
        "Scale layers proportionally with everything about them (Figma's Scale tool): size, children, stroke \
         weights, corner radii, effects, text sizes and spacing. `factor` 0.01–100 (2 = twice as big); `origin` is \
         the page point that stays put (default: the selection's top-left corner).",
        scale,
    );
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Scale {
    ids: Vec<NodeId>,
    factor: f64,
    /// Page-space point that stays in place.
    origin: Option<Vec2>,
}

/// A node's own properties scaled by `k` (not its position: the caller places it). Auto-sizing
/// text is re-measured when the ops are applied (line boxes round to whole pixels).
pub(crate) fn scaled_props(n: &Node, k: f64) -> Node {
    let mut s = n.clone();
    s.size = vangogh_geometry::Size::new(n.size.w * k, n.size.h * k);
    s.stroke_weight = n.stroke_weight * k;
    s.corner_radius = n.corner_radius * k;
    if let Some(v) = &mut s.vector {
        for p in &mut v.vertices {
            p.corner_radius = p.corner_radius.map(|r| (r * k).min(vangogh_schema::MAX_VERTEX_RADIUS));
        }
    }
    if let Some(st) = &mut s.stroke_style {
        for d in &mut st.dashes {
            *d = (*d * k).min(MAX_STROKE_PX);
        }
        if let Some(w) = &mut st.weights {
            for v in [&mut w.top, &mut w.right, &mut w.bottom, &mut w.left] {
                *v = (*v * k).min(MAX_STROKE_PX);
            }
        }
    }
    let px = |v: f64| (v * k).clamp(-MAX_EFFECT_PX, MAX_EFFECT_PX);
    if let Some(fx) = &mut s.effects {
        for e in fx.iter_mut() {
            match e {
                Effect::DropShadow { x, y, blur, spread, .. } | Effect::InnerShadow { x, y, blur, spread, .. } => {
                    *x = px(*x);
                    *y = px(*y);
                    *blur = px(*blur).max(0.0);
                    *spread = px(*spread);
                }
                Effect::LayerBlur { blur, .. } | Effect::BackgroundBlur { blur, .. } => *blur = px(*blur).max(0.0),
            }
        }
    }
    for p in s.fills.iter_mut().chain(s.strokes.iter_mut()) {
        if let Paint::Image { scale, scale_mode: vangogh_schema::ImageScaleMode::Tile, .. } = p {
            *scale = (*scale * k as f32).clamp(MIN_TILE_SCALE as f32, MAX_TILE_SCALE as f32);
        }
    }
    // Auto layout re-lays the layer out, so its spacing and limits scale with it.
    let lpx = |v: f64| (v * k).clamp(-MAX_LAYOUT_PX, MAX_LAYOUT_PX);
    if let Some(al) = &mut s.auto_layout {
        al.gap = lpx(al.gap);
        al.cross_gap = lpx(al.cross_gap);
        let p = &mut al.padding;
        (p.top, p.right, p.bottom, p.left) = (lpx(p.top), lpx(p.right), lpx(p.bottom), lpx(p.left));
        if let Some(g) = &mut al.grid {
            (g.column_gap, g.row_gap) = (lpx(g.column_gap), lpx(g.row_gap));
            for t in g.columns.iter_mut().chain(g.rows.iter_mut()) {
                if let GridTrack::Fixed { size } = t {
                    *size = lpx(*size);
                }
            }
        }
    }
    if let Some(l) = &mut s.layout {
        for v in [&mut l.min_w, &mut l.max_w, &mut l.min_h, &mut l.max_h] {
            *v = v.map(lpx);
        }
    }
    if let Some(t) = &mut s.text {
        let size = move |v: f64| (v * k).clamp(0.01, MAX_FONT_SIZE);
        // Px lengths scale; a percentage of the font size follows the scaled size by itself.
        t.line_height = t.line_height.map(|v| v.scaled(k));
        t.letter_spacing = t.letter_spacing.scaled(k);
        t.font_size = size(t.font_size);
        t.paragraph_spacing *= k;
        t.paragraph_indent *= k;
        for r in &mut t.runs {
            r.style.font_size = r.style.font_size.map(size);
            r.style.letter_spacing = r.style.letter_spacing.map(|v| v.scaled(k));
        }
    }
    s
}

/// Ops writing the fields of `after` that differ from `before`.
fn diff_ops(before: &Node, after: &Node, ops: &mut Vec<Op>) {
    let fields: [(&str, serde_json::Value, serde_json::Value); 11] = [
        ("size", serde_json::json!(before.size), serde_json::json!(after.size)),
        ("transform", serde_json::json!(before.transform), serde_json::json!(after.transform)),
        ("strokeWeight", serde_json::json!(before.stroke_weight), serde_json::json!(after.stroke_weight)),
        ("cornerRadius", serde_json::json!(before.corner_radius), serde_json::json!(after.corner_radius)),
        ("strokeStyle", serde_json::json!(before.stroke_style), serde_json::json!(after.stroke_style)),
        ("effects", serde_json::json!(before.effects), serde_json::json!(after.effects)),
        ("text", serde_json::json!(before.text), serde_json::json!(after.text)),
        ("fills", serde_json::json!(before.fills), serde_json::json!(after.fills)),
        ("autoLayout", serde_json::json!(before.auto_layout), serde_json::json!(after.auto_layout)),
        ("layout", serde_json::json!(before.layout), serde_json::json!(after.layout)),
        ("vector", serde_json::json!(before.vector), serde_json::json!(after.vector)),
    ];
    for (path, b, a) in fields {
        if b != a {
            ops.push(Op::set_json(after.id, path, a));
        }
    }
    if before.strokes != after.strokes {
        ops.push(Op::set(after.id, "strokes", &after.strokes));
    }
}

fn scale(ctx: &mut CommandCtx, a: Scale) -> CommandResult {
    if !(a.factor.is_finite() && (0.01..=100.0).contains(&a.factor)) {
        return Err(CommandError::invalid("factor must be between 0.01 and 100"));
    }
    let ids = top_level(ctx.doc, &a.ids)?;
    let k = a.factor;
    let bounds = vangogh_geometry::Rect::union_all(ids.iter().filter_map(|id| ctx.doc.world_bounds(*id)))
        .ok_or_else(|| CommandError::invalid("nothing to scale"))?;
    let o = a.origin.unwrap_or(Vec2::new(bounds.x, bounds.y));
    if !(o.x.is_finite() && o.y.is_finite()) {
        return Err(CommandError::invalid("origin must be finite"));
    }
    let mut ops = vec![];
    for id in &ids {
        let n = ctx.doc.get(*id).unwrap();
        if n.locked {
            continue;
        }
        // The layer's origin moves away from `origin` by k (in page space), its linear part stays.
        let world = ctx.doc.world_transform(*id);
        let to = Vec2::new(o.x + (world.e - o.x) * k, o.y + (world.f - o.y) * k);
        let parent = n.parent.map(|p| ctx.doc.world_transform(p)).unwrap_or(Affine::IDENTITY);
        let inv = parent.invert().ok_or_else(|| CommandError::invalid("the parent has a degenerate transform"))?;
        let local = inv.apply(to);
        let mut after = scaled_props(n, k);
        after.transform = Affine { e: local.x, f: local.y, ..n.transform };
        diff_ops(n, &after, &mut ops);
        // Everything inside scales about the layer's own origin: positions and properties.
        for d in ctx.doc.subtree(*id).into_iter().skip(1) {
            let dn = ctx.doc.get(d).unwrap();
            let mut s = scaled_props(dn, k);
            s.transform = Affine { e: dn.transform.e * k, f: dn.transform.f * k, ..dn.transform };
            diff_ops(dn, &s, &mut ops);
        }
    }
    let label = format!("Scale {}%", (k * 100.0).round());
    Ok(CommandOutput::ops(ops).label(label))
}
