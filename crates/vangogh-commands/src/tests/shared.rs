//! Rules the web mirrors run the same cases as Rust here (H1 D12, H1.MIRR).
//!
//! Scaling a layer's own properties (`node.scale`): the web's `scaledProps`
//! (`apps/web/src/editor/doc/scale.ts`, the live preview) runs the same cases
//! (`tests/fixtures/scale.json`; H1 D12). `BLESS=1` rewrites the nodes, in full, and the
//! expected results.

use serde_json::{Value, json};
use vangogh_schema::Node;

#[test]
fn scale_shared_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/scale.json");
    let mut cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bless = std::env::var("BLESS").is_ok();
    for c in &mut cases {
        let node: Node = serde_json::from_value(c["node"].clone()).unwrap();
        node.validate().unwrap_or_else(|e| panic!("{}: {e}", c["name"]));
        let got = json!(crate::scale::scaled_props(&node, c["k"].as_f64().unwrap()));
        if bless {
            c["node"] = json!(node);
            c["expect"] = got;
        } else {
            assert_eq!(got, c["expect"], "{}", c["name"]);
        }
    }
    if bless {
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
    }
}

/// A new text layer's name from its text: the web's `textLayerName` (`doc/textEdits.ts`, named
/// while typing) runs `tests/fixtures/text-layer-name.json` too.
#[test]
fn text_layer_name_shared_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/text-layer-name.json");
    let cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    assert!(cases.len() >= 6);
    for c in &cases {
        assert_eq!(
            crate::create::text_layer_name(c["characters"].as_str().unwrap()),
            c["expect"].as_str().unwrap(),
            "{}",
            c["name"]
        );
    }
}

/// Where `node.scale` puts each layer (position and size, page-space origin): the web's live
/// preview (`scaleOverrides`, `doc/scale.ts`) runs `tests/fixtures/scale-placement.json` on the
/// same document, stored here when blessed. Text is left out: Rust re-measures it.
#[test]
fn scale_placement_shared_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/scale-placement.json");
    let mut cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bless = std::env::var("BLESS").is_ok();
    for c in &mut cases {
        let mut t = super::T::new();
        let page = t.page().to_string();
        let roots = t.run("markup.apply", json!({ "parent": page, "markup": c["markup"] }));
        let document = json!(t.doc.document());
        let ids: Vec<String> = roots.iter().map(|id| id.to_string()).collect();
        t.run("node.scale", json!({ "ids": ids, "factor": c["factor"], "origin": c["origin"] }));
        let mut expect = serde_json::Map::new();
        let mut stack = roots.clone();
        while let Some(id) = stack.pop() {
            let n = t.doc.get(id).unwrap();
            if n.kind != vangogh_schema::NodeKind::Text {
                expect.insert(n.name.clone(), json!([n.transform.e, n.transform.f, n.size.w, n.size.h]));
            }
            stack.extend(t.doc.children(id).iter().copied());
        }
        if bless {
            c["roots"] = json!(ids);
            c["document"] = document;
            c["expect"] = Value::Object(expect);
        } else {
            assert_eq!(json!(ids), c["roots"], "{}: ids", c["name"]);
            assert_eq!(document, c["document"], "{}: document", c["name"]);
            assert_eq!(Value::Object(expect), c["expect"], "{}", c["name"]);
        }
    }
    if bless {
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
    }
}

/// Where resizing a layer puts what it holds (a group scales its layers, a frame's layers follow
/// their constraints): the web's live preview (`constraintOverrides`, `doc/layout.ts`) runs
/// `tests/fixtures/resize-placement.json` on the same document, stored here when blessed.
#[test]
fn resize_placement_shared_fixtures() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/resize-placement.json");
    let mut cases: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let bless = std::env::var("BLESS").is_ok();
    for c in &mut cases {
        let mut t = super::T::new();
        let page = t.page().to_string();
        t.run("markup.apply", json!({ "parent": page, "markup": c["markup"] }));
        let target = t.doc.document().nodes.values().find(|n| n.name == c["target"].as_str().unwrap()).unwrap().id;
        let document = json!(t.doc.document());
        t.run("node.resize", json!({ "ids": [target.to_string()], "w": c["w"], "h": c["h"] }));
        let mut expect = serde_json::Map::new();
        let mut stack = t.doc.children(target).to_vec();
        while let Some(id) = stack.pop() {
            let n = t.doc.get(id).unwrap();
            expect.insert(n.name.clone(), json!([n.transform.e, n.transform.f, n.size.w, n.size.h]));
            stack.extend(t.doc.children(id).iter().copied());
        }
        if bless {
            c["document"] = document;
            c["expect"] = Value::Object(expect);
        } else {
            assert_eq!(document, c["document"], "{}: document", c["name"]);
            assert_eq!(Value::Object(expect), c["expect"], "{}", c["name"]);
        }
    }
    if bless {
        std::fs::write(path, serde_json::to_string_pretty(&cases).unwrap() + "\n").unwrap();
    }
}
