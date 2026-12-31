//! Sections and slices (P4.5c, P3.9a; Figma's region tools). A section is a named, coloured area
//! on a page (or in another section) that holds frames and other layers; a slice is an export
//! area that isn't drawn.

use crate::helpers::*;
use crate::{CommandCtx, CommandError, CommandOutput, CommandResult, Registry};
use schemars::JsonSchema;
use serde::Deserialize;
use vangogh_doc::Op;
use vangogh_geometry::{Affine, Rect, Size};
use vangogh_schema::{ExportFormat, ExportSetting, Node, NodeId, NodeKind};

/// A new section's fill: a step lighter than the canvas.
/// Room a wrapping section leaves around what it wraps (px): Figma's 10 × Big nudge, at its default.
const WRAP_PADDING: f64 = 100.0;

pub fn register(r: &mut Registry) {
    r.register(
        "section.create",
        "New section",
        "Create a section (Figma's region for organizing frames) on a page or in another section, at (x, y) with size \
         w×h (default 400×400); with `ids`, those layers (on the same page or section) move into it, and without a \
         size it wraps them with `padding` around (default 100 px; Figma's Wrap in new section uses 10 × Big nudge).",
        section_create,
    );
    r.register(
        "slice.create",
        "New slice",
        "Create a slice: an export area that isn't drawn. Exporting it renders everything inside it (PNG 1× by default).",
        slice_create,
    );
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SectionCreate {
    /// The page or section to create it in. Defaults to the first page (or the wrapped layers' parent).
    parent: Option<NodeId>,
    /// Name. Defaults to "Section N".
    name: Option<String>,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    /// Size (default 400×400, or around the wrapped layers).
    w: Option<f64>,
    h: Option<f64>,
    /// Fill as hex (default a step lighter than the canvas); "" for none.
    fill: Option<String>,
    /// Layers to move into it.
    ids: Option<Vec<NodeId>>,
    /// With `ids` and no size: room around them on every side (px, default 100).
    padding: Option<f64>,
}

fn section_create(ctx: &mut CommandCtx, a: SectionCreate) -> CommandResult {
    let wrap = a.ids.unwrap_or_default();
    let padding = a.padding.unwrap_or(WRAP_PADDING);
    if !(padding.is_finite() && padding >= 0.0) {
        return Err(CommandError::invalid("padding must be finite and not negative"));
    }
    let sized = a.w.is_some() || a.h.is_some();
    let (parent, rect) = if wrap.is_empty() || sized {
        let (w, h) = (a.w.unwrap_or(400.0), a.h.unwrap_or(400.0));
        check_finite("x", a.x)?;
        check_finite("y", a.y)?;
        check_size(w, h)?;
        let parent = match (a.parent, wrap.first()) {
            (None, Some(id)) => node(ctx.doc, *id)?.parent,
            (p, _) => p,
        };
        (parent_for(ctx, parent, NodeKind::Section)?, Rect::new(a.x, a.y, w, h))
    } else {
        let ids = top_level(ctx.doc, &wrap)?;
        let parent = node(ctx.doc, ids[0])?.parent.expect("scene nodes have parents");
        if ids.iter().any(|id| ctx.doc.get(*id).and_then(|n| n.parent) != Some(parent)) {
            return Err(CommandError::invalid("the layers to wrap must share a parent"));
        }
        if !node(ctx.doc, parent)?.kind.accepts_child(NodeKind::Section) {
            return Err(CommandError::invalid("sections go on pages or in other sections"));
        }
        let b = ids
            .iter()
            .filter_map(|id| ctx.doc.get(*id).map(parent_space_bounds))
            .reduce(|a, b| a.union(&b))
            .ok_or_else(|| CommandError::invalid("nothing to wrap"))?;
        (parent, b.inflate(padding))
    };
    let id = ctx.ids.next_id();
    let mut n = Node::new(
        id,
        NodeKind::Section,
        Some(parent),
        ctx.doc.index_for_append(parent),
        a.name.unwrap_or_else(|| unique_name(ctx.doc, parent, "Section")),
    );
    n.transform = Affine::translate(rect.x, rect.y);
    n.size = Size::new(rect.w, rect.h);
    n.fills = match a.fill.as_deref() {
        Some("") => vec![],
        Some(hex) => vec![solid(hex)?],
        None => default_fills(NodeKind::Section, false),
    };
    let mut ops = vec![Op::create(n)];
    // Wrapped layers move in, keeping where they are on the canvas and their order.
    let kids: Vec<NodeId> = ctx.doc.children(parent).iter().copied().filter(|c| wrap.contains(c)).collect();
    let idx = vangogh_schema::FractionalIndex::n_between(None, None, kids.len());
    for (c, i) in kids.iter().zip(idx) {
        let t = node(ctx.doc, *c)?.transform;
        ops.push(Op::Move { id: *c, parent: id, index: i });
        ops.push(Op::set(*c, "transform", Affine::translate(-rect.x, -rect.y).mul(&t)));
    }
    Ok(CommandOutput::ops(ops).select(vec![id]))
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SliceCreate {
    /// Parent page, frame, group or section. Defaults to the first page.
    parent: Option<NodeId>,
    /// Name. Defaults to "Slice N".
    name: Option<String>,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    w: f64,
    h: f64,
}

fn slice_create(ctx: &mut CommandCtx, a: SliceCreate) -> CommandResult {
    check_finite("x", a.x)?;
    check_finite("y", a.y)?;
    check_size(a.w, a.h)?;
    let parent = parent_for(ctx, a.parent, NodeKind::Slice)?;
    let id = ctx.ids.next_id();
    let mut n = Node::new(
        id,
        NodeKind::Slice,
        Some(parent),
        ctx.doc.index_for_append(parent),
        a.name.unwrap_or_else(|| unique_name(ctx.doc, parent, "Slice")),
    );
    n.transform = Affine::translate(a.x, a.y);
    n.size = Size::new(a.w, a.h);
    n.exports = Some(vec![ExportSetting { scale: 1.0, format: ExportFormat::Png, suffix: String::new() }]);
    Ok(CommandOutput::layer(ctx.doc, n))
}
