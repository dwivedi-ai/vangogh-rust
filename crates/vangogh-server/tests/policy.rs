//! Apply mode, the destructive-change gate, the project AI policy and Pause AI (docs/16 § Safety).

mod support;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use std::sync::Arc;
use support::{call, send, until};
use vangogh_adapters::FakeProvider;
use vangogh_ai::Provider;
use vangogh_ai::messages::Turn;
use vangogh_server::ai::AdapterConfig;
use vangogh_server::{AppState, router};

fn call_turn(name: &str, input: Value) -> Turn {
    Turn {
        content: vec![json!({"type":"tool_use","id":name,"name":name,"input":input})],
        kind: vangogh_ai::messages::TurnKind::Tools,
        ..Default::default()
    }
}

fn done() -> Vec<Turn> {
    vec![call_turn("finish", json!({"summary": "Done."}))]
}

#[tokio::test]
async fn apply_mode_gate_policy_and_pause() {
    let dir = tempfile::tempdir().unwrap();
    let mut turns = vec![call_turn("text_create", json!({"parent": "1:1", "characters": "Hello"}))];
    turns.extend(done());
    turns.push(call_turn("node_delete", json!({"ids": ["1:1"]})));
    turns.extend(done());
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    until(&mut ws, |m| m["type"] == "welcome").await;
    send(
        &mut ws,
        json!({"type":"exec","clientSeq":1,"command":"frame.create","args":{"device":"phone","name":"Login"}}),
    )
    .await;
    until(&mut ws, |m| m["type"] == "ack").await;

    // 1. Apply mode: the run's changes are committed when it ends, attributed to the AI, and one
    //    undo by the person who asked removes them.
    send(&mut ws, json!({"type":"ai.run","clientSeq":2,"prompt":"Add a greeting","scope":["1:1"],"mode":"apply"}))
        .await;
    let applied = until(&mut ws, |m| m["type"] == "applied").await;
    assert_eq!(applied["tx"]["actor"]["type"], "agent");
    let run = until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] != "running").await;
    assert_eq!((run["run"]["status"].as_str(), run["run"]["mode"].as_str()), (Some("applied"), Some("apply")));
    let doc = state.hub.peek_document(&f.id).await.unwrap();
    assert!(doc.nodes.values().any(|n| n.text.as_ref().is_some_and(|t| t.characters == "Hello")));
    send(&mut ws, json!({"type":"undo","clientSeq":3})).await;
    until(&mut ws, |m| m["type"] == "ack" && m["clientSeq"] == 3).await;
    let doc = state.hub.peek_document(&f.id).await.unwrap();
    assert!(!doc.nodes.values().any(|n| n.kind == vangogh_schema::NodeKind::Text), "one undo removes the AI's change");

    // 2. The gate: deleting a screen is never applied automatically, even in Apply mode.
    send(&mut ws, json!({"type":"ai.run","clientSeq":4,"prompt":"Clean up","mode":"apply"})).await;
    let run = until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] != "running").await;
    assert_eq!(run["run"]["status"], "awaitingReview");
    assert_eq!(run["run"]["gate"], "Deletes the screen “Login”");
    let rid = run["run"]["runId"].as_str().unwrap().to_string();
    send(&mut ws, json!({"type":"ai.reject","clientSeq":5,"runId":rid})).await;
    until(&mut ws, |m| m["type"] == "ack" && m["clientSeq"] == 5).await;

    // 3. Policy: no Apply mode, and runs must be given layers.
    let base = format!("/api/projects/{}/ai-policy", p.id);
    let (_, pol) = call(&app, Method::GET, &base, None).await;
    assert_eq!(
        pol,
        json!({"allowApply": true, "maxScope": "file", "confirmDeletesFrom": 10, "readScope": "file", "researchWeb": true})
    );
    let (s, _) = call(
        &app,
        Method::PUT,
        &base,
        Some(json!({"allowApply": false, "maxScope": "selection", "confirmDeletesFrom": 5})),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert!(dir.path().join("P/.vangogh/config/ai-policy.json").exists());
    send(&mut ws, json!({"type":"ai.run","clientSeq":6,"prompt":"x","scope":["1:1"],"mode":"apply"})).await;
    let r = until(&mut ws, |m| m["clientSeq"] == 6).await;
    assert_eq!((r["type"].as_str(), r["error"]["code"].as_str()), (Some("reject"), Some("policy")));
    send(&mut ws, json!({"type":"ai.run","clientSeq":7,"prompt":"x"})).await;
    let r = until(&mut ws, |m| m["clientSeq"] == 7).await;
    assert_eq!(r["error"]["code"], "policy");
    assert!(r["error"]["message"].as_str().unwrap().contains("Select or attach layers"));
    let (s, _) = call(&app, Method::PUT, &base, Some(json!({"confirmDeletesFrom": 0}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // A read scope narrower than the file also needs layers to work on.
    let (s, _) = call(&app, Method::PUT, &base, Some(json!({"readScope": "pages"}))).await;
    assert_eq!(s, StatusCode::OK);
    send(&mut ws, json!({"type":"ai.run","clientSeq":9,"prompt":"x"})).await;
    let r = until(&mut ws, |m| m["clientSeq"] == 9).await;
    assert!(r["error"]["message"].as_str().unwrap().contains("only lets the AI see"), "{r}");
    let (_, pol) = call(&app, Method::GET, &base, None).await;
    assert_eq!((pol["readScope"].as_str(), pol["maxScope"].as_str()), (Some("pages"), Some("file")));

    // 4. Pause AI refuses new runs until resumed.
    let (_, st) = call(&app, Method::POST, "/api/ai/pause", Some(json!({"paused": true}))).await;
    assert_eq!(st["paused"], true);
    send(&mut ws, json!({"type":"ai.run","clientSeq":8,"prompt":"x","scope":["1:1"]})).await;
    let r = until(&mut ws, |m| m["clientSeq"] == 8).await;
    assert_eq!(r["error"]["code"], "ai_paused");
    let (_, st) = call(&app, Method::POST, "/api/ai/pause", Some(json!({"paused": false}))).await;
    assert_eq!(st["paused"], false);
    let (_, st) = call(&app, Method::GET, "/api/ai/status", None).await;
    assert_eq!(st["paused"], false);
}

#[test]
fn the_gate_counts_existing_layers_and_screens() {
    use vangogh_commands::Registry;
    use vangogh_doc::{Actor, Doc, Draft, IdGen, Transaction};
    let mut doc = Doc::new_with_page("P");
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(1, &doc);
    reg.exec(&mut doc, &mut ids, Actor::System, "frame.create", json!({"device": "phone", "name": "A"})).unwrap();
    for i in 0..3 {
        reg.exec(&mut doc, &mut ids, Actor::System, "shape.createRectangle", json!({"parent": "1:1", "x": i * 20}))
            .unwrap();
    }
    let delete = |ids: &[&str]| {
        let mut d = Draft::new(&doc);
        let ops = ids.iter().map(|i| vangogh_doc::Op::Delete { id: i.parse().unwrap() }).collect();
        d.apply(Transaction::new(ops, Actor::System, "t")).unwrap();
        d
    };
    let two = delete(&["1:2", "1:3"]);
    assert_eq!(vangogh_server::ai::destructive_gate(&doc, &two, 3), None);
    assert_eq!(vangogh_server::ai::destructive_gate(&doc, &two, 2).as_deref(), Some("Deletes 2 layers"));
    let screen = delete(&["1:1"]);
    assert_eq!(vangogh_server::ai::destructive_gate(&doc, &screen, 100).as_deref(), Some("Deletes the screen “A”"));
}

#[tokio::test]
async fn parts_of_a_suggestion_can_be_accepted_or_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let mut turns = vec![Turn {
        content: vec![
            json!({"type":"tool_use","id":"a","name":"node_setFill","input":{"ids":["1:2"],"color":"#FF0000"}}),
            json!({"type":"tool_use","id":"b","name":"node_setOpacity","input":{"ids":["1:2"],"opacity":0.5}}),
            json!({"type":"tool_use","id":"c","name":"node_setFill","input":{"ids":["1:3"],"color":"#00FF00"}}),
        ],
        kind: vangogh_ai::messages::TurnKind::Tools,
        ..Default::default()
    }];
    turns.extend(done());
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    until(&mut ws, |m| m["type"] == "welcome").await;
    let mut seq = 0;
    for (cmd, args) in [
        ("frame.create", json!({"device":"phone","name":"Login"})),
        ("shape.createRectangle", json!({"parent":"1:1","name":"A"})),
        ("shape.createRectangle", json!({"parent":"1:1","name":"B","x":50})),
    ] {
        seq += 1;
        send(&mut ws, json!({"type":"exec","clientSeq":seq,"command":cmd,"args":args})).await;
        until(&mut ws, |m| m["type"] == "ack").await;
    }
    send(&mut ws, json!({"type":"ai.run","clientSeq":10,"prompt":"Recolor"})).await;
    let draft = until(&mut ws, |m| m["type"] == "ai.draft" && m["base"].is_object()).await;
    assert_eq!(
        (draft["from"].clone(), draft["ops"].clone()),
        (json!(3), json!([])),
        "the 3 ops came as they were staged"
    );
    assert_eq!(draft["base"]["1:2"]["opacity"], json!(1.0), "the draft says what each property was before");
    let run = until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] == "awaitingReview").await;
    let rid = run["run"]["runId"].as_str().unwrap().to_string();

    // Accept only A's fill: one undoable step; A's opacity and B stay suggested.
    send(&mut ws, json!({"type":"ai.accept","clientSeq":11,"runId":rid,"only":[{"id":"1:2","paths":["fills"]}]})).await;
    let applied = until(&mut ws, |m| m["type"] == "applied").await;
    assert_eq!(applied["tx"]["ops"].as_array().unwrap().len(), 1);
    let rest = until(&mut ws, |m| m["type"] == "ai.draft").await;
    assert_eq!(rest["ops"].as_array().unwrap().len(), 2);
    until(&mut ws, |m| m["type"] == "ack" && m["clientSeq"] == 11).await;
    let doc = state.hub.peek_document(&f.id).await.unwrap();
    let a = &doc.nodes[&"1:2".parse().unwrap()];
    let red = |p: &vangogh_schema::Paint| p.representative_color().r;
    assert_eq!((red(&a.fills[0]), a.opacity), (1.0, 1.0));

    // Reject everything about A, then the rest of B: the run ends as applied (part of it was).
    send(&mut ws, json!({"type":"ai.reject","clientSeq":12,"runId":rid,"only":[{"id":"1:2"}]})).await;
    let rest = until(&mut ws, |m| m["type"] == "ai.draft").await;
    assert_eq!(rest["ops"].as_array().unwrap().len(), 1);
    send(&mut ws, json!({"type":"ai.reject","clientSeq":13,"runId":rid,"only":[{"id":"1:3"}]})).await;
    let run = until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] != "awaitingReview").await;
    assert_eq!(run["run"]["status"], "applied");
    let doc = state.hub.peek_document(&f.id).await.unwrap();
    let green = |p: &vangogh_schema::Paint| p.representative_color().g;
    assert!(green(&doc.nodes[&"1:3".parse().unwrap()].fills[0]) < 1.0, "B was never changed");

    // Picking something that isn't in the suggestion is an error.
    send(&mut ws, json!({"type":"ai.accept","clientSeq":14,"runId":rid,"only":[{"id":"1:3"}]})).await;
    let r = until(&mut ws, |m| m["clientSeq"] == 14).await;
    assert_eq!(r["type"], "reject");
}

