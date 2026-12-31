//! Box trees → a vanGogh [`Document`]: one page, one screen per route × breakpoint (device variants
//! of the route's first screen), every layer placed relative to its parent.

use crate::build::{BKind, BNode};
use std::sync::Arc;
use vangogh_doc::Doc;
use vangogh_geometry::{Affine, Rect, Size};
use vangogh_schema::{Device, Document, FractionalIndex, Node, NodeId, NodeKind, ScreenMeta};

/// Session number of captured layers (ids `"7:<n>"`).
pub const SESSION: u32 = 7;

pub struct Emitter {
    pub doc: Document,
    page: NodeId,
    next: u32,
    screens: usize,
    /// Every emitted layer: (id, its box in its capture's page coordinates = relative to its
    /// screen).
    pub placed: Vec<(NodeId, Rect, BKind)>,
}

/// A screen to place on the page.
pub struct ScreenSpec<'a> {
    pub name: String,
    pub tree: &'a BNode,
    pub at: (f64, f64),
    pub device: Device,
    pub variant_of: Option<NodeId>,
}

pub fn device_for(width: f64) -> Device {
    if width >= 1024.0 {
        Device::Desktop
    } else if width >= 600.0 {
        Device::Tablet
    } else {
        Device::Phone
    }
}

impl Emitter {
    pub fn new(page_name: &str) -> Emitter {
        let mut doc = Document::new_with_page(page_name);
        doc.derived = None;
        Emitter { doc, page: NodeId::new(0, 1), next: 1, screens: 0, placed: vec![] }
    }

    fn id(&mut self) -> NodeId {
        let id = NodeId::new(SESSION, self.next);
        self.next += 1;
        id
    }

    /// Add a screen; returns its id.
    pub fn screen(&mut self, s: ScreenSpec) -> NodeId {
        let index =
            FractionalIndex::n_between(None, None, self.screens + 1).pop().unwrap_or_else(FractionalIndex::first);
        // Screens are appended: keep indexes increasing.
        let index = match self.last_screen_index() {
            Some(last) => FractionalIndex::after(&last),
            None => index,
        };
        self.screens += 1;
        let id = self.emit(s.tree, self.page, (s.tree.rect.x - s.at.0, s.tree.rect.y - s.at.1), index);
        let mut n = (*self.doc.nodes.get(&id).unwrap().clone()).clone();
        n.name = s.name;
        let preset_id = vangogh_schema::preset_for_width(s.device, n.size.w).map(|p| p.id.to_string());
        n.screen = Some(ScreenMeta { device: s.device, preset_id, variant_of: s.variant_of, route: None });
        self.doc.nodes.insert(id, Arc::new(n));
        id
    }

    fn last_screen_index(&self) -> Option<FractionalIndex> {
        self.doc
            .nodes
            .values()
            .filter(|n| n.parent == Some(self.page))
            .map(|n| n.index.clone())
            .max_by(|a, b| a.0.cmp(&b.0))
    }

    /// Emit `b` under `parent`, whose origin is `origin` in the capture's page coordinates.
    fn emit(&mut self, b: &BNode, parent: NodeId, origin: (f64, f64), index: FractionalIndex) -> NodeId {
        let id = self.id();
        let kind = match b.kind {
            BKind::Frame => NodeKind::Frame,
            BKind::Rect => NodeKind::Rectangle,
            BKind::Text => NodeKind::Text,
        };
        let mut n = Node::new(id, kind, Some(parent), index, b.name.clone());
        n.transform = Affine::translate(b.rect.x - origin.0, b.rect.y - origin.1);
        n.size = Size::new(b.rect.w.max(0.0), b.rect.h.max(0.0));
        n.fills = b.fills.clone();
        n.strokes = b.strokes.clone();
        n.stroke_weight = if b.strokes.is_empty() { 0.0 } else { b.stroke_weight };
        n.stroke_style = if b.strokes.is_empty() { None } else { b.stroke_style.clone() };
        if kind != NodeKind::Text {
            n.corner_radius = b.radius;
        }
        n.effects = (!b.effects.is_empty()).then(|| b.effects.clone());
        n.opacity = b.opacity;
        n.blend_mode = b.blend;
        if kind == NodeKind::Frame {
            n.clips_content = b.clips;
            n.auto_layout = b.auto_layout.clone();
        }
        n.layout = b.item;
        if let Some(t) = &b.text {
            n.text = Some(t.clone());
        }
        self.placed.push((id, b.flow.unwrap_or(b.rect), b.kind));
        self.doc.nodes.insert(id, Arc::new(n));
        let idx = FractionalIndex::n_between(None, None, b.children.len());
        for (c, i) in b.children.iter().zip(idx) {
            self.emit(c, id, (b.rect.x, b.rect.y), i);
        }
        id
    }

    /// The finished document, validated, with derived geometry (text sizes, auto layout)
    /// computed by vanGogh's own engine.
    pub fn finish(self) -> anyhow::Result<Doc> {
        let mut doc = Doc::from_document(self.doc).map_err(|e| anyhow::anyhow!("invalid document: {}", e.message))?;
        doc.normalize().map_err(|e| anyhow::anyhow!("layout failed: {}", e.message))?;
        Ok(doc)
    }
}

/// Every node under `root` (inclusive), depth first.
pub fn subtree(doc: &Doc, root: NodeId) -> Vec<NodeId> {
    let mut out = vec![root];
    let mut i = 0;
    while i < out.len() {
        out.extend_from_slice(doc.children(out[i]));
        i += 1;
    }
    out
}
