//! The reference design system (`fixtures/ds/tokens`, 5.B3; four collections, Brand {vanGogh, Site}
//! × Theme {Light, Dark}) imports into a vanGogh document through `variable.import` — one
//! transaction, undoable — and every variable resolves, in every Brand × Theme combination, to
//! exactly what `vangogh_tokens::Resolver` gives for the token files. Layers bound to the Theme
//! colours in four frames (one per combination) hold those values, and layers using the text and
//! effect styles made from the typography and shadow tokens hold each combination's values.

use serde_json::json;
use std::collections::HashMap;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, History, IdGen};
use vangogh_schema::{NodeId, NodeKind, VariableValue};
use vangogh_tokens as tk;

const FILES: [(&str, &str, &str); 6] = [
    ("Primitives", "Value", "primitives.tokens.json"),
    ("Brand", "vanGogh", "brand.vangogh.tokens.json"),
    ("Brand", "Site", "brand.site.tokens.json"),
    ("Theme", "Light", "theme.light.tokens.json"),
    ("Theme", "Dark", "theme.dark.tokens.json"),
    ("Styles", "Value", "styles.tokens.json"),
];

fn read(f: &str) -> String {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds/tokens").join(f);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

#[test]
fn reference_ds_imports_and_resolves_like_the_token_files() {
    let texts: Vec<String> = FILES.iter().map(|(_, _, f)| read(f)).collect();
    let files: Vec<tk::DtcgFile> = FILES
        .iter()
        .zip(&texts)
        .map(|(&(collection, mode, _), json)| tk::DtcgFile { collection, mode, json })
        .collect();
    let set = tk::from_dtcg_files(&files).unwrap_or_else(|e| panic!("{}", tk::join_errors(&e)));

    let reg = Registry::standard();
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    let mut history = History::new(100);
    let start = doc.document().clone();
    let args = json!({"format": "dtcg", "files": FILES.iter().zip(&texts).map(|(&(c, m, _), j)| json!({"collection": c, "mode": m, "json": j})).collect::<Vec<_>>()});
    let (applied, select) = reg.exec(&mut doc, &mut ids, Actor::System, "variable.import", args).unwrap();
    history.record(&applied);
    doc.check_invariants().unwrap();

    // Primitives, Brand and Theme become collections; Styles holds only composites (styles, 5.3).
    let cols: Vec<(String, Vec<String>)> = select
        .unwrap()
        .iter()
        .map(|c| {
            let n = doc.get(*c).unwrap();
            (n.name.clone(), n.variable_collection.as_ref().unwrap().modes.iter().map(|m| m.name.clone()).collect())
        })
        .collect();
    assert_eq!(
        cols,
        [
            ("Primitives".to_string(), vec!["Value".to_string()]),
            ("Brand".into(), vec!["vanGogh".into(), "Site".into()]),
            ("Theme".into(), vec!["Light".into(), "Dark".into()]),
        ]
    );

    // vanGogh's variable for each token, by collection and name.
    let mut by_name: HashMap<(String, String), NodeId> = HashMap::new();
    let mut col_by_name: HashMap<String, NodeId> = HashMap::new();
    for c in doc.children(doc.definitions().unwrap()) {
        let cn = doc.get(*c).unwrap().name.clone();
        col_by_name.insert(cn.clone(), *c);
        for v in doc.children(*c) {
            by_name.insert((cn.clone(), doc.get(*v).unwrap().name.clone()), *v);
        }
    }
    let mode = |doc: &Doc, col: &str, name: &str| {
        let c = col_by_name[col];
        doc.get(c).unwrap().variable_collection.as_ref().unwrap().modes.iter().find(|m| m.name == name).unwrap().mode_id
    };

    // A frame per Brand × Theme; in it, a rectangle bound to each Theme colour.
    let page = doc.pages()[0];
    let theme_colors: Vec<(String, NodeId)> = by_name
        .iter()
        .filter(|((c, _), v)| {
            c == "Theme"
                && doc.get(**v).unwrap().variable.as_ref().unwrap().resolved_type == vangogh_schema::VariableType::Color
        })
        .map(|((_, n), v)| (n.clone(), *v))
        .collect();
    assert!(theme_colors.len() >= 40, "{} Theme colours", theme_colors.len());
    let resolver = set.resolver();
    let mut checked = 0;
    // Styles from the composite tokens, by name.
    let styles: Vec<(NodeId, String)> = doc
        .children(doc.definitions().unwrap())
        .iter()
        .filter_map(|id| doc.get(*id).filter(|n| n.kind == NodeKind::Style).map(|n| (*id, n.name.clone())))
        .collect();
    let composites = set.variables().filter(|(_, v)| matches!(v.kind, tk::Kind::Shadow | tk::Kind::Typography)).count();
    assert_eq!(styles.len(), composites);
    let mut checked_styles = 0;
    for brand in ["vanGogh", "Site"] {
        for theme in ["Light", "Dark"] {
            let run = |doc: &mut Doc, ids: &mut IdGen, name: &str, args: serde_json::Value| {
                reg.exec(doc, ids, Actor::System, name, args)
                    .unwrap_or_else(|e| panic!("{name}: {e}"))
                    .1
                    .unwrap_or_default()
            };
            let frame = run(
                &mut doc,
                &mut ids,
                "frame.create",
                json!({"parent": page.to_string(), "x": 0, "y": 0, "w": 400, "h": 400}),
            )[0];
            for (col, m) in [("Brand", brand), ("Theme", theme)] {
                let m = mode(&doc, col, m);
                run(
                    &mut doc,
                    &mut ids,
                    "node.setMode",
                    json!({"ids": [frame.to_string()], "collection": col_by_name[col].to_string(), "mode": m.to_string()}),
                );
            }
            let mut rects = vec![];
            for (_, var) in &theme_colors {
                // The first place its scopes offer it: a shape's fill, a stroke, a text's fill, a shadow.
                let scopes = doc.get(*var).unwrap().variable.as_ref().unwrap().scopes.clone();
                let (kind, path) = [
                    (NodeKind::Rectangle, "fills.0.color"),
                    (NodeKind::Rectangle, "strokes.0.color"),
                    (NodeKind::Text, "fills.0.color"),
                    (NodeKind::Rectangle, "effects.0.color"),
                ]
                .into_iter()
                .find(|(k, p)| vangogh_schema::bindable_field(*k, p).unwrap().offers(&scopes))
                .unwrap_or_else(|| panic!("{var}: {scopes:?}"));
                let parent = frame.to_string();
                let r = if kind == NodeKind::Text {
                    run(
                        &mut doc,
                        &mut ids,
                        "text.create",
                        json!({"parent": parent, "characters": "Aa", "fill": "#000000"}),
                    )[0]
                } else {
                    let r = run(
                        &mut doc,
                        &mut ids,
                        "shape.createRectangle",
                        json!({"parent": parent, "x": 0, "y": 0, "w": 4, "h": 4, "fill": "#000000"}),
                    )[0];
                    run(
                        &mut doc,
                        &mut ids,
                        "node.setStroke",
                        json!({"ids": [r.to_string()], "color": "#000000", "weight": 1}),
                    );
                    run(
                        &mut doc,
                        &mut ids,
                        "node.setEffects",
                        json!({"ids": [r.to_string()], "effects": [{"type": "dropShadow", "color": {"r": 0, "g": 0, "b": 0, "a": 1}, "x": 0, "y": 1, "blur": 2}]}),
                    );
                    r
                };
                run(
                    &mut doc,
                    &mut ids,
                    "variable.bind",
                    json!({"ids": [r.to_string()], "path": path, "variable": var.to_string()}),
                );
                rects.push((r, path));
            }
            let modes: tk::ModeSelection =
                [("Brand".to_string(), brand.to_string()), ("Theme".to_string(), theme.to_string())].into();
            // Every variable, through the store's resolver at the frame.
            for c in &set.collections {
                for v in &c.variables {
                    let Some(want) = vangogh_commands::tokens::literal(&resolver.resolve(&v.id, &modes).unwrap())
                    else {
                        continue;
                    };
                    let got = doc.resolve_variable(by_name[&(c.name.clone(), v.name.clone())], frame);
                    assert_eq!(got.as_ref(), Some(&want), "{} {} in {brand} × {theme}", c.name, v.name);
                    checked += 1;
                }
            }
            // The bound layers hold the values.
            for ((name, _), (r, path)) in theme_colors.iter().zip(&rects) {
                let want = resolver.resolve(&set.by_name(name).unwrap().1.id, &modes).unwrap();
                let Some(VariableValue::Color(c)) = vangogh_commands::tokens::literal(&want) else { panic!("{name}") };
                let held =
                    vangogh_doc::path::lookup(&serde_json::to_value(doc.get(*r).unwrap()).unwrap(), path).cloned();
                assert_eq!(held, Some(serde_json::to_value(c).unwrap()), "{name} ({path}) in {brand} × {theme}");
            }
            // Typography and shadow tokens are styles; their variables follow the frame's modes.
            for (style, name) in &styles {
                let token = set.by_name(name).unwrap().1;
                let want = resolver.resolve(&token.id, &modes).unwrap();
                let parent = frame.to_string();
                match want {
                    tk::Literal::Typography(ty) => {
                        let t =
                            run(&mut doc, &mut ids, "text.create", json!({"parent": parent, "characters": "Aa"}))[0];
                        run(
                            &mut doc,
                            &mut ids,
                            "style.apply",
                            json!({"ids": [t.to_string()], "style": style.to_string()}),
                        );
                        let text = doc.get(t).unwrap().text.clone().unwrap();
                        let num = |v: &tk::Value| match v {
                            tk::Value::Literal(l) => match vangogh_commands::tokens::literal(l) {
                                Some(VariableValue::Float(x)) => x,
                                other => panic!("{other:?}"),
                            },
                            alias => panic!("resolved, not {alias:?}"),
                        };
                        let at = format!("{name} in {brand} × {theme}");
                        assert_eq!(text.font_size, num(&ty.font_size), "{at}: size");
                        assert_eq!(text.font_weight as f64, num(&ty.font_weight).round(), "{at}: weight");
                        assert_eq!(
                            text.letter_spacing,
                            vangogh_schema::TextLength::Px(num(&ty.letter_spacing)),
                            "{at}: tracking"
                        );
                        let lh = text.line_height.unwrap();
                        assert!(
                            lh.is_percent() && (lh.value() - num(&ty.line_height) * 100.0).abs() < 1e-9,
                            "{at}: line height {lh:?}"
                        );
                        checked_styles += 1;
                    }
                    tk::Literal::Shadow(list) => {
                        let r = run(
                            &mut doc,
                            &mut ids,
                            "shape.createRectangle",
                            json!({"parent": parent, "x": 0, "y": 0, "w": 4, "h": 4}),
                        )[0];
                        run(
                            &mut doc,
                            &mut ids,
                            "style.apply",
                            json!({"ids": [r.to_string()], "style": style.to_string()}),
                        );
                        let fx = doc.get(r).unwrap().effects.clone().unwrap();
                        assert_eq!(fx.len(), list.len());
                        let tk::Value::Literal(lit) = &list[0].color else { panic!("resolved") };
                        let Some(VariableValue::Color(c)) = vangogh_commands::tokens::literal(lit) else {
                            panic!("colour")
                        };
                        assert_eq!(
                            serde_json::to_value(&fx[0]).unwrap()["color"],
                            serde_json::to_value(c).unwrap(),
                            "{name}"
                        );
                        checked_styles += 1;
                    }
                    other => panic!("{name}: {other:?}"),
                }
            }
        }
    }
    assert_eq!(checked_styles, styles.len() * 4);
    println!("checked {checked} resolutions, {} bound layers, {checked_styles} styled layers", theme_colors.len() * 4);
    doc.check_resolved().unwrap();

    // The import is one undo step.
    let mut fresh = Doc::from_document(start.clone()).unwrap();
    let mut h = History::new(10);
    let mut fresh_ids = IdGen::for_session(1, &fresh);
    let applied = reg.exec(&mut fresh, &mut fresh_ids, Actor::System, "variable.import", json!({"format": "dtcg", "files": FILES.iter().zip(&texts).map(|(&(c, m, _), j)| json!({"collection": c, "mode": m, "json": j})).collect::<Vec<_>>()})).unwrap().0;
    h.record(&applied);
    let vars = fresh.document().nodes.values().filter(|n| n.kind == NodeKind::Variable).count();
    let tokens = set.variables().filter(|(_, v)| !matches!(v.kind, tk::Kind::Shadow | tk::Kind::Typography)).count();
    assert_eq!(vars, tokens);
    h.undo(&mut fresh, Actor::System).unwrap().unwrap();
    assert_eq!(fresh.document(), &start);
}
