//! A large, realistic document for the benchmark and the scale test: `screens` phone screens of
//! 214 layers each (a header and 19 list cards with avatars, texts, a button, a badge, a divider
//! and an icon), sprinkled with the problems the rules look for, about 15 per screen: gray
//! text, an off-scale font size, odd gaps, a fractional position, default names, small buttons,
//! a hidden layer. 47 screens ≈ 10k layers.

use serde_json::json;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_geometry::{Affine, Size};
use vangogh_schema::{Color, Device, Document, FractionalIndex, Node, NodeId, NodeKind, Paint, ScreenMeta, TextData};

struct Gen {
    doc: Document,
    next: u32,
}

fn hex(s: &str) -> Color {
    Color::from_hex(s).unwrap()
}

impl Gen {
    fn add(&mut self, parent: NodeId, k: usize, kind: NodeKind, name: &str, rect: (f64, f64, f64, f64)) -> NodeId {
        let id = NodeId::new(1, self.next);
        self.next += 1;
        // Distinct sibling keys in order: "1", "2", … as base-62 digits, two digits past 61.
        const D: &[u8] = b"123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        let key = if k < D.len() { (D[k] as char).to_string() } else { format!("z{}", D[k - D.len()] as char) };
        let mut n = Node::new(id, kind, Some(parent), FractionalIndex(key), name);
        n.transform = Affine::translate(rect.0, rect.1);
        n.size = Size::new(rect.2, rect.3);
        self.doc.nodes.insert(id, n.into());
        id
    }

    fn node(&mut self, id: NodeId) -> &mut Node {
        std::sync::Arc::make_mut(self.doc.nodes.get_mut(&id).unwrap())
    }

    fn fill(&mut self, id: NodeId, c: &str) {
        self.node(id).fills = vec![Paint::solid(hex(c))];
    }

    fn text(
        &mut self,
        parent: NodeId,
        k: usize,
        chars: &str,
        rect: (f64, f64, f64, f64),
        size: f64,
        c: &str,
    ) -> NodeId {
        let id = self.add(parent, k, NodeKind::Text, chars, rect);
        let n = self.node(id);
        n.text = Some(TextData { characters: chars.into(), font_size: size, ..TextData::default() });
        n.fills = vec![Paint::solid(hex(c))];
        id
    }
}

pub fn document(screens: usize) -> Doc {
    let mut g = Gen { doc: Document::new_with_page("Page 1"), next: 1 };
    let page = NodeId::new(0, 1);
    for s in 0..screens {
        let screen = g.add(page, s, NodeKind::Frame, &format!("Inbox {s}"), (s as f64 * 450.0, 0.0, 390.0, 2200.0));
        g.fill(screen, "#FFFFFF");
        {
            let n = g.node(screen);
            n.clips_content = true;
            n.screen = Some(ScreenMeta { device: Device::Phone, preset_id: None, variant_of: None, route: None });
        }
        let header = g.add(screen, 0, NodeKind::Frame, "Header", (0.0, 0.0, 390.0, 96.0));
        g.fill(header, "#F9FAFB");
        g.text(header, 0, "Inbox", (16.0, 48.0, 80.0, 34.0), 28.0, "#111827");
        let close = g.add(header, 1, NodeKind::Frame, "Close button", (350.0, 52.0, 24.0, 24.0));
        g.text(close, 0, "✕", (4.0, 2.0, 16.0, 20.0), 16.0, "#374151");
        for c in 0..19usize {
            let y = 112.0 + c as f64 * 108.0 + if c == 3 { 1.0 } else { 0.0 };
            let name = if c % 10 == 0 { format!("Frame {c}") } else { format!("Message {c}") };
            let x = if c == 4 { 16.5 } else { 16.0 };
            let card = g.add(screen, c + 1, NodeKind::Frame, &name, (x, y, 358.0, 96.0));
            g.node(card).clips_content = true;
            let bg = g.add(
                card,
                0,
                NodeKind::Rectangle,
                if c == 0 { "Rectangle 1" } else { "Background" },
                (0.0, 0.0, 358.0, 96.0),
            );
            g.fill(bg, if c % 2 == 0 { "#FFFFFF" } else { "#F3F4F6" });
            let avatar = g.add(card, 1, NodeKind::Ellipse, "Avatar", (12.0, 12.0, 40.0, 40.0));
            g.fill(avatar, "#93C5FD");
            g.text(card, 2, "Ada Lovelace", (64.0, 12.0, 120.0, 20.0), 16.0, "#111827");
            let muted = if c % 9 == 0 { "#C0C4CC" } else { "#4B5563" };
            g.text(
                card,
                3,
                "About the analytical engine…",
                (64.0, 36.0, 220.0, 18.0),
                if c == 7 { 15.0 } else { 14.0 },
                muted,
            );
            let h = if c % 6 == 5 { 28.0 } else { 44.0 };
            let btn = g.add(card, 4, NodeKind::Frame, "Reply", (64.0, 46.0, 72.0, h));
            g.fill(btn, "#2563EB");
            g.text(btn, 0, "Reply", (16.0, (h - 18.0) / 2.0, 40.0, 18.0), 14.0, "#FFFFFF");
            let badge = g.add(card, 5, NodeKind::Rectangle, "Unread badge", (330.0, 12.0, 16.0, 16.0));
            g.fill(badge, "#DC2626");
            let divider = g.add(card, 6, NodeKind::Rectangle, "Divider", (0.0, 95.0, 358.0, 1.0));
            g.fill(divider, "#E5E7EB");
            let icon = g.add(card, 7, NodeKind::Frame, "Favorite", (300.0, 56.0, 24.0, 24.0));
            let star = g.add(icon, 0, NodeKind::Star, "Star", (2.0, 2.0, 20.0, 20.0));
            g.fill(star, "#F59E0B");
            let hidden = g.add(card, 8, NodeKind::Rectangle, "Old highlight", (0.0, 0.0, 4.0, 96.0));
            g.fill(hidden, "#2563EB");
            g.node(hidden).visible = c != 10;
        }
    }
    Doc::from_document(g.doc).unwrap()
}

