//! The reference design system (`fixtures/ds`: Brand {vanGogh, Site} × Theme {Light, Dark}) in a
//! document, with a screen per mode combination whose layers use the system's values by hand.
//! The lint finds each raw value as the variable(s) it is in that combination — exactly, scopes
//! and modes included — and binding them makes the screen fully bound (the Phase 5 exit
//! measure). The findings are kept as a golden file:
//!
//! ```sh
//! VANGOGH_UPDATE_GOLDEN=1 cargo test -p vangogh-lint --test integration reference_ds::
//! ```

use crate::common;

use common::exec;
use serde_json::{Value, json};
use std::collections::HashMap;
use vangogh_doc::Doc;
use vangogh_lint::{Config, Finding, ds_metrics, lint};
use vangogh_schema::{NodeId, NodeKind, Paint, VariableValue};

const FILES: [(&str, &str, &str); 6] = [
    ("Primitives", "Value", "primitives.tokens.json"),
    ("Brand", "vanGogh", "brand.vangogh.tokens.json"),
    ("Brand", "Site", "brand.site.tokens.json"),
    ("Theme", "Light", "theme.light.tokens.json"),
    ("Theme", "Dark", "theme.dark.tokens.json"),
    ("Styles", "Value", "styles.tokens.json"),
];

/// A document with the reference DS imported (`variable.import`, as the server does).
pub fn reference_ds() -> Doc {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds/tokens");
    let files: Vec<Value> = FILES
        .iter()
        .map(|(c, m, f)| json!({ "collection": c, "mode": m, "json": std::fs::read_to_string(dir.join(f)).unwrap() }))
        .collect();
    let mut doc = Doc::new_with_page("Page 1");
    exec(&mut doc, "variable.import", json!({ "format": "dtcg", "files": files }));
    doc
}

/// (collection, mode) names → (collection id, mode id).
type Modes = HashMap<(String, String), (NodeId, NodeId)>;

/// Variables by name, and collections' modes by name.
fn names(doc: &Doc) -> (HashMap<String, NodeId>, Modes) {
    let (mut vars, mut modes) = (HashMap::new(), HashMap::new());
    for c in doc.children(doc.definitions().unwrap()) {
        let n = doc.get(*c).unwrap();
        let Some(col) = n.variable_collection.as_deref() else { continue };
        for m in &col.modes {
            modes.insert((n.name.clone(), m.name.clone()), (*c, m.mode_id));
        }
        for v in doc.children(*c) {
            vars.insert(doc.get(*v).unwrap().name.clone(), *v);
        }
    }
    (vars, modes)
}

/// Raw layers: (layer name, kind, property, the variable whose value it takes).
const RAW: &[(&str, NodeKind, &str, &str)] = &[
    ("Screen", NodeKind::Frame, "fills.0.color", "color/bg/canvas"),
    ("Card", NodeKind::Frame, "fills.0.color", "color/bg/surface"),
    ("Card", NodeKind::Frame, "strokes.0.color", "color/border/subtle"),
    ("Card", NodeKind::Frame, "cornerRadius", "radius/container"),
    ("Card", NodeKind::Frame, "autoLayout.gap", "space/stack/sm"),
    ("Title", NodeKind::Text, "fills.0.color", "color/text/primary"),
    ("Caption", NodeKind::Text, "fills.0.color", "color/text/secondary"),
    ("Accent", NodeKind::Rectangle, "fills.0.color", "color/bg/accent"),
    ("Icon", NodeKind::Rectangle, "fills.0.color", "color/icon/secondary"),
];

