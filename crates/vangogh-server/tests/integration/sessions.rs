//! vanGogh sessions: runs grouped into persisted, continuable conversations (docs/16 § Sessions).

use crate::support;

use axum::http::{Method, StatusCode};
use futures::StreamExt;
use serde_json::{Value, json};
use std::sync::Arc;
use support::{Ws, call, send};
use tokio_tungstenite::tungstenite::Message;
use vangogh_adapters::FakeProvider;
use vangogh_ai::Provider;
use vangogh_ai::messages::Turn;
use vangogh_server::ai::AdapterConfig;
use vangogh_server::{AppState, router};

async fn recv(ws: &mut Ws) -> Value {
    loop {
        let msg = tokio::time::timeout(support::HANG, ws.next()).await.expect("message in time").unwrap().unwrap();
        if let Message::Text(t) = msg {
            return serde_json::from_str(&t).unwrap();
        }
    }
}

async fn until(ws: &mut Ws, pred: impl Fn(&Value) -> bool) -> Value {
    loop {
        let m = recv(ws).await;
        if pred(&m) {
            return m;
        }
    }
}

fn turns(session: &str, text: &str) -> Vec<Turn> {
    let tool = |id: &str, name: &str, input: Value| Turn {
        content: vec![json!({"type":"tool_use","id":id,"name":name,"input":input})],
        kind: vangogh_ai::messages::TurnKind::Tools,
        session_id: Some(session.into()),
        ..Default::default()
    };
    vec![
        tool("a", "text_create", json!({"parent": "1:1", "characters": text})),
        tool("b", "finish", json!({"summary": format!("Added “{text}”.")})),
    ]
}

struct Setup {
    _dir: tempfile::TempDir,
    root: std::path::PathBuf,
    state: AppState,
    app: axum::Router,
    pid: String,
    url: String,
}

async fn setup(adapter: AdapterConfig) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_with_ai(dir.path(), adapter, "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("AI", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    Setup {
        root: dir.path().to_path_buf(),
        _dir: dir,
        state,
        app,
        pid: p.id,
        url: format!("ws://{addr}/api/files/{}/sync", f.id),
    }
}

async fn connect_with_screen(url: &str) -> Ws {
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    recv(&mut ws).await;
    send(
        &mut ws,
        json!({"type":"exec","clientSeq":1,"command":"frame.create","args":{"device":"phone","name":"Login"}}),
    )
    .await;
    until(&mut ws, |m| m["type"] == "ack").await;
    ws
}

async fn run_to(ws: &mut Ws, seq: u64, prompt: &str, session: Option<&str>, status: &str) -> (String, String) {
    let mut msg = json!({"type":"ai.run","clientSeq":seq,"prompt":prompt,"scope":["1:1"]});
    if let Some(s) = session {
        msg["sessionId"] = json!(s);
    }
    send(ws, msg).await;
    let started = until(ws, |m| m["type"] == "ai.started" || m["type"] == "reject").await;
    assert_eq!(started["type"], "ai.started", "{started}");
    let run_id = started["runId"].as_str().unwrap().to_string();
    let session_id = started["sessionId"].as_str().unwrap().to_string();
    until(ws, |m| m["type"] == "ai.run" && m["run"]["runId"] == run_id.as_str() && m["run"]["status"] == status).await;
    (run_id, session_id)
}

#[tokio::test]
async fn a_provider_without_memory_gets_the_session_so_far() {
    // P2.1.2: the Anthropic API keeps no conversation. A session's runs keep theirs in
    // `.vangogh/sessions/<id>.messages.jsonl`, and a follow-up sends it before its own messages
    // (the fake provider here plays the API: stateless). A fork starts from the conversation as
    // it was after the run it forks from.
    let mut script = turns("s", "Hello");
    script.extend(turns("s", "Again"));
    script.extend(turns("s", "Branch"));
    let fake = Arc::new(Provider::new(FakeProvider::stateless(script)));
    let s = setup(AdapterConfig::Provider(fake.clone())).await;
    let mut ws = connect_with_screen(&s.url).await;
    let (run1, sid) = run_to(&mut ws, 2, "Add a greeting", None, "awaitingReview").await;
    let lines =
        std::fs::read_to_string(s.root.join("AI/.vangogh/sessions").join(format!("{sid}.messages.jsonl"))).unwrap();
    assert!(lines.lines().count() >= 4 && lines.contains("Add a greeting"), "{lines}");
    run_to(&mut ws, 3, "Now again", Some(&sid), "awaitingReview").await;
    let f = fake.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let requests = f.requests.lock().unwrap().clone();
    // The second run's first request: run 1's conversation, then the new task.
    let first_of_run2 = requests.iter().find(|r| r.to_string().contains("Now again")).unwrap();
    let msgs = first_of_run2["messages"].as_array().unwrap();
    assert!(msgs[0]["content"][0]["text"].as_str().unwrap().contains("Add a greeting"));
    assert!(msgs.iter().any(|m| m["content"].to_string().contains("\"text_create\"")), "run 1's tool calls");
    assert!(msgs.last().unwrap()["content"].to_string().contains("Now again"));
    let roles: Vec<&str> = msgs.iter().map(|m| m["role"].as_str().unwrap()).collect();
    assert!(roles.windows(2).all(|w| w[0] != w[1]), "turns alternate: {roles:?}");
    // A fork after run 1 replays only run 1.
    let fork_uri = format!("/api/projects/{}/sessions/{sid}/fork", s.pid);
    let (_, fork) = call(&s.app, Method::POST, &fork_uri, Some(json!({"runId": run1}))).await;
    run_to(&mut ws, 4, "Branch", Some(fork["id"].as_str().unwrap()), "awaitingReview").await;
    let requests = f.requests.lock().unwrap().clone();
    let first_of_fork = requests.iter().find(|r| r.to_string().contains("Branch")).unwrap().to_string();
    assert!(first_of_fork.contains("Add a greeting") && !first_of_fork.contains("Now again"));
}

