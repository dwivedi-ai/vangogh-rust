//! A transport disappearing between applying and logging must not split a transaction.
use super::support::call;
use axum::http::{Method, StatusCode};
use serde_json::json;
use std::sync::Arc;
use tokio::sync::{Mutex, oneshot};
use vangogh_server::{AppState, docs::DocHub, router};
use vangogh_store::{DocStore, Loaded, Record, Result, Snapshot};

struct Gate {
    entered: oneshot::Sender<()>,
    release: oneshot::Receiver<bool>,
}

struct Delayed {
    store: Arc<dyn DocStore>,
    next: Mutex<Option<Gate>>,
}

#[async_trait::async_trait]
impl DocStore for Delayed {
    async fn append_checked(&self, file: &str, records: Vec<Record>, base: Option<&str>) -> Result<()> {
        let gate = self.next.lock().await.take();
        if let Some(gate) = gate {
            gate.entered.send(()).unwrap();
            if !gate.release.await.unwrap() {
                return Err(vangogh_store::Error::Unavailable("fixture disk full".into()));
            }
        }
        self.store.append_checked(file, records, base).await
    }

    async fn load(&self, file: &str) -> Result<Loaded> {
        self.store.load(file).await
    }
    async fn snapshot_revision(&self, file: &str) -> Result<String> {
        self.store.snapshot_revision(file).await
    }
    async fn put_snapshot_checked(&self, file: &str, s: Snapshot, guard: Option<(&str, bool)>) -> Result<()> {
        self.store.put_snapshot_checked(file, s, guard).await
    }
    async fn session_counter(&self, file: &str) -> Result<Option<u32>> {
        self.store.session_counter(file).await
    }
    async fn set_session_counter(&self, file: &str, next: u32) -> Result<()> {
        self.store.set_session_counter(file, next).await
    }
    async fn purge(&self, file: &str) -> Result<()> {
        self.store.purge(file).await
    }
}

async fn disconnect(restore: bool, writable: bool) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = AppState::open(dir.path()).await.unwrap();
    let store = Arc::new(Delayed { store: app.storage.docs.clone(), next: Mutex::new(None) });
    app.storage.docs = store.clone();
    app.hub = DocHub::new(app.ws.clone(), &app.storage, app.registry.clone());
    let project = app.ws.create_project("Local", "").await.unwrap();
    let file = app.ws.create_file(&project.id, Some("Checkout")).await.unwrap().id;
    let doc = app.hub.open(&file).await.unwrap();
    let session = app.hub.join(&doc).await.session;
    let screen = json!({"device":"phone"});
    app.hub.exec(&doc, session, "frame.create", screen.clone(), None).await.unwrap();
    let router = router(app.clone());
    let base = format!("/api/files/{file}");
    let (path, body) = if restore {
        let (_, saved) = call(&router, Method::POST, &format!("{base}/versions"), None).await;
        let version = saved["version"]["id"].as_str().unwrap();
        app.hub.exec(&doc, session, "frame.create", screen.clone(), None).await.unwrap();
        (format!("{base}/versions/{version}/restore"), json!({"session":session}))
    } else {
        let (status, task) = call(
            &router,
            Method::POST,
            &format!("{base}/runs"),
            Some(json!({"prompt":"Add a rectangle","scope":["1:1"],"agent":{"name":"local"}})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{task}");
        let id = task["runId"].as_str().unwrap();
        let draw = json!({"name":"shape_createRectangle", "input":{"parent":"1:1","x":1,"y":1,"w":50,"h":40}});
        let (status, _) =
            call(&router, Method::POST, &format!("{base}/runs/{id}/calls"), Some(json!({"calls":[draw]}))).await;
        assert_eq!(status, StatusCode::OK);
        let (_, end) =
            call(&router, Method::POST, &format!("{base}/runs/{id}/finish"), Some(json!({"summary":"Created"}))).await;
        assert_eq!(end["run"]["status"], "awaitingReview", "{end}");
        (format!("{base}/sessions/{session}/decision"), json!({"runId":id, "kind":"accept"}))
    };
    let nodes = app.hub.document(&doc).await.nodes;
    let next = store.load(&file).await.unwrap().next_lsn();
    let (entered, blocked) = oneshot::channel();
    let (release, gate) = oneshot::channel();
    *store.next.lock().await = Some(Gate { entered, release: gate });
    let request = tokio::spawn(async move { call(&router, Method::POST, &path, Some(body)).await });
    tokio::time::timeout(crate::support::HANG, blocked).await.unwrap().unwrap();
    request.abort();
    assert!(request.await.unwrap_err().is_cancelled());
    release.send(writable).expect("disconnection must not cancel the append");
    tokio::time::timeout(crate::support::HANG, app.wait_for_writes()).await.unwrap();
    assert_eq!(store.load(&file).await.unwrap().next_lsn(), next + u64::from(writable));
    if writable {
        assert_ne!(nodes, app.hub.document(&doc).await.nodes);
        app.hub.undo_redo_with(&doc, session, false, None).await.unwrap();
    }
    assert_eq!(nodes, app.hub.document(&doc).await.nodes);
    // Either rollback or Undo leaves a contiguous log for the next manual edit.
    app.hub.exec(&doc, session, "frame.create", screen, None).await.unwrap();
    app.hub.versions.flush().await;
}

#[tokio::test]
async fn dropped_decision_request_still_finishes_or_rolls_back() {
    for writable in [true, false] {
        disconnect(false, writable).await;
    }
}

#[tokio::test]
async fn dropped_restore_request_still_finishes_or_rolls_back() {
    for writable in [true, false] {
        disconnect(true, writable).await;
    }
}