#[tokio::test]
async fn a_run_sees_open_comments_on_its_scope_and_the_style_digest() {
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(Provider::new(FakeProvider::new(done())));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    until(&mut ws, |m| m["type"] == "welcome").await;
    send(&mut ws, json!({"type":"exec","clientSeq":1,"command":"markup.apply","args":{"markup":"<Screen name=\"Login\" device=\"phone\"><Rect name=\"Button\" x=24 y=300 w=345 h=48 fill=\"#1473E6\" radius=8/><Rect name=\"Field\" x=24 y=200 w=345 h=48/></Screen>"}})).await;
    until(&mut ws, |m| m["type"] == "ack").await;
    let anchor =
        |id: &str| json!({"pageId": "0:1", "nodeId": id, "offset": {"x": 1, "y": 1}, "point": {"x": 25, "y": 301}});
    let page: Value = {
        let doc = state.hub.peek_document(&f.id).await.unwrap();
        json!(doc.nodes.values().find(|n| n.kind == vangogh_schema::NodeKind::Page).unwrap().id.to_string())
    };
    let mut a = anchor("1:2");
    a["pageId"] = page.clone();
    call(
        &app,
        Method::POST,
        &format!("/api/files/{}/comments", f.id),
        Some(json!({"anchor": a, "body": "Button text is hard to read"})),
    )
    .await;
    let mut b = anchor("1:3");
    b["pageId"] = page;
    call(
        &app,
        Method::POST,
        &format!("/api/files/{}/comments", f.id),
        Some(json!({"anchor": b, "body": "Field is fine"})),
    )
    .await;

    send(&mut ws, json!({"type":"ai.run","clientSeq":2,"prompt":"Fix it","scope":["1:2"]})).await;
    until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] != "running").await;
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let first = fake.requests.lock().unwrap()[0]["messages"][0]["content"][0]["text"].as_str().unwrap().to_string();
    assert!(first.contains("<comments>") && first.contains("“Button text is hard to read”"), "{first}");
    assert!(!first.contains("Field is fine"), "comments outside the scope stay out");
    assert!(first.contains("<style>") && first.contains("#1473E6"), "{first}");
    assert!(first.contains("The screen around it"), "{first}");
}

