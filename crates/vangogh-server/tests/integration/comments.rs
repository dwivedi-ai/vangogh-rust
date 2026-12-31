//! Comments v0 + `@ai` replies (docs/16 § Select elements → Comment → AI).

use crate::support;
use axum::http::{Method, StatusCode};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use support::{Ws, call};
use tokio_tungstenite::tungstenite::Message;
use vangogh_server::ai::AdapterConfig;
use vangogh_server::{AppState, router};

async fn until(ws: &mut Ws, pred: impl Fn(&Value) -> bool) -> Value {
    loop {
        let msg = tokio::time::timeout(support::HANG, ws.next()).await.expect("in time").unwrap().unwrap();
        if let Message::Text(t) = msg {
            let v: Value = serde_json::from_str(&t).unwrap();
            if pred(&v) {
                return v;
            }
        }
    }
}

#[tokio::test]
async fn comment_threads_and_ai_replies() {
    let dir = tempfile::tempdir().unwrap();
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::from(vangogh_adapters::demo::install()), "sonnet".into())
            .await
            .unwrap();
    let p = state.ws.create_project("C", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    // A normal design file has no codebase; this is not a missing resource.
    let (status, origin) = call(&app, Method::GET, &format!("/api/files/{}/codebase", f.id), None).await;
    assert_eq!((status, origin), (StatusCode::OK, Value::Null));
    let (status, _) = call(&app, Method::GET, "/api/files/missing/codebase", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    until(&mut ws, |m| m["type"] == "welcome").await;
    ws.send(Message::Text(
        json!({"type":"exec","clientSeq":1,"command":"frame.create","args":{"device":"phone","name":"Login"}})
            .to_string()
            .into(),
    ))
    .await
    .unwrap();
    until(&mut ws, |m| m["type"] == "ack").await;
    let base = format!("/api/files/{}/comments", f.id);

    // A plain comment pinned to the screen; everyone with the file open hears about it.
    let anchor = json!({"pageId": "0:1", "nodeId": "1:1", "offset": {"x": 40, "y": 60}, "point": {"x": 40, "y": 60}});
    let (st, t) = call(&app, Method::POST, &base, Some(json!({"anchor": anchor, "body": "Feels cramped"}))).await;
    assert_eq!(st, StatusCode::CREATED, "{t}");
    assert!(t.get("ai").is_none());
    let tid = t["id"].as_str().unwrap().to_string();
    assert_eq!(t["comments"][0]["author"], json!({"kind": "user", "name": "You"}));
    until(&mut ws, |m| m["type"] == "comments.changed" && m["threadId"] == tid.as_str()).await;
    assert!(dir.path().join("C/.vangogh/comments").join(format!("{}.json", f.id)).exists());

    // "@ai" in a reply starts a run scoped to the pinned layer, in a session for the thread…
    let reply = json!({"body": "@ai give it more room", "runtime": {}});
    let (st, t) = call(&app, Method::POST, &format!("{base}/{tid}/replies"), Some(reply)).await;
    assert_eq!(st, StatusCode::OK, "{t}");
    let run_id = t["ai"]["runId"].as_str().expect("a run started").to_string();
    let session_id = t["ai"]["sessionId"].as_str().unwrap().to_string();
    assert_eq!(t["sessionId"], session_id.as_str());
    let run = until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["runId"] == run_id.as_str()).await;
    assert_eq!(run["run"]["scope"], json!(["1:1"]));
    // People see the comment that asked (the model gets the thread quoted as data).
    assert_eq!(run["run"]["prompt"], "@ai give it more room");
    // …and the AI replies in the thread with its summary, linking the run for review.
    until(&mut ws, |m| {
        m["type"] == "ai.run" && m["run"]["runId"] == run_id.as_str() && m["run"]["status"] == "awaitingReview"
    })
    .await;
    until(&mut ws, |m| m["type"] == "comments.changed").await;
    let (_, list) = call(&app, Method::GET, &base, None).await;
    let ai = &list[0]["comments"][2];
    assert_eq!(ai["author"], json!({"kind": "ai"}));
    assert_eq!(ai["runId"], run_id.as_str());
    assert!(ai["body"].as_str().unwrap().starts_with("Demo AI"));

    // Design replies have no code edits, while unknown runs/files must still be 404.
    let changes = format!("/api/files/{}/code-runs", f.id);
    let (status, edits) = call(&app, Method::GET, &format!("{changes}/{run_id}"), None).await;
    assert_eq!((status, edits), (StatusCode::OK, Value::Null));
    for path in [format!("{changes}/missing"), format!("/api/files/missing/code-runs/{run_id}")] {
        let (status, _) = call(&app, Method::GET, &path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    // The Home page sees the suggestion waiting, the open comment, and the active session.
    let (_, status) = call(&app, Method::GET, "/api/files/status", None).await;
    assert_eq!(status[&f.id], json!({"pendingSuggestions": 1, "runningRuns": 0, "openComments": 1}));
    let (_, active) = call(&app, Method::GET, "/api/sessions/active", None).await;
    assert_eq!(active[0]["id"], session_id.as_str());
    assert_eq!(active[0]["state"], "review");
    assert_eq!(active[0]["projectName"], "C");

    // "Ask AI to resolve" continues the same session.
    let (_, again) = call(&app, Method::POST, &format!("{base}/{tid}/ai"), None).await;
    assert_eq!(again["ai"]["sessionId"], session_id.as_str());

    // Resolve, reopen by replying, delete a reply, delete the thread.
    let (_, t) = call(&app, Method::PATCH, &format!("{base}/{tid}"), Some(json!({"resolved": true}))).await;
    assert_eq!(t["resolved"], true);
    let (_, t) =
        call(&app, Method::POST, &format!("{base}/{tid}/replies"), Some(json!({"body": "One more thing"}))).await;
    assert_eq!(t["resolved"], false, "a reply reopens the thread");
    let first = t["comments"][0]["id"].as_str().unwrap().to_string();
    let last = t["comments"].as_array().unwrap().last().unwrap()["id"].as_str().unwrap().to_string();
    let (st, _) = call(&app, Method::DELETE, &format!("{base}/{tid}/replies/{first}"), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "the first comment goes with the thread");
    let (st, t) = call(&app, Method::DELETE, &format!("{base}/{tid}/replies/{last}"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(t["comments"].as_array().unwrap().iter().all(|c| c["id"] != last.as_str()));

    // Validation.
    let (st, _) = call(&app, Method::POST, &base, Some(json!({"anchor": anchor, "body": "   "}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let bad = json!({"pageId": "0:1", "nodeId": "1:1", "point": {"x": 0, "y": 0}});
    let (st, _) = call(&app, Method::POST, &base, Some(json!({"anchor": bad, "body": "x"}))).await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "a layer pin needs its offset");
    let (st, _) =
        call(&app, Method::POST, "/api/files/nope/comments", Some(json!({"anchor": anchor, "body": "x"}))).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    let (st, _) = call(&app, Method::DELETE, &format!("{base}/{tid}"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (_, list) = call(&app, Method::GET, &base, None).await;
    assert_eq!(list, json!([]));
}

#[tokio::test]
async fn comments_are_signed_with_the_profile_name() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("C", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let app = router(state);
    let (s, prof) = call(&app, Method::GET, "/api/profile", None).await;
    assert_eq!((s, prof["name"].as_str()), (StatusCode::OK, Some("You")));
    let (s, _) = call(&app, Method::PATCH, "/api/profile", Some(json!({"name": "  "}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, prof) = call(&app, Method::PATCH, "/api/profile", Some(json!({"name": " Ada "}))).await;
    assert_eq!(prof["name"], "Ada");
    let anchor = json!({"pageId": "0:1", "point": {"x": 1, "y": 2}});
    let (s, t) = call(
        &app,
        Method::POST,
        &format!("/api/files/{}/comments", f.id),
        Some(json!({"anchor": anchor, "body": "Hi"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(t["comments"][0]["author"], json!({"kind": "user", "name": "Ada"}));
    let tid = t["id"].as_str().unwrap();
    let (_, t) = call(
        &app,
        Method::POST,
        &format!("/api/files/{}/comments/{tid}/replies", f.id),
        Some(json!({"body": "Again"})),
    )
    .await;
    assert_eq!(t["comments"][1]["author"]["name"], "Ada");
}

/// Interact: a comment on a live app keeps the element and the state it was left on, pinned to
/// the screen; a live pin off a screen is refused.
#[tokio::test]
async fn comments_on_a_live_app_keep_where_they_were_left() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("C", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let app = router(state);
    let base = format!("/api/files/{}/comments", f.id);
    let live = json!({
        "path": "/?panel=open", "title": "Sample", "selector": "main > button#open",
        "label": "button “Open the panel”", "text": "Open the panel", "html": "<button id=\"open\">Open the panel</button>",
        "at": {"x": 0.25, "y": 0.5}, "viewport": {"x": 1440.0, "y": 900.0}
    });
    let anchor = json!({"pageId": "0:1", "nodeId": "1:2", "offset": {"x": 40, "y": 120}, "point": {"x": 40, "y": 120}, "live": live});
    let (s, t) = call(&app, Method::POST, &base, Some(json!({"anchor": anchor, "body": "Make this bigger"}))).await;
    assert_eq!(s, StatusCode::CREATED, "{t}");
    assert_eq!(t["anchor"]["live"], live);
    let (_, list) = call(&app, Method::GET, &base, None).await;
    assert_eq!(list[0]["anchor"]["live"]["selector"], "main > button#open");
    // Plain pins say so (null), as before.
    let (_, plain) = call(
        &app,
        Method::POST,
        &base,
        Some(json!({"anchor": {"pageId": "0:1", "point": {"x": 1, "y": 2}}, "body": "plain"})),
    )
    .await;
    assert_eq!(plain["anchor"]["live"], Value::Null);
    let off = json!({"pageId": "0:1", "point": {"x": 1, "y": 2}, "live": live});
    let (s, e) = call(&app, Method::POST, &base, Some(json!({"anchor": off, "body": "x"}))).await;
    assert_eq!(
        (s, e["error"]["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("a live pin is on a screen: it needs nodeId and offset"))
    );
}

#[tokio::test]
async fn offline_mentions_stay_local_and_orphaned_pins_never_widen() {
    let dir = tempfile::tempdir().unwrap();
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::from(vangogh_adapters::demo::install()), "sonnet".into())
            .await
            .unwrap();
    let p = state.ws.create_project("Local", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let app = router(state);
    let base = format!("/api/files/{}/comments", f.id);
    let anchor = json!({"pageId":"0:1", "point":{"x":0, "y":0}});
    let (st, saved) =
        call(&app, Method::POST, &base, Some(json!({"anchor": anchor, "body":"@ai later", "runtime":null}))).await;
    assert_eq!(st, StatusCode::CREATED);
    let tid = saved["id"].as_str().unwrap();
    assert!(saved["ai"].is_null());
    let (_, reply) =
        call(&app, Method::POST, &format!("{base}/{tid}/replies"), Some(json!({"body":"@AI offline", "runtime":null})))
            .await;
    assert!(reply["ai"].is_null());
    assert_eq!(reply["comments"].as_array().unwrap().len(), 2);
    assert_eq!(reply["comments"][1]["body"], "@AI offline");
    // Without a runtime it is the same: a run starts only on the runtime the editor names.
    let (st, plain) = call(&app, Method::POST, &base, Some(json!({"anchor": anchor, "body":"@ai no runtime"}))).await;
    assert_eq!(st, StatusCode::CREATED, "{plain}");
    assert!(plain["ai"].is_null(), "{plain}");
    assert_eq!(plain["comments"].as_array().unwrap().len(), 1, "no error reply: nothing was asked");

    let lost = json!({"pageId":"0:1", "nodeId":"2:77", "point":{"x":0,"y":0}, "offset":{"x":0,"y":0}});
    let mut live = lost.clone();
    live["live"] = json!({"path":"/", "title":"Sample", "selector":"button", "label":"buy", "text":"Buy",
        "html":"<button>Buy</button>", "at":{"x":0.5, "y":0.5}, "viewport":{"x":400, "y":800}});
    for (anchor, reason) in [
        (lost, "Pin a new comment"),
        (json!({"pageId":"2:80","point":{"x":0,"y":0}}), "Pin a new comment"),
        (live, "codebase"),
    ] {
        let (st, t) =
            call(&app, Method::POST, &base, Some(json!({"anchor": anchor,"body":"@ai update","runtime":{}}))).await;
        assert_eq!(st, StatusCode::CREATED, "{t}");
        assert!(t["ai"].is_null(), "{t}");
        assert!(t["comments"][1]["body"].as_str().unwrap().contains(reason), "{t}");
        let (_, retry) = call(&app, Method::POST, &format!("{base}/{}/ai", t["id"].as_str().unwrap()), None).await;
        assert!(retry["ai"].is_null(), "{retry}");
    }
    let (_, active) = call(&app, Method::GET, "/api/sessions/active", None).await;
    assert_eq!(active, json!([]));
}
