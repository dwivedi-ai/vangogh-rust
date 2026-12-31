//! Helpers shared by the integration tests (each test binary uses some of them).
#![allow(dead_code)]

use std::path::PathBuf;
use std::time::Duration;

/// The workspace at `root` as the server opens it at launch (`main`: a canonical root).
pub async fn open_workspace(root: &std::path::Path, launch_override: bool) -> vangogh_server::workspace::Workspace {
    vangogh_server::workspace::Workspace::launch(root.canonicalize().unwrap(), launch_override, None).await.unwrap()
}

/// How long a test waits for something before it says it never came. It only ends a hang, so it is
/// far longer than anything takes on a crowded machine; a test that passes never waits it out.
pub const HANG: Duration = Duration::from_secs(60);

/// Poll `check` until it holds ([`HANG`] at most), instead of sleeping a fixed time and hoping.
pub async fn wait_for(what: &str, mut check: impl AsyncFnMut() -> bool) {
    let started = std::time::Instant::now();
    while !check().await {
        assert!(started.elapsed() < HANG, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

/// Observe the automatic save before running the shutdown barrier. Truncation
/// precedes the manifest commit. Even an unedited socket queues "last opened".
pub async fn wait_for_snapshot(state: &vangogh_server::AppState, file_id: &str) -> PathBuf {
    let (snapshot, oplog) = state.ws.file_paths(file_id).await.unwrap();
    wait_for("an empty op log", async || std::fs::metadata(&oplog).is_ok_and(|m| m.is_file() && m.len() == 0)).await;
    state.hub.flush_all().await.unwrap();
    snapshot
}

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use futures::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;
use vangogh_ai::messages::Turn;

pub type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

pub async fn call(app: &axum::Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let (status, bytes) = call_raw(app, method, uri, body).await;
    let v = if bytes.is_empty() { Value::Null } else { serde_json::from_slice(&bytes).unwrap() };
    (status, v)
}

pub async fn call_raw(app: &axum::Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Vec<u8>) {
    let mut req = Request::builder().method(method).uri(uri);
    let body = match body {
        Some(b) => {
            req = req.header("content-type", "application/json");
            Body::from(b.to_string())
        }
        None => Body::empty(),
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status();
    (status, res.into_body().collect().await.unwrap().to_bytes().to_vec())
}

pub async fn recv(ws: &mut Ws) -> Value {
    loop {
        let msg = tokio::time::timeout(HANG, ws.next()).await.expect("message in time").unwrap().unwrap();
        if let Message::Text(t) = msg {
            return serde_json::from_str(&t).unwrap();
        }
    }
}

pub async fn send(ws: &mut Ws, v: Value) {
    ws.send(Message::Text(v.to_string().into())).await.unwrap();
}

pub async fn until(ws: &mut Ws, pred: impl Fn(&Value) -> bool) -> Value {
    loop {
        let m = recv(ws).await;
        if pred(&m) {
            return m;
        }
    }
}

pub fn tool_turn(id: &str, name: &str, input: Value) -> Turn {
    Turn {
        content: vec![json!({"type":"tool_use","id":id,"name":name,"input":input})],
        kind: vangogh_ai::messages::TurnKind::Tools,
        session_id: Some("claude-session-1".into()),
        ..Default::default()
    }
}

pub async fn json_request(app: &axum::Router, method: &str, uri: &str, body: Option<Value>) -> (u16, Value) {
    use tower::ServiceExt;
    let req = axum::http::Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map_or_else(axum::body::Body::empty, |b| axum::body::Body::from(b.to_string()));
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    let bytes = http_body_util::BodyExt::collect(res.into_body()).await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}
