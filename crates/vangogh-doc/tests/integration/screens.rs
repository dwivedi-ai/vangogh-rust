//! Which frames are screens (top-level frames): on a page or directly in a section, not inside a
//! frame or a group. The web's `DocMirror.isScreen` / `screens(page)` run the same document
//! (`tests/fixtures/screens.json`, H1.MIRR). `BLESS=1` rebuilds the document and the answer here.

use serde_json::{Value, json};
use vangogh_doc::Doc;
use vangogh_geometry::{Affine, Size};
use vangogh_schema::{Document, FractionalIndex, Node, NodeId, NodeKind};

const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/screens.json");

/// A page with: a section holding a frame and a nested section with a frame; a frame on the page
/// with a frame inside; a group holding a frame.
fn build() -> Doc {
    let mut d = Doc::new_with_page("Page 1");
    let page = d.pages()[0];
    let mut ops = vec![];
    let keys = FractionalIndex::n_between(None, None, 8);
    let mut add = |id: u32, kind: NodeKind, parent: NodeId, name: &str, x: f64| {
        let mut n = Node::new(NodeId::new(1, id), kind, Some(parent), keys[id as usize - 1].clone(), name);
        n.transform = Affine::translate(x, 0.0);
        n.size = Size::new(100.0, 100.0);
        ops.push(vangogh_doc::Op::create(n));
        NodeId::new(1, id)
    };
    let section = add(1, NodeKind::Section, page, "Onboarding", 0.0);
    add(2, NodeKind::Frame, section, "Welcome", 10.0);
    let inner = add(3, NodeKind::Section, section, "Sign-up", 20.0);
    add(4, NodeKind::Frame, inner, "Email", 5.0);
    let settings = add(5, NodeKind::Frame, page, "Settings", 500.0);
    add(6, NodeKind::Frame, settings, "Card", 5.0);
    let group = add(7, NodeKind::Group, page, "Group", 800.0);
    add(8, NodeKind::Frame, group, "Grouped", 0.0);
    d.apply(vangogh_doc::Transaction::new(ops, vangogh_doc::Actor::System, "fixture")).unwrap();
    d
}

#[test]
fn shared_screen_cases() {
    if std::env::var("BLESS").is_ok() {
        let d = build();
        let mut screens: Vec<String> =
            d.document().nodes.keys().filter(|id| d.is_screen(**id)).map(|id| id.to_string()).collect();
        screens.sort();
        std::fs::write(
            PATH,
            serde_json::to_string_pretty(&json!({ "document": d.document(), "screens": screens })).unwrap() + "\n",
        )
        .unwrap();
    }
    let c: Value = serde_json::from_str(&std::fs::read_to_string(PATH).unwrap()).unwrap();
    let doc: Document = serde_json::from_value(c["document"].clone()).unwrap();
    let d = Doc::from_document(doc).unwrap();
    let mut screens: Vec<String> =
        d.document().nodes.keys().filter(|id| d.is_screen(**id)).map(|id| id.to_string()).collect();
    screens.sort();
    assert_eq!(json!(screens), c["screens"]);
    // Welcome and Email (in sections) and Settings; not Card (in a frame) or Grouped (in a group).
    assert_eq!(screens, ["1:2", "1:4", "1:5"]);
}
