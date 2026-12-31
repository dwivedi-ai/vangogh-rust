//! Version history in the server (S4.4b): the hooks that record versions, the REST contract,
//! restore as one undoable change, and purge.

use crate::support;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use support::wait_for;
use support::{Ws, call, call_raw, recv, send, tool_turn, until};
use vangogh_adapters::FakeProvider;
use vangogh_ai::Provider;
use vangogh_ai::messages::Turn;
use vangogh_doc::Op;
use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};
use vangogh_server::ai::AdapterConfig;
use vangogh_server::{AppState, router};

/// A valid 2×1 PNG: a red and a blue pixel.
const PNG_2X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00,
    0x02, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x7B, 0x40, 0xE8, 0xDD, 0x00, 0x00, 0x00, 0x0F, 0x49,
    0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xC0, 0xC0, 0xF0, 0x1F, 0x00, 0x07, 0x00, 0x01, 0xFF, 0x7E,
    0x08, 0xB1, 0xD0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn heading(text: &str, summary: &str) -> Vec<Turn> {
    vec![
        tool_turn("a", "text_create", json!({"parent": "1:1", "characters": text, "x": 24, "y": 64})),
        tool_turn("b", "finish", json!({"summary": summary})),
    ]
}

struct Served {
    _dir: tempfile::TempDir,
    state: AppState,
    app: axum::Router,
    url: String,
    project: String,
    file: String,
}

async fn serve(turns: Vec<Turn>) -> Served {
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("V", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    let url = format!("ws://{addr}/api/files/{}/sync", f.id);
    Served { _dir: dir, state, app, url, project: p.id, file: f.id }
}

impl Served {
    async fn versions(&self) -> Vec<Value> {
        self.state.hub.versions.flush().await;
        let (s, page) =
            call(&self.app, Method::GET, &format!("/api/files/{}/versions?limit=200", self.file), None).await;
        assert_eq!(s, StatusCode::OK, "{page}");
        page["versions"].as_array().unwrap().clone()
    }

    async fn connect(&self) -> (Ws, u32) {
        let (mut ws, _) = tokio_tungstenite::connect_async(&self.url).await.unwrap();
        let welcome = recv(&mut ws).await;
        (ws, welcome["sessionId"].as_u64().unwrap() as u32)
    }

    async fn run(&self, ws: &mut Ws, seq: u64, extra: Value) -> String {
        let mut msg = json!({"type":"ai.run","clientSeq":seq,"prompt":"Add a heading","scope":["1:1"]});
        msg.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        send(ws, msg).await;
        let started = until(ws, |m| m["type"] == "ai.started").await;
        started["runId"].as_str().unwrap().to_string()
    }
}

/// The hooks: a person's edits become a checkpoint when they accept a run (first, so the run's
/// version holds the run's changes only); the accept is exactly one version by vanGogh AI with the
/// accepter as co-author; an Apply-mode run is one version too; nothing changed = no version.
#[tokio::test]
async fn accepted_and_applied_runs_each_record_one_version() {
    let mut turns = heading("Welcome back", "Added a heading.");
    turns.extend(heading("Second", "Added another heading."));
    let s = serve(turns).await;
    let (mut ws, _) = s.connect().await;
    send(&mut ws, json!({"type":"exec","clientSeq":1,"command":"frame.create","args":{"device":"phone"}})).await;
    until(&mut ws, |m| m["type"] == "ack").await;
    assert!(s.versions().await.is_empty(), "no version until the person stops or something is accepted");

    let run = s.run(&mut ws, 2, json!({})).await;
    until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] == "awaitingReview").await;
    assert!(s.versions().await.is_empty(), "a suggestion is not a version");
    send(&mut ws, json!({"type":"ai.accept","clientSeq":3,"runId":run})).await;
    until(&mut ws, |m| m["type"] == "ack").await;
    let changed = until(&mut ws, |m| m["type"] == "versions.changed").await;
    assert_eq!(changed["fileId"], s.file);
    let v = s.versions().await;
    assert_eq!(v.len(), 2, "{v:#?}");
    assert_eq!(v[1]["kind"], json!({"type":"checkpoint","reason":"idle"}), "the person's frame first");
    assert_eq!(v[1]["author"]["name"], "You");
    let accepted = &v[0];
    assert_eq!(accepted["kind"]["type"], "runAccepted");
    assert_eq!(accepted["kind"]["runId"], run);
    assert_eq!(accepted["kind"]["acceptedBy"]["name"], "You");
    assert_eq!(accepted["summary"], "Added a heading.");
    assert_eq!(accepted["author"]["name"], format!("vanGogh AI · run {run}"));
    assert_eq!(accepted["coAuthors"], json!([{"name":"You","email":""}]));
    let (_, cmp) = call(
        &s.app,
        Method::GET,
        &format!("/api/files/{}/versions/{}/compare", s.file, accepted["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(cmp["layers"], json!({"added":1,"removed":0,"changed":0}), "the heading only: {cmp}");

    // Apply mode (the policy allows it): the run commits itself, and that is one version.
    let (st, _) =
        call(&s.app, Method::PUT, &format!("/api/projects/{}/ai-policy", s.project), Some(json!({"allowApply": true})))
            .await;
    assert_eq!(st, StatusCode::OK);
    let run2 = s.run(&mut ws, 4, json!({"mode":"apply"})).await;
    until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] == "applied").await;
    let v = s.versions().await;
    assert_eq!(v.len(), 3);
    assert_eq!(v[0]["kind"], json!({"type":"runApplied","runId":run2,"sessionId":v[0]["kind"]["sessionId"]}));
    assert_eq!(v[0]["coAuthors"], json!([]));

    // Nothing changed since: saving records nothing new, leaving records nothing.
    let (st, saved) = call(&s.app, Method::POST, &format!("/api/files/{}/versions", s.file), None).await;
    assert_eq!(
        (st, saved["created"].clone(), saved["version"]["id"].clone()),
        (StatusCode::OK, json!(false), v[0]["id"].clone())
    );
}