/// A screen per Brand × Theme; its layers take the system's values raw (and one is bound).
fn screens(doc: &mut Doc) -> Vec<(String, NodeId)> {
    let (vars, modes) = names(doc);
    let page = doc.pages()[0];
    let mut out = vec![];
    for (k, (brand, theme)) in
        [("vanGogh", "Light"), ("vanGogh", "Dark"), ("Site", "Light"), ("Site", "Dark")].into_iter().enumerate()
    {
        let screen = exec(
            doc,
            "frame.create",
            json!({ "parent": page, "name": "Screen", "x": k * 500, "y": 0, "w": 390, "h": 844 }),
        )[0];
        for (col, m) in [("Brand", brand), ("Theme", theme)] {
            let (c, mode) = modes[&(col.to_string(), m.to_string())];
            exec(doc, "node.setMode", json!({ "ids": [screen], "collection": c, "mode": mode }));
        }
        let card = exec(
            doc,
            "frame.create",
            json!({ "parent": screen, "name": "Card", "x": 16, "y": 16, "w": 358, "h": 200 }),
        )[0];
        exec(doc, "autoLayout.add", json!({ "ids": [card], "mode": "vertical" }));
        exec(doc, "text.create", json!({ "parent": card, "characters": "Title", "name": "Title" }));
        exec(doc, "text.create", json!({ "parent": card, "characters": "Caption", "name": "Caption" }));
        exec(
            doc,
            "shape.createRectangle",
            json!({ "parent": screen, "name": "Accent", "x": 16, "y": 300, "w": 120, "h": 40 }),
        );
        exec(
            doc,
            "shape.createRectangle",
            json!({ "parent": screen, "name": "Icon", "x": 16, "y": 360, "w": 20, "h": 20 }),
        );
        let bound = exec(
            doc,
            "shape.createRectangle",
            json!({ "parent": screen, "name": "Bound", "x": 16, "y": 400, "w": 120, "h": 40 }),
        )[0];
        exec(
            doc,
            "variable.bind",
            json!({ "ids": [bound], "path": "fills.0.color", "variable": vars["color/bg/accent"] }),
        );
        for (layer, kind, path, var) in RAW {
            let id = if *layer == "Screen" { screen } else { doc.find(screen, |n| n.name == *layer)[0] };
            assert_eq!(doc.get(id).unwrap().kind, *kind);
            let value = match doc.resolve_variable(vars[*var], id) {
                Some(VariableValue::Color(c)) => serde_json::to_value(Paint::solid(c)).unwrap(),
                Some(VariableValue::Float(x)) => json!(x),
                other => panic!("{var}: {other:?}"),
            };
            let props = match *path {
                "fills.0.color" => json!({ "fills": [value] }),
                "strokes.0.color" => json!({ "strokes": [value], "strokeWeight": 1 }),
                "autoLayout.gap" => {
                    exec(doc, "autoLayout.set", json!({ "ids": [id], "gap": value }));
                    continue;
                }
                p => json!({ p: value }),
            };
            exec(doc, "node.setProperties", json!({ "ids": [id], "properties": props }));
        }
        out.push((format!("{brand} × {theme}"), screen));
    }
    out
}

fn summary(doc: &Doc, combos: &[(String, NodeId)], findings: &[Finding]) -> Value {
    let combo = |f: &Finding| combos.iter().find(|(_, s)| Some(*s) == f.screen_id).unwrap().0.clone();
    let rows: Vec<Value> = findings
        .iter()
        .filter(|f| f.rule.starts_with("consistency/unbound"))
        .map(|f| {
            json!({
                "combo": combo(f),
                "layer": doc.get(f.node_id).unwrap().name,
                "property": f.data["property"],
                "variables": f.data["variables"],
                "fix": f.fix.as_ref().map(|x| x.command.clone()),
            })
        })
        .collect();
    Value::Array(rows)
}

#[test]
fn raw_values_are_found_as_the_variables_they_are_in_each_mode() {
    let mut doc = reference_ds();
    let combos = screens(&mut doc);
    let (vars, _) = names(&doc);
    let findings = lint(&doc, None, &Config::default(), &());
    common::assert_fixes_valid(&doc, &findings);

    // Every raw value is reported as (among) the variable it was taken from, in every combination.
    for (combo, screen) in &combos {
        for (layer, _, path, var) in RAW {
            let id = if *layer == "Screen" { *screen } else { doc.find(*screen, |n| n.name == *layer)[0] };
            let f = findings
                .iter()
                .find(|f| f.node_id == id && f.data["property"] == *path)
                .unwrap_or_else(|| panic!("{combo}: {layer} {path} not reported"));
            let listed: Vec<&str> =
                f.data["variables"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
            assert!(listed.contains(var), "{combo}: {layer} {path} lists {listed:?}, not {var}");
        }
    }
    // Golden: which variables share a value where, and which findings can be fixed by binding.
    let got = summary(&doc, &combos, &findings);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/reference_ds.json");
    if std::env::var("VANGOGH_UPDATE_GOLDEN").is_ok_and(|v| v == "1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap();
    }
    let want: Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("golden (VANGOGH_UPDATE_GOLDEN=1)")).unwrap();
    assert_eq!(got, want, "golden mismatch: rerun with VANGOGH_UPDATE_GOLDEN=1 and review the diff");

    // The measure: before, one solid paint per screen bound (Bound) of seven; binding each raw
    // color to its variable makes every screen 100 % bound.
    let scope: Vec<NodeId> = combos.iter().map(|c| c.1).collect();
    let before = ds_metrics(&doc, Some(&scope));
    assert_eq!((before.bound_paints, before.solid_paints), (4, 4 * 8));
    for (_, screen) in &combos {
        for (layer, _, path, var) in RAW.iter().filter(|r| r.2.ends_with(".color")) {
            let id = if *layer == "Screen" { *screen } else { doc.find(*screen, |n| n.name == *layer)[0] };
            exec(&mut doc, "variable.bind", json!({ "ids": [id], "path": path, "variable": vars[*var] }));
        }
    }
    let after = ds_metrics(&doc, Some(&scope));
    assert_eq!((after.bound_paints, after.solid_paints, after.bound_color_share()), (32, 32, 1.0));
    assert!(lint(&doc, None, &Config::default(), &()).iter().all(|f| f.rule != "consistency/unbound-color"));
}

