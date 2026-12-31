use crate::support;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use futures::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::time::Duration;
use support::{Ws, call, recv, send};
use tokio_tungstenite::tungstenite::Message;
use tower::ServiceExt;
use vangogh_server::{AppState, router};

#[tokio::test]
async fn projects_and_files_rest_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let app = router(AppState::open(dir.path()).await.unwrap());

    let (s, v) = call(&app, Method::GET, "/api/health", None).await;
    assert_eq!((s, v["ok"].clone()), (StatusCode::OK, json!(true)));

    let (s, p) =
        call(&app, Method::POST, "/api/projects", Some(json!({"name": "My App", "description": "Checkout"}))).await;
    assert_eq!(s, StatusCode::CREATED);
    let pid = p["id"].as_str().unwrap().to_string();
    assert!(dir.path().join("My App/vangogh.project.json").exists());
    // Same name → deduplicated folder.
    let (_, p2) = call(&app, Method::POST, "/api/projects", Some(json!({"name": "My App"}))).await;
    assert!(p2["path"].as_str().unwrap().ends_with("My App 2"));
    let (s, e) = call(&app, Method::POST, "/api/projects", Some(json!({"name": "  "}))).await;
    assert_eq!((s, e["error"]["code"].clone()), (StatusCode::BAD_REQUEST, json!("invalid_request")));

    let (s, f) =
        call(&app, Method::POST, &format!("/api/projects/{pid}/files"), Some(json!({"name": "Checkout"}))).await;
    assert_eq!(s, StatusCode::CREATED);
    let fid = f["id"].as_str().unwrap().to_string();
    assert_eq!(
        (f["pageCount"].clone(), f["screenCount"].clone(), f["starred"].clone()),
        (json!(1), json!(0), json!(false))
    );
    assert!(dir.path().join("My App/Checkout.vangogh").exists());
    let (_, untitled) = call(&app, Method::POST, &format!("/api/projects/{pid}/files"), None).await;
    assert_eq!(untitled["name"], "Untitled");

    let (s, f) =
        call(&app, Method::PATCH, &format!("/api/files/{fid}"), Some(json!({"name": "Cart", "starred": true}))).await;
    assert_eq!((s, f["name"].clone(), f["starred"].clone()), (StatusCode::OK, json!("Cart"), json!(true)));
    assert!(dir.path().join("My App/Cart.vangogh").exists() && !dir.path().join("My App/Checkout.vangogh").exists());
    let (s, _) = call(&app, Method::PATCH, &format!("/api/files/{fid}"), Some(json!({"name": "Untitled"}))).await;
    assert_eq!(s, StatusCode::CONFLICT);

    let (s, d) = call(&app, Method::GET, &format!("/api/files/{fid}/document"), None).await;
    assert_eq!((s, d["format"].clone()), (StatusCode::OK, json!("vangogh/0")));
    let (_, recent) = call(&app, Method::GET, "/api/files/recent", None).await;
    assert_eq!(recent[0]["id"], fid.as_str());
    assert!(recent[0]["lastOpenedAt"].is_string());

    let (_, starred) = call(&app, Method::GET, "/api/files?starred=true", None).await;
    assert_eq!(starred.as_array().unwrap().len(), 1);
    let (_, all) = call(&app, Method::GET, "/api/files", None).await;
    assert_eq!(all.as_array().unwrap().len(), 2);

    let (s, dup) = call(&app, Method::POST, &format!("/api/files/{fid}/duplicate"), None).await;
    assert_eq!((s, dup["name"].clone()), (StatusCode::CREATED, json!("Cart copy")));

    let (_, detail) = call(&app, Method::GET, &format!("/api/projects/{pid}"), None).await;
    assert_eq!(detail["files"].as_array().unwrap().len(), 3);
    assert_eq!(detail["fileCount"], 3);

    let (s, _) = call(&app, Method::DELETE, &format!("/api/files/{fid}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(dir.path().join("My App/.vangogh/trash").read_dir().unwrap().next().is_some());
    let (s, e) = call(&app, Method::GET, &format!("/api/files/{fid}"), None).await;
    assert_eq!((s, e["error"]["code"].clone()), (StatusCode::NOT_FOUND, json!("not_found")));

    let (_, cmds) = call(&app, Method::GET, "/api/commands", None).await;
    assert!(cmds.as_array().unwrap().iter().any(|c| c["name"] == "screen.setDevice"));

    let (s, _) = call(&app, Method::DELETE, &format!("/api/projects/{pid}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(!dir.path().join("My App").exists());
    let (_, list) = call(&app, Method::GET, "/api/projects", None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (s, _) = call(&app, Method::GET, "/api/nope", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

async fn serve(dir: &std::path::Path) -> (String, AppState, tokio::task::JoinHandle<()>) {
    let state = AppState::open(dir).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    let h = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("127.0.0.1:{}", addr.port()), state, h)
}

#[tokio::test]
async fn websocket_sync_between_two_clients() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, state, _h) = serve(dir.path()).await;
    let p = state.ws.create_project("Demo", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let url = format!("ws://{addr}/api/files/{}/sync", f.id);

    let (mut a, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let (mut b, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let wa = recv(&mut a).await;
    let wb = recv(&mut b).await;
    assert_eq!((wa["type"].clone(), wb["type"].clone()), (json!("welcome"), json!("welcome")));
    assert_ne!(wa["sessionId"], wb["sessionId"]);
    let page =
        wa["document"]["nodes"].as_object().unwrap().values().find(|n| n["kind"] == "page").unwrap()["id"].clone();

    send(
        &mut a,
        json!({"type": "exec", "clientSeq": 1, "command": "frame.create", "args": {"parent": page, "device": "phone"}}),
    )
    .await;
    let applied_a = recv(&mut a).await;
    let ack = recv(&mut a).await;
    assert_eq!(applied_a["type"], "applied");
    assert_eq!(applied_a["version"], 1);
    assert_eq!(
        (ack["type"].clone(), ack["clientSeq"].clone(), ack["canUndo"].clone()),
        (json!("ack"), json!(1), json!(true))
    );
    assert_eq!(ack["txId"], applied_a["tx"]["id"]);
    let frame_id = ack["select"][0].as_str().unwrap().to_string();
    // B sees the change but gets no ack.
    let applied_b = recv(&mut b).await;
    assert_eq!(applied_b["tx"]["id"], applied_a["tx"]["id"]);
    assert_eq!(applied_b["session"], wa["sessionId"]);

    // Invalid command → reject, document untouched.
    send(&mut b, json!({"type": "exec", "clientSeq": 7, "command": "node.delete", "args": {"ids": ["99:99"]}})).await;
    let rej = recv(&mut b).await;
    assert_eq!(
        (rej["type"].clone(), rej["clientSeq"].clone(), rej["error"]["code"].clone()),
        (json!("reject"), json!(7), json!("not_found"))
    );
    send(&mut b, json!({"type": "undo", "clientSeq": 8})).await;
    assert_eq!(recv(&mut b).await["error"]["code"], "nothing_to_undo");

    // A undoes its own change; both clients receive it.
    send(&mut a, json!({"type": "undo", "clientSeq": 2})).await;
    let undo = recv(&mut a).await;
    assert_eq!(
        (undo["type"].clone(), undo["tx"]["origin"].clone(), undo["version"].clone()),
        (json!("applied"), json!("undo"), json!(2))
    );
    let ack = recv(&mut a).await;
    assert_eq!((ack["canUndo"].clone(), ack["canRedo"].clone()), (json!(false), json!(true)));
    assert_eq!(recv(&mut b).await["tx"]["origin"], "undo");
    let doc = state.hub.document(&state.hub.open(&f.id).await.unwrap()).await;
    assert!(!doc.nodes.keys().any(|k| k.to_string() == frame_id));

    send(&mut a, json!({"type": "ping"})).await;
    assert_eq!(recv(&mut a).await["type"], "pong");

    // Closing both clients snapshots the file.
    a.close(None).await.unwrap();
    b.close(None).await.unwrap();
    let path = support::wait_for_snapshot(&state, &f.id).await;
    let on_disk = vangogh_io::load(&path).unwrap();
    assert_eq!(on_disk.document(), &doc);
}

// More edits than the broadcast buffer, all on one layer. Reading an unbroken stream of input
// must not starve the same socket's applied events and the acknowledgements waiting for them.
#[tokio::test]
async fn a_flooding_client_still_gets_its_acks() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, state, _h) = serve(dir.path()).await;
    let p = state.ws.create_project("Demo", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    recv(&mut ws).await;
    send(&mut ws, json!({"type": "exec", "clientSeq": 1, "command": "frame.create", "args": {"name": "Layer"}})).await;
    recv(&mut ws).await;
    let id = recv(&mut ws).await["select"][0].clone();

    const LAST: u64 = 1100;
    let (mut tx, mut rx) = ws.split();
    let flood = async {
        for seq in 2..=LAST {
            let edit = json!({"type": "exec", "clientSeq": seq, "command": "node.rename",
                              "args": {"id": id, "name": seq.to_string()}});
            tx.send(Message::Text(edit.to_string().into())).await.unwrap();
        }
    };
    let read = async {
        for seq in 2..=LAST {
            for kind in ["applied", "ack"] {
                let message = rx.next().await.expect("socket closed").unwrap();
                let m: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
                assert_eq!(m["type"], kind, "{m}");
                if kind == "ack" {
                    assert_eq!(m["clientSeq"], seq);
                }
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), futures::future::join(flood, read)).await.expect("acks keep coming");
}

#[tokio::test]
async fn merge_keys_fold_a_burst_into_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, state, _h) = serve(dir.path()).await;
    let p = state.ws.create_project("Demo", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let (mut a, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    recv(&mut a).await;
    send(
        &mut a,
        json!({"type": "exec", "clientSeq": 1, "command": "shape.createRectangle", "args": {"w": 10, "h": 10}}),
    )
    .await;
    recv(&mut a).await;
    let id = recv(&mut a).await["select"][0].clone();
    // Three nudges with one key: the first is a new step, the others merge (and say so).
    let mut merged = vec![];
    for seq in 2..5 {
        let nudge = json!({"ids": [id], "dx": 1, "dy": 0});
        send(
            &mut a,
            json!({"type": "exec", "clientSeq": seq, "command": "node.translate", "args": nudge, "mergeKey": "nudge"}),
        )
        .await;
        recv(&mut a).await;
        merged.push(recv(&mut a).await.get("merged").cloned());
    }
    assert_eq!(merged, vec![None, Some(json!(true)), Some(json!(true))]);
    send(&mut a, json!({"type": "undo", "clientSeq": 5})).await;
    recv(&mut a).await;
    assert_eq!(recv(&mut a).await["canUndo"], true, "the rectangle's creation is still there to undo");
    let doc = state.hub.document(&state.hub.open(&f.id).await.unwrap()).await;
    let rect = doc.nodes.values().find(|n| n.kind == vangogh_schema::NodeKind::Rectangle).unwrap();
    assert_eq!(rect.transform.e, 0.0, "one undo reverted all three nudges");
}

#[tokio::test]
async fn undo_groups_make_one_step_and_can_be_discarded() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, state, _h) = serve(dir.path()).await;
    let p = state.ws.create_project("Demo", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let (mut a, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    recv(&mut a).await;
    let texts = |state: &vangogh_server::AppState| {
        let state = state.clone();
        let id = f.id.clone();
        async move {
            let doc = state.hub.document(&state.hub.open(&id).await.unwrap()).await;
            doc.nodes
                .values()
                .filter(|n| n.kind == vangogh_schema::NodeKind::Text)
                .map(|n| n.text.as_ref().unwrap().characters.clone())
                .collect::<Vec<_>>()
        }
    };
    // Create an empty text layer, then type into it, in one group: one undo step.
    let create = json!({"type": "exec", "clientSeq": 1, "command": "text.create", "args": {"characters": ""}, "undoGroup": "text:a"});
    send(&mut a, create).await;
    recv(&mut a).await;
    let ack = recv(&mut a).await;
    assert_eq!(ack["canUndo"], true);
    let id = ack["select"][0].clone();
    let typed = json!({"id": id, "characters": "Hello"});
    send(
        &mut a,
        json!({"type": "exec", "clientSeq": 2, "command": "text.setContent", "args": typed, "undoGroup": "text:a"}),
    )
    .await;
    recv(&mut a).await;
    assert_eq!(recv(&mut a).await["merged"], true);
    assert_eq!(texts(&state).await, vec!["Hello".to_string()]);
    send(&mut a, json!({"type": "undo", "clientSeq": 3})).await;
    recv(&mut a).await;
    assert_eq!(recv(&mut a).await["canUndo"], false, "one undo removed the typed layer");
    assert!(texts(&state).await.is_empty());

    // A new layer left empty is discarded: nothing to undo or redo afterwards.
    let create = json!({"type": "exec", "clientSeq": 4, "command": "text.create", "args": {"characters": ""}, "undoGroup": "text:b"});
    send(&mut a, create).await;
    recv(&mut a).await;
    recv(&mut a).await;
    send(&mut a, json!({"type": "discardGroup", "clientSeq": 5, "group": "text:b"})).await;
    let applied = recv(&mut a).await;
    assert_eq!(applied["type"], "applied");
    let ack = recv(&mut a).await;
    assert_eq!(ack["type"], "ack");
    assert_eq!((ack["canUndo"].clone(), ack["canRedo"].clone()), (json!(false), json!(false)));
    assert!(texts(&state).await.is_empty());
    send(&mut a, json!({"type": "discardGroup", "clientSeq": 6, "group": "text:b"})).await;
    let r = recv(&mut a).await;
    assert_eq!((r["type"].as_str(), r["error"]["code"].as_str()), (Some("reject"), Some("nothing_to_discard")));
}

#[tokio::test]
async fn a_vangogh_file_taken_elsewhere_keeps_its_images() {
    // P3.4d: "Save local copy" carries the images the file uses; importing it into another
    // project puts them in that project's blob store, checked against their hashes.
    const PNG_2X1: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
        0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x7B, 0x40, 0xE8, 0xDD, 0x00, 0x00, 0x00,
        0x0F, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xC0, 0xC0, 0xF0, 0x1F, 0x00, 0x07, 0x00,
        0x01, 0xFF, 0x7E, 0x08, 0xB1, 0xD0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let a = state.ws.create_project("A", "").await.unwrap();
    let b = state.ws.create_project("B", "").await.unwrap();
    let f = state.ws.create_file(&a.id, Some("Photos")).await.unwrap();
    let blob = vangogh_server::blobs::put(&*state.storage.blobs, &f.project_id, PNG_2X1).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let s = state.hub.join(&doc).await.session;
    let place = json!({"hash": blob.hash, "width": 2, "height": 1});
    state.hub.exec(&doc, s, "image.place", place, None).await.unwrap();

    let res = app
        .clone()
        .oneshot(Request::builder().uri(format!("/api/files/{}/export/vangogh", f.id)).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let disposition = res.headers()["content-disposition"].to_str().unwrap().to_string();
    assert_eq!(disposition, "attachment; filename=\"Photos.vangogh\"");
    let text = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(text.contains(&format!("\"{}\"", blob.hash)) && text.contains("\"blobs\""));

    let import = |body: String| {
        let uri = format!("/api/projects/{}/files/import?name=Copy", b.id);
        let req = Request::builder().method(Method::POST).uri(uri).header("content-type", "application/json");
        app.clone().oneshot(req.body(Body::from(body)).unwrap())
    };
    // An image that isn't what its hash says is refused.
    let wrong = text.replace(&blob.hash, &"ab".repeat(32));
    assert_eq!(import(wrong).await.unwrap().status(), 400);
    assert_eq!(import(text).await.unwrap().status(), 201);
    let b_blobs = state.ws.project_meta_dir(&b.id).await.unwrap().join("blobs");
    assert_eq!(std::fs::read(b_blobs.join(&blob.hash)).unwrap(), PNG_2X1, "the image came along");
}

#[tokio::test]
async fn a_reconnect_keeps_undo() {
    // H1 W10: the socket drops mid-edit; reconnecting with `?resume=<session>` gives the session
    // back — its undo history and its id counter — so ⌘Z undoes the step from before the drop.
    let dir = tempfile::tempdir().unwrap();
    let (addr, state, _h) = serve(dir.path()).await;
    let p = state.ws.create_project("Demo", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let url = format!("ws://{addr}/api/files/{}/sync", f.id);
    let (mut a, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let sid = recv(&mut a).await["sessionId"].as_u64().unwrap();
    send(
        &mut a,
        json!({"type": "exec", "clientSeq": 1, "command": "shape.createRectangle", "args": {"w": 10, "h": 10}}),
    )
    .await;
    recv(&mut a).await;
    let first = recv(&mut a).await["select"][0].as_str().unwrap().to_string();
    drop(a);
    let (mut b, _) = tokio_tungstenite::connect_async(format!("{url}?resume={sid}")).await.unwrap();
    let welcome = recv(&mut b).await;
    assert_eq!((welcome["sessionId"].as_u64(), welcome["canUndo"].clone()), (Some(sid), json!(true)), "{welcome}");
    // New layers continue the session's ids.
    send(
        &mut b,
        json!({"type": "exec", "clientSeq": 1, "command": "shape.createRectangle", "args": {"w": 10, "h": 10}}),
    )
    .await;
    recv(&mut b).await;
    let second = recv(&mut b).await["select"][0].as_str().unwrap().to_string();
    assert_ne!(first, second);
    assert!(second.starts_with(&format!("{sid}:")));
    // (The drop recorded the edit as a version: `versions.changed` may come in between.)
    let next = async |b: &mut Ws| loop {
        let m = recv(b).await;
        if m["type"] != "versions.changed" {
            return m;
        }
    };
    for _ in 0..2 {
        send(&mut b, json!({"type": "undo", "clientSeq": 2})).await;
        assert_eq!(next(&mut b).await["type"], "applied");
        next(&mut b).await;
    }
    let doc = state.hub.peek_document(&f.id).await.unwrap();
    assert!(doc.nodes.get(&first.parse().unwrap()).is_none(), "the step from before the drop was undone");
    // An unknown session (or one long gone) starts afresh.
    let (mut c, _) = tokio_tungstenite::connect_async(format!("{url}?resume=999")).await.unwrap();
    let welcome = recv(&mut c).await;
    assert_ne!(welcome["sessionId"].as_u64(), Some(999));
    assert_eq!(welcome["canUndo"], json!(false));
}

#[tokio::test]
async fn selection_changes_are_undo_steps() {
    // UF2.24 (Figma): select A, select B, ⌘Z gives A — with no change to the document — and an
    // edit right after a selection change is one step with it (no second ⌘Z).
    let dir = tempfile::tempdir().unwrap();
    let (addr, state, _h) = serve(dir.path()).await;
    let p = state.ws.create_project("Demo", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let (mut a, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    recv(&mut a).await;
    // Every answer below comes straight after its request: no `applied` (no layer changes).
    send(&mut a, json!({"type": "select", "clientSeq": 1, "before": [], "selection": ["0:1"]})).await;
    let ack = recv(&mut a).await;
    assert_eq!(
        (ack["type"].as_str(), ack["txId"].clone(), ack["canUndo"].clone()),
        (Some("ack"), json!(null), json!(true))
    );
    send(&mut a, json!({"type": "select", "clientSeq": 2, "before": ["0:1"], "selection": ["0:0"]})).await;
    recv(&mut a).await;
    send(&mut a, json!({"type": "undo", "clientSeq": 3, "selection": ["0:0"]})).await;
    let ack = recv(&mut a).await;
    assert_eq!((ack["type"].as_str(), ack["restoreSelection"].clone()), (Some("ack"), json!(["0:1"])), "{ack}");
    send(&mut a, json!({"type": "redo", "clientSeq": 4})).await;
    let ack = recv(&mut a).await;
    assert_eq!((ack["type"].as_str(), ack["restoreSelection"].clone()), (Some("ack"), json!(["0:0"])));
    // Select (from 0:0 to nothing), then draw: one ⌘Z removes the shape and selects 0:0 again.
    send(&mut a, json!({"type": "select", "clientSeq": 5, "before": ["0:0"], "selection": []})).await;
    recv(&mut a).await;
    let rect = json!({"w": 10, "h": 10});
    send(
        &mut a,
        json!({"type": "exec", "clientSeq": 6, "command": "shape.createRectangle", "args": rect, "selection": []}),
    )
    .await;
    recv(&mut a).await;
    recv(&mut a).await;
    send(&mut a, json!({"type": "undo", "clientSeq": 7, "selection": []})).await;
    assert_eq!(recv(&mut a).await["type"], "applied");
    assert_eq!(recv(&mut a).await["restoreSelection"], json!(["0:0"]));
    send(&mut a, json!({"type": "undo", "clientSeq": 8})).await;
    let ack = recv(&mut a).await;
    assert_eq!(
        (ack["type"].as_str(), ack["restoreSelection"].clone()),
        (Some("ack"), json!(["0:1"])),
        "the earlier selection"
    );
}

#[tokio::test]
async fn undo_and_redo_give_back_the_selection_sent_with_each_step() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, state, _h) = serve(dir.path()).await;
    let p = state.ws.create_project("Demo", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let (mut a, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    recv(&mut a).await;
    let rect = json!({"w": 10, "h": 10});
    send(
        &mut a,
        json!({"type": "exec", "clientSeq": 1, "command": "shape.createRectangle", "args": rect, "selection": []}),
    )
    .await;
    recv(&mut a).await;
    let id = recv(&mut a).await["select"][0].clone();
    // Moved with the rectangle selected.
    let mv = json!({"ids": [id], "dx": 5, "dy": 0});
    send(&mut a, json!({"type": "exec", "clientSeq": 2, "command": "node.translate", "args": mv, "selection": [id]}))
        .await;
    recv(&mut a).await;
    let ack = recv(&mut a).await;
    assert!(ack.get("restoreSelection").is_none(), "only undo/redo acks carry one");
    // Undo (nothing selected now): the move's selection comes back; redo gives back the empty one.
    send(&mut a, json!({"type": "undo", "clientSeq": 3, "selection": []})).await;
    recv(&mut a).await;
    assert_eq!(recv(&mut a).await["restoreSelection"], json!([id]));
    send(&mut a, json!({"type": "redo", "clientSeq": 4})).await;
    recv(&mut a).await;
    assert_eq!(recv(&mut a).await["restoreSelection"], json!([]));
    // A client that sends none gets none back.
    send(&mut a, json!({"type": "exec", "clientSeq": 5, "command": "node.translate", "args": mv})).await;
    recv(&mut a).await;
    recv(&mut a).await;
    send(&mut a, json!({"type": "undo", "clientSeq": 6})).await;
    recv(&mut a).await;
    assert!(recv(&mut a).await.get("restoreSelection").is_none());
}

#[tokio::test]
async fn layer_history_lists_who_changed_what() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, state, _h) = serve(dir.path()).await;
    let p = state.ws.create_project("Demo", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let (mut a, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    recv(&mut a).await;
    let mut seq = 0;
    let mut exec = async |ws: &mut Ws, command: &str, args: Value| {
        seq += 1;
        send(ws, json!({"type": "exec", "clientSeq": seq, "command": command, "args": args})).await;
        recv(ws).await;
        recv(ws).await
    };
    let frame = exec(&mut a, "frame.create", json!({"name": "Card"})).await["select"][0].clone();
    let rect =
        exec(&mut a, "shape.createRectangle", json!({"parent": frame, "w": 10, "h": 10})).await["select"][0].clone();
    exec(&mut a, "node.setFill", json!({"ids": [rect], "color": "#1473E6"})).await;
    exec(&mut a, "node.resize", json!({"ids": [rect], "w": 20})).await;
    exec(&mut a, "node.rename", json!({"id": frame, "name": "Card v2"})).await;
    a.close(None).await.unwrap();

    let app = router(state.clone());
    let rid = rect.as_str().unwrap();
    let (status, h) = call(&app, Method::GET, &format!("/api/files/{}/history?node={rid}", f.id), None).await;
    assert_eq!(status, StatusCode::OK, "{h}");
    let labels: Vec<&str> = h["entries"].as_array().unwrap().iter().map(|e| e["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["Resize", "Set fill", "New rectangle"], "newest first, only this layer");
    let first = &h["entries"][0];
    assert_eq!((first["changes"].clone(), first["actor"]["type"].clone()), (json!(["size"]), json!("user")));
    assert!(first["at"].as_str().unwrap().contains('T'));
    // The frame: its own changes, or everything inside it too.
    let fid = frame.as_str().unwrap();
    let (_, own) = call(&app, Method::GET, &format!("/api/files/{}/history?node={fid}", f.id), None).await;
    assert_eq!(own["entries"].as_array().unwrap().len(), 2, "created and renamed");
    let (_, deep) =
        call(&app, Method::GET, &format!("/api/files/{}/history?node={fid}&deep=true&limit=3", f.id), None).await;
    let labels: Vec<&str> = deep["entries"].as_array().unwrap().iter().map(|e| e["label"].as_str().unwrap()).collect();
    assert_eq!(labels, ["Rename", "Resize", "Set fill"]);
    // History survives the snapshot that truncates the op log.
    support::wait_for_snapshot(&state, &f.id).await;
    let (_, again) = call(&app, Method::GET, &format!("/api/files/{}/history?node={rid}", f.id), None).await;
    assert_eq!(again["entries"].as_array().unwrap().len(), 3);
    let (bad, _) = call(&app, Method::GET, &format!("/api/files/{}/history?node=nope", f.id), None).await;
    assert_eq!(bad, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn unsaved_changes_are_recovered_from_the_op_log() {
    let dir = tempfile::tempdir().unwrap();
    let file_id;
    {
        let (addr, state, h) = serve(dir.path()).await;
        let p = state.ws.create_project("Crashy", "").await.unwrap();
        let f = state.ws.create_file(&p.id, None).await.unwrap();
        file_id = f.id.clone();
        let (mut a, _) =
            tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
        recv(&mut a).await;
        send(&mut a, json!({"type": "exec", "clientSeq": 1, "command": "frame.create", "args": {"device": "desktop", "name": "Survivor"}})).await;
        recv(&mut a).await;
        recv(&mut a).await;
        // "Crash": stop serving without disconnecting cleanly or snapshotting.
        h.abort();
        let (path, oplog) = state.ws.file_paths(&f.id).await.unwrap();
        assert!(std::fs::read_to_string(&oplog).unwrap().contains("Survivor"));
        assert!(!std::fs::read_to_string(path).unwrap().contains("Survivor"));
        // The crash cut a later transaction in the middle of a multi-byte character (H1 S2: this
        // used to make the file fail to open forever).
        let mut f = std::fs::OpenOptions::new().append(true).open(&oplog).unwrap();
        std::io::Write::write_all(&mut f, b"{\"id\":\"x\",\"label\":\"Caf\xc3").unwrap();
        std::mem::forget(a); // keep the socket from closing gracefully
    }
    let (_addr, state, _h) = serve(dir.path()).await;
    let doc = state.hub.document(&state.hub.open(&file_id).await.unwrap()).await;
    assert!(doc.nodes.values().any(|n| n.name == "Survivor"), "change recovered from op log");
    let (path, oplog) = state.ws.file_paths(&file_id).await.unwrap();
    assert!(std::fs::read_to_string(path).unwrap().contains("Survivor"), "recovery rewrote the snapshot");
    assert_eq!(std::fs::read_to_string(oplog).unwrap(), "");
    let meta = state.ws.file_meta(&file_id).await.unwrap();
    assert_eq!(meta.screen_count, 1);
}

#[tokio::test]
async fn trash_lists_restores_and_purges() {
    let dir = tempfile::tempdir().unwrap();
    let app = router(AppState::open(dir.path()).await.unwrap());
    let (_, p) = call(&app, Method::POST, "/api/projects", Some(json!({"name": "Shop"}))).await;
    let pid = p["id"].as_str().unwrap().to_string();
    let (_, f) = call(&app, Method::POST, &format!("/api/projects/{pid}/files"), Some(json!({"name": "Cart"}))).await;
    let fid = f["id"].as_str().unwrap().to_string();
    let (_, g) = call(&app, Method::POST, &format!("/api/projects/{pid}/files"), Some(json!({"name": "Promo"}))).await;
    let gid = g["id"].as_str().unwrap().to_string();

    let (s, t) = call(&app, Method::GET, "/api/trash", None).await;
    assert_eq!((s, t), (StatusCode::OK, json!({"projects": [], "files": []})));

    // Delete Cart → listed with its project; a new "Cart" takes the name meanwhile.
    call(&app, Method::DELETE, &format!("/api/files/{fid}"), None).await;
    let (_, t) = call(&app, Method::GET, "/api/trash", None).await;
    assert_eq!(t["files"].as_array().unwrap().len(), 1);
    assert_eq!((t["files"][0]["id"].as_str(), t["files"][0]["name"].as_str()), (Some(fid.as_str()), Some("Cart")));
    assert_eq!(t["files"][0]["projectName"], "Shop");
    assert!(t["files"][0]["deletedAt"].as_str().unwrap().ends_with('Z'));
    call(&app, Method::POST, &format!("/api/projects/{pid}/files"), Some(json!({"name": "Cart"}))).await;

    // Restore → same id, deduplicated name, gone from the trash, document readable.
    let (s, r) = call(&app, Method::POST, &format!("/api/trash/files/{fid}/restore"), None).await;
    assert_eq!((s, r["id"].as_str(), r["name"].as_str()), (StatusCode::OK, Some(fid.as_str()), Some("Cart 2")));
    assert!(dir.path().join("Shop/Cart 2.vangogh").exists());
    let (s, _) = call(&app, Method::GET, &format!("/api/files/{fid}/document"), None).await;
    assert_eq!(s, StatusCode::OK);
    let (_, t) = call(&app, Method::GET, "/api/trash", None).await;
    assert!(t["files"].as_array().unwrap().is_empty());
    let (s, e) = call(&app, Method::POST, &format!("/api/trash/files/{fid}/restore"), None).await;
    assert_eq!((s, e["error"]["code"].clone()), (StatusCode::NOT_FOUND, json!("not_found")));

    // Delete Promo, then delete it forever, with everything it left in `.vangogh/` (H1 S16: its
    // per-layer history used to stay behind).
    let meta = dir.path().join("Shop/.vangogh");
    let records = [format!("history/{gid}.jsonl"), format!("runs/{gid}.jsonl"), format!("comments/{gid}.json")];
    for r in &records {
        std::fs::create_dir_all(meta.join(r).parent().unwrap()).unwrap();
        std::fs::write(meta.join(r), "{}\n").unwrap();
    }
    call(&app, Method::DELETE, &format!("/api/files/{gid}"), None).await;
    let (s, _) = call(&app, Method::DELETE, &format!("/api/trash/files/{gid}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(std::fs::read_dir(meta.join("trash")).unwrap().count(), 0);
    for r in &records {
        assert!(!meta.join(r).exists(), "{r} is purged with the file");
    }

    // Projects: delete → listed with its file count; restore puts the folder back.
    let (s, _) = call(&app, Method::DELETE, &format!("/api/projects/{pid}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(!dir.path().join("Shop").exists());
    let (_, t) = call(&app, Method::GET, "/api/trash", None).await;
    assert_eq!(
        (t["projects"][0]["id"].as_str(), t["projects"][0]["fileCount"].as_u64()),
        (Some(pid.as_str()), Some(2))
    );
    let (s, r) = call(&app, Method::POST, &format!("/api/trash/projects/{pid}/restore"), None).await;
    assert_eq!((s, r["name"].as_str()), (StatusCode::OK, Some("Shop")));
    assert!(dir.path().join("Shop/vangogh.project.json").exists());
    assert!(!dir.path().join("Shop/.vangogh/trashed.json").exists());
    let (_, list) = call(&app, Method::GET, "/api/projects", None).await;
    assert_eq!(list.as_array().unwrap().len(), 1);

    // Empty trash removes everything for good.
    call(&app, Method::DELETE, &format!("/api/projects/{pid}"), None).await;
    let (s, v) = call(&app, Method::DELETE, "/api/trash", None).await;
    assert_eq!((s, v["removed"].as_u64()), (StatusCode::OK, Some(1)));
    assert_eq!(std::fs::read_dir(dir.path().join(".trash")).unwrap().count(), 0);
    let (s, _) = call(&app, Method::DELETE, &format!("/api/trash/projects/{pid}"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn open_existing_folder_as_project() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let app = router(AppState::open(dir.path()).await.unwrap());
    // A plain folder with two .vangogh files (and a broken one that is skipped).
    let designs = outside.path().join("Designs");
    std::fs::create_dir_all(&designs).unwrap();
    let doc = vangogh_doc::Doc::new_with_page("Page 1");
    vangogh_io::save(&designs.join("Home.vangogh"), doc.document()).unwrap();
    vangogh_io::save(&designs.join("Cart.vangogh"), doc.document()).unwrap();
    std::fs::write(designs.join("Broken.vangogh"), "not json").unwrap();

    let (s, e) = call(&app, Method::POST, "/api/projects/open", Some(json!({"path": "relative/dir"}))).await;
    assert_eq!((s, e["error"]["code"].clone()), (StatusCode::BAD_REQUEST, json!("invalid_request")));
    let root = dir.path().display().to_string();
    let (s, _) = call(&app, Method::POST, "/api/projects/open", Some(json!({"path": root}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let path = designs.display().to_string();
    let (s, p) = call(&app, Method::POST, "/api/projects/open", Some(json!({"path": path}))).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    assert_eq!(
        (p["name"].as_str(), p["fileCount"].as_u64(), p["linked"].as_bool()),
        (Some("Designs"), Some(2), Some(true))
    );
    let pid = p["id"].as_str().unwrap().to_string();
    assert!(designs.join("vangogh.project.json").exists());
    // Opening it again returns the same project.
    let (_, again) = call(&app, Method::POST, "/api/projects/open", Some(json!({"path": path}))).await;
    assert_eq!(again["id"].as_str(), Some(pid.as_str()));
    // Its files open like any other.
    let (_, detail) = call(&app, Method::GET, &format!("/api/projects/{pid}"), None).await;
    let fid = detail["files"][0]["id"].as_str().unwrap().to_string();
    let (s, _) = call(&app, Method::GET, &format!("/api/files/{fid}/document"), None).await;
    assert_eq!(s, StatusCode::OK);

    // A restart finds it again (linked list), and deleting only unlinks it.
    let app = router(AppState::open(dir.path()).await.unwrap());
    let (_, list) = call(&app, Method::GET, "/api/projects", None).await;
    assert!(list.as_array().unwrap().iter().any(|x| x["id"] == pid.as_str() && x["linked"] == true));
    let (s, _) = call(&app, Method::DELETE, &format!("/api/projects/{pid}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(designs.join("Home.vangogh").exists(), "the folder stays where it was");
    let (_, list) = call(&app, Method::GET, "/api/projects", None).await;
    assert!(list.as_array().unwrap().is_empty());
    let (_, t) = call(&app, Method::GET, "/api/trash", None).await;
    assert!(t["projects"].as_array().unwrap().is_empty());

    // The folder browser lists sub-folders and flags projects.
    let (s, l) = call(&app, Method::GET, &format!("/api/fs/dirs?path={}", outside.path().display()), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(l["entries"][0]["name"], "Designs");
    assert_eq!(l["entries"][0]["isProject"], true);
}

#[tokio::test]
async fn recent_screens_come_from_recently_opened_files() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("Shop", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Checkout")).await.unwrap();
    // Two phone screens and a desktop one, written straight to the file.
    let (path, _) = state.ws.file_paths(&f.id).await.unwrap();
    let mut doc = vangogh_io::load(&path).unwrap();
    let mut ids = vangogh_doc::IdGen::for_session(1, &doc);
    let reg = vangogh_commands::Registry::standard();
    for (name, device) in [("Login", "phone"), ("Cart", "phone"), ("Admin", "desktop"), ("Extra", "tablet")] {
        reg.exec(
            &mut doc,
            &mut ids,
            vangogh_doc::Actor::System,
            "frame.create",
            json!({"name": name, "device": device}),
        )
        .unwrap();
    }
    // Cart resized off its preset's width reads as Custom (H1 D4: as the screen header shows it).
    let cart = doc.document().nodes.values().find(|n| n.name == "Cart").unwrap().id.to_string();
    reg.exec(&mut doc, &mut ids, vangogh_doc::Actor::System, "node.resize", json!({"ids": [cart], "w": 500})).unwrap();
    vangogh_io::save(&path, doc.document()).unwrap();
    let app = router(state.clone());
    let (s, list) = call(&app, Method::GET, "/api/screens/recent", None).await;
    assert_eq!(s, StatusCode::OK);
    let names: Vec<_> = list.as_array().unwrap().iter().map(|x| x["name"].as_str().unwrap().to_string()).collect();
    assert_eq!(names, ["Login", "Cart", "Admin"], "three per file, in canvas order");
    assert_eq!((list[0]["device"].as_str(), list[0]["w"].as_f64()), (Some("phone"), Some(393.0)));
    assert_eq!((list[1]["device"].as_str(), list[1]["w"].as_f64()), (Some("custom"), Some(500.0)));
    assert_eq!((list[0]["fileName"].as_str(), list[0]["projectName"].as_str()), (Some("Checkout"), Some("Shop")));
}

#[tokio::test]
async fn vangogh_files_import_into_a_project() {
    let dir = tempfile::tempdir().unwrap();
    let app = router(AppState::open(dir.path()).await.unwrap());
    let (_, p) = call(&app, Method::POST, "/api/projects", Some(json!({"name": "Shop"}))).await;
    let pid = p["id"].as_str().unwrap().to_string();
    let doc = vangogh_doc::Doc::new_with_page("Imported page");
    let body = serde_json::to_value(doc.document()).unwrap();
    let (s, f) =
        call(&app, Method::POST, &format!("/api/projects/{pid}/files/import?name=Checkout.vangogh"), Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{f}");
    assert_eq!(f["name"], "Checkout");
    let (_, d) = call(&app, Method::GET, &format!("/api/files/{}/document", f["id"].as_str().unwrap()), None).await;
    assert!(d["nodes"].as_object().unwrap().values().any(|n| n["name"] == "Imported page"));
    // Garbage and future formats are refused.
    let (s, e) = call(
        &app,
        Method::POST,
        &format!("/api/projects/{pid}/files/import"),
        Some(json!({"format": "vangogh/99", "nodes": {}})),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(e["error"]["message"].as_str().unwrap().contains("not a valid vanGogh file"));
}

#[tokio::test]
async fn image_blobs_upload_dedupe_and_stay_in_their_project() {
    let dir = tempfile::tempdir().unwrap();
    let app = router(AppState::open(dir.path()).await.unwrap());
    let (_, p) = call(&app, Method::POST, "/api/projects", Some(json!({"name": "A"}))).await;
    let (_, f) = call(&app, Method::POST, &format!("/api/projects/{}/files", p["id"].as_str().unwrap()), None).await;
    let fid = f["id"].as_str().unwrap().to_string();
    // A 1×1 PNG.
    let png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0, 0, 0, 1, 0,
        0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8,
        0xCF, 0xC0, 0xF0, 0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0, 0, 0, 0, 0x49, 0x45, 0x4E,
        0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let upload = |bytes: Vec<u8>| {
        let app = app.clone();
        let fid = fid.clone();
        async move {
            let req = Request::post(format!("/api/files/{fid}/blobs")).body(Body::from(bytes)).unwrap();
            let res = app.oneshot(req).await.unwrap();
            let status = res.status();
            let body = res.into_body().collect().await.unwrap().to_bytes();
            (status, serde_json::from_slice::<Value>(&body).unwrap())
        }
    };
    let (s, info) = upload(png.to_vec()).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(
        (info["width"].clone(), info["height"].clone(), info["mime"].clone()),
        (json!(1), json!(1), json!("image/png"))
    );
    let hash = info["hash"].as_str().unwrap().to_string();
    assert!(dir.path().join("A/.vangogh/blobs").join(&hash).exists());
    assert_eq!(upload(png.to_vec()).await.1["hash"], json!(hash), "same bytes, same blob");
    let (s, e) = upload(b"GIF89a".to_vec()).await;
    assert_eq!((s, e["error"]["message"].clone()), (StatusCode::BAD_REQUEST, json!("the image file is damaged")));

    let res = app
        .clone()
        .oneshot(Request::get(format!("/api/files/{fid}/blobs/{hash}")).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "image/png");
    assert!(res.headers()["cache-control"].to_str().unwrap().contains("immutable"));
    assert_eq!(res.into_body().collect().await.unwrap().to_bytes().as_ref(), png);

    // Another project doesn't see it.
    let (_, p2) = call(&app, Method::POST, "/api/projects", Some(json!({"name": "B"}))).await;
    let (_, f2) = call(&app, Method::POST, &format!("/api/projects/{}/files", p2["id"].as_str().unwrap()), None).await;
    let (s, _) =
        call(&app, Method::GET, &format!("/api/files/{}/blobs/{hash}", f2["id"].as_str().unwrap()), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn layers_export_to_a_multi_page_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let app = router(AppState::open(dir.path()).await.unwrap());
    let (_, p) = call(&app, Method::POST, "/api/projects", Some(json!({"name": "Print"}))).await;
    let pid = p["id"].as_str().unwrap().to_string();
    // Two screens built with markup, imported as a file.
    let mut doc = vangogh_doc::Doc::new_with_page("Page 1");
    let mut ids = vangogh_doc::IdGen::for_session(1, &doc);
    let (_, sel) = vangogh_commands::Registry::standard()
        .exec(
            &mut doc,
            &mut ids,
            vangogh_doc::Actor::System,
            "markup.apply",
            json!({"markup": "<Screen name=\"A\" device=\"custom\" w=200 h=100 fill=\"#FFFFFF\"><Text x=10 y=10>Hello</Text></Screen><Screen name=\"B\" device=\"custom\" x=300 w=50 h=50 fill=\"#FF0000\"/>"}),
        )
        .unwrap();
    let screens: Vec<String> = sel.unwrap().iter().map(|i| i.to_string()).collect();
    let body = serde_json::to_value(doc.document()).unwrap();
    let (_, f) = call(&app, Method::POST, &format!("/api/projects/{pid}/files/import?name=Print"), Some(body)).await;
    let fid = f["id"].as_str().unwrap().to_string();
    let req = Request::post(format!("/api/files/{fid}/export/pdf"))
        .header("content-type", "application/json")
        .body(Body::from(json!({"ids": screens}).to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["content-type"], "application/pdf");
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    assert!(bytes.starts_with(b"%PDF-"), "a PDF");
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("/Count 2"), "two pages");
    assert!(text.contains("/Title (Print)") || text.contains("Print"), "titled after the file");
    // Unknown layers are refused.
    let (s, e) = call(&app, Method::POST, &format!("/api/files/{fid}/export/pdf"), Some(json!({"ids": ["9:9"]}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
}

/// H1 S3: a foreign project's `vangogh.project.json` can't make the server write or delete outside
/// the project folder (file ids and names are checked when read).
#[tokio::test]
async fn a_hostile_project_config_cannot_reach_outside_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let app = router(AppState::open(dir.path()).await.unwrap());
    let shared = outside.path().join("Shared");
    std::fs::create_dir_all(&shared).unwrap();
    let victim = outside.path().join("victim.vangogh");
    std::fs::write(&victim, "precious").unwrap();
    let doc = vangogh_doc::Doc::new_with_page("Page 1");
    vangogh_io::save(&shared.join("Good.vangogh"), doc.document()).unwrap();
    let entry = |file_name: &str| json!({"name": "x", "fileName": file_name, "createdAt": "2026-10-08T00:00:00Z", "updatedAt": "2026-10-08T00:00:00Z", "pageCount": 1, "screenCount": 0});
    let good = vangogh_server::model::new_id();
    let config = json!({
        "version": 1, "id": vangogh_server::model::new_id(), "name": "Shared", "description": "", "createdAt": "2026-10-08T00:00:00Z",
        "files": {
            good.clone(): entry("Good.vangogh"),
            vangogh_server::model::new_id(): entry(&victim.display().to_string()),
            "../../../escape": entry("Good.vangogh"),
            vangogh_server::model::new_id(): entry("../victim.vangogh"),
        }
    });
    std::fs::write(shared.join("vangogh.project.json"), config.to_string()).unwrap();
    let (s, p) =
        call(&app, Method::POST, "/api/projects/open", Some(json!({"path": shared.display().to_string()}))).await;
    assert_eq!(s, StatusCode::OK, "{p}");
    let (_, detail) = call(&app, Method::GET, &format!("/api/projects/{}", p["id"].as_str().unwrap()), None).await;
    let ids: Vec<&str> = detail["files"].as_array().unwrap().iter().map(|f| f["id"].as_str().unwrap()).collect();
    assert_eq!(ids, vec![good.as_str()], "only the valid entry is listed");
    // Nothing outside was touched, and no op log/history escaped.
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
    assert!(!outside.path().join("escape.log").exists());
}

/// H1 S4: DNS rebinding (a foreign Host) and cross-site writes/sockets are refused; the import
/// endpoint wants JSON (so cross-site callers hit a CORS preflight).
#[tokio::test]
async fn requests_from_other_sites_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let app = router(state);
    let send = |method: Method, uri: String, headers: Vec<(&'static str, &'static str)>, body: &'static str| {
        let app = app.clone();
        async move {
            let mut b = axum::http::Request::builder().method(method).uri(uri);
            for (k, v) in headers {
                b = b.header(k, v);
            }
            app.oneshot(b.body(axum::body::Body::from(body)).unwrap()).await.unwrap().status()
        }
    };
    assert_eq!(send(Method::GET, "/api/projects".into(), vec![("host", "localhost:7410")], "").await, StatusCode::OK);
    assert_eq!(
        send(Method::GET, "/api/projects".into(), vec![("host", "attacker.example:7410")], "").await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            Method::POST,
            "/api/projects".into(),
            vec![("host", "localhost:7410"), ("origin", "https://evil.example"), ("content-type", "application/json")],
            "{\"name\":\"x\"}"
        )
        .await,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            Method::GET,
            "/api/files/x/sync".into(),
            vec![
                ("host", "localhost:7410"),
                ("origin", "https://evil.example"),
                ("upgrade", "websocket"),
                ("connection", "upgrade")
            ],
            ""
        )
        .await,
        StatusCode::FORBIDDEN
    );
    // A second loopback web server isn't this editor. In particular it cannot
    // read or answer commands, initiate login, change billing or join a sync socket.
    let questions = "/api/files/f/runs/r/requests";
    for (method, path) in [
        (Method::GET, questions),
        (Method::POST, questions),
        (Method::POST, "/api/ai/codex/login"),
        (Method::POST, "/api/ai/claude-adapter/billing"),
        (Method::GET, "/api/files/f/sync"),
    ] {
        let mut headers = vec![("host", "localhost:7410"), ("origin", "http://localhost:5173")];
        if path.ends_with("/sync") {
            headers.extend([("upgrade", "websocket"), ("connection", "upgrade")]);
        }
        assert_eq!(send(method, path.into(), headers, "").await, StatusCode::FORBIDDEN, "{path}");
    }
    for headers in
        [vec![("host", "localhost:5173"), ("origin", "http://localhost:5173")], vec![("host", "127.0.0.1:7410")]]
    {
        assert_eq!(send(Method::GET, questions.into(), headers, "").await, StatusCode::OK);
    }
    let import = format!("/api/projects/{}/files/import", p.id);
    let doc = serde_json::to_string(vangogh_doc::Doc::new_with_page("Page 1").document()).unwrap().leak();
    assert_eq!(
        send(Method::POST, import.clone(), vec![("host", "localhost:7410"), ("content-type", "text/plain")], doc).await,
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    );
    assert_eq!(
        send(
            Method::POST,
            import,
            vec![("host", "localhost:5173"), ("origin", "http://localhost:5173"), ("content-type", "application/json")],
            doc
        )
        .await,
        StatusCode::CREATED
    );
}

/// H1 S5: trashing a file tells its connected clients and disconnects them; nothing they send
/// afterwards is acked (it used to be acked by a zombie copy and lost).
#[tokio::test]
async fn trashing_an_open_file_disconnects_its_clients() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, state, _h) = serve(dir.path()).await;
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Doomed")).await.unwrap();
    let (mut a, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    recv(&mut a).await; // welcome
    let app = router(state.clone());
    let (s, _) = call(&app, Method::DELETE, &format!("/api/files/{}", f.id), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let closed = recv(&mut a).await;
    assert_eq!(closed["type"], "closed");
    // The socket ends; an edit sent now is never acked.
    let ghost = json!({"type": "exec", "clientSeq": 1, "command": "frame.create", "args": {"name": "Ghost"}});
    let _ = a.send(Message::Text(ghost.to_string().into())).await;
    let next = tokio::time::timeout(Duration::from_secs(2), a.next()).await;
    if let Ok(Some(Ok(Message::Text(t)))) = next {
        panic!("got {t} after the file was trashed");
    }
    // Restore: the file has no ghost edits, and no stray op log appeared.
    let (s, _) = call(&app, Method::POST, &format!("/api/trash/files/{}/restore", f.id), None).await;
    assert_eq!(s, StatusCode::OK);
    let doc = state.hub.peek_document(&f.id).await.unwrap();
    assert!(!doc.nodes.values().any(|n| n.name == "Ghost"));
}

#[tokio::test]
async fn a_journal_retry_is_guarded_and_shared_across_tabs_and_reconnects() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, state, _server) = serve(dir.path()).await;
    let project = state.ws.create_project("Demo", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Home")).await.unwrap();
    let (path, log) = state.ws.file_paths(&file.id).await.unwrap();
    let initial = std::fs::read(&path).unwrap();
    let url = format!("ws://{addr}/api/files/{}/sync", file.id);
    let (mut a, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let session = recv(&mut a).await["sessionId"].as_u64().unwrap() as u32;
    let doc = state.hub.open(&file.id).await.unwrap();
    state.hub.exec(&doc, session, "frame.create", json!({"device":"phone"}), None).await.unwrap();
    let original = std::fs::read(&log).unwrap();
    std::fs::write(&log, b"changed").unwrap();
    assert_eq!(recv(&mut a).await["type"], "applied");
    assert_eq!(state.hub.snapshot(&doc).await.unwrap_err().code, "journal_changed");
    let issue = recv(&mut a).await;
    assert_eq!(issue["type"], "disk.conflict");
    assert!(issue["revision"].is_null());
    assert!(issue["journalIssue"].as_str().unwrap().contains("save a local copy"));
    let (mut b, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    assert_eq!(recv(&mut b).await["journalIssue"], issue["journalIssue"]);

    send(&mut a, json!({"type":"disk.retry","clientSeq":1})).await;
    assert_eq!(recv(&mut a).await["error"]["code"], "journal_changed");
    assert_eq!(std::fs::read(&log).unwrap(), b"changed");
    // Repairing the journal must never approve overwriting another design.
    std::fs::write(&path, b"another design").unwrap();
    std::fs::write(&log, &original).unwrap();
    send(&mut b, json!({"type":"disk.retry","clientSeq":1})).await;
    let revision = vangogh_store::sha256_hex(b"another design");
    for tab in [&mut a, &mut b] {
        assert_eq!(recv(tab).await, json!({"type":"disk.conflict","revision":revision}));
    }
    assert_eq!(recv(&mut b).await["error"]["code"], "disk_conflict");
    assert_eq!(std::fs::read(&path).unwrap(), b"another design");
    assert_eq!(std::fs::read(&log).unwrap(), original);

    std::fs::write(&path, initial).unwrap();
    send(&mut a, json!({"type":"disk.retry","clientSeq":2})).await;
    for tab in [&mut a, &mut b] {
        assert_eq!(recv(tab).await, json!({"type":"disk.conflict","revision":null}));
    }
    assert_eq!(recv(&mut a).await["type"], "ack");
    assert_eq!(vangogh_io::load(&path).unwrap().document(), &state.hub.document(&doc).await);
    assert!(std::fs::read(log).unwrap().is_empty());
}

#[tokio::test]
async fn disk_conflict_survives_restart_and_keeps_both_revisions_across_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("Demo", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let (path, log) = state.ws.file_paths(&f.id).await.unwrap();
    let d = state.hub.open(&f.id).await.unwrap();
    let session = state.hub.join(&d).await.session;
    state.hub.exec(&d, session, "frame.create", json!({"device":"phone"}), None).await.unwrap();
    let local = state.hub.document(&d).await;
    std::fs::write(&path, b"external A").unwrap();
    assert_eq!(state.hub.snapshot(&d).await.unwrap_err().code, "disk_conflict");
    assert_eq!(state.hub.close(&f.id).await.unwrap_err().code, "disk_conflict");
    assert!(std::sync::Arc::ptr_eq(&d, &state.hub.open(&f.id).await.unwrap()));
    assert_eq!(std::fs::read(&path).unwrap(), b"external A");
    assert!(!std::fs::read(&log).unwrap().is_empty());
    drop(d);
    drop(state);

    let (addr, _, _h) = serve(dir.path()).await;
    let url = format!("ws://{addr}/api/files/{}/sync", f.id);
    let (mut a, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let (mut b, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let welcome = recv(&mut a).await;
    let old = vangogh_store::sha256_hex(b"external A");
    assert_eq!(welcome["diskConflict"], old);
    assert_eq!(recv(&mut b).await["diskConflict"], old);
    assert_eq!(serde_json::from_value::<vangogh_schema::Document>(welcome["document"].clone()).unwrap(), local);

    // A stale confirmation must not authorize overwriting different bytes of the same length.
    std::fs::write(&path, b"external B").unwrap();
    let revision = vangogh_store::sha256_hex(b"external B");
    send(&mut a, json!({"type":"disk.keepBoth","clientSeq":1,"revision":old})).await;
    for tab in [&mut a, &mut b] {
        assert_eq!(recv(tab).await, json!({"type":"disk.conflict","revision":revision}));
    }
    assert_eq!(recv(&mut a).await["type"], "reject");
    assert_eq!(std::fs::read(&path).unwrap(), b"external B");
    send(&mut a, json!({"type":"disk.keepBoth","clientSeq":2,"revision":revision})).await;
    for tab in [&mut a, &mut b] {
        assert_eq!(recv(tab).await, json!({"type":"disk.conflict","revision":null}));
    }
    assert_eq!(recv(&mut a).await["type"], "ack");
    let backup = dir.path().join(format!("Demo/.vangogh/recovery/{revision}.vangogh"));
    assert_eq!(std::fs::read(backup).unwrap(), b"external B");
    assert_eq!(vangogh_io::load(&path).unwrap().document(), &local);
    assert!(std::fs::read(&log).unwrap().is_empty());
    assert!(!log.with_extension("base").exists());
}

#[tokio::test]
async fn disk_conflict_before_first_edit_requires_permission_to_recreate() {
    let dir = tempfile::tempdir().unwrap();
    let (addr, state, _h) = serve(dir.path()).await;
    let p = state.ws.create_project("Demo", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let (path, log) = state.ws.file_paths(&f.id).await.unwrap();
    let url = format!("ws://{addr}/api/files/{}/sync", f.id);
    let (mut tab, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let original = recv(&mut tab).await;
    std::fs::remove_file(&path).unwrap();
    let edit = |seq| json!({"type":"exec","clientSeq":seq,"command":"frame.create","args":{"device":"phone"}});
    send(&mut tab, edit(1)).await;
    let events = [recv(&mut tab).await, recv(&mut tab).await];
    assert!(events.iter().any(|e| e["type"] == "disk.conflict" && e["revision"] == "missing"));
    assert!(events.iter().any(|e| e["type"] == "reject" && e["clientSeq"] == 1));
    assert!(!path.exists() && !log.exists());

    send(&mut tab, json!({"type":"disk.keepBoth","clientSeq":2,"revision":"missing"})).await;
    assert_eq!(recv(&mut tab).await, json!({"type":"disk.conflict","revision":null}));
    assert_eq!(recv(&mut tab).await["type"], "ack");
    let original: vangogh_schema::Document = serde_json::from_value(original["document"].clone()).unwrap();
    assert_eq!(vangogh_io::load(&path).unwrap().document(), &original);
    send(&mut tab, edit(3)).await;
    assert_eq!(recv(&mut tab).await["type"], "applied");
    assert_eq!(recv(&mut tab).await["type"], "ack");
    assert_eq!(std::fs::read(log.with_extension("base")).unwrap(), std::fs::read(path).unwrap());
}

#[tokio::test]
async fn workspace_preference_preserves_legacy_projects_and_requires_reconnect() {
    use vangogh_server::workspace::settings::{launch_root, writer_lock};
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let user = home.join(".vangogh");
    let normal = || launch_root(None, false, Some(&home), Some(&user));
    let fresh = normal().unwrap();
    assert_eq!(fresh, home.join("vangogh-workspace"));
    let lock = writer_lock(&fresh).unwrap();
    assert!(writer_lock(&fresh).is_err());
    drop(lock);
    writer_lock(&fresh).unwrap();
    let legacy = home.join("vanGogh");
    std::fs::create_dir(&legacy).unwrap();
    assert_eq!(normal().unwrap(), legacy);
    let state =
        AppState::open_with(&legacy, vangogh_server::ai::AdapterConfig::None, "test".into(), Some(user.clone()))
            .await
            .unwrap();
    let app = router(state.clone());
    let project = state.ws.create_project("Checkout", "").await.unwrap();
    let folder = legacy.join("Checkout");
    assert!(folder.join("assets").is_dir());
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    let uri = "/api/workspace/settings";
    for invalid in [folder, home.join("unmounted"), "relative".into()] {
        let (status, _) = call(&app, Method::PUT, uri, Some(json!({"root":invalid}))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    let (status, body) = call(&app, Method::PUT, uri, Some(json!({"root":fresh}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["restartRequired"], true);
    assert_eq!(body["root"], json!(legacy));
    assert!(body["storageBytes"].as_u64().unwrap() > 0);
    assert_eq!(normal().unwrap(), fresh);
    assert_eq!(state.ws.list_projects().await[0].id, project.id);
    assert!(user.join("workspace.json").is_file());
    std::fs::rename(&fresh, home.join("away")).unwrap();
    // Startup keeps the saved root and never recreates it; settings ask to reconnect it (below).
    assert_eq!(normal().unwrap(), fresh);
    assert!(!fresh.exists());
    assert_eq!(launch_root(Some(&legacy), true, Some(&home), Some(&user)).unwrap(), legacy);
    let (_, settings) = call(&app, Method::GET, uri, None).await;
    assert_eq!(settings["savedRootMissing"], true);
}

#[tokio::test]
async fn workspace_disconnected_links_keep_their_original_manifest() {
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let path = other.path().canonicalize().unwrap().join("Linked");
    let away = other.path().join("Away");
    std::fs::create_dir(&path).unwrap();
    let state = AppState::open(root.path()).await.unwrap();
    let project = state.ws.open_folder(path.to_str().unwrap(), false).await.unwrap();
    std::fs::rename(&path, &away).unwrap();
    let state = AppState::open(root.path()).await.unwrap();
    let app = router(state.clone());
    let (_, settings) = call(&app, Method::GET, "/api/workspace/settings", None).await;
    assert_eq!(settings["disconnected"], json!([path]));
    std::fs::create_dir(&path).unwrap();
    assert!(state.ws.open_folder(path.to_str().unwrap(), false).await.is_err());
    assert!(!path.join("vangogh.project.json").exists());
    std::fs::remove_dir(&path).unwrap();
    std::fs::rename(&away, &path).unwrap();
    assert_eq!(state.ws.open_folder(path.to_str().unwrap(), false).await.unwrap().id, project.id);
}

#[tokio::test]
async fn workspace_linked_project_excludes_other_writers_and_reconnects() {
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let path = other.path().to_str().unwrap();
    let open = async |root: &tempfile::TempDir| support::open_workspace(root.path(), false).await;
    let owner = open(&first).await;
    let project = owner.open_folder(path, false).await.unwrap();
    owner.rescan().await.unwrap();
    assert_eq!(owner.list_projects().await[0].id, project.id);
    let manifest = other.path().join("vangogh.project.json");
    let before = std::fs::read(&manifest).unwrap();
    let peer = open(&second).await;
    let local = peer.create_project("Local", "").await.unwrap();
    let conflict = peer.open_folder(path, false).await.unwrap_err();
    assert_eq!((conflict.status, conflict.code.as_ref()), (StatusCode::CONFLICT, "project_busy"));
    assert_eq!(std::fs::read(&manifest).unwrap(), before);
    owner.trash_project(&project.id).await.unwrap();
    assert_eq!(peer.open_folder(path, false).await.unwrap().id, project.id);
    drop(peer);
    assert_eq!(owner.open_folder(path, false).await.unwrap().id, project.id);
    // A saved link already in use must leave other projects available.
    let peer = open(&second).await;
    let available = peer.list_projects().await;
    assert_eq!(available.len(), 1);
    assert_eq!(available[0].id, local.id);
    drop(owner);
    assert_eq!(peer.open_folder(path, false).await.unwrap().id, project.id);
    assert_eq!(std::fs::read(&manifest).unwrap(), before);
}

#[tokio::test]
async fn workspace_native_and_linked_folders_share_a_lease_without_project_writes() {
    let root = tempfile::tempdir().unwrap();
    let links = tempfile::tempdir().unwrap();
    let owner = support::open_workspace(root.path(), false).await;
    let project = owner.create_project("Designs", "").await.unwrap();
    let path = root.path().join("Designs");
    let folder = path.to_str().unwrap();
    let peer = support::open_workspace(links.path(), false).await;
    assert_eq!(peer.open_folder(folder, false).await.unwrap_err().code, "project_busy");
    drop(owner);
    let original = std::fs::metadata(&path).unwrap().permissions();
    let mut permissions = original.clone();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions).unwrap();
    let result = peer.open_folder(folder, false).await;
    std::fs::set_permissions(&path, original).unwrap();
    assert_eq!(result.unwrap().id, project.id);
    assert_eq!(std::fs::read_dir(&path).unwrap().count(), 2);
    let owner = support::open_workspace(root.path(), false).await;
    assert!(owner.list_projects().await.is_empty());
    drop(peer);
    owner.rescan().await.unwrap();
    assert_eq!(owner.list_projects().await[0].id, project.id);
}

#[tokio::test]
async fn asset_reveal_requires_post_and_the_asset_owning_project() {
    let temp = tempfile::tempdir().unwrap();
    let state = AppState::open(temp.path()).await.unwrap();
    let p = state.ws.create_project("Brand", "").await.unwrap();
    let other = state.ws.create_project("Other", "").await.unwrap();
    let original = temp.path().join("Brand/assets/mark.png");
    std::fs::write(&original, b"example").unwrap();
    let app = router(state);
    let assets = format!("/api/projects/{}/assets", p.id);
    let (_, list) = call(&app, Method::GET, &assets, None).await;
    let id = list["assets"][0]["id"].as_str().unwrap();
    let uri = format!("{assets}/{id}/reveal");
    assert_eq!(call(&app, Method::GET, &uri, None).await.0, StatusCode::METHOD_NOT_ALLOWED);
    let different = format!("/api/projects/{}/assets/{id}/reveal", other.id);
    assert_eq!(call(&app, Method::POST, &different, None).await.0, StatusCode::NOT_FOUND);
    std::fs::remove_file(&original).unwrap();
    let (s, body) = call(&app, Method::POST, &uri, None).await;
    assert_eq!(s, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "asset_conflict");
    assert!(!original.exists());
}

#[tokio::test]
async fn workspace_live_disconnect_does_not_recreate_or_overwrite_a_mount() {
    use std::fs;
    use vangogh_server::workspace::Workspace;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let home = root.join("Home");
    let mounted = root.join("Design drive");
    let away = root.join("Disconnected");
    fs::create_dir(&home).unwrap();
    fs::create_dir(&mounted).unwrap();
    let ws = support::open_workspace(&home, false).await;
    let project = ws.open_folder(mounted.to_str().unwrap(), false).await.unwrap();
    let file = ws.create_file(&project.id, Some("Original")).await.unwrap();
    let manifest = mounted.join("vangogh.project.json");
    let before = fs::read(&manifest).unwrap();
    fs::rename(&mounted, &away).unwrap();
    assert!(ws.update_project(&project.id, Some("Rename"), None).await.is_err());
    assert!(ws.create_file(&project.id, Some("Wrong volume")).await.is_err());
    assert!(ws.trash_file(&file.id).await.is_err());
    assert!(!mounted.exists());
    fs::create_dir(&mounted).unwrap();
    assert!(ws.open_folder(mounted.to_str().unwrap(), false).await.is_err());
    assert!(ws.update_file(&file.id, None, Some(true)).await.is_err());
    assert_eq!(fs::read_dir(&mounted).unwrap().count(), 0);

    // A different volume can present an otherwise valid project at the same path.
    let substitute = Workspace::open(root.join("Other")).await.unwrap();
    let other = substitute.open_folder(mounted.to_str().unwrap(), false).await.unwrap();
    assert_ne!(project.id, other.id);
    let unrelated = fs::read(&manifest).unwrap();
    assert!(ws.open_folder(mounted.to_str().unwrap(), false).await.is_err());
    assert!(ws.create_file(&project.id, None).await.is_err());
    assert_eq!(fs::read(&manifest).unwrap(), unrelated);
    drop(substitute);
    fs::rename(&mounted, root.join("Other drive")).unwrap();
    fs::rename(&away, &mounted).unwrap();
    assert_eq!(ws.open_folder(mounted.to_str().unwrap(), false).await.unwrap().id, project.id);
    assert_eq!(ws.project_detail(&project.id).await.unwrap().files[0].id, file.id);
    assert_eq!(fs::read(&manifest).unwrap(), before);
    assert_eq!(ws.list_projects().await[0].name, project.name);
    drop(ws);
    let ws = support::open_workspace(&home, false).await;
    assert_eq!(ws.file_meta(&file.id).await.unwrap().name, "Original");
}

#[tokio::test]
async fn workspace_read_only_choice_preserves_saved_root_and_reconnects() {
    use std::fs;
    use vangogh_server::workspace::settings::launch_root;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let user = home.join("preferences");
    let saved = home.join("Design archive");
    let readonly = home.join("Read only");
    for dir in [&saved, &readonly] {
        fs::create_dir(dir).unwrap();
    }
    let state = AppState::open_with(
        home.join("Current"),
        vangogh_server::ai::AdapterConfig::None,
        "test".into(),
        Some(user.clone()),
    )
    .await
    .unwrap();
    let app = router(state);
    let uri = "/api/workspace/settings";
    assert_eq!(call(&app, Method::PUT, uri, Some(json!({"root":saved}))).await.0, StatusCode::OK);
    let preference = user.join("workspace.json");
    let before = fs::read(&preference).unwrap();
    let original = fs::metadata(&readonly).unwrap().permissions();
    let mut restricted = original.clone();
    restricted.set_readonly(true);
    fs::set_permissions(&readonly, restricted).unwrap();
    let response = call(&app, Method::PUT, uri, Some(json!({"root":readonly}))).await;
    fs::set_permissions(&readonly, original).unwrap();
    assert_eq!(response.0, StatusCode::BAD_REQUEST);
    assert_eq!(fs::read(&preference).unwrap(), before);
    let away = home.join("Disconnected");
    fs::rename(&saved, &away).unwrap();
    // Launch keeps the saved root, for the Reconnect screen, and creates nothing in its place.
    assert_eq!(launch_root(None, false, Some(&home), Some(&user)).unwrap(), saved);
    assert!(!saved.exists());
    fs::rename(&away, &saved).unwrap();
    assert_eq!(launch_root(None, false, Some(&home), Some(&user)).unwrap(), saved);
    let (_, settings) = call(&app, Method::GET, uri, None).await;
    assert_eq!(settings["savedRootMissing"], false);
    assert_eq!(settings["savedRoot"], json!(saved));
    assert_eq!(fs::read(&preference).unwrap(), before);
}

#[tokio::test]
async fn workspace_backup_restores_trash_from_an_independent_project_copy() {
    use std::fs;
    use vangogh_server::workspace::Workspace;

    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let source = home.join("Original volume");
    let restored = home.join("Replacement volume");
    let ws = Workspace::open(&source).await.unwrap();
    let project = ws.create_project("Brand", "").await.unwrap();
    let file = ws.create_file(&project.id, Some("Archived screen")).await.unwrap();
    let before = fs::read(ws.file_paths(&file.id).await.unwrap().0).unwrap();
    ws.trash_file(&file.id).await.unwrap();
    drop(ws);
    // Copy just the project. The containing workspace, user preferences and
    // original volume are all unavailable during the recovery.
    let copy = restored.join("Moved project");
    crate::copy_dir(&source.join("Brand"), &copy);
    fs::rename(&source, home.join("Offline")).unwrap();
    let manifest = copy.join("vangogh.project.json");
    let config = fs::read(&manifest).unwrap();
    let original = fs::metadata(&copy).unwrap().permissions();
    let mut restricted = original.clone();
    restricted.set_readonly(true);
    fs::set_permissions(&copy, restricted).unwrap();
    let ws = support::open_workspace(&restored, false).await;
    // Read-only directory flags do not imply denied writes on every OS
    // or for privileged accounts. Exercise real denial when enforced.
    let probe = copy.join("write-probe");
    match fs::write(&probe, []) {
        Ok(()) => fs::remove_file(probe).unwrap(),
        Err(e) => {
            assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied);
            assert!(ws.update_project(&project.id, Some("Should fail"), None).await.is_err());
        }
    }
    fs::set_permissions(&copy, original).unwrap();
    assert_eq!(ws.list_projects().await[0].name, "Brand");
    assert_eq!(fs::read(&manifest).unwrap(), config);
    assert_eq!(ws.restore_file(&file.id).await.unwrap().project_id, project.id);
    drop(ws);
    let reopened = support::open_workspace(&restored, false).await;
    let path = reopened.file_paths(&file.id).await.unwrap().0;
    assert_eq!(path.parent().unwrap(), copy);
    assert_eq!(fs::read(path).unwrap(), before);
    assert!(!source.exists());
}
