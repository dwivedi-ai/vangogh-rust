//! A file's design system over REST (PLAN 5.10): token import as one undo step of the asking
//! session, Figma-shaped reads of variables, styles, components and component sets, and token
//! export in every format — with the reference design system (`fixtures/ds/tokens`).

use crate::support;
use serde_json::{Value, json};
use support::json_request as call;
use vangogh_doc::Op;
use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};
use vangogh_server::{AppState, router};

fn reference_ds_files() -> Value {
    let files = [
        ("Primitives", "Value", "primitives.tokens.json"),
        ("Brand", "vanGogh", "brand.vangogh.tokens.json"),
        ("Brand", "Site", "brand.site.tokens.json"),
        ("Theme", "Light", "theme.light.tokens.json"),
        ("Theme", "Dark", "theme.dark.tokens.json"),
        ("Styles", "Value", "styles.tokens.json"),
    ];
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds/tokens");
    files
        .iter()
        .map(|(c, m, f)| json!({"collection": c, "mode": m, "json": std::fs::read_to_string(dir.join(f)).unwrap()}))
        .collect()
}

/// `meta.variables` by `collection name / variable name` → (type, scopes, values by mode name,
/// aliases by target name): what two files with different ids share.
fn by_names(meta: &Value) -> std::collections::BTreeMap<String, String> {
    let cols = meta["variableCollections"].as_object().unwrap();
    let vars = meta["variables"].as_object().unwrap();
    vars.values()
        .map(|v| {
            let col = &cols[v["variableCollectionId"].as_str().unwrap()];
            let mode_name =
                |id: &str| col["modes"].as_array().unwrap().iter().find(|m| m["modeId"] == id).unwrap()["name"].clone();
            let values: Vec<String> = v["valuesByMode"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(m, value)| {
                    let value = match value["id"].as_str() {
                        Some(target) => json!(format!("→ {}", vars[target]["name"].as_str().unwrap())),
                        None => value.clone(),
                    };
                    format!("{}={value}", mode_name(m))
                })
                .collect();
            (
                format!("{} / {}", col["name"].as_str().unwrap(), v["name"].as_str().unwrap()),
                format!("{} {} {:?}", v["resolvedType"], v["scopes"], values),
            )
        })
        .collect()
}

#[tokio::test]
async fn import_read_and_export_a_design_system() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Tokens")).await.unwrap();
    let d = state.hub.open(&f.id).await.unwrap();
    let session = state.hub.join(&d).await.session;
    let app = router(state.clone());
    let base = format!("/api/files/{}", f.id);

    // Nothing yet: empty lists, and nothing to export.
    let (st, v) = call(&app, "GET", &format!("{base}/variables/local"), None).await;
    assert_eq!((st, v["meta"]["variables"].as_object().unwrap().len()), (200, 0), "{v}");
    let (st, e) = call(&app, "GET", &format!("{base}/tokens/export?format=dtcg"), None).await;
    assert_eq!((st, e["error"]["code"].clone()), (422, json!("nothing_to_export")));

    // Import: one undo step of this session, warnings and the new collections back.
    let body = json!({"session": session, "format": "dtcg", "files": reference_ds_files()});
    let (st, imported) = call(&app, "POST", &format!("{base}/tokens/import"), Some(body.clone())).await;
    assert_eq!(st, 200, "{imported}");
    assert_eq!(imported["collections"].as_array().unwrap().len(), 3);
    assert!(imported["label"].as_str().unwrap().starts_with("Import "), "{imported}");
    assert_eq!(imported["canUndo"], json!(true));
    assert_eq!(imported["warnings"], json!([]));
    let (st, e) = call(
        &app,
        "POST",
        &format!("{base}/tokens/import"),
        Some(json!({"session": 999, "format": "css", "text": ":root{--a:1px}"})),
    )
    .await;
    assert_eq!((st, e["error"]["code"].clone()), (409, json!("no_session")));
    let (st, e) = call(
        &app,
        "POST",
        &format!("{base}/tokens/import"),
        Some(json!({"session": session, "format": "dtcg", "text": "{"})),
    )
    .await;
    assert_eq!((st, e["error"]["code"].clone()), (400, json!("invalid_args")));
    assert!(e["error"]["message"].as_str().unwrap().contains("token file"), "{e}");

    // Figma-shaped reads.
    let (st, local) = call(&app, "GET", &format!("{base}/variables/local"), None).await;
    assert_eq!((st, local["status"].clone(), local["error"].clone()), (200, json!(200), json!(false)));
    let meta = &local["meta"];
    assert_eq!(meta["variableCollections"].as_object().unwrap().len(), 3);
    let any = meta["variables"].as_object().unwrap().values().find(|v| v["resolvedType"] == "COLOR").unwrap();
    for field in [
        "id",
        "name",
        "key",
        "variableCollectionId",
        "valuesByMode",
        "scopes",
        "codeSyntax",
        "hiddenFromPublishing",
        "remote",
        "description",
    ] {
        assert!(any.get(field).is_some(), "{field} in {any}");
    }
    let (_, styles) = call(&app, "GET", &format!("{base}/styles"), None).await;
    let styles = styles["meta"]["styles"].as_array().unwrap().clone();
    assert_eq!(styles.len(), 17);
    assert_eq!(styles.iter().filter(|s| s["style_type"] == "TEXT").count(), 15);
    assert_eq!(styles[0]["file_key"], json!(f.id));

    // The Figma JSON imports into another file as the same variables.
    let g = state.ws.create_file(&p.id, Some("Copy")).await.unwrap();
    let dg = state.hub.open(&g.id).await.unwrap();
    let sg = state.hub.join(&dg).await.session;
    let (_, figma) = call(&app, "GET", &format!("{base}/tokens/export?format=figma"), None).await;
    assert_eq!(serde_json::from_str::<Value>(figma["text"].as_str().unwrap()).unwrap()["meta"], *meta);
    let body = json!({"session": sg, "format": "figma", "text": figma["text"]});
    let (st, r) = call(&app, "POST", &format!("/api/files/{}/tokens/import", g.id), Some(body)).await;
    assert_eq!(st, 200, "{r}");
    let (_, copy) = call(&app, "GET", &format!("/api/files/{}/variables/local", g.id), None).await;
    assert_eq!(by_names(&copy["meta"]), by_names(meta));

    // Every export format.
    for (format, needle, name) in [
        ("dtcg", "\"$type\": \"dimension\"", "Tokens.tokens.json"),
        ("css", "[data-theme~=\"dark\"]", "Tokens.tokens.css"),
        ("tailwind4", "@theme", "Tokens.theme.css"),
        ("tailwind3", "module.exports", "Tokens.tailwind.config.js"),
        ("swift", "extension Color", "Tokens.swift"),
        ("compose", "object Tokens", "Tokens.kt"),
    ] {
        let (st, out) = call(&app, "GET", &format!("{base}/tokens/export?format={format}"), None).await;
        assert_eq!(st, 200, "{format}: {out}");
        assert_eq!(out["filename"], json!(name));
        assert!(out["text"].as_str().unwrap().contains(needle), "{format} has {needle}");
        assert_eq!(out["warnings"], json!([]), "{format}");
    }
    // Native exports resolve in the chosen modes.
    let theme = meta["variableCollections"].as_object().unwrap().values().find(|c| c["name"] == "Theme").unwrap();
    let dark = theme["modes"][1]["modeId"].as_str().unwrap();
    let pair = format!("{}:{dark}", theme["id"].as_str().unwrap());
    let (_, light_swift) = call(&app, "GET", &format!("{base}/tokens/export?format=swift"), None).await;
    let (st, dark_swift) = call(&app, "GET", &format!("{base}/tokens/export?format=swift&modes={pair}"), None).await;
    assert_eq!(st, 200, "{dark_swift}");
    assert_ne!(light_swift["text"], dark_swift["text"]);
    let (st, _) = call(&app, "GET", &format!("{base}/tokens/export?format=swift&modes=nope"), None).await;
    assert_eq!(st, 400);
    let (st, _) = call(&app, "GET", &format!("{base}/tokens/export?format=pdf"), None).await;
    assert_eq!(st, 400);

    // Undo takes the whole import back.
    state.hub.undo_redo_with(&d, session, false, None).await.unwrap();
    let (_, after) = call(&app, "GET", &format!("{base}/variables/local"), None).await;
    assert_eq!(after["meta"]["variables"].as_object().unwrap().len(), 0);
    let (_, styles) = call(&app, "GET", &format!("{base}/styles"), None).await;
    assert_eq!(styles["meta"]["styles"], json!([]));
}