/// A person's edits become a version after a quiet period, and when they leave the file.
#[tokio::test]
async fn idle_and_close_checkpoints() {
    let s = serve(vec![]).await;
    s.state.hub.versions.set_idle(Duration::from_secs(600));
    let (mut ws, _) = s.connect().await;
    for seq in 1..=3 {
        send(&mut ws, json!({"type":"exec","clientSeq":seq,"command":"frame.create","args":{"device":"phone"}})).await;
        until(&mut ws, |m| m["type"] == "ack").await;
    }
    assert_eq!(s.versions().await.len(), 0, "nothing while the quiet period lasts");
    s.state.hub.versions.set_idle(Duration::from_millis(1));
    until(&mut ws, |m| m["type"] == "versions.changed").await;
    let v = s.versions().await;
    assert_eq!(v.len(), 1, "three quick edits, one checkpoint");
    assert_eq!((v[0]["kind"]["reason"].clone(), v[0]["summary"].clone()), (json!("idle"), json!("Checkpoint")));

    s.state.hub.versions.set_idle(Duration::from_secs(600));
    send(&mut ws, json!({"type":"exec","clientSeq":9,"command":"frame.create","args":{"device":"phone"}})).await;
    until(&mut ws, |m| m["type"] == "ack").await;
    ws.close(None).await.unwrap();
    drop(ws);
    let app = s.app.clone();
    let file = s.file.clone();
    wait_for("the close checkpoint", async || {
        let (_, page) = call(&app, Method::GET, &format!("/api/files/{file}/versions"), None).await;
        page["versions"].as_array().unwrap().len() == 2
    })
    .await;
    assert_eq!(s.versions().await[0]["kind"], json!({"type":"checkpoint","reason":"close"}));
}