#[tokio::test]
async fn activity_lists_runs_and_comments_and_an_applied_run_can_be_undone() {
    let dir = tempfile::tempdir().unwrap();
    let mut turns = vec![call_turn("node_setOpacity", json!({"ids": ["1:1"], "opacity": 0.5}))];
    turns.extend(done());
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    until(&mut ws, |m| m["type"] == "welcome").await;
    send(
        &mut ws,
        json!({"type":"exec","clientSeq":1,"command":"frame.create","args":{"device":"phone","name":"Login"}}),
    )
    .await;
    let created = until(&mut ws, |m| m["type"] == "applied").await;
    until(&mut ws, |m| m["type"] == "ack").await;
    send(&mut ws, json!({"type":"ai.run","clientSeq":2,"prompt":"Fade it","scope":["1:1"],"mode":"apply"})).await;
    let run = until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] == "applied").await;
    let rid = run["run"]["runId"].as_str().unwrap().to_string();
    let page = state
        .hub
        .peek_document(&f.id)
        .await
        .unwrap()
        .nodes
        .values()
        .find(|n| n.kind == vangogh_schema::NodeKind::Page)
        .unwrap()
        .id
        .to_string();
    call(
        &app,
        Method::POST,
        &format!("/api/files/{}/comments", f.id),
        Some(json!({"anchor": {"pageId": page, "point": {"x": 1, "y": 1}}, "body": "Looks good"})),
    )
    .await;

    let (_, items) = call(&app, Method::GET, "/api/activity", None).await;
    let items = items.as_array().unwrap();
    assert_eq!(items.len(), 2);
    let r = items.iter().find(|i| i["kind"] == "run").unwrap();
    assert_eq!(
        (r["run"]["runId"].as_str(), r["canRevert"].as_bool(), r["fileName"].as_str()),
        (Some(rid.as_str()), Some(true), Some("Home"))
    );
    assert!(items.iter().any(|i| i["kind"] == "comment" && i["body"] == "Looks good" && i["author"] == "You"));
    let (_, scoped) = call(&app, Method::GET, &format!("/api/activity?projectId={}&fileId=nope", p.id), None).await;
    assert_eq!(scoped, json!([]));

    let (s, detail) = call(&app, Method::GET, &format!("/api/files/{}/runs/{rid}", f.id), None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(detail["context"].as_str().unwrap().contains("Task: Fade it"), "what the AI saw: {detail}");
    assert_eq!(detail["steps"][0]["tool"], "node_setOpacity");

    // A later edit of the same property wins. An unrelated manual rename
    // survives undoing this run, including after the earlier refusal.
    let doc = state.hub.open(&f.id).await.unwrap();
    let other = state.hub.join(&doc).await.session;
    let layer = "1:1".parse().unwrap();
    state.hub.apply_ops(&doc, other, vec![vangogh_doc::Op::set(layer, "opacity", 0.25)], "Manual").await.unwrap();
    let err = state.ai.revert(&state.hub, &doc, other, &rid).await.err().unwrap();
    assert_eq!(err.code, "conflict");
    assert_eq!(state.hub.document(&doc).await.nodes[&layer].opacity, 0.25);
    state.hub.undo_redo_with(&doc, other, false, None).await.unwrap();
    state.hub.apply_ops(&doc, other, vec![vangogh_doc::Op::set(layer, "name", "Payment")], "Manual").await.unwrap();
    state.hub.leave(&doc, other).await;
    // Drain the three broadcasts from the other tab, including the rename.
    for _ in 0..3 {
        until(&mut ws, |m| m["type"] == "applied").await;
    }
    // Undo run: one step on the requester's history; the record says reverted.
    send(&mut ws, json!({"type":"ai.revert","clientSeq":3,"runId":rid})).await;
    let applied = until(&mut ws, |m| m["type"] == "applied").await;
    assert!(applied["tx"]["label"].as_str().unwrap().starts_with("Undo AI run"));
    assert_eq!(applied["tx"]["actor"], created["tx"]["actor"], "one person, one id (H1 S18)");
    until(&mut ws, |m| m["type"] == "ack" && m["clientSeq"] == 3).await;
    let doc = state.hub.peek_document(&f.id).await.unwrap();
    assert_eq!(doc.nodes[&"1:1".parse().unwrap()].opacity, 1.0);
    assert_eq!(doc.nodes[&layer].name, "Payment");
    let (_, items) = call(&app, Method::GET, "/api/activity", None).await;
    let r = items.as_array().unwrap().iter().find(|i| i["kind"] == "run").unwrap().clone();
    assert_eq!((r["run"]["status"].as_str(), r["canRevert"].as_bool()), (Some("reverted"), Some(false)));
    send(&mut ws, json!({"type":"ai.revert","clientSeq":4,"runId":rid})).await;
    let again = until(&mut ws, |m| m["clientSeq"] == 4).await;
    assert_eq!((again["type"].as_str(), again["error"]["code"].as_str()), (Some("reject"), Some("invalid_state")));
}

