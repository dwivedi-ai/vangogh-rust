//! The reference design system (`fixtures/ds`, Brand {vanGogh, Site} × Theme {Light, Dark}) in code:
//! a card bound to its variables, in each mode combination. Every token is named like the token
//! export of the file names it, and its fallback is the variable's value in that combination
//! (the document's resolver, the oracle of `vangogh_tokens::Resolver`). The React CSS of each
//! combination is a golden file:
//!
//! ```sh
//! VANGOGH_UPDATE_GOLDEN=1 cargo test -p vangogh-codegen --test integration reference_ds::
//! ```

use crate::common;

use common::exec;
use serde_json::{Value, json};
use std::collections::HashMap;
use vangogh_codegen::{DocProvider, IrNode, IrPaint, Options, StyleValue, Target, emit_files, lower};
use vangogh_doc::Doc;
use vangogh_schema::{NodeId, VariableValue};

const FILES: [(&str, &str, &str); 6] = [
    ("Primitives", "Value", "primitives.tokens.json"),
    ("Brand", "vanGogh", "brand.vangogh.tokens.json"),
    ("Brand", "Site", "brand.site.tokens.json"),
    ("Theme", "Light", "theme.light.tokens.json"),
    ("Theme", "Dark", "theme.dark.tokens.json"),
    ("Styles", "Value", "styles.tokens.json"),
];

/// Bindings of the card: (layer, path, variable).
const BINDS: &[(&str, &str, &str)] = &[
    ("Card", "fills.0.color", "color/bg/surface"),
    ("Card", "strokes.0.color", "color/border/subtle"),
    ("Card", "cornerRadius", "radius/container"),
    ("Card", "autoLayout.gap", "space/stack/sm"),
    ("Card", "autoLayout.padding.top", "space/inset/md"),
    ("Card", "autoLayout.padding.bottom", "space/inset/md"),
    ("Title", "fills.0.color", "color/text/primary"),
    ("Caption", "fills.0.color", "color/text/secondary"),
];

/// (collection, mode) names → (collection id, mode id).
type Modes = HashMap<(String, String), (NodeId, NodeId)>;

/// A document with the reference DS imported, its variables by name and modes by name.
fn reference_ds() -> (Doc, HashMap<String, NodeId>, Modes) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds/tokens");
    let files: Vec<Value> = FILES
        .iter()
        .map(|(c, m, f)| json!({ "collection": c, "mode": m, "json": std::fs::read_to_string(dir.join(f)).unwrap() }))
        .collect();
    let mut doc = Doc::new_with_page("Page 1");
    exec(&mut doc, "variable.import", json!({ "format": "dtcg", "files": files }));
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
    (doc, vars, modes)
}

fn walk<'a>(n: &'a IrNode, out: &mut Vec<&'a IrNode>) {
    out.push(n);
    n.children.iter().for_each(|c| walk(c, out));
}

#[test]
fn a_card_bound_to_the_reference_ds_in_every_mode_combination() {
    let (mut doc, vars, modes) = reference_ds();
    let page = doc.pages()[0];
    let mut combos = vec![];
    for (k, (brand, theme)) in
        [("vanGogh", "Light"), ("vanGogh", "Dark"), ("Site", "Light"), ("Site", "Dark")].into_iter().enumerate()
    {
        let card = exec(
            &mut doc,
            "frame.create",
            json!({ "parent": page, "name": "Card", "x": k * 400, "y": 0, "w": 320, "h": 120, "fill": "#FFFFFF" }),
        )[0];
        exec(&mut doc, "autoLayout.add", json!({ "ids": [card], "mode": "vertical" }));
        exec(&mut doc, "node.setStroke", json!({ "ids": [card], "color": "#000000", "weight": 1 }));
        exec(&mut doc, "text.create", json!({ "parent": card, "characters": "Plan", "name": "Title" }));
        exec(&mut doc, "text.create", json!({ "parent": card, "characters": "Billed monthly", "name": "Caption" }));
        for (col, m) in [("Brand", brand), ("Theme", theme)] {
            let (c, mode) = modes[&(col.to_string(), m.to_string())];
            exec(&mut doc, "node.setMode", json!({ "ids": [card], "collection": c, "mode": mode }));
        }
        for (layer, path, var) in BINDS {
            let id = doc.find(card, |n| n.name == *layer)[0];
            exec(&mut doc, "variable.bind", json!({ "ids": [id], "path": path, "variable": vars[*var] }));
        }
        combos.push((format!("{}-{}", brand.to_lowercase(), theme.to_lowercase()), card));
    }

    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/reference-ds");
    let update = std::env::var("VANGOGH_UPDATE_GOLDEN").is_ok_and(|v| v == "1");
    for (combo, card) in &combos {
        let ir = lower(doc.document(), *card, &DocProvider).unwrap();
        // Every bound value is a token with the variable's value in this combination.
        let mut nodes = vec![];
        walk(&ir.root, &mut nodes);
        let mut tokens = 0;
        for n in nodes {
            let layer = doc.get(n.source).unwrap();
            let paints = n.style.fills.iter().chain(n.style.stroke.iter().flat_map(|s| &s.paints));
            for p in paints {
                if let IrPaint::Solid { color: StyleValue::Token { name, fallback, .. } } = p {
                    let want = doc.resolve_variable(vars[name.as_str()], layer.id);
                    assert_eq!(Some(VariableValue::Color(*fallback)), want, "{combo}: {name}");
                    tokens += 1;
                }
            }
            if let Some(StyleValue::Token { name, fallback, .. }) = &n.style.corner_radius {
                assert_eq!(Some(VariableValue::Float(*fallback)), doc.resolve_variable(vars[name.as_str()], layer.id));
                tokens += 1;
            }
        }
        assert_eq!(tokens, 5, "{combo}: card fill, stroke, radius, two text colors");
        // Golden: the React CSS module of this combination.
        let css = emit_files(&ir, Target::React, &Options::default())
            .into_iter()
            .find(|f| f.path.ends_with(".css"))
            .unwrap()
            .contents;
        let path = base.join(format!("{combo}.module.css"));
        if update {
            std::fs::create_dir_all(&base).unwrap();
            std::fs::write(&path, &css).unwrap();
        }
        let want = std::fs::read_to_string(&path).expect("golden (VANGOGH_UPDATE_GOLDEN=1)");
        assert_eq!(css, want, "{}: rerun with VANGOGH_UPDATE_GOLDEN=1 and review the diff", path.display());
    }
}
