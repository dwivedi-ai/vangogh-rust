//! Idle files leave memory (P0.7.13) and come back without reissuing ids: session numbers are
//! saved per file (P0.7.14), so a deleted layer's id is never given to a new layer, and the
//! comments and history that name it stay with it.

use axum::body::Body;
use axum::http::{Method, Request};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tower::ServiceExt;
use vangogh_server::docs::OpenDoc;
use vangogh_server::{AppState, router};

async fn call(app: &axum::Router, method: Method, uri: &str, body: Option<Value>) -> (u16, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// Run a command as a newly joined editor (who then leaves); returns the session and the ids it selected.
async fn edit(state: &AppState, doc: &Arc<OpenDoc>, steps: &[(&str, Value)]) -> (u32, Vec<String>) {
    let s = state.hub.join(doc).await.session;
    let mut selected = vec![];
    for (command, args) in steps {
        let done = state.hub.exec(doc, s, command, args.clone(), None).await.unwrap();
        selected = done.select.unwrap_or_default().iter().map(|id| id.to_string()).collect();
    }
    state.hub.leave(doc, s).await;
    (s, selected)
}

#[tokio::test]
async fn an_unloaded_file_comes_back_without_reissuing_ids() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();

    let doc = state.hub.open(&f.id).await.unwrap();
    let rect = json!({"w": 10, "h": 10});
    let (first, kept) = edit(&state, &doc, &[("shape.createRectangle", rect.clone())]).await;
    let (_, gone) = edit(&state, &doc, &[("shape.createRectangle", rect.clone())]).await;
    let (kept, gone) = (kept[0].clone(), gone[0].clone());
    let page = state.hub.peek_document(&f.id).await.unwrap().nodes.values().find(|n| n.page.is_some()).unwrap().id;
    let anchor = json!({"pageId": page, "nodeId": gone, "offset": {"x": 2, "y": 2}, "point": {"x": 2, "y": 2}});
    let body = json!({"anchor": anchor, "body": "Too dark"});
    let (s, v) = call(&app, Method::POST, &format!("/api/files/{}/comments", f.id), Some(body)).await;
    assert_eq!(s, 201, "{v}");
    edit(&state, &doc, &[("node.delete", json!({ "ids": [gone] }))]).await;

    // In use (someone holds it, or a client is connected): it stays.
    assert_eq!(state.hub.unload_idle(Duration::ZERO).await, 0, "a request still holds it");
    let s = state.hub.join(&doc).await.session;
    drop(doc);
    assert_eq!(state.hub.unload_idle(Duration::ZERO).await, 0, "a client is connected");
    let doc = state.hub.open(&f.id).await.unwrap();
    state.hub.leave(&doc, s).await;
    drop(doc);
    assert_eq!(state.hub.unload_idle(Duration::from_secs(600)).await, 0, "not idle long enough");
    assert_eq!(state.hub.unload_idle(Duration::ZERO).await, 1);
    assert_eq!(state.hub.unload_idle(Duration::ZERO).await, 0, "already gone");

    // Back: new editors get new session numbers, so nothing reuses the deleted layer's id.
    let doc = state.hub.open(&f.id).await.unwrap();
    let (later, made) = edit(&state, &doc, &[("shape.createRectangle", rect.clone())]).await;
    assert!(later > first + 3, "sessions {first}.. were used before the unload; got {later}");
    assert!(!made.contains(&gone) && !made.contains(&kept), "{made:?}");
    let history = async |id: &str| {
        let (_, h) = call(&app, Method::GET, &format!("/api/files/{}/history?node={id}", f.id), None).await;
        h["entries"].as_array().unwrap().iter().map(|e| e["label"].as_str().unwrap().to_string()).collect::<Vec<_>>()
    };
    assert_eq!(history(&made[0]).await, ["New rectangle"], "the new layer's history is its own");
    assert_eq!(history(&gone).await.len(), 2, "created and deleted, nothing added");
    let (_, threads) = call(&app, Method::GET, &format!("/api/files/{}/comments", f.id), None).await;
    let pinned: Vec<&str> =
        threads.as_array().unwrap().iter().map(|t| t["anchor"]["nodeId"].as_str().unwrap()).collect();
    assert_eq!(pinned, [gone.as_str()], "the comment still names the deleted layer, and only it");
    drop(doc);

    // A restart, and a file whose counter was lost (older files have none): still no reuse.
    let restarted = AppState::open(dir.path()).await.unwrap();
    let doc = restarted.hub.open(&f.id).await.unwrap();
    let (after_restart, _) = edit(&restarted, &doc, &[("shape.createRectangle", rect.clone())]).await;
    assert!(after_restart > later, "{after_restart} after {later}");
    drop(doc);
    assert_eq!(restarted.hub.unload_idle(Duration::ZERO).await, 1);
    let meta = restarted.ws.project_meta_dir(&f.project_id).await.unwrap();
    std::fs::remove_file(vangogh_store::fs::layout::session_counter(&meta, &f.id)).unwrap();
    let doc = restarted.hub.open(&f.id).await.unwrap();
    let (legacy, made) = edit(&restarted, &doc, &[("shape.createRectangle", rect)]).await;
    assert!(legacy > after_restart, "past every session in the file's ids: {legacy}");
    assert!(!made.contains(&gone));
}
