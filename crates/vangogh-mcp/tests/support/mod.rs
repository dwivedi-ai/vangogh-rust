//! A real, in-process vangogh-server on a temp workspace (with its external-run endpoints, TODO
//! P8.3.2), plus a person watching the file over the sync socket.

#![allow(dead_code)]

use axum::Router;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;
use vangogh_server::AppState;

pub type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Only ends a hang: far longer than anything takes on a crowded machine.
const WAIT: Duration = Duration::from_secs(60);

// ---- the workspace ---------------------------------------------------------------------------

pub struct VanGogh {
    pub url: String,
    pub state: AppState,
    pub project_id: String,
    pub file_id: String,
    pub login: String,
    pub welcome: String,
    pub home: String,
    _dir: tempfile::TempDir,
}

impl VanGogh {
    /// vangogh-server + the external-run endpoints, with a file "Home" holding two phone screens:
    /// "Login" (with a text "Welcome back") and "Home".
    pub async fn start() -> VanGogh {
        Self::start_with(true).await
    }

    /// `external_runs: false` = a vangogh-server from before the external-run endpoints (they 404
    /// like any unknown route).
    pub async fn start_with(external_runs: bool) -> VanGogh {
        let dir = tempfile::tempdir().unwrap();
        // AI off: external runs need no provider (the agent does the work).
        let state = AppState::open(dir.path()).await.unwrap();
        let project = state.ws.create_project("Shop", "").await.unwrap();
        let file = state.ws.create_file(&project.id, Some("Home")).await.unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = vangogh_server::router(state.clone());
        let app = if external_runs {
            server
        } else {
            let missing = || async {
                let body = json!({ "error": { "code": "not_found", "message": "no such endpoint" } });
                (StatusCode::NOT_FOUND, axum::Json(body)).into_response()
            };
            Router::new()
                .route("/api/files/{id}/runs", axum::routing::post(missing))
                .route("/api/files/{id}/runs/{rid}/{step}", axum::routing::post(missing))
                .fallback_service(server)
        };
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let url = format!("http://{addr}");

        let mut designer = Designer::join(&url, &file.id).await;
        let login = designer.exec("frame.create", json!({"device":"phone","name":"Login"})).await;
        let welcome =
            designer.exec("text.create", json!({"parent": login, "characters":"Welcome back","x":24,"y":64})).await;
        let home = designer.exec("frame.create", json!({"device":"phone","name":"Home","x":500})).await;
        VanGogh { url, state, project_id: project.id, file_id: file.id, login, welcome, home, _dir: dir }
    }

    pub async fn designer(&self) -> Designer {
        Designer::join(&self.url, &self.file_id).await
    }

    pub async fn document(&self) -> Value {
        reqwest::get(format!("{}/api/files/{}/document", self.url, self.file_id)).await.unwrap().json().await.unwrap()
    }

    pub async fn set_policy(&self, policy: Value) {
        let r = reqwest::Client::new()
            .put(format!("{}/api/projects/{}/ai-policy", self.url, self.project_id))
            .json(&policy)
            .send()
            .await
            .unwrap();
        assert!(r.status().is_success(), "{}", r.text().await.unwrap());
    }
}

/// A person in vanGogh: a sync-socket client watching (and reviewing) the file.
pub struct Designer {
    ws: Ws,
    seq: u64,
    pub welcome: Value,
}

impl Designer {
    pub async fn join(url: &str, file_id: &str) -> Designer {
        let ws_url = format!("{}/api/files/{file_id}/sync", url.replacen("http://", "ws://", 1));
        let (mut ws, _) = tokio_tungstenite::connect_async(&ws_url).await.unwrap();
        let welcome = Self::recv_on(&mut ws).await;
        assert_eq!(welcome["type"], "welcome");
        Designer { ws, seq: 100, welcome }
    }

    async fn recv_on(ws: &mut Ws) -> Value {
        loop {
            let msg = tokio::time::timeout(WAIT, ws.next()).await.expect("a message in time").unwrap().unwrap();
            if let Message::Text(t) = msg {
                return serde_json::from_str(&t).unwrap();
            }
        }
    }

    pub async fn recv(&mut self) -> Value {
        Self::recv_on(&mut self.ws).await
    }

    /// Receive until `pred` matches; returns that message.
    pub async fn until(&mut self, mut pred: impl FnMut(&Value) -> bool) -> Value {
        loop {
            let m = self.recv().await;
            if pred(&m) {
                return m;
            }
        }
    }

    pub async fn send(&mut self, v: Value) {
        self.ws.send(Message::Text(v.to_string().into())).await.unwrap();
    }

    /// Run a command as the person; returns the first layer it created.
    pub async fn exec(&mut self, command: &str, args: Value) -> String {
        self.seq += 1;
        let seq = self.seq;
        self.send(json!({"type":"exec","clientSeq":seq,"command":command,"args":args})).await;
        let applied = self.until(|m| m["type"] == "applied" || (m["type"] == "reject" && m["clientSeq"] == seq)).await;
        assert_eq!(applied["type"], "applied", "{command}: {applied}");
        let created = applied["tx"]["ops"]
            .as_array()
            .unwrap()
            .iter()
            .find(|op| op["op"] == "create")
            .map(|op| op["node"]["id"].as_str().unwrap().to_string())
            .unwrap_or_default();
        self.until(|m| m["type"] == "ack" && m["clientSeq"] == seq).await;
        created
    }

    /// Send an `ai.*` review message; returns its ack or reject.
    pub async fn review(&mut self, kind: &str, run_id: &str) -> Value {
        self.seq += 1;
        let seq = self.seq;
        self.send(json!({"type": kind, "clientSeq": seq, "runId": run_id})).await;
        self.until(|m| (m["type"] == "ack" || m["type"] == "reject") && m["clientSeq"] == seq).await
    }
}
