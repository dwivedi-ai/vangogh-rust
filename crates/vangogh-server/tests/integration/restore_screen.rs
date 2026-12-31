//! "Restore this screen" (5.14, D33): one screen back from a version, today's components kept
//! unless the person opts in per component — then the main comes back for every screen.

use crate::support;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use support::call;
use vangogh_schema::NodeId;
use vangogh_server::{AppState, router};

fn hex(doc: &vangogh_schema::Document, id: NodeId) -> String {
    match &doc.nodes.get(&id).unwrap().fills[0] {
        vangogh_schema::Paint::Solid { color, .. } => color.to_hex(),
        p => panic!("{p:?}"),
    }
}

#[tokio::test]
async fn restoring_a_screen_keeps_todays_components_unless_asked() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("App")).await.unwrap().id;
    let d = state.hub.open(&f).await.unwrap();
    let s = state.hub.join(&d).await.session;
    let one = async |cmd: &str, args: Value| -> NodeId {
        let r = state.hub.exec(&d, s, cmd, args, None).await.unwrap();
        r.select.and_then(|v| v.first().copied()).unwrap_or(NodeId::new(0, 0))
    };
    // A Button main (red), screen A with an instance of it and a title, screen B with another.
    let btn = one(
        "frame.create",
        json!({"x": 0, "y": -200, "w": 120, "h": 40, "name": "Button", "screen": false, "fill": "#FF0000"}),
    )
    .await;
    let btn = one("component.create", json!({"ids": [btn.to_string()]})).await;
    let a = one("frame.create", json!({"device": "phone", "x": 0, "y": 0, "name": "Login"})).await;
    let title = one("text.create", json!({"parent": a.to_string(), "x": 24, "y": 64, "characters": "Welcome"})).await;
    let ia =
        one("instance.create", json!({"component": btn.to_string(), "parent": a.to_string(), "x": 24, "y": 600})).await;
    let b = one("frame.create", json!({"device": "phone", "x": 500, "y": 0, "name": "Home"})).await;
    let ib =
        one("instance.create", json!({"component": btn.to_string(), "parent": b.to_string(), "x": 24, "y": 600})).await;
    let (_, saved) = call(&app, Method::POST, &format!("/api/files/{f}/versions"), None).await;
    let vid = saved["version"]["id"].as_str().unwrap().to_string();

    // Since: the main turned blue, A lost its title and gained a note, B was renamed.
    one("node.setFill", json!({"ids": [btn.to_string()], "color": "#0000FF"})).await;
    one("node.delete", json!({"ids": [title.to_string()]})).await;
    let note = one("text.create", json!({"parent": a.to_string(), "x": 24, "y": 300, "characters": "Note"})).await;
    one("node.rename", json!({"id": b.to_string(), "name": "Start"})).await;

    // The preview: the screen's changes, and Button as an opt-in used on one other screen.
    let url = format!("/api/files/{f}/versions/{vid}/screens/{a}");
    let (st, plan) = call(&app, Method::GET, &url, None).await;
    assert_eq!(st, StatusCode::OK, "{plan}");
    assert_eq!((plan["name"].as_str(), plan["exists"].as_bool()), (Some("Login"), Some(true)));
    assert_eq!(plan["layers"], json!({"added": 1, "removed": 1, "changed": 0}), "the title back, the note gone");
    assert_eq!(
        plan["components"],
        json!([{"id": btn.to_string(), "name": "Button", "removed": false, "otherScreens": 1, "otherInstances": 1}])
    );

    // Default: the screen comes back, its instance on today's (blue) main; B untouched.
    let (st, r) = call(&app, Method::POST, &format!("{url}/restore"), Some(json!({"session": s}))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["version"]["kind"]["type"], "restore");
    assert!(r["version"]["summary"].as_str().unwrap().starts_with("Restored “Login” from"));
    let doc = state.hub.document(&d).await;
    assert!(doc.nodes.contains_key(&title) && !doc.nodes.contains_key(&note));
    assert_eq!((hex(&doc, btn), hex(&doc, ia), hex(&doc, ib)), ("#0000FF".into(), "#0000FF".into(), "#0000FF".into()));
    assert_eq!(doc.nodes.get(&b).unwrap().name, "Start", "other screens keep today's state");

    // One undo step takes it all back.
    state.hub.undo_redo_with(&d, s, false, None).await.unwrap();
    let doc = state.hub.document(&d).await;
    assert!(!doc.nodes.contains_key(&title) && doc.nodes.contains_key(&note));

    // Opted in: Button comes back (red) for every screen that uses it.
    let (st, r) = call(
        &app,
        Method::POST,
        &format!("{url}/restore"),
        Some(json!({"session": s, "components": [btn.to_string()]})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let doc = state.hub.document(&d).await;
    assert_eq!((hex(&doc, btn), hex(&doc, ia), hex(&doc, ib)), ("#FF0000".into(), "#FF0000".into(), "#FF0000".into()));
    assert_eq!(doc.nodes.get(&b).unwrap().name, "Start");

    // Only what the plan offers can be opted in; only screens restore.
    let (st, _) =
        call(&app, Method::POST, &format!("{url}/restore"), Some(json!({"session": s, "components": [b.to_string()]})))
            .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = call(&app, Method::GET, &format!("/api/files/{f}/versions/{vid}/screens/{title}"), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_deleted_screen_comes_back_with_the_variables_it_used() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("App")).await.unwrap().id;
    let d = state.hub.open(&f).await.unwrap();
    let s = state.hub.join(&d).await.session;
    let one = async |cmd: &str, args: Value| -> NodeId {
        let r = state.hub.exec(&d, s, cmd, args, None).await.unwrap();
        r.select.and_then(|v| v.first().copied()).unwrap_or(NodeId::new(0, 0))
    };
    let col = one("variable.createCollection", json!({"name": "Color"})).await;
    let brand = one(
        "variable.create",
        json!({"collection": col.to_string(), "name": "brand", "type": "color", "value": "#123456"}),
    )
    .await;
    let a = one("frame.create", json!({"device": "phone", "x": 0, "y": 0, "name": "Login"})).await;
    one("variable.bind", json!({"ids": [a.to_string()], "path": "fills.0.color", "variable": brand.to_string()})).await;
    let (_, saved) = call(&app, Method::POST, &format!("/api/files/{f}/versions"), None).await;
    let vid = saved["version"]["id"].as_str().unwrap().to_string();
    one("node.delete", json!({"ids": [a.to_string()]})).await;
    one("variable.deleteCollection", json!({"id": col.to_string()})).await;

    let url = format!("/api/files/{f}/versions/{vid}/screens/{a}");
    let (_, plan) = call(&app, Method::GET, &url, None).await;
    assert_eq!(plan["exists"], false);
    let (st, r) = call(&app, Method::POST, &format!("{url}/restore"), Some(json!({"session": s}))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let doc = state.hub.document(&d).await;
    let n = doc.nodes.get(&a).unwrap();
    assert_eq!(n.bound_variables.as_ref().unwrap()["fills.0.color"], brand, "bound again");
    assert!(doc.nodes.contains_key(&col) && doc.nodes.contains_key(&brand), "the variable came back with it");
    assert_eq!(hex(&doc, a), "#123456");
}