/// `doc` with a design system: color variables with most matching fills bound (every tenth
/// layer is not: a file mid-way through adopting variables), and semantics on the reply buttons.
pub fn with_system(mut doc: Doc) -> Doc {
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(900, &doc);
    let mut run = |doc: &mut Doc, name: &str, args: serde_json::Value| {
        reg.exec(doc, &mut ids, Actor::System, name, args)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .1
            .unwrap_or_default()
    };
    let col = run(&mut doc, "variable.createCollection", json!({ "name": "Theme", "modes": ["Light"] }))[0];
    let tokens = [("color/action", "#2563EB"), ("color/text", "#111827"), ("color/muted", "#4B5563")];
    for (name, c) in tokens {
        let var =
            run(&mut doc, "variable.create", json!({ "collection": col, "name": name, "type": "color", "value": c }))
                [0];
        let bound: Vec<NodeId> = doc
            .document()
            .nodes
            .values()
            .filter(
                |n| matches!(n.fills.first(), Some(Paint::Solid { color, .. }) if color.to_hex() == hex(c).to_hex()),
            )
            .filter(|n| n.id.counter % 10 != 0)
            .map(|n| n.id)
            .collect();
        run(&mut doc, "variable.bind", json!({ "ids": bound, "path": "fills.0.color", "variable": var }));
    }
    let replies: Vec<NodeId> = doc
        .document()
        .nodes
        .values()
        .filter(|n| n.kind == NodeKind::Frame && n.name == "Reply")
        .map(|n| n.id)
        .collect();
    run(&mut doc, "node.setProperties", json!({ "ids": replies, "properties": { "semantics": { "role": "button" } } }));
    doc
}

/// `doc` (from [`with_system`]) with a Dark mode in its Theme collection and every card
/// choosing Light or Dark: hundreds of layers with mode choices, two
/// distinct contexts (what a file of cards previewed in both themes looks like).
#[allow(dead_code)]
pub fn with_mode_choices(mut doc: Doc) -> Doc {
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(901, &doc);
    let mut run = |doc: &mut Doc, name: &str, args: serde_json::Value| {
        reg.exec(doc, &mut ids, Actor::System, name, args)
            .unwrap_or_else(|e| panic!("{name}: {e}"))
            .1
            .unwrap_or_default()
    };
    let col = doc.document().nodes.values().find(|n| n.name == "Theme" && n.variable_collection.is_some()).unwrap().id;
    run(&mut doc, "variable.addMode", json!({ "collection": col, "name": "Dark" }));
    let modes: Vec<_> =
        doc.get(col).unwrap().variable_collection.as_ref().unwrap().modes.iter().map(|m| m.mode_id).collect();
    let cards: Vec<NodeId> = doc
        .document()
        .nodes
        .values()
        .filter(|n| n.kind == NodeKind::Frame && (n.name.starts_with("Message ") || n.name.starts_with("Frame ")))
        .map(|n| n.id)
        .collect();
    assert!(cards.len() >= 400, "{}", cards.len());
    for (k, card) in cards.iter().enumerate() {
        run(&mut doc, "node.setMode", json!({ "ids": [card], "collection": col, "mode": modes[k % 2] }));
    }
    doc
}