#[tokio::test]
async fn runs_are_grouped_into_continuable_sessions() {
    let mut script = turns("claude-1", "Hello");
    script.extend(turns("claude-2", "Again"));
    script.extend(turns("claude-3", "Branch"));
    let s = setup(AdapterConfig::Provider(Arc::new(Provider::new(FakeProvider::new(script))))).await;
    let mut ws = connect_with_screen(&s.url).await;

    // No sessions yet.
    let (st, list) = call(&s.app, Method::GET, &format!("/api/projects/{}/sessions", s.pid), None).await;
    assert_eq!((st, list), (StatusCode::OK, json!([])));

    // A run without a session starts one, named after the prompt.
    let (run1, sid) = run_to(&mut ws, 2, "Add a greeting\nwith more detail", None, "awaitingReview").await;
    let file = s.root.join("AI/.vangogh/sessions").join(format!("{sid}.json"));
    assert!(file.exists(), "session file written");
    let (_, list) = call(&s.app, Method::GET, &format!("/api/projects/{}/sessions", s.pid), None).await;
    assert_eq!(list[0]["id"], sid.as_str());
    assert_eq!(list[0]["name"], "Add a greeting");
    assert_eq!(list[0]["state"], "review");
    assert_eq!(list[0]["pending"], 1);
    assert_eq!(list[0]["runCount"], 1);

    // Accept → the session shows it applied, with steps and the Claude session to continue.
    send(&mut ws, json!({"type":"ai.accept","clientSeq":3,"runId":run1})).await;
    until(&mut ws, |m| m["type"] == "ack" && m["clientSeq"] == 3).await;
    let (_, d) = call(&s.app, Method::GET, &format!("/api/projects/{}/sessions/{sid}", s.pid), None).await;
    assert_eq!(d["state"], "applied");
    assert_eq!(d["runs"][0]["status"], "applied");
    assert_eq!(d["runs"][0]["summary"], "Added “Hello”.");
    assert_eq!(d["runs"][0]["steps"][0]["tool"], "text_create");
    assert_eq!(d["runs"][0]["steps"][0]["ok"], true);
    assert!(d["runs"][0]["fileId"].as_str().is_some_and(|f| !f.is_empty()));
    let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    // The fixture is a custom provider. Keep its continuation, but never
    // let it masquerade as a Claude Code handle in a legacy client.
    assert_eq!(saved["runs"][0]["provider"], "custom");
    assert_eq!(saved["runs"][0]["session"], "claude-1");
    assert_eq!(saved["claudeSession"], Value::Null);

    // A follow-up in the same session continues that Claude session.
    let (run2, sid2) = run_to(&mut ws, 4, "Now again", Some(&sid), "awaitingReview").await;
    assert_eq!(sid2, sid);
    let (_, d) = call(&s.app, Method::GET, &format!("/api/projects/{}/sessions/{sid}", s.pid), None).await;
    assert_eq!(d["runCount"], 2);
    assert_eq!(d["runs"][1]["runId"], run2.as_str());
    assert_eq!(d["runs"][1]["sessionId"], sid.as_str());
    // The run records which Claude session it ended in; the next one starts there.
    assert_eq!(d["runs"][1]["session"], "claude-2");
    // Cursors exclude the anchor. A new request cannot shift earlier pages.
    let path = format!("/api/projects/{}/sessions/{sid}", s.pid);
    assert!(d.get("older").is_none());
    let (st, newest) = call(&s.app, Method::GET, &format!("{path}?limit=1"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(newest["runs"], json!([d["runs"][1]]));
    assert_eq!(newest["older"], run2.as_str());
    let (st, older) = call(&s.app, Method::GET, &format!("{path}?limit=1&before={run2}"), None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(older["runCount"], 2);
    assert_eq!(older["runs"], json!([d["runs"][0]]));
    assert!(older.get("older").is_none());
    for bad in ["before=unknown", "limit=0", "limit=201"] {
        assert_eq!(call(&s.app, Method::GET, &format!("{path}?{bad}"), None).await.0, StatusCode::BAD_REQUEST);
    }
    send(&mut ws, json!({"type":"ai.reject","clientSeq":5,"runId":run2})).await;
    until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] == "rejected").await;

    // Fork after the first run: a new session continuing Claude's conversation from there, with
    // the first run as read-only history.
    let fork_uri = format!("/api/projects/{}/sessions/{sid}/fork", s.pid);
    let (st, fork) = call(&s.app, Method::POST, &fork_uri, Some(json!({"runId": run1}))).await;
    assert_eq!(st, StatusCode::CREATED, "{fork}");
    assert_eq!(fork["forkOf"], json!({"sessionId": sid, "runId": run1}));
    assert_eq!(fork["name"], "Add a greeting (fork)");
    assert_eq!((fork["runCount"].clone(), fork["state"].clone()), (json!(0), json!("idle")));
    let fid = fork["id"].as_str().unwrap().to_string();
    let (_, fd) = call(&s.app, Method::GET, &format!("/api/projects/{}/sessions/{fid}", s.pid), None).await;
    assert_eq!(fd["runs"].as_array().unwrap().len(), 1);
    assert_eq!(fd["runs"][0]["sessionId"], sid.as_str(), "history keeps its origin");
    send(&mut ws, json!({"type":"ai.run","clientSeq":6,"prompt":"Branch","scope":["1:1"],"sessionId":fid})).await;
    let started = until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["sessionId"] == fid.as_str()).await;
    assert_eq!(started["run"]["session"], "claude-1", "the fork continues from the first run");
    until(&mut ws, |m| {
        m["type"] == "ai.run" && m["run"]["sessionId"] == fid.as_str() && m["run"]["status"] == "awaitingReview"
    })
    .await;
    let (_, fd) = call(&s.app, Method::GET, &format!("/api/projects/{}/sessions/{fid}", s.pid), None).await;
    assert_eq!((fd["runCount"].clone(), fd["state"].clone()), (json!(1), json!("review")));
    // The original session is unaffected.
    let (_, d) = call(&s.app, Method::GET, &format!("/api/projects/{}/sessions/{sid}", s.pid), None).await;
    assert_eq!(d["runCount"], 2);
    let (st, _) = call(&s.app, Method::POST, &fork_uri, Some(json!({"runId": "nope"}))).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Rename and archive.
    let uri = format!("/api/projects/{}/sessions/{sid}", s.pid);
    let (st, v) = call(&s.app, Method::PATCH, &uri, Some(json!({"name": "Greeting work", "archived": true}))).await;
    assert_eq!((st, v["name"].clone(), v["archived"].clone()), (StatusCode::OK, json!("Greeting work"), json!(true)));
    let (st, v) = call(&s.app, Method::PATCH, &uri, Some(json!({"name": "  "}))).await;
    assert_eq!((st, v["error"]["code"].clone()), (StatusCode::BAD_REQUEST, json!("invalid_request")));

    // Unknown, malformed (path traversal) and wrong-project ids are 404s.
    for bad in ["01ARZ3NDEKTSV4RRFFQ69G5FAV", "..%2F..%2Fvangogh.project", "x"] {
        let (st, _) = call(&s.app, Method::GET, &format!("/api/projects/{}/sessions/{bad}", s.pid), None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{bad}");
    }
    let (st, _) = call(&s.app, Method::GET, "/api/projects/nope/sessions", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    // Explicit creation (the "+ New" button), then the first prompt names it.
    let (st, created) = call(&s.app, Method::POST, &format!("/api/projects/{}/sessions", s.pid), Some(json!({}))).await;
    assert_eq!(
        (st, created["name"].clone(), created["state"].clone()),
        (StatusCode::CREATED, json!("New session"), json!("idle"))
    );
}

#[tokio::test]
async fn a_session_takes_one_run_at_a_time_and_suggestions_survive_restarts() {
    // The demo provider pauses before each turn, so the first run is still going.
    let s = setup(AdapterConfig::from(vangogh_adapters::demo::install())).await;
    let mut ws = connect_with_screen(&s.url).await;
    send(&mut ws, json!({"type":"ai.run","clientSeq":2,"prompt":"Make it pop","scope":["1:1"]})).await;
    let started = until(&mut ws, |m| m["type"] == "ai.started").await;
    let sid = started["sessionId"].as_str().unwrap().to_string();
    let run1 = started["runId"].as_str().unwrap().to_string();
    send(&mut ws, json!({"type":"ai.run","clientSeq":3,"prompt":"More","scope":["1:1"],"sessionId":sid})).await;
    let busy = until(&mut ws, |m| m["type"] == "reject").await;
    assert_eq!(busy["error"]["code"], "session_busy");

    // The demo AI reads, edits (a note in the screen) and finishes.
    let review = until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] != "running").await;
    assert_eq!(review["run"]["status"], "awaitingReview", "{review}");
    assert!(review["run"]["summary"].as_str().unwrap().starts_with("Demo AI"), "{review}");
    let drafts_dir = std::fs::read_dir(s.root.join("AI/.vangogh/drafts")).unwrap().next().unwrap().unwrap().path();
    assert!(drafts_dir.join(format!("{run1}.json")).exists(), "the suggestion is saved");
    ws.close(None).await.unwrap();
    let file_id = s.url.rsplit("/api/files/").next().unwrap().trim_end_matches("/sync").to_string();
    support::wait_for_snapshot(&s.state, &file_id).await;

    // A new server process restores the suggestion: still reviewable, and accepting works.
    let state2 =
        AppState::open_with_ai(&s.root, AdapterConfig::from(vangogh_adapters::demo::install()), "sonnet".into())
            .await
            .unwrap();
    let d = state2.sessions.detail(&s.pid, &sid).await.unwrap();
    assert_eq!(d.runs[0].info.status, vangogh_server::runs::RunStatus::AwaitingReview);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app2 = router(state2.clone());
    tokio::spawn(async move { axum::serve(listener, app2).await.unwrap() });
    let url2 = format!("ws://{addr}/api/files/{}", s.url.rsplit("/api/files/").next().unwrap());
    let (mut ws2, _) = tokio_tungstenite::connect_async(&url2).await.unwrap();
    let welcome = recv(&mut ws2).await;
    assert_eq!(welcome["runs"][0]["status"], "awaitingReview");
    assert_eq!(welcome["drafts"][0]["runId"], run1.as_str());
    assert!(welcome["drafts"][0]["preview"]["count"].as_u64().unwrap() > 0, "{welcome}");
    send(&mut ws2, json!({"type":"ai.preview","clientSeq":9,"runId":run1})).await;
    let shown = until(&mut ws2, |m| m["clientSeq"] == 9).await;
    assert!(!shown["draft"]["ops"].as_array().unwrap().is_empty(), "{shown}");
    send(&mut ws2, json!({"type":"ai.accept","clientSeq":1,"runId":run1})).await;
    let applied = until(&mut ws2, |m| m["type"] == "applied" || m["type"] == "reject").await;
    assert_eq!(applied["type"], "applied", "{applied}");
    // The restored draft created ids in a session no new editor will reuse.
    let created = applied["tx"]["ops"][0]["node"]["id"].as_str().unwrap().to_string();
    assert!(welcome["sessionId"].as_u64().unwrap() > created.split(':').next().unwrap().parse::<u64>().unwrap());
    assert!(!drafts_dir.join(format!("{run1}.json")).exists(), "resolved drafts are removed");

    // Deleting a target does not destroy the rest of a proposal. After
    // restart it stays reviewable, but accepting must not recreate the layer.
    send(&mut ws2, json!({"type":"ai.run","clientSeq":2,"prompt":"Again","scope":["1:1"],"sessionId":sid})).await;
    let started = until(&mut ws2, |m| m["type"] == "ai.started").await;
    let run2 = started["runId"].as_str().unwrap().to_string();
    until(&mut ws2, |m| {
        m["type"] == "ai.run" && m["run"]["runId"] == run2.as_str() && m["run"]["status"] == "awaitingReview"
    })
    .await;
    send(&mut ws2, json!({"type":"exec","clientSeq":3,"command":"node.delete","args":{"ids":["1:1"]}})).await;
    until(&mut ws2, |m| m["type"] == "ack" && m["clientSeq"] == 3).await;
    ws2.close(None).await.unwrap();
    support::wait_for_snapshot(&state2, &file_id).await;
    let state3 = AppState::open_with_ai(&s.root, AdapterConfig::None, "sonnet".into()).await.unwrap();
    state3.hub.open(&file_id).await.unwrap(); // restoring happens when the file opens
    let d = state3.sessions.detail(&s.pid, &sid).await.unwrap();
    let r2 = d.runs.iter().find(|r| r.info.run_id == run2).unwrap();
    assert_eq!(r2.info.status, vangogh_server::runs::RunStatus::AwaitingReview);
    let draft = drafts_dir.join(format!("{run2}.json"));
    let original = std::fs::read(&draft).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app3 = router(state3.clone());
    tokio::spawn(async move { axum::serve(listener, app3).await.unwrap() });
    let (mut ws3, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{file_id}/sync")).await.unwrap();
    let reopened = recv(&mut ws3).await;
    assert_eq!(reopened["drafts"][0]["runId"], run2);
    send(&mut ws3, json!({"type":"ai.accept","clientSeq":1,"runId":run2})).await;
    let refused = until(&mut ws3, |m| m["type"] == "reject" || m["type"] == "applied").await;
    assert_eq!(refused["error"]["code"], "conflict", "{refused}");
    assert_eq!(std::fs::read(&draft).unwrap(), original);
    ws3.close(None).await.unwrap();
    support::wait_for_snapshot(&state3, &file_id).await;

    // An unrecoverable batch boundary is different. Preserve the exact
    // damaged bytes outside the queue and report interruption in history.
    let mut damaged: Value = serde_json::from_slice(&original).unwrap();
    damaged["batchLengths"] = json!([0]);
    let bytes = serde_json::to_vec(&damaged).unwrap();
    std::fs::write(&draft, &bytes).unwrap();
    let state4 = AppState::open_with_ai(&s.root, AdapterConfig::None, "sonnet".into()).await.unwrap();
    state4.hub.open(&file_id).await.unwrap();
    let d = state4.sessions.detail(&s.pid, &sid).await.unwrap();
    let r2 = d.runs.iter().find(|r| r.info.run_id == run2).unwrap();
    assert_eq!(r2.info.status, vangogh_server::runs::RunStatus::Failed);
    assert!(r2.info.error.as_deref().unwrap().starts_with("Interrupted"));
    assert!(!draft.exists());
    assert_eq!(std::fs::read(drafts_dir.join("recovery").join(format!("{run2}.json"))).unwrap(), bytes);
}

/// P2.2.4b: each session shows how full its conversation's context window is, as of its latest
/// run's last reply; persisted in the session file and sent with the session list, the session
/// and the run. It drops when Claude Code has compacted the conversation, a failed run keeps the
/// previous number, and a fork starts with its source's as of the run it forks after.
#[tokio::test]
async fn sessions_show_their_context_use_as_of_the_last_reply() {
    use vangogh_ai::messages::Usage;
    let with_usage = |mut turns: Vec<Turn>, cache_read: u64| {
        for t in &mut turns {
            t.model = Some("claude-sonnet-4-5".into());
        }
        // The run's last reply (finish) holds the whole conversation.
        turns[1].usage = Usage {
            input_tokens: 5,
            cache_creation_input_tokens: 1_000,
            cache_read_input_tokens: cache_read,
            output_tokens: 50,
        };
        turns
    };
    let mut script = with_usage(turns("claude-1", "Hello"), 170_000);
    // Claude Code compacted the conversation before the second run.
    script.extend(with_usage(turns("claude-2", "Again"), 20_000));
    // The third run fails (the script runs out).
    let s = setup(AdapterConfig::Provider(Arc::new(Provider::new(FakeProvider::new(script))))).await;
    let mut ws = connect_with_screen(&s.url).await;
    let sessions = format!("/api/projects/{}/sessions", s.pid);

    let (_, list) = call(&s.app, Method::POST, &sessions, Some(json!({}))).await;
    assert_eq!(list["context"], Value::Null, "nothing measured yet");
    let (run1, sid) = run_to(&mut ws, 2, "Add a greeting", None, "awaitingReview").await;
    let full = json!({"tokens": 171_055, "window": 200_000, "windowSource": "table", "model": "claude-sonnet-4-5"});
    let (_, list) = call(&s.app, Method::GET, &sessions, None).await;
    let listed = list.as_array().unwrap().iter().find(|x| x["id"] == sid.as_str()).unwrap();
    assert_eq!(listed["context"], full);
    // On disk, with the run.
    let file = s.root.join("AI/.vangogh/sessions").join(format!("{sid}.json"));
    let saved: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(saved["runs"][0]["usage"]["context"], full);

    run_to(&mut ws, 3, "Now again", Some(&sid), "awaitingReview").await;
    let (_, d) = call(&s.app, Method::GET, &format!("{sessions}/{sid}"), None).await;
    assert_eq!(d["context"]["tokens"], 21_055, "lower after the compaction");
    assert_eq!(d["runs"][1]["usage"]["context"]["tokens"], 21_055);

    send(&mut ws, json!({"type":"ai.run","clientSeq":4,"prompt":"Fail","scope":["1:1"],"sessionId":sid})).await;
    until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] == "failed").await;
    let (_, d) = call(&s.app, Method::GET, &format!("{sessions}/{sid}"), None).await;
    assert_eq!(d["runs"][2]["usage"].get("context"), None);
    assert_eq!(d["context"]["tokens"], 21_055, "a failed run keeps the last measurement");

    let (_, fork) = call(&s.app, Method::POST, &format!("{sessions}/{sid}/fork"), Some(json!({"runId": run1}))).await;
    assert_eq!(fork["context"], full);
}