/// Every text pair of `fixtures/ds/contrast-pairs.json`, built as bound layers on each of its
/// `backdrops` (a wash shows what it is placed on: the editorial Callout title sits on the page,
/// a banner on a card, a menu row in a dialog) in every Brand × Theme: the lint, compositing
/// what is really under each text, finds no contrast problem. Two independent checks of the
/// same promise (the token test composites the values itself).
#[test]
fn every_text_pair_passes_lint_on_every_backdrop() {
    let mut doc = reference_ds();
    let (vars, modes) = names(&doc);
    let spec: Value = serde_json::from_str(
        &std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds/contrast-pairs.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let backdrops: Vec<&String> = spec["backdrops"].as_object().unwrap().keys().collect();
    let pairs: Vec<(&str, &str)> = spec["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["kind"] == "text")
        .map(|p| (p["fg"].as_str().unwrap(), p["bg"].as_str().unwrap()))
        .collect();
    let page = doc.pages()[0];
    let bound = |doc: &mut Doc, id: NodeId, var: &str| {
        exec(
            doc,
            "node.setProperties",
            json!({ "ids": [id], "properties": { "fills": [Paint::solid(vangogh_schema::Color::BLACK)] } }),
        );
        exec(doc, "variable.bind", json!({ "ids": [id], "path": "fills.0.color", "variable": vars[var] }));
    };
    let mut texts = 0;
    for (k, (brand, theme)) in
        [("vanGogh", "Light"), ("vanGogh", "Dark"), ("Site", "Light"), ("Site", "Dark")].into_iter().enumerate()
    {
        for (j, backdrop) in backdrops.iter().enumerate() {
            let h = pairs.len() as f64 * 40.0;
            let (x, y) = (k as f64 * 400.0, j as f64 * (h + 100.0));
            let screen = exec(
                &mut doc,
                "frame.create",
                json!({ "parent": page, "name": format!("{brand} {theme} on {backdrop}"), "x": x, "y": y, "w": 360, "h": h }),
            )[0];
            for (col, m) in [("Brand", brand), ("Theme", theme)] {
                let (c, mode) = modes[&(col.to_string(), m.to_string())];
                exec(&mut doc, "node.setMode", json!({ "ids": [screen], "collection": c, "mode": mode }));
            }
            bound(&mut doc, screen, backdrop);
            for (i, (fg, bg)) in pairs.iter().enumerate() {
                // An opaque background hides the backdrop: one placement is enough.
                let opaque =
                    matches!(doc.resolve_variable(vars[*bg], screen), Some(VariableValue::Color(c)) if c.a >= 1.0);
                if opaque && j > 0 {
                    continue;
                }
                let wash = exec(
                    &mut doc,
                    "frame.create",
                    json!({ "parent": screen, "name": bg, "x": 0, "y": i as f64 * 40.0, "w": 360, "h": 40 }),
                )[0];
                bound(&mut doc, wash, bg);
                let t = exec(
                    &mut doc,
                    "text.create",
                    json!({ "parent": wash, "characters": format!("{fg} on {bg}"), "x": 8, "y": 8 }),
                )[0];
                bound(&mut doc, t, fg);
                texts += 1;
            }
        }
    }
    assert!(texts > 4 * pairs.len(), "{texts}: washes are placed on more than one backdrop");
    let problems: Vec<String> = lint(&doc, None, &Config::default(), &())
        .into_iter()
        .filter(|f| f.rule == "contrast/text")
        .map(|f| {
            let screen = doc.get(f.screen_id.unwrap()).unwrap().name.clone();
            format!("{screen}: {}", f.message)
        })
        .collect();
    assert!(problems.is_empty(), "{} contrast findings:\n{}", problems.len(), problems.join("\n"));
}
