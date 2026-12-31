//! Export bounds: room for strokes past the box, line caps and arrowheads, shadows and blur, and
//! what groups, sections and unclipped frames draw outside their box. The web's SVG export
//! (`exportBounds` in `apps/web/src/editor/export/index.ts`) sizes its files from the same rules,
//! so PNG/PDF and SVG from one Export dialog agree; both run `tests/fixtures/export-bounds.json`
//! (H1.MIRR). `BLESS=1` rebuilds the document and the answers here.

use serde_json::{Value, json};
use vangogh_doc::{Actor, Doc, Op, Transaction};
use vangogh_schema::{Document, FractionalIndex, Node, NodeId, NodeKind};

const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/export-bounds.json");

const SOLID: &str = r#"[{"type":"solid","color":{"r":0,"g":0,"b":0,"a":1},"opacity":1,"visible":true}]"#;

/// One layer per rule (ids `1:n`; their names say what each case is).
fn build() -> Doc {
    let mut d = Doc::new_with_page("Page 1");
    let page = d.pages()[0];
    let keys = FractionalIndex::n_between(None, None, 20);
    let solid: Value = serde_json::from_str(SOLID).unwrap();
    let mut ops = vec![];
    let mut add =
        |n: u32, kind: NodeKind, parent: NodeId, name: &str, (x, y, w, h): (f64, f64, f64, f64), extra: Value| {
            let id = NodeId::new(1, n);
            let base = Node::new(id, kind, Some(parent), keys[n as usize - 1].clone(), name);
            let mut v = serde_json::to_value(base).unwrap();
            v["transform"] = json!({"a": 1.0, "b": 0.0, "c": 0.0, "d": 1.0, "e": x, "f": y});
            v["size"] = json!({"w": w, "h": h});
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            ops.push(Op::create(serde_json::from_value::<Node>(v).unwrap()));
            id
        };
    let stroke =
        |weight: f64, align: &str| json!({"strokes": solid, "strokeWeight": weight, "strokeStyle": {"align": align}});
    let shadow = json!({"type": "dropShadow", "color": {"r": 0, "g": 0, "b": 0, "a": 0.25}, "x": 0, "y": 4, "blur": 4, "spread": 2, "visible": true});
    add(1, NodeKind::Rectangle, page, "Outside stroke 4", (0.0, 0.0, 100.0, 50.0), stroke(4.0, "outside"));
    add(2, NodeKind::Rectangle, page, "Centre stroke 4", (200.0, 0.0, 100.0, 50.0), stroke(4.0, "center"));
    add(3, NodeKind::Rectangle, page, "Inside stroke 4", (400.0, 0.0, 100.0, 50.0), stroke(4.0, "inside"));
    add(4, NodeKind::Rectangle, page, "Drop shadow", (600.0, 0.0, 100.0, 50.0), json!({"effects": [shadow]}));
    add(
        5,
        NodeKind::Ellipse,
        page,
        "Layer blur",
        (800.0, 0.0, 80.0, 80.0),
        json!({"effects": [{"type": "layerBlur", "blur": 10, "visible": true}]}),
    );
    add(
        6,
        NodeKind::Line,
        page,
        "Line with arrowheads",
        (0.0, 200.0, 120.0, 0.0),
        json!({"strokes": solid, "strokeWeight": 2, "line": {"startCap": "arrow", "endCap": "triangleArrow"}}),
    );
    let open = add(
        7,
        NodeKind::Frame,
        page,
        "Unclipped frame",
        (0.0, 400.0, 200.0, 100.0),
        json!({"clipsContent": false, "effects": [shadow]}),
    );
    add(8, NodeKind::Rectangle, open, "Sticks out", (150.0, 50.0, 100.0, 100.0), stroke(2.0, "outside"));
    add(9, NodeKind::Rectangle, open, "Hidden", (-100.0, 0.0, 50.0, 50.0), json!({"visible": false}));
    let clipped =
        add(10, NodeKind::Frame, page, "Clipped frame", (400.0, 400.0, 200.0, 100.0), json!({"clipsContent": true}));
    add(11, NodeKind::Rectangle, clipped, "Clipped away", (150.0, 50.0, 100.0, 100.0), json!({}));
    let group = add(12, NodeKind::Group, page, "Group with a mask", (800.0, 400.0, 1.0, 1.0), json!({}));
    add(13, NodeKind::Rectangle, group, "Mask", (0.0, 0.0, 50.0, 50.0), json!({"mask": "alpha"}));
    add(14, NodeKind::Rectangle, group, "Masked", (0.0, 0.0, 200.0, 200.0), stroke(8.0, "outside"));
    let section = add(15, NodeKind::Section, page, "Section", (0.0, 700.0, 300.0, 200.0), json!({}));
    add(16, NodeKind::Rectangle, section, "Out of the section", (250.0, 150.0, 100.0, 100.0), json!({}));
    d.apply(Transaction::new(ops, Actor::System, "fixture")).unwrap();
    d
}

fn answers(d: &Doc) -> Value {
    let mut out = serde_json::Map::new();
    for (id, n) in &d.document().nodes {
        if matches!(n.kind, NodeKind::Document | NodeKind::Page) {
            continue;
        }
        let b = vangogh_render::export_bounds(d, *id).unwrap();
        out.insert(id.to_string(), json!({"x": b.x, "y": b.y, "w": b.w, "h": b.h}));
    }
    Value::Object(out)
}

#[test]
fn shared_export_bounds_cases() {
    if std::env::var("BLESS").is_ok() {
        let d = build();
        let doc = json!({ "document": d.document(), "bounds": answers(&d) });
        std::fs::write(PATH, serde_json::to_string_pretty(&doc).unwrap() + "\n").unwrap();
    }
    let c: Value = serde_json::from_str(&std::fs::read_to_string(PATH).unwrap()).unwrap();
    let doc: Document = serde_json::from_value(c["document"].clone()).unwrap();
    let d = Doc::from_document(doc).unwrap();
    assert_eq!(answers(&d), c["bounds"]);
    let b = |n: u32| &c["bounds"][NodeId::new(1, n).to_string()];
    // Spot checks of the rules, so a BLESS can't quietly change them.
    assert_eq!(b(1), &json!({"x": -4.0, "y": -4.0, "w": 108.0, "h": 58.0}), "outside stroke");
    assert_eq!(b(3), &json!({"x": 400.0, "y": 0.0, "w": 100.0, "h": 50.0}), "inside stroke");
    assert_eq!(b(4)["x"], json!(586.0), "shadow: |y| 4 + 1.5 × blur 4 + spread 2 + 2 = 14");
    assert_eq!(b(10), &json!({"x": 400.0, "y": 400.0, "w": 200.0, "h": 100.0}), "a clipped frame is its box");
    assert!(b(15)["h"].as_f64().unwrap() > 200.0, "a section takes in what sticks out of it");
}
