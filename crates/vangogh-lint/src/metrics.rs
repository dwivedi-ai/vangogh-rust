//! How much of a design comes from the design system: the numbers the Phase 5 exit (and an AI
//! draft's verification record, D32) measure — component share, library share, bound colors and
//! detached instances — computed exactly from the document.

use crate::config::Config;
use crate::ds::Prop;
use crate::index::Ctx;
use crate::rules::detached_from;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use vangogh_doc::Doc;
use vangogh_schema::{NodeId, NodeKind, Paint};

/// Design-system use of the layers under a scope.
///
/// - **Layers**: visible leaf layers below the scope roots (a layer with no visible children; a
///   boolean group counts once, as the shape it draws). Frames that only arrange others don't
///   count, so a screen of instances in layout frames is all components.
/// - **Component layers**: leaf instances and leaves copied from a main component inside an
///   instance (`instanceSource`). Slot content belongs to the instance's user. **Library layers**: those
///   whose outermost instance's main is a library copy (`library` on it or its set), and **text on
///   the system**: a text layer whose look comes entirely from the design system — a text style
///   linked (the library's or the file's own) with no type field set over it (a run may change
///   only emphasis: weight, italics, decoration, a link), and every visible fill bound to a
///   variable or set by a fill style (no run colours). Paragraphs, headings and cells are text
///   layers in text styles, as in Figma.
/// - **Solid paints**: visible solid fills and strokes of visible layers in the scope (roots
///   included), and solid text range colors; not a component set's outline (editor chrome).
///   **Bound** ones are bound to a variable, or set by a
///   fill style; text range colors can't be bound.
/// - **Detached**: frames that are copies of a component's layers (`consistency/detached-instance`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(rename = "DsMetrics")]
pub struct DsMetrics {
    pub layers: usize,
    pub component_layers: usize,
    pub library_layers: usize,
    /// Of the library layers, the text layers on the system (not in an instance).
    pub system_text_layers: usize,
    pub solid_paints: usize,
    pub bound_paints: usize,
    pub detached: usize,
    /// Each unbound solid paint: the layer and the property (`fills.0.color`, …).
    pub unbound_paints: Vec<UnboundPaint>,
    /// The detached copies (frame ids).
    pub detached_layers: Vec<NodeId>,
}

/// A solid paint not bound to the design system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
pub struct UnboundPaint {
    pub node_id: NodeId,
    pub property: String,
}

impl DsMetrics {
    /// Component layers ÷ layers (1 when there are no layers).
    pub fn component_share(&self) -> f64 {
        share(self.component_layers, self.layers)
    }

    /// Library layers ÷ layers (1 when there are no layers).
    pub fn library_share(&self) -> f64 {
        share(self.library_layers, self.layers)
    }

    /// Bound solid paints ÷ solid paints (1 when there are none).
    pub fn bound_color_share(&self) -> f64 {
        share(self.bound_paints, self.solid_paints)
    }
}

fn share(part: usize, whole: usize) -> f64 {
    if whole == 0 { 1.0 } else { part as f64 / whole as f64 }
}