#[tokio::test]
async fn components_and_sets_in_figmas_published_shape() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Kit")).await.unwrap();
    let d = state.hub.open(&f.id).await.unwrap();
    let session = state.hub.join(&d).await.session;
    let page = state.hub.document(&d).await.nodes.values().find(|n| n.kind == NodeKind::Page).unwrap().id;
    let id = |n| NodeId::new(session, n);
    let node =
        |n, kind, parent, name: &str| Node::new(id(n), kind, Some(parent), FractionalIndex::first(), name.to_string());
    let mut set = node(1, NodeKind::ComponentSet, page, "Button");
    set.component = Some(Box::default());
    let mut variant = node(2, NodeKind::Component, id(1), "Size=Sm");
    variant.component =
        Some(Box::new(vangogh_schema::ComponentData { description: "Small".into(), ..Default::default() }));
    let frame = node(3, NodeKind::Frame, page, "Icons");
    let mut icon = node(4, NodeKind::Component, id(3), "Icon/Star");
    icon.component = Some(Box::default());
    icon.index = FractionalIndex::after(&FractionalIndex::first());
    let ops = [set, variant, frame, icon].map(Op::create).to_vec();
    state.hub.apply_ops(&d, session, ops, "kit").await.unwrap();
    let app = router(state.clone());

    let (st, c) = call(&app, "GET", &format!("/api/files/{}/components", f.id), None).await;
    assert_eq!(st, 200, "{c}");
    let list = c["meta"]["components"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    let sm = list.iter().find(|c| c["name"] == "Size=Sm").unwrap();
    assert_eq!(sm["description"], json!("Small"));
    assert_eq!(sm["node_id"], json!(id(2).to_string()));
    assert_eq!(
        sm["containing_frame"]["containingComponentSet"],
        json!({"nodeId": id(1).to_string(), "name": "Button"})
    );
    assert_eq!(sm["containing_frame"]["pageId"], json!(page.to_string()));
    let star = list.iter().find(|c| c["name"] == "Icon/Star").unwrap();
    assert_eq!(star["containing_frame"]["name"], json!("Icons"));
    assert!(star["containing_frame"].get("containingComponentSet").is_none());

    let (_, s) = call(&app, "GET", &format!("/api/files/{}/component_sets", f.id), None).await;
    let sets = s["meta"]["component_sets"].as_array().unwrap();
    assert_eq!((sets.len(), sets[0]["name"].clone()), (1, json!("Button")));
}