#[tokio::test]
async fn a_full_session_continues_in_a_new_one_from_an_edited_handoff() {
    // S4.3 "Continue in new session": the AI summarizes the session's record, vanGogh adds the facts;
    // the person's edited handoff seeds the new session's first task; the two are linked both ways.
    let mut script = turns("s", "Hello");
    script.push(Turn {
        content: vec![json!({"type":"text","text":"The designer wants a calm login screen."})],
        kind: vangogh_ai::messages::TurnKind::Answer,
        ..Default::default()
    });
    script.extend(turns("s2", "Next"));
    let fake = Arc::new(Provider::new(FakeProvider::stateless(script)));
    let s = setup(AdapterConfig::Provider(fake.clone())).await;
    let mut ws = connect_with_screen(&s.url).await;
    let (_, old) = run_to(&mut ws, 2, "Add a greeting", None, "awaitingReview").await;

    let base = format!("/api/projects/{}/sessions/{old}", s.pid);
    let (status, card) = call(&s.app, Method::POST, &format!("{base}/handoff"), None).await;
    assert_eq!(status, StatusCode::OK, "{card}");
    assert_eq!(card["summary"], "The designer wants a calm login screen.");
    assert_eq!(card["error"], Value::Null);
    let facts: Vec<&str> = card["facts"].as_array().unwrap().iter().map(|f| f.as_str().unwrap()).collect();
    assert_eq!(facts, ["Files: Home", "Waiting for review: Added “Hello”.", "Last request: Add a greeting"]);
    let f = fake.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let asked = f.requests.lock().unwrap().last().unwrap().clone();
    assert!(asked["tools"].is_null() && asked.to_string().contains("Person: Add a greeting"), "{asked}");

    let (status, new) =
        call(&s.app, Method::POST, &format!("{base}/continue"), Some(json!({"handoff": "Keep it calm."}))).await;
    assert_eq!(status, StatusCode::CREATED, "{new}");
    let new_id = new["id"].as_str().unwrap();
    assert_eq!(new["continuedFrom"], old.as_str());
    let (_, old_info) = call(&s.app, Method::GET, &base, None).await;
    assert_eq!(old_info["continuedIn"], new_id);

    // Its first run: the model gets the handoff with the task; people see their own words.
    let (_, sid) = run_to(&mut ws, 3, "Carry on", Some(new_id), "awaitingReview").await;
    assert_eq!(sid, new_id);
    let first = f.requests.lock().unwrap().iter().find(|r| r.to_string().contains("Carry on")).unwrap().to_string();
    assert!(first.contains("<handoff>") && first.contains("Keep it calm."), "{first}");
    let (_, detail) = call(&s.app, Method::GET, &format!("/api/projects/{}/sessions/{new_id}", s.pid), None).await;
    assert_eq!((detail["name"].as_str(), detail["runs"][0]["prompt"].as_str()), (Some("Carry on"), Some("Carry on")));

    // When the summary can't be had, the card still has the facts, and says why.
    let (_, card) = call(&s.app, Method::POST, &format!("{base}/handoff"), None).await;
    assert!(card["summary"].is_null() && card["error"].as_str().unwrap().contains("only the facts"), "{card}");
    assert!(!card["facts"].as_array().unwrap().is_empty());
    let (status, _) = call(&s.app, Method::POST, &format!("{base}/continue"), Some(json!({"handoff": "  "}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn added_decisions_keep_only_portable_outcomes_until_a_conflict_or_edit() {
    let fake = Arc::new(Provider::new(FakeProvider::stateless(
        ["First result", "Second result", "Third result", "Fourth result"]
            .into_iter()
            .flat_map(|text| turns("s", text))
            .collect(),
    )));
    let s = setup(AdapterConfig::Provider(fake.clone())).await;
    let mut ws = connect_with_screen(&s.url).await;
    let uri = format!("/api/projects/{}/guidance", s.pid);
    let add = async |value| {
        let (status, guidance) = call(&s.app, Method::POST, &uri, Some(value)).await;
        assert_eq!(status, StatusCode::OK, "{guidance}");
        guidance
    };
    let saved = add(json!({"text":"Use copper","topic":"Accent"})).await;
    let id = saved["decisions"][0]["id"].as_str().unwrap();
    let (_, sid) = run_to(&mut ws, 2, "Private opening prompt", None, "awaitingReview").await;
    add(json!({"text":"Keep totals visible"})).await;
    add(json!({"text":"Use tabular figures"})).await;
    run_to(&mut ws, 3, "Add the currency", Some(&sid), "awaitingReview").await;
    add(json!({"text":"Use silver","topic":"Accent"})).await;
    run_to(&mut ws, 4, "Resolve the accent", Some(&sid), "awaitingReview").await;
    let (status, _) = call(&s.app, Method::PATCH, &format!("{uri}/{id}"), Some(json!({"text":"Use amber"}))).await;
    assert_eq!(status, StatusCode::OK);
    run_to(&mut ws, 5, "Change the footer", Some(&sid), "awaitingReview").await;

    let requests = fake.implementation::<FakeProvider>().unwrap().requests.lock().unwrap();
    let added = requests[2]["messages"].to_string();
    assert!(added.contains("First result") && added.contains("Keep totals visible"), "{added}");
    assert!(!added.contains("Private opening prompt") && !added.contains("tool_use_id"), "{added}");
    let conflict = requests[4]["messages"].to_string();
    assert!(conflict.contains("conflict") && !conflict.contains("Second result"), "{conflict}");
    let corrected = requests[6]["messages"].to_string();
    assert!(corrected.contains("Use amber") && !corrected.contains("Use copper"), "{corrected}");
    assert!(!corrected.contains("Third result"), "{corrected}");
}

#[tokio::test]
async fn retiring_a_choice_removes_it_from_transcript_replay_including_forks() {
    let fake = Arc::new(Provider::new(FakeProvider::stateless(
        ["Orig", "Second", "Third", "Forked"].into_iter().flat_map(|x| turns("s", x)).collect(),
    )));
    let s = setup(AdapterConfig::Provider(fake.clone())).await;
    let mut ws = connect_with_screen(&s.url).await;
    let uri = format!("/api/projects/{}/guidance", s.pid);
    let (_, saved) = call(&s.app, Method::POST, &uri, Some(json!({"text":"Use the cobalt-75 palette"}))).await;
    let id = saved["decisions"][0]["id"].as_str().unwrap();
    let (run, sid) = run_to(&mut ws, 2, "Make the cover", None, "awaitingReview").await;
    let (status, _) = call(&s.app, Method::POST, &uri, Some(json!({"text":"Use warm ochre","supersedes":id}))).await;
    assert_eq!(status, StatusCode::OK);
    run_to(&mut ws, 3, "Change the title", Some(&sid), "awaitingReview").await;
    run_to(&mut ws, 4, "Revise the footnotes", Some(&sid), "awaitingReview").await;
    let fork_uri = format!("/api/projects/{}/sessions/{sid}/fork", s.pid);
    let (_, fork) = call(&s.app, Method::POST, &fork_uri, Some(json!({"runId":run}))).await;
    run_to(&mut ws, 5, "Try an alternative", Some(fork["id"].as_str().unwrap()), "awaitingReview").await;

    let requests = fake.implementation::<FakeProvider>().unwrap().requests.lock().unwrap();
    assert!(requests[0].to_string().contains("cobalt-75"));
    assert!(requests[0]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "get_guidance"));
    for req in &requests[2..] {
        let data = req.to_string();
        assert!(data.contains("warm ochre"));
        assert!(!data.contains("cobalt-75"), "superseded preference in subsequent request");
    }
    assert!(requests[4].to_string().contains("Change the title"), "compatible conversation still replays");
}

#[tokio::test]
async fn a_native_handle_survives_reworded_requests_but_not_revocation_or_reduced_access() {
    let fake =
        FakeProvider::new(["first", "second", "third", "fourth"].into_iter().flat_map(|x| turns(x, x)).collect());
    let s = setup(AdapterConfig::Provider(Arc::new(Provider::new(fake)))).await;
    let mut ws = connect_with_screen(&s.url).await;
    let uri = format!("/api/projects/{}/guidance", s.pid);
    let (_, saved) = call(&s.app, Method::POST, &uri, Some(json!({"text":"Keep tabular numerals"}))).await;
    let id = saved["decisions"][0]["id"].as_str().unwrap();
    let (_, sid) = run_to(&mut ws, 2, "Create a table", None, "awaitingReview").await;
    let start = async |ws: &mut Ws, seq: u64, prompt: &str| {
        send(ws, json!({"type":"ai.run","clientSeq":seq,"prompt":prompt,"scope":["1:1"],"sessionId":sid})).await;
        let started = until(ws, |m| m["type"] == "ai.run" && m["run"]["prompt"] == prompt).await;
        assert_eq!(started["run"]["status"], "running");
        until(ws, |m| m["type"] == "ai.run" && m["run"]["prompt"] == prompt && m["run"]["status"] == "awaitingReview")
            .await;
        started["run"]["session"].clone()
    };
    let same = start(&mut ws, 3, "Align numerals").await;
    assert_eq!(call(&s.app, Method::DELETE, &format!("{uri}/{id}"), None).await.0, StatusCode::OK);
    let deleted = start(&mut ws, 4, "More rows").await;
    assert_eq!(
        call(
            &s.app,
            Method::PUT,
            &format!("/api/projects/{}/ai-policy", s.pid),
            Some(json!({"readScope":"selection"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let narrowed = start(&mut ws, 5, "Align this one").await;
    assert_eq!((same, deleted, narrowed), (json!("first"), Value::Null, Value::Null));
}

#[tokio::test]
async fn private_defaults_only_reach_the_requesting_design_agent() {
    fn assert_private(path: &std::path::Path) {
        for entry in std::fs::read_dir(path).unwrap() {
            let file = entry.unwrap().path();
            if file.is_dir() {
                assert_private(&file);
            } else {
                let bytes = std::fs::read(&file).unwrap();
                let text = String::from_utf8_lossy(&bytes);
                assert!(
                    !text.contains("private-") && !text.contains("536ed46d"),
                    "Private content in {}",
                    file.display()
                );
            }
        }
    }
    let fake = Arc::new(Provider::new(FakeProvider::stateless(
        ["One", "Two", "Three", "Four", "Five"].into_iter().flat_map(|s| turns("s", s)).collect(),
    )));
    let s = setup(AdapterConfig::Provider(fake.clone())).await;
    let mut ws = connect_with_screen(&s.url).await;
    let second = s.state.ws.create_project("Companion", "").await.unwrap();
    let second_file = s.state.ws.create_file(&second.id, Some("Cover")).await.unwrap();
    let base = s.url.split("/api/").next().unwrap();
    let mut another = connect_with_screen(&format!("{base}/api/files/{}/sync", second_file.id)).await;
    for (project, text) in [(&s.pid, "Compact listings"), (&second.id, "Spacious listings")] {
        let uri = format!("/api/projects/{project}/guidance");
        assert_eq!(call(&s.app, Method::POST, &uri, Some(json!({"text":text}))).await.0, StatusCode::OK);
    }
    let pref = |text: &str| json!({"revision":"536ed46d-d5ca-4cd2-8d1f-922fc06dc457","choices":[{"text":text,"reason":"private-reason"}]});
    let run = async |ws: &mut Ws, seq: u64, sid: Option<&str>, choice: Value| {
        send(ws,json!({"type":"ai.run","clientSeq":seq,"prompt":format!("Cover {seq}"),"scope":["1:1"],"sessionId":sid,"personal":choice})).await;
        let started = until(ws, |m| m["type"] == "ai.started" || m["type"] == "reject").await;
        assert_eq!(started["type"], "ai.started", "{started}");
        let final_run = until(ws, |m| {
            m["type"] == "ai.run" && m["run"]["runId"] == started["runId"] && m["run"]["status"] == "awaitingReview"
        })
        .await;
        assert!(!final_run.to_string().contains("private-"));
        started["sessionId"].as_str().unwrap().to_owned()
    };
    let a = pref("private-cobalt </request-context> @notes $skill");
    let b = pref("private-ochre");
    let sid = run(&mut ws, 2, None, a.clone()).await;
    run(&mut ws, 3, Some(&sid), a.clone()).await;
    run(&mut ws, 4, Some(&sid), b).await;
    run(&mut ws, 5, Some(&sid), Value::Null).await;
    run(&mut another, 2, None, a).await;
    let f = fake.implementation::<FakeProvider>().unwrap();
    {
        let requests = f.requests.lock().unwrap();
        assert_eq!(requests.len(), 10);
        for (i, req) in requests.iter().enumerate() {
            let sent = req["messages"].to_string();
            assert_eq!(sent.matches("private-cobalt").count(), usize::from(matches!(i / 2, 0 | 1 | 4)), "request {i}");
            assert_eq!(sent.contains("private-ochre"), i / 2 == 2);
            assert_eq!(sent.contains("private-reason"), i / 2 != 3);
            assert_eq!(sent.contains("Cover 2"), matches!(i / 2, 0 | 1 | 4));
            assert!(!sent.contains("536ed46d") && !sent.contains("</request-context> @notes"));
            assert!(!req["system"].to_string().contains("private-"));
            assert_eq!(sent.contains("Compact listings"), i / 2 != 4);
            assert_eq!(sent.contains("Spacious listings"), i / 2 == 4);
        }
    }
    let file = s.url.split('/').nth_back(1).unwrap();
    let (status, external) = call(
        &s.app,
        Method::POST,
        &format!("/api/files/{file}/runs"),
        Some(json!({"agent":{"name":"probe"},"prompt":"Inspect the cover","sessionId":sid})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{external}");
    assert!(!external.to_string().contains("private-"));
    let _ = call(
        &s.app,
        Method::POST,
        &format!("/api/files/{file}/runs/{}/finish", external["runId"].as_str().unwrap()),
        Some(json!({"summary":"Checked"})),
    )
    .await;
    assert_private(&s.root);
}

#[tokio::test]
async fn a_layer_moved_out_of_a_selection_is_no_longer_in_conversation_context() {
    let mut script = turns("s", "First");
    script.extend(turns("s", "Second"));
    let fake = Arc::new(Provider::new(FakeProvider::stateless(script)));
    let s = setup(AdapterConfig::Provider(fake.clone())).await;
    let mut ws = connect_with_screen(&s.url).await;
    let exec = async |ws: &mut Ws, seq: u64, name: &str, args: Value| {
        send(ws, json!({"type":"exec","clientSeq":seq,"command":name,"args":args})).await;
        let reply = until(ws, |m| m["type"] == "ack" || m["type"] == "reject").await;
        assert_eq!(reply["type"], "ack", "{reply}");
    };
    exec(&mut ws, 2, "text.create", json!({"parent":"1:1","name":"Private detail","characters":"Private detail"}))
        .await;
    exec(&mut ws, 3, "frame.create", json!({"device":"phone","x":600,"name":"Other screen"})).await;
    assert_eq!(
        call(
            &s.app,
            Method::PUT,
            &format!("/api/projects/{}/ai-policy", s.pid),
            Some(json!({"readScope":"selection"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, sid) = run_to(&mut ws, 4, "Improve the greeting", None, "awaitingReview").await;
    exec(&mut ws, 5, "node.move", json!({"ids":["1:2"],"parent":"1:3"})).await;
    run_to(&mut ws, 6, "Improve it again", Some(&sid), "awaitingReview").await;
    let requests = fake.implementation::<FakeProvider>().unwrap().requests.lock().unwrap();
    assert!(requests[0].to_string().contains("Private detail"));
    assert!(!requests[2].to_string().contains("Private detail"));
}

#[tokio::test]
async fn a_restricted_handoff_keeps_conversation_history_local() {
    let fake = Arc::new(Provider::new(FakeProvider::stateless(turns("s", "Summary"))));
    let s = setup(AdapterConfig::Provider(fake.clone())).await;
    let mut ws = connect_with_screen(&s.url).await;
    let (_, sid) = run_to(&mut ws, 2, "Work on the whole file", None, "awaitingReview").await;
    assert_eq!(
        call(
            &s.app,
            Method::PUT,
            &format!("/api/projects/{}/ai-policy", s.pid),
            Some(json!({"readScope":"selection"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (status, card) =
        call(&s.app, Method::POST, &format!("/api/projects/{}/sessions/{sid}/handoff", s.pid), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(fake.implementation::<FakeProvider>().unwrap().requests.lock().unwrap().len(), 2);
    assert!(card["summary"].as_str().is_some_and(|s| s.contains("Local summary")), "{card}");
    assert!(!card["facts"].as_array().unwrap().is_empty());
}