/// The REST contract: list with paging, get, content, images, compare, names, errors.
#[tokio::test]
async fn endpoints() {
    let s = serve(vec![]).await;
    let (f, p, app) = (s.file.clone(), s.project.clone(), s.app.clone());
    let d = s.state.hub.open(&f).await.unwrap();
    let session = s.state.hub.join(&d).await.session;
    let frame = NodeId::new(session, 1);
    let mut ids = vec![];
    for (i, name) in ["One", "Two", "Three"].iter().enumerate() {
        let id = NodeId::new(session, 1 + i as u32);
        let parent = if i == 0 { NodeId::new(0, 1) } else { frame };
        let n = Node::new(
            id,
            if i == 0 { NodeKind::Frame } else { NodeKind::Rectangle },
            Some(parent),
            if i == 2 { FractionalIndex::after(&FractionalIndex::first()) } else { FractionalIndex::first() },
            *name,
        );
        s.state.hub.apply_ops(&d, session, vec![Op::create(n)], "add").await.unwrap();
        let (st, saved) =
            call(&app, Method::POST, &format!("/api/files/{f}/versions"), Some(json!({"name": format!("v{i}")}))).await;
        assert_eq!((st, saved["created"].clone()), (StatusCode::CREATED, json!(true)), "{saved}");
        assert_eq!(saved["version"]["kind"], json!({"type":"manual"}));
        assert_eq!(saved["version"]["tags"][0]["name"], format!("v{i}"));
        ids.push(saved["version"]["id"].as_str().unwrap().to_string());
    }
    // Paging: newest first, `next` continues.
    let (_, page) = call(&app, Method::GET, &format!("/api/files/{f}/versions?limit=2"), None).await;
    let got: Vec<&str> = page["versions"].as_array().unwrap().iter().map(|v| v["id"].as_str().unwrap()).collect();
    assert_eq!(got, [ids[2].as_str(), ids[1].as_str()]);
    let next = page["next"].as_str().unwrap();
    let (_, page2) = call(&app, Method::GET, &format!("/api/files/{f}/versions?limit=2&after={next}"), None).await;
    assert_eq!((page2["versions"][0]["id"].as_str().unwrap(), page2["next"].clone()), (ids[0].as_str(), Value::Null));
    let (_, proj) = call(&app, Method::GET, &format!("/api/projects/{p}/versions?file={f}"), None).await;
    assert_eq!(proj["versions"].as_array().unwrap().len(), 3);
    assert_eq!(proj["versions"][0]["changes"], json!([{"path": format!("{f}.vangogh"), "change": "modified"}]));
    // One version, its content (a document that parses), and a comparison with its parent.
    let (st, one) = call(&app, Method::GET, &format!("/api/files/{f}/versions/{}", ids[1]), None).await;
    assert_eq!((st, one["summary"].clone()), (StatusCode::OK, json!("v1")));
    let (st, bytes) = call_raw(&app, Method::GET, &format!("/api/files/{f}/versions/{}/content", ids[1]), None).await;
    assert_eq!(st, StatusCode::OK);
    let doc = vangogh_io::parse_document(std::str::from_utf8(&bytes).unwrap(), "v1").unwrap();
    assert!(doc.get(NodeId::new(session, 2)).is_some() && doc.get(NodeId::new(session, 3)).is_none());
    let (_, cmp) = call(&app, Method::GET, &format!("/api/files/{f}/versions/{}/compare", ids[2]), None).await;
    assert_eq!(cmp["against"], ids[1]);
    assert_eq!(cmp["layers"], json!({"added":1,"removed":0,"changed":0}));
    assert_eq!(cmp["files"], json!([{"path": format!("{f}.vangogh"), "change": "modified"}]));
    let (_, first) = call(&app, Method::GET, &format!("/api/files/{f}/versions/{}/compare", ids[0]), None).await;
    assert_eq!((first["against"].clone(), first["files"][0]["change"].clone()), (Value::Null, json!("added")));
    s.state.hub.apply_ops(&d, session, vec![Op::set(frame, "name", "Renamed")], "rename").await.unwrap();
    let (_, live) =
        call(&app, Method::GET, &format!("/api/files/{f}/versions/{}/compare?against=live", ids[0]), None).await;
    assert_eq!(live["layers"], json!({"added":0,"removed":2,"changed":1}), "{live}");
    // Named versions: per file and per project; rename; delete.
    let (_, names) = call(&app, Method::GET, &format!("/api/files/{f}/named-versions"), None).await;
    assert_eq!(names.as_array().unwrap().len(), 3);
    let tag = names[0]["id"].as_str().unwrap().to_string();
    let (st, renamed) = call(
        &app,
        Method::PATCH,
        &format!("/api/projects/{p}/named-versions/{tag}"),
        Some(json!({"name":"Client review"})),
    )
    .await;
    assert_eq!(
        (st, renamed["name"].clone(), renamed["id"].clone()),
        (StatusCode::OK, json!("Client review"), json!(tag))
    );
    let (st, _) = call(&app, Method::DELETE, &format!("/api/projects/{p}/named-versions/{tag}"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (st, named) = call(
        &app,
        Method::POST,
        &format!("/api/projects/{p}/named-versions"),
        Some(json!({"version": ids[0], "name": "First", "description": "the start"})),
    )
    .await;
    assert_eq!(
        (st, named["version"].clone(), named["description"].clone()),
        (StatusCode::CREATED, json!(ids[0]), json!("the start"))
    );
    let (_, all) = call(&app, Method::GET, &format!("/api/projects/{p}/named-versions"), None).await;
    assert_eq!(all.as_array().unwrap().len(), 3);
    // Errors.
    let unknown = "0".repeat(40);
    let (st, e) = call(&app, Method::GET, &format!("/api/files/{f}/versions/{unknown}"), None).await;
    assert_eq!((st, e["error"]["code"].clone()), (StatusCode::NOT_FOUND, json!("not_found")));
    let (st, _) = call(&app, Method::GET, &format!("/api/files/{f}/versions/{}/images/nothex", ids[0]), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) =
        call(&app, Method::GET, &format!("/api/files/{f}/versions/{}/images/{}", ids[0], "a".repeat(64)), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) =
        call(&app, Method::POST, &format!("/api/files/{f}/versions/{}/restore", ids[0]), Some(json!({}))).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "restore needs the editing session");
    let (st, e) =
        call(&app, Method::POST, &format!("/api/files/{f}/versions/{}/restore", ids[0]), Some(json!({"session": 999})))
            .await;
    assert_eq!((st, e["error"]["code"].clone()), (StatusCode::CONFLICT, json!("no_session")));
    let (st, _) = call(&app, Method::GET, "/api/files/nope/versions", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

/// Restore puts back images the image store no longer has, and serves them for previews.
#[tokio::test]
async fn restore_brings_back_images_and_records_a_restore_version() {
    let s = serve(vec![]).await;
    let (f, app) = (s.file.clone(), s.app.clone());
    let d = s.state.hub.open(&f).await.unwrap();
    let session = s.state.hub.join(&d).await.session;
    let png = PNG_2X1.to_vec();
    let blobs = s.state.ws.blobs_dir(&f).await.unwrap();
    let project = s.state.ws.project_of_file(&f).await.unwrap();
    let info = vangogh_server::blobs::put(&*s.state.storage.blobs, &project, &png).await.unwrap();
    let rect = NodeId::new(session, 1);
    let mut n = Node::new(rect, NodeKind::Rectangle, Some(NodeId::new(0, 1)), FractionalIndex::first(), "Photo");
    n.fills = vec![serde_json::from_value(json!({"type":"image","hash": info.hash, "width": 2, "height": 1})).unwrap()];
    s.state.hub.apply_ops(&d, session, vec![Op::create(n)], "photo").await.unwrap();
    let (_, saved) = call(&app, Method::POST, &format!("/api/files/{f}/versions"), None).await;
    let vid = saved["version"]["id"].as_str().unwrap().to_string();
    s.state.hub.apply_ops(&d, session, vec![Op::Delete { id: rect }], "delete").await.unwrap();
    std::fs::remove_file(blobs.join(&info.hash)).unwrap(); // collected meanwhile
    let (st, bytes) =
        call_raw(&app, Method::GET, &format!("/api/files/{f}/versions/{vid}/images/{}", info.hash), None).await;
    assert_eq!((st, bytes.as_slice()), (StatusCode::OK, png.as_slice()));
    let (st, r) =
        call(&app, Method::POST, &format!("/api/files/{f}/versions/{vid}/restore"), Some(json!({"session": session})))
            .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["layers"], json!({"added":1,"removed":0,"changed":0}));
    assert_eq!(r["version"]["kind"], json!({"type":"restore","from": vid}));
    assert_eq!(r["canUndo"], true);
    assert!(r["txId"].is_string());
    assert_eq!(std::fs::read(blobs.join(&info.hash)).unwrap(), png, "the image is back");
    // The person's delete became a version of its own before the restore.
    let v = s.versions().await;
    let kinds: Vec<&str> = v.iter().map(|v| v["kind"]["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["restore", "checkpoint", "manual"]);
    // Restoring again changes nothing.
    let (_, again) =
        call(&app, Method::POST, &format!("/api/files/{f}/versions/{vid}/restore"), Some(json!({"session": session})))
            .await;
    assert_eq!((again["txId"].clone(), again["version"].clone()), (Value::Null, Value::Null));
}

#[tokio::test]
async fn restoring_a_version_requires_only_the_images_in_the_planned_result() {
    let s = serve(vec![]).await;
    let file = &s.file;
    let d = s.state.hub.open(file).await.unwrap();
    let session = s.state.hub.join(&d).await.session;
    let available = vangogh_server::blobs::put(&*s.state.storage.blobs, &s.project, PNG_2X1).await.unwrap();
    let missing = "a".repeat(64);
    let mut screens = Vec::new();
    for (i, hash) in [&available.hash, &missing].into_iter().enumerate() {
        let result = s
            .state
            .hub
            .exec(
                &d,
                session,
                "frame.create",
                json!({"device":"phone","x":i*500,"y":0,"name":format!("Screen {i}")}),
                None,
            )
            .await
            .unwrap();
        let screen = result.select.unwrap()[0];
        screens.push(screen);
        let image = NodeId::new(session, 100 + i as u32);
        let mut node = Node::new(image, NodeKind::Rectangle, Some(screen), FractionalIndex::first(), "Photo");
        node.fills = vec![serde_json::from_value(json!({"type":"image","hash":hash,"width":2,"height":1})).unwrap()];
        s.state.hub.apply_ops(&d, session, vec![Op::create(node)], "photo").await.unwrap();
    }
    let uri = format!("/api/files/{file}/versions");
    let (_, saved) = call(&s.app, Method::POST, &uri, None).await;
    let base = format!("{uri}/{}", saved["version"]["id"].as_str().unwrap());
    let first = format!("{base}/screens/{}", screens[0]);
    let second = format!("{base}/screens/{}", screens[1]);
    let blob = s.state.ws.blobs_dir(file).await.unwrap().join(&available.hash);
    s.state.hub.exec(&d, session, "node.delete", json!({"ids":screens}), None).await.unwrap();
    std::fs::remove_file(&blob).unwrap();

    let (st, _) = call(&s.app, Method::GET, &first, None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(!blob.exists(), "preview must not publish anything");
    let restore = async |path: &str| {
        call(&s.app, Method::POST, &format!("{path}/restore"), Some(json!({"session":session}))).await
    };
    let (status, response) = restore(&first).await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert_eq!(std::fs::read(blob).unwrap(), PNG_2X1);
    let current = s.state.hub.document(&d).await;
    assert!(current.nodes.contains_key(&screens[0]));
    assert!(!current.nodes.contains_key(&screens[1]));
    let history = s.versions().await;
    for path in [&second, &base] {
        let (st, error) = restore(path).await;
        assert_eq!(st, StatusCode::CONFLICT, "{error}");
        assert!(error.to_string().contains("missing_revision"), "{error}");
        assert_eq!(s.state.hub.document(&d).await, current);
        assert_eq!(s.versions().await, history);
    }
}

/// Every file of a directory, raw and zlib-inflated, as one byte haystack per file.
fn contents(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = vec![];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(p) = stack.pop() {
        if p.is_dir() {
            stack.extend(std::fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
        } else {
            let raw = std::fs::read(&p).unwrap();
            let mut inflated = vec![];
            let _ = std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(raw.as_slice()), &mut inflated);
            out.push((p, [raw, inflated].concat()));
        }
    }
    out
}

fn mentions(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

/// Purge through the API: the version, its name and its unique content leave no trace in the
/// repository; later versions get new ids; clients are told.
#[tokio::test]
async fn purge_leaves_no_trace() {
    let s = serve(vec![]).await;
    let (f, p, app) = (s.file.clone(), s.project.clone(), s.app.clone());
    let d = s.state.hub.open(&f).await.unwrap();
    let session = s.state.hub.join(&d).await.session;
    let (mut ws, _) = s.connect().await;
    let id = NodeId::new(session, 1);
    let page = NodeId::new(0, 1);
    let add = |name: &str| Op::create(Node::new(id, NodeKind::Frame, Some(page), FractionalIndex::first(), name));
    s.state.hub.apply_ops(&d, session, vec![add("Kept")], "a").await.unwrap();
    call(&app, Method::POST, &format!("/api/files/{f}/versions"), None).await;
    s.state.hub.apply_ops(&d, session, vec![Op::set(id, "name", "Secret-Layer-7f3a")], "b").await.unwrap();
    let (_, secret) =
        call(&app, Method::POST, &format!("/api/files/{f}/versions"), Some(json!({"name":"Secret-Name-91c2"}))).await;
    s.state.hub.apply_ops(&d, session, vec![Op::set(id, "name", "Later")], "c").await.unwrap();
    let (_, later) = call(&app, Method::POST, &format!("/api/files/{f}/versions"), None).await;
    let git = s._dir.path().join("V/.vangogh/versions.git");
    assert!(contents(&git).iter().any(|(_, c)| mentions(c, "Secret-Layer-7f3a")), "the scan sees it before");

    let secret_id = secret["version"]["id"].as_str().unwrap();
    let (st, purged) = call(&app, Method::DELETE, &format!("/api/projects/{p}/versions/{secret_id}"), None).await;
    assert_eq!(st, StatusCode::OK, "{purged}");
    assert_eq!(purged["removed"], secret_id);
    assert_eq!(purged["namesRemoved"].as_array().unwrap().len(), 1);
    assert_eq!(purged["rewritten"][0][0], later["version"]["id"]);
    until(&mut ws, |m| m["type"] == "versions.changed").await;
    for (path, c) in contents(&git) {
        for needle in ["Secret-Layer-7f3a", "Secret-Name-91c2", secret_id] {
            assert!(!mentions(&c, needle), "{needle} is still in {}", path.display());
        }
    }
    let v = s.versions().await;
    assert_eq!(v.len(), 2);
    assert_eq!(v[0]["id"], purged["rewritten"][0][1]);
    let (st, _) = call(&app, Method::GET, &format!("/api/files/{f}/versions/{secret_id}"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

mod round_trip {
    use super::*;
    use proptest::prelude::*;

    /// One random edit; `pick`s choose among the layers that exist when it runs.
    #[derive(Debug, Clone)]
    enum Edit {
        Create { kind: u8, parent: usize },
        Page,
        Rename { pick: usize, name: String },
        Opacity { pick: usize, value: f32 },
        Fill { pick: usize, rgb: (u8, u8, u8) },
        Resize { pick: usize, w: u16, h: u16 },
        Translate { pick: usize, x: i16, y: i16 },
        Move { pick: usize, parent: usize, first: bool },
        Delete { pick: usize },
    }

    fn edit() -> impl Strategy<Value = Edit> {
        prop_oneof![
            3 => (0u8..3, any::<usize>()).prop_map(|(kind, parent)| Edit::Create { kind, parent }),
            1 => Just(Edit::Page),
            1 => (any::<usize>(), "[a-zA-Z ]{0,12}").prop_map(|(pick, name)| Edit::Rename { pick, name }),
            1 => (any::<usize>(), 0.0f32..=1.0).prop_map(|(pick, value)| Edit::Opacity { pick, value }),
            1 => (any::<usize>(), any::<(u8, u8, u8)>()).prop_map(|(pick, rgb)| Edit::Fill { pick, rgb }),
            1 => (any::<usize>(), 1u16..2000, 1u16..2000).prop_map(|(pick, w, h)| Edit::Resize { pick, w, h }),
            1 => (any::<usize>(), any::<i16>(), any::<i16>()).prop_map(|(pick, x, y)| Edit::Translate { pick, x, y }),
            2 => (any::<usize>(), any::<usize>(), any::<bool>()).prop_map(|(pick, parent, first)| Edit::Move { pick, parent, first }),
            1 => any::<usize>().prop_map(|pick| Edit::Delete { pick }),
        ]
    }

    /// The ops of `e` on `doc` (None when it picks nothing that can take it).
    fn ops(e: &Edit, doc: &vangogh_schema::Document, next: &mut impl FnMut() -> NodeId) -> Option<Vec<Op>> {
        let layers: Vec<&Node> = doc
            .nodes
            .values()
            .map(|n| &**n)
            .filter(|n| !matches!(n.kind, NodeKind::Document | NodeKind::Page))
            .collect();
        let containers: Vec<&Node> =
            doc.nodes.values().map(|n| &**n).filter(|n| matches!(n.kind, NodeKind::Page | NodeKind::Frame)).collect();
        let last_child = |p: NodeId| {
            let mut kids: Vec<&Node> = doc.nodes.values().map(|n| &**n).filter(|n| n.parent == Some(p)).collect();
            kids.sort_by(|a, b| (&a.index, a.id).cmp(&(&b.index, b.id)));
            kids.last().map(|n| n.index.clone())
        };
        let first_child = |p: NodeId| {
            let mut kids: Vec<&Node> = doc.nodes.values().map(|n| &**n).filter(|n| n.parent == Some(p)).collect();
            kids.sort_by(|a, b| (&a.index, a.id).cmp(&(&b.index, b.id)));
            kids.first().map(|n| n.index.clone())
        };
        let pick = |i: usize| (!layers.is_empty()).then(|| layers[i % layers.len()]);
        Some(match e {
            Edit::Create { kind, parent } => {
                let p = containers[parent % containers.len()];
                let kind = [NodeKind::Frame, NodeKind::Rectangle, NodeKind::Ellipse][*kind as usize];
                let index = last_child(p.id).map_or_else(FractionalIndex::first, |i| FractionalIndex::after(&i));
                let mut n = Node::new(next(), kind, Some(p.id), index, "Layer");
                n.size = vangogh_schema::Size { w: 100.0, h: 50.0 };
                vec![Op::create(n)]
            }
            Edit::Page => {
                let index = last_child(vangogh_schema::ROOT_ID)
                    .map_or_else(FractionalIndex::first, |i| FractionalIndex::after(&i));
                vec![Op::create(Node::new(next(), NodeKind::Page, Some(vangogh_schema::ROOT_ID), index, "Page"))]
            }
            Edit::Rename { pick: i, name } => vec![Op::set(pick(*i)?.id, "name", name)],
            Edit::Opacity { pick: i, value } => vec![Op::set(pick(*i)?.id, "opacity", value)],
            Edit::Fill { pick: i, rgb } => {
                let color = vangogh_schema::Color {
                    r: rgb.0 as f32 / 255.0,
                    g: rgb.1 as f32 / 255.0,
                    b: rgb.2 as f32 / 255.0,
                    a: 1.0,
                };
                vec![Op::set(
                    pick(*i)?.id,
                    "fills",
                    vec![vangogh_schema::Paint::Solid { color, opacity: 1.0, visible: true }],
                )]
            }
            Edit::Resize { pick: i, w, h } => {
                vec![Op::set(pick(*i)?.id, "size", vangogh_schema::Size { w: *w as f64, h: *h as f64 })]
            }
            Edit::Translate { pick: i, x, y } => {
                let n = pick(*i)?;
                let t = n.transform.translation();
                let moved = n.transform.with_translation(vangogh_geometry::Vec2::new(t.x + *x as f64, t.y + *y as f64));
                vec![Op::set(n.id, "transform", moved)]
            }
            Edit::Move { pick: i, parent, first } => {
                let n = pick(*i)?;
                let p = containers[parent % containers.len()];
                let index = if *first {
                    first_child(p.id).map_or_else(FractionalIndex::first, |i| FractionalIndex::before(&i))
                } else {
                    last_child(p.id).map_or_else(FractionalIndex::first, |i| FractionalIndex::after(&i))
                };
                vec![Op::Move { id: n.id, parent: p.id, index }]
            }
            Edit::Delete { pick: i } => vec![Op::Delete { id: pick(*i)?.id }],
        })
    }

    async fn edit_all(s: &Served, d: &vangogh_server::docs::OpenDoc, session: u32, edits: &[Edit], counter: &mut u32) {
        for e in edits {
            let doc = s.state.hub.document(d).await;
            let mut next = || {
                *counter += 1;
                NodeId::new(session, *counter)
            };
            if let Some(ops) = ops(e, &doc, &mut next) {
                // Edits the document refuses (a cycle, a page in a frame…) change nothing.
                let _ = s.state.hub.apply_ops(d, session, ops, "edit").await;
            }
        }
    }

    fn nodes(doc: &vangogh_schema::Document) -> Vec<(NodeId, Node)> {
        doc.nodes.iter().map(|(id, n)| (*id, (**n).clone())).collect()
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

        /// Random edits → save → more edits → restore: the document is the saved one exactly;
        /// undoing the restore gives back the document from just before it.
        #[test]
        fn restore_round_trips(before in prop::collection::vec(edit(), 1..25), after in prop::collection::vec(edit(), 1..25)) {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(async {
                let s = serve(vec![]).await;
                let (f, app) = (s.file.clone(), s.app.clone());
                let d = s.state.hub.open(&f).await.unwrap();
                let session = s.state.hub.join(&d).await.session;
                let mut counter = 0;
                edit_all(&s, &d, session, &before, &mut counter).await;
                let saved = s.state.hub.document(&d).await;
                let (_, v) = call(&app, Method::POST, &format!("/api/files/{f}/versions"), None).await;
                let vid = v["version"]["id"].as_str().unwrap().to_string();
                // The version holds exactly what was saved.
                let (_, bytes) = call_raw(&app, Method::GET, &format!("/api/files/{f}/versions/{vid}/content"), None).await;
                let stored = vangogh_io::parse_document(std::str::from_utf8(&bytes).unwrap(), "v").unwrap();
                assert_eq!(nodes(stored.document()), nodes(&saved));

                edit_all(&s, &d, session, &after, &mut counter).await;
                let pre = s.state.hub.document(&d).await;
                let (st, r) = call(&app, Method::POST, &format!("/api/files/{f}/versions/{vid}/restore"), Some(json!({"session": session}))).await;
                assert_eq!(st, StatusCode::OK, "{r}");
                assert_eq!(nodes(&s.state.hub.document(&d).await), nodes(&saved), "restored");
                if r["txId"].is_string() {
                    s.state.hub.undo_redo_with(&d, session, false, None).await.unwrap();
                }
                assert_eq!(nodes(&s.state.hub.document(&d).await), nodes(&pre), "undo gives back the pre-restore state");
            });
        }
    }
}

/// Save version on an unchanged file names (and returns) the file's own latest version, even
/// when another file of the project was versioned since (one store per project — M1).
#[tokio::test]
async fn save_on_an_unchanged_file_names_its_own_latest_version() {
    let s = serve(vec![]).await;
    let (a, app) = (s.file.clone(), s.app.clone());
    let b = s.state.ws.create_file(&s.project, Some("Other")).await.unwrap().id;
    let rect = |id: NodeId| Node::new(id, NodeKind::Rectangle, Some(NodeId::new(0, 1)), FractionalIndex::first(), "R");
    let da = s.state.hub.open(&a).await.unwrap();
    let sa = s.state.hub.join(&da).await.session;
    s.state.hub.apply_ops(&da, sa, vec![Op::create(rect(NodeId::new(sa, 1)))], "add").await.unwrap();
    let (st, first) = call(&app, Method::POST, &format!("/api/files/{a}/versions"), Some(json!({}))).await;
    assert_eq!(st, StatusCode::CREATED, "{first}");
    let a_version = first["version"]["id"].as_str().unwrap().to_string();
    // File B changes and is versioned after A.
    let db = s.state.hub.open(&b).await.unwrap();
    let sb = s.state.hub.join(&db).await.session;
    s.state.hub.apply_ops(&db, sb, vec![Op::create(rect(NodeId::new(sb, 1)))], "add").await.unwrap();
    let (st, other) = call(&app, Method::POST, &format!("/api/files/{b}/versions"), Some(json!({}))).await;
    assert_eq!(st, StatusCode::CREATED, "{other}");
    // A is unchanged: its own version gets the name.
    let (st, saved) = call(&app, Method::POST, &format!("/api/files/{a}/versions"), Some(json!({"name": "v2"}))).await;
    assert_eq!((st, saved["created"].clone()), (StatusCode::OK, json!(false)), "{saved}");
    assert_eq!(saved["version"]["id"].as_str(), Some(a_version.as_str()), "{saved}");
    assert_eq!(saved["version"]["tags"][0]["name"], "v2");
    let (_, list) = call(&app, Method::GET, &format!("/api/files/{a}/versions"), None).await;
    assert_eq!(list["versions"][0]["tags"][0]["name"], "v2", "A's Versions panel shows the named version: {list}");
    let (_, list_b) = call(&app, Method::GET, &format!("/api/files/{b}/versions"), None).await;
    assert_eq!(list_b["versions"][0]["tags"], json!([]), "B's version keeps no name: {list_b}");
}

/// A restore that is applied answers as applied even when its version can't be recorded (the
/// canvas changed and the undo step exists): `version: null`, never a 500 (L4).
#[cfg(unix)]
#[tokio::test]
async fn a_restore_whose_version_cannot_be_recorded_still_reports_the_restore() {
    use std::os::unix::fs::PermissionsExt;
    let s = serve(vec![]).await;
    let (f, app) = (s.file.clone(), s.app.clone());
    let d = s.state.hub.open(&f).await.unwrap();
    let session = s.state.hub.join(&d).await.session;
    let rect = NodeId::new(session, 1);
    let n = Node::new(rect, NodeKind::Rectangle, Some(NodeId::new(0, 1)), FractionalIndex::first(), "R");
    s.state.hub.apply_ops(&d, session, vec![Op::create(n)], "add").await.unwrap();
    let (_, saved) = call(&app, Method::POST, &format!("/api/files/{f}/versions"), None).await;
    let vid = saved["version"]["id"].as_str().unwrap().to_string();
    s.state.hub.apply_ops(&d, session, vec![Op::Delete { id: rect }], "delete").await.unwrap();
    // The version store can't be written any more.
    let objects =
        s.state.ws.project_meta_dir(&s.project).await.unwrap().join(vangogh_versions::REPO_DIR).join("objects");
    let dirs: Vec<std::path::PathBuf> = walkdirs(&objects);
    let set = |mode: u32| {
        for dir in &dirs {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    set(0o555);
    let (st, r) =
        call(&app, Method::POST, &format!("/api/files/{f}/versions/{vid}/restore"), Some(json!({"session": session})))
            .await;
    set(0o755);
    assert_eq!(st, StatusCode::OK, "{r}");
    assert!(r["txId"].is_string() && r["version"].is_null() && r["canUndo"] == true, "{r}");
    assert!(s.state.hub.document(&d).await.nodes.contains_key(&rect), "the layer is back");
}

fn walkdirs(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![dir.to_path_buf()];
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            out.extend(walkdirs(&e.path()));
        }
    }
    out
}