/// H1 S1: an Apply run whose requester disconnects before it finishes is still committed like any
/// change (op log, broadcast to the others, version) — it used to change memory only, then fail.
#[tokio::test]
async fn apply_run_commits_properly_after_the_requester_leaves() {
    let dir = tempfile::tempdir().unwrap();
    let provider =
        Arc::new(Provider::new(vangogh_adapters::demo::DemoProvider { delay: std::time::Duration::from_millis(150) }));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let url = format!("ws://{addr}/api/files/{}/sync", f.id);
    let (mut a, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    until(&mut a, |m| m["type"] == "welcome").await;
    send(&mut a, json!({"type":"exec","clientSeq":1,"command":"markup.apply","args":{"markup":"<Rect name=\"Box\" w=40 h=40 fill=\"#111111\"/>"}})).await;
    let ack = until(&mut a, |m| m["type"] == "ack").await;
    let rect = ack["select"][0].as_str().unwrap().to_string();
    // A watcher stays connected.
    let (mut b, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let welcome = until(&mut b, |m| m["type"] == "welcome").await;
    let v0 = welcome["version"].as_u64().unwrap();

    send(&mut a, json!({"type":"ai.run","clientSeq":2,"prompt":"Make it pop","scope":[rect],"mode":"apply"})).await;
    until(&mut a, |m| m["type"] == "ai.started").await;
    a.close(None).await.unwrap();
    drop(a);

    // The watcher gets the change as a normal applied transaction, attributed to the AI.
    let applied = until(&mut b, |m| m["type"] == "applied").await;
    assert_eq!(applied["tx"]["actor"]["type"], "agent");
    assert!(applied["version"].as_u64().unwrap() > v0);
    let run = until(&mut b, |m| m["type"] == "ai.run" && m["run"]["status"] != "running").await;
    assert_eq!(run["run"]["status"], "applied", "{run}");
    // It's durable: a fresh load (snapshot + op log) has it.
    let d = state.hub.open(&f.id).await.unwrap();
    state.hub.snapshot(&d).await.unwrap();
    let (path, _) = state.ws.file_paths(&f.id).await.unwrap();
    let reloaded = vangogh_io::load(&path).unwrap();
    let live = state.hub.document(&d).await;
    assert_eq!(reloaded.document().nodes, live.nodes);
    let box_now = &live.nodes[&rect.parse().unwrap()];
    assert_ne!(
        box_now.fills,
        vec![vangogh_schema::Paint::solid(vangogh_schema::Color::from_hex("#111111").unwrap())],
        "the demo AI recolored it"
    );
}