/// [`DsMetrics`] of the subtrees of `scope` (screens, frames, any layer; `None` or the root = every
/// page). Unknown ids are ignored. Linear in the document's size.
pub fn ds_metrics(doc: &Doc, scope: Option<&[NodeId]>) -> DsMetrics {
    let config = Config::default();
    let cx = Ctx::new(doc, scope, &config, &());
    let roots: Vec<usize> = match scope {
        Some(ids) if !ids.contains(&vangogh_schema::ROOT_ID) => {
            let mut r: Vec<usize> = ids.iter().filter_map(|id| cx.index_of(*id)).collect();
            r.sort_unstable();
            r.dedup();
            r
        }
        _ => (0..cx.nodes().len()).filter(|i| cx.node(*i).parent.is_none()).collect(),
    };
    let mut m = DsMetrics::default();
    let mut is_library: std::collections::HashMap<NodeId, bool> = Default::default();
    // A boolean group draws its operands as one shape, with its own paints.
    let mut skip_until = 0;
    for i in 0..cx.nodes().len() {
        let n = cx.node(i);
        if i < skip_until || !n.in_scope || !n.visible || !n.node.kind.is_scene() {
            continue;
        }
        let node = n.node;
        if node.kind == NodeKind::BooleanOp {
            skip_until = n.end;
        }
        // Paints.
        let mut paint = |prop: Prop, p: &Paint| {
            if !matches!(p, Paint::Solid { .. }) || !p.is_drawn() {
                return;
            }
            m.solid_paints += 1;
            if prop.is_bound(node) {
                m.bound_paints += 1;
            } else {
                m.unbound_paints.push(UnboundPaint { node_id: node.id, property: prop.path() });
            }
        };
        node.fills.iter().enumerate().for_each(|(k, p)| paint(Prop::Fill(k), p));
        // A component set's outline (the purple dashed border) is editor chrome, Figma's set
        // outline: never part of a design (user decision, 2026-10-16).
        if node.stroke_weight > 0.0 && node.kind != NodeKind::ComponentSet {
            node.strokes.iter().enumerate().for_each(|(k, p)| paint(Prop::Stroke(k), p));
        }
        for (r, run) in node.text.iter().flat_map(|t| t.runs.iter().enumerate()) {
            for (k, p) in run.style.fills.iter().flatten().enumerate() {
                paint(Prop::RunFill { run: r, paint: k }, p);
            }
        }
        if detached_from(&cx, i).is_some() {
            m.detached += 1;
            m.detached_layers.push(node.id);
        }
        // Leaves below the roots.
        if roots.binary_search(&i).is_ok() || !is_leaf(&cx, i) {
            continue;
        }
        m.layers += 1;
        if !n.in_instance && text_on_system(doc, node) {
            m.library_layers += 1;
            m.system_text_layers += 1;
        }
        // A single-layer instance has no copied descendants or instanceSource of its own.
        if n.is_instance || n.in_instance {
            m.component_layers += 1;
            if let Some(outer) = doc.outer_instance(node.id)
                && *is_library.entry(outer).or_insert_with(|| library_instance(doc, outer))
            {
                m.library_layers += 1;
            }
        }
    }
    m
}

/// A layer with no visible scene children, or a boolean group (drawn as one shape).
fn is_leaf(cx: &Ctx, i: usize) -> bool {
    cx.node(i).node.kind == NodeKind::BooleanOp
        || !cx.children(i).any(|c| cx.node(c).visible && cx.node(c).node.kind.is_scene())
}

/// Whether instance `id`'s main is a library copy.
fn library_instance(doc: &Doc, id: NodeId) -> bool {
    let Some(main) = doc.main_component(id).and_then(|m| doc.get(m)) else { return false };
    main.library.is_some()
        || main.parent.and_then(|p| doc.get(p)).is_some_and(|s| s.kind == NodeKind::ComponentSet && s.library.is_some())
}

/// A text layer whose look comes entirely from the design system (see [`DsMetrics`]).
fn text_on_system(doc: &Doc, node: &vangogh_schema::Node) -> bool {
    let Some(text) = node.text.as_ref() else { return false };
    let styled =
        node.styles.as_ref().and_then(|s| s.text).and_then(|id| doc.get(id)).is_some_and(|s| s.style.is_some());
    // A run may emphasise (weight, italics, decoration, a link); it may not set type or colour.
    let runs_plain = text.runs.iter().all(|r| {
        let s = &r.style;
        s.font_family.is_none()
            && s.font_size.is_none()
            && s.letter_spacing.is_none()
            && s.case.is_none()
            && s.fills.is_none()
    });
    let fills_bound = node
        .fills
        .iter()
        .enumerate()
        .filter(|(_, p)| p.is_drawn())
        .all(|(k, p)| matches!(p, Paint::Solid { .. }) && Prop::Fill(k).is_bound(node));
    styled && runs_plain && fills_bound
}
