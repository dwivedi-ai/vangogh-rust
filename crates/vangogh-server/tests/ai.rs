#[path = "ai/billing.rs"]
mod billing;
#[path = "ai/directions.rs"]
mod directions;
#[cfg(unix)]
#[path = "ai/retirement.rs"]
mod retirement;
#[path = "ai/runtime_contract.rs"]
mod runtime_contract;
mod support;

use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use support::wait_for;
use support::{Ws, recv, send, tool_turn};
use vangogh_adapters::FakeProvider;
use vangogh_ai::Provider;
use vangogh_ai::messages::Turn;
use vangogh_server::ai::AdapterConfig;
use vangogh_server::{AppState, router};

/// Receive until a message of `kind` arrives (collecting everything seen).
async fn until(ws: &mut Ws, kind: &str, seen: &mut Vec<Value>) -> Value {
    loop {
        let m = recv(ws).await;
        seen.push(m.clone());
        if m["type"] == kind {
            return m;
        }
    }
}

fn script(screen: &str) -> Vec<Turn> {
    vec![
        tool_turn("a", "text_create", json!({"parent": screen, "characters": "Welcome back", "x": 24, "y": 64})),
        // (The fake answers the request that closes the conversation after finish itself.)
        tool_turn("b", "finish", json!({"summary": "Added a heading."})),
    ]
}

#[tokio::test]
async fn ai_run_streams_a_draft_that_can_be_accepted_undone_or_rejected() {
    let dir = tempfile::tempdir().unwrap();
    // Two scripted runs: the first gets accepted, the second rejected.
    let mut turns = script("1:1");
    turns.extend(script("1:1"));
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("AI", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let url = format!("ws://{addr}/api/files/{}/sync", f.id);

    let (mut a, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let w = recv(&mut a).await;
    assert_eq!(w["runs"], json!([]));
    send(
        &mut a,
        json!({"type":"exec","clientSeq":1,"command":"frame.create","args":{"device":"phone","name":"Login"}}),
    )
    .await;
    recv(&mut a).await;
    let ack = recv(&mut a).await;
    assert_eq!(ack["select"][0], "1:1");

    // A second client watches.
    let (mut b, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    recv(&mut b).await;

    send(&mut a, json!({"type":"ai.run","clientSeq":2,"prompt":"Add a heading","scope":["1:1"]})).await;
    let mut seen = vec![];
    let started = until(&mut a, "ai.started", &mut seen).await;
    let run_id = started["runId"].as_str().unwrap().to_string();
    let review = loop {
        let m = until(&mut a, "ai.run", &mut seen).await;
        if m["run"]["status"] == "awaitingReview" {
            break m;
        }
    };
    assert_eq!(review["run"]["summary"], "Added a heading.");
    assert_eq!(review["run"]["session"], "claude-session-1");
    assert_eq!(review["run"]["requestedBy"], w["sessionId"]);
    let draft = seen.iter().rev().find(|m| m["type"] == "ai.draft" && m["ops"][0].is_object()).expect("draft streamed");
    assert_eq!(draft["ops"][0]["op"], "create");
    assert!(
        seen.iter()
            .any(|m| m["type"] == "ai.event" && m["event"]["kind"] == "tool" && m["event"]["name"] == "text_create")
    );
    // The live document is untouched until someone accepts.
    let live = state.hub.document(&state.hub.open(&f.id).await.unwrap()).await;
    assert_eq!(live.nodes.len(), 3);
    // The watcher saw the same suggestion.
    let mut seen_b = vec![];
    loop {
        let m = until(&mut b, "ai.run", &mut seen_b).await;
        if m["run"]["status"] == "awaitingReview" {
            break;
        }
    }
    assert!(seen_b.iter().any(|m| m["type"] == "ai.draft"));

    // A client joining now gets the waiting suggestion's summary, and asks for the one it shows;
    // the reply goes to it alone (B never sees an `ai.preview`, below).
    let (mut c, _) = tokio_tungstenite::connect_async(&url).await.unwrap();
    let compact = recv(&mut c).await;
    assert_eq!(compact["drafts"][0]["ops"], json!([]));
    assert_eq!(compact["drafts"][0]["base"], json!({}));
    assert_eq!(compact["drafts"][0]["preview"]["count"], draft["ops"].as_array().unwrap().len());
    assert_eq!(compact["drafts"][0]["preview"]["nodeId"], draft["ops"][0]["node"]["id"]);
    send(&mut c, json!({"type":"ai.preview","clientSeq":1,"runId":run_id})).await;
    let response = recv(&mut c).await;
    assert_eq!(response["type"], "ai.preview");
    assert_eq!(response["clientSeq"], 1);
    assert_eq!(response["draft"]["runId"], run_id.as_str());
    assert_eq!(response["draft"]["ops"], draft["ops"]);
    assert!(response["draft"]["preview"].is_null(), "{response}");

    // A Stop sent while the final response was in flight is not a rejection.
    send(&mut c, json!({"type":"ai.cancel","clientSeq":2,"runId":run_id})).await;
    let late = until(&mut c, "reject", &mut vec![]).await;
    assert_eq!(late["clientSeq"], 2);
    assert_eq!(late["error"]["code"], "invalid_state");
    // B accepts → applied (attributed to the agent) for everyone, ack + undo for B.
    send(&mut b, json!({"type":"ai.accept","clientSeq":9,"runId":run_id})).await;
    let applied = until(&mut b, "applied", &mut seen_b).await;
    assert_eq!(applied["tx"]["actor"], json!({"type":"agent","runId": run_id}));
    assert!(seen_b.iter().all(|m| m["type"] != "ai.preview"));
    send(&mut c, json!({"type":"ai.preview","clientSeq":3,"runId":run_id})).await;
    let stale = until(&mut c, "reject", &mut vec![]).await;
    assert_eq!(stale["error"]["code"], "not_found");
    assert_eq!(stale["clientSeq"], 3);
    c.close(None).await.unwrap();
    assert_eq!(applied["tx"]["label"], "Added a heading.");
    let mut review_events = vec![];
    let ack = until(&mut b, "ack", &mut review_events).await;
    assert!(review_events.iter().any(|m| m["type"] == "ai.draft" && m["runId"] == run_id && m["ops"] == json!([])));
    assert_eq!((ack["type"].clone(), ack["canUndo"].clone()), (json!("ack"), json!(true)));
    let live = state.hub.document(&state.hub.open(&f.id).await.unwrap()).await;
    assert!(live.nodes.values().any(|n| n.text.as_ref().is_some_and(|t| t.characters == "Welcome back")));
    send(&mut b, json!({"type":"undo","clientSeq":10})).await;
    assert_eq!(until(&mut b, "applied", &mut seen_b).await["tx"]["origin"], "undo");
    // A lost ack can be retried by its sender, even after undo, without applying again.
    assert_eq!(until(&mut b, "ack", &mut seen_b).await["clientSeq"], 10);
    send(&mut b, json!({"type":"ai.accept","clientSeq":11,"runId":run_id})).await;
    // Checkpoint notifications can be interleaved. No replayed transaction
    // or second draft lifecycle is allowed before the retry acknowledgement.
    let mut retry = Vec::new();
    let reply = until(&mut b, "ack", &mut retry).await;
    assert_eq!(reply["clientSeq"], 11);
    assert!(retry[..retry.len() - 1].iter().all(|m| m["type"] == "versions.changed"), "{retry:?}");
    assert_eq!(state.hub.document(&state.hub.open(&f.id).await.unwrap()).await.nodes.len(), 3);
    // Accepting twice from a different session is refused.
    send(&mut a, json!({"type":"ai.accept","clientSeq":3,"runId":run_id})).await;
    assert_eq!(until(&mut a, "reject", &mut seen).await["error"]["code"], "invalid_state");

    // Second run → rejected.
    send(&mut a, json!({"type":"ai.run","clientSeq":4,"prompt":"Again","scope":["1:1"]})).await;
    let run2 = until(&mut a, "ai.started", &mut seen).await["runId"].as_str().unwrap().to_string();
    loop {
        let m = until(&mut a, "ai.run", &mut seen).await;
        if m["run"]["runId"] == run2.as_str() && m["run"]["status"] == "awaitingReview" {
            break;
        }
    }
    send(&mut a, json!({"type":"ai.reject","clientSeq":5,"runId":run2})).await;
    let rejected = until(&mut a, "ai.run", &mut seen).await;
    assert_eq!(rejected["run"]["status"], "rejected");

    // Unknown scope and empty prompts are refused up front.
    send(&mut a, json!({"type":"ai.run","clientSeq":6,"prompt":"x","scope":["9:9"]})).await;
    assert_eq!(until(&mut a, "reject", &mut seen).await["error"]["code"], "not_found");

    // Both resolved runs are in the file's run log.
    let log = std::fs::read_to_string(dir.path().join("AI/.vangogh/runs").join(format!("{}.jsonl", f.id))).unwrap();
    let statuses: Vec<String> = log
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap()["run"]["status"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(statuses, vec!["applied", "rejected"]);
    assert!(log.contains("\"tool\":\"text_create\""));
}

#[tokio::test]
async fn images_attached_to_a_request_reach_the_model() {
    // P2.2.2: a pasted image (uploaded as a blob) goes with the task as an image block.
    const PNG_2X1: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
        0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x7B, 0x40, 0xE8, 0xDD, 0x00, 0x00, 0x00,
        0x0F, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xC0, 0xC0, 0xF0, 0x1F, 0x00, 0x07, 0x00,
        0x01, 0xFF, 0x7E, 0x08, 0xB1, 0xD0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(Provider::new(FakeProvider::new(script("1:1"))));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("AI", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let blob = vangogh_server::blobs::put(&*state.storage.blobs, &f.project_id, PNG_2X1).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    let (mut a, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    recv(&mut a).await;
    // An image that isn't in the project is refused before anything starts.
    let missing = "0".repeat(64);
    send(&mut a, json!({"type":"ai.run","clientSeq":1,"prompt":"Like this","images":[missing]})).await;
    let r = recv(&mut a).await;
    assert_eq!((r["type"].as_str(), r["error"]["code"].as_str()), (Some("reject"), Some("not_found")), "{r}");
    send(&mut a, json!({"type":"ai.run","clientSeq":2,"prompt":"Make it look like this","images":[blob.hash]})).await;
    let mut seen = vec![];
    until(&mut a, "ai.started", &mut seen).await;
    while until(&mut a, "ai.run", &mut seen).await["run"]["status"] == "running" {}
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let first = fake.requests.lock().unwrap()[0]["messages"][0]["content"].clone();
    assert_eq!(first[0]["type"], "image");
    assert_eq!(first[0]["source"]["media_type"], "image/png");
    assert!(first[1]["text"].as_str().unwrap().contains("Make it look like this"));
}

#[tokio::test]
async fn the_servers_effort_and_output_limit_go_with_each_model_request() {
    // `--ai-effort max --ai-max-tokens 32000`: every turn of a run asks for them.
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(Provider::new(FakeProvider::new(script("1:1"))));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "opus".into()).await.unwrap();
    state.ai.set_tuning(vangogh_server::ai::RunTuning { effort: Some("max".into()), max_tokens: Some(32_000) });
    let p = state.ws.create_project("AI", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    let (mut a, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    recv(&mut a).await;
    send(&mut a, json!({"type":"ai.run","clientSeq":1,"prompt":"Add a heading"})).await;
    let mut seen = vec![];
    until(&mut a, "ai.started", &mut seen).await;
    while until(&mut a, "ai.run", &mut seen).await["run"]["status"] == "running" {}
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let requests = fake.requests.lock().unwrap().clone();
    let in_run: Vec<_> = requests.iter().filter(|r| r["max_tokens"] != 200).collect();
    assert!(!in_run.is_empty());
    for r in in_run {
        assert_eq!((r["model"].as_str(), r["max_tokens"].as_u64()), (Some("opus"), Some(32_000)), "{r}");
        assert_eq!(r["output_config"], json!({"effort": "max"}), "{r}");
    }
}

#[tokio::test]
async fn a_long_draft_streams_each_op_once() {
    // H1 S12: the running draft went out whole after tool calls (≤ 4/s), so a 500-op suggestion
    // cost many times its size. Deltas `{from, ops}` send each staged op once.
    let dir = tempfile::tempdir().unwrap();
    let mut turns: Vec<Turn> = (0..20)
        .map(|i| {
            let rects: String =
                (0..25).map(|k| format!("<Rect name=\"R{i}-{k}\" x={} y={} w=8 h=8/>", k * 10, i * 10)).collect();
            tool_turn(&format!("t{i}"), "markup_apply", json!({"parent": "1:1", "markup": rects}))
        })
        .collect();
    turns.push(tool_turn("f", "finish", json!({"summary": "Added 500 squares."})));
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("AI", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    let (mut a, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    recv(&mut a).await;
    let screen = json!({"type":"exec","clientSeq":1,"command":"frame.create","args":{"device":"desktop"}});
    send(&mut a, screen).await;
    recv(&mut a).await;
    recv(&mut a).await;
    send(&mut a, json!({"type":"ai.run","clientSeq":2,"prompt":"Squares","scope":["1:1"]})).await;
    let mut seen = vec![];
    loop {
        let m = until(&mut a, "ai.run", &mut seen).await;
        if m["run"]["status"] == "awaitingReview" {
            break;
        }
    }
    let drafts: Vec<&Value> = seen.iter().filter(|m| m["type"] == "ai.draft").collect();
    // Put together like a client does.
    let mut ops: Vec<Value> = vec![];
    for d in &drafts {
        let from = d["from"].as_u64().expect("running drafts are deltas") as usize;
        assert!(from <= ops.len());
        ops.truncate(from);
        ops.extend(d["ops"].as_array().unwrap().iter().cloned());
    }
    assert!(ops.len() >= 500, "{} ops", ops.len());
    assert!(drafts.last().unwrap()["base"].is_object(), "the last one brings the base values");
    let op_bytes = serde_json::to_string(&ops).unwrap().len();
    let sent: usize = drafts.iter().map(|d| d.to_string().len()).sum();
    assert!(sent as f64 <= 1.2 * op_bytes as f64, "{sent} bytes streamed for {op_bytes} bytes of ops");
}

#[tokio::test]
async fn ai_status_reports_when_ai_is_off() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let s = state.ai.status().await;
    assert!(!s.report.available);
    assert!(!s.report.message.contains("terminal") && !s.report.message.contains("pnpm"));
    assert!(s.provider.is_none() && s.runtimes.is_empty());
    assert!(s.report.message.contains("disabled"), "{}", s.report.message);
}

/// What a stand-in claude-adapter saw.
#[derive(Default)]
struct StubAdapter {
    /// Optional completed first turn before blocking until cancellation.
    first: std::sync::Mutex<Option<String>>,
    release: tokio::sync::Notify,
    /// `x-claude-adapter-tag` of each `/v1/messages` request.
    message_tags: std::sync::Mutex<Vec<Option<String>>>,
    /// (`x-api-key`, body) of each `/v1/adapter/cancel` request.
    cancels: std::sync::Mutex<Vec<(Option<String>, Value)>>,
}

/// A stand-in claude-adapter: reports usage windows in its status, never answers `/v1/messages`
/// (so a run stays in its first model turn), and records cancels.
async fn stub_adapter() -> (String, Arc<StubAdapter>) {
    use axum::extract::State;
    use axum::http::HeaderMap;
    use axum::routing::{get, post};
    let header = |h: &HeaderMap, name: &str| h.get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let stub = Arc::new(StubAdapter::default());
    let app = axum::Router::new()
        .route("/health", get(|| async { "ok" }))
        .route(
            "/v1/adapter/status",
            get(|| async {
                axum::Json(json!({
                    "claude_code_version": "9.9.9",
                    "model_resolutions": {"haiku": "haiku-reported", "default": "account-default"},
                    "finish_receipt":true,
                    "auth": {"loggedIn": true, "authMethod": "api_key", "apiProvider":"anthropic", "programmatic":true},
                    "usage": {
                        "warnings": ["usage-limit-approaching-seven_day"],
                        "windows": {"five_hour": 0.03, "seven_day": 0.27},
                        "resets": {"five_hour": 1900000000.0, "seven_day": 1901000000, "unknown": 2},
                        // Claude Code 2.1.295 reports allowed_warning for the 7-day limit at 27 %.
                        "limit_warning": {"rate_limit_type": "seven_day", "utilization": 0.27, "resets_at": 1792105200}
                    }
                }))
            }),
        )
        .route(
            "/v1/messages",
            post(move |State(s): State<Arc<StubAdapter>>, h: HeaderMap| async move {
                s.message_tags.lock().unwrap().push(header(&h, "x-claude-adapter-tag"));
                if let Some(sse) = s.first.lock().unwrap().take() {
                    return ([("content-type", "text/event-stream")], sse);
                }
                s.release.notified().await;
                let close = [
                    json!({"type":"message_start","message":{"usage":{"input_tokens":0}}}),
                    json!({"type":"message_delta","delta":{"stop_reason":"end_turn"}}),
                    json!({"type":"message_stop"}),
                ]
                .iter()
                .map(|event| format!("data: {event}\n\n"))
                .collect();
                ([("content-type", "text/event-stream")], close)
            }),
        )
        .route(
            "/v1/adapter/cancel",
            post(
                move |State(s): State<Arc<StubAdapter>>, h: HeaderMap, axum::Json(body): axum::Json<Value>| async move {
                    s.cancels.lock().unwrap().push((header(&h, "x-api-key"), body));
                    axum::Json(json!({"cancelled": 1}))
                },
            ),
        )
        .with_state(stub.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, stub)
}

/// The runs of an open document, as the wire shows them.
async fn runs(state: &AppState, doc: &vangogh_server::docs::OpenDoc) -> Vec<Value> {
    let joined = state.hub.join(doc).await;
    state.hub.leave(doc, joined.session).await;
    joined.runs.iter().map(|r| serde_json::to_value(r).unwrap()).collect()
}

#[tokio::test]
async fn cancelling_a_running_run_tells_claude_adapter_to_stop_it() {
    let dir = tempfile::tempdir().unwrap();
    let (url, stub) = stub_adapter().await;
    let config = AdapterConfig::from(vangogh_adapters::claude::install_bridge(url, Some("key-1".into())));
    let state = AppState::open_with_ai(dir.path(), config, "haiku".into()).await.unwrap();
    // The adapter's usage numbers show in the AI status (camelCase window names).
    let status = serde_json::to_value(state.ai.status().await).unwrap();
    assert_eq!(status["available"], true);
    assert_eq!(status["usage"], json!({"fiveHour": 0.03, "sevenDay": 0.27}));
    // The warning names its limit (P2.2.4b); no raw warning strings reach the app.
    assert_eq!(
        status["usageWarning"],
        json!({"limit": "sevenDay", "utilization": 0.27, "resetsAt": "2026-10-15T23:00:00Z"})
    );
    assert!(status.get("warnings").is_none());

    let p = state.ws.create_project("AI", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let req = vangogh_server::ai::RunRequest { prompt: "Add a heading".into(), ..Default::default() };
    let (run_id, _) = state.ai.start_run(doc.clone(), &p.id, 1, req).await.unwrap();
    let tag = format!("vangogh-run:{run_id}");
    wait_for("the run's first model request", async || !stub.message_tags.lock().unwrap().is_empty()).await;
    assert_eq!(*stub.message_tags.lock().unwrap(), vec![Some(tag.clone())]);
    assert!(stub.cancels.lock().unwrap().is_empty());

    // Neither Trash route may strand a running native operation without an editor.
    let api = router(state.clone());
    let second = state.ws.create_file(&p.id, Some("Other")).await.unwrap();
    let other = state.hub.open(&second.id).await.unwrap();
    for path in [format!("/api/files/{}", f.id), format!("/api/projects/{}", p.id)] {
        let (status, error) = support::json_request(&api, "DELETE", &path, None).await;
        assert_eq!(status, 409, "{error}");
        assert_eq!(error["error"]["code"], "run_active");
        assert!(Arc::ptr_eq(&doc, &state.hub.open(&f.id).await.unwrap()));
        assert!(!doc.is_closed() && !other.is_closed());
    }
    state.ai.cancel(&doc, &run_id).await.unwrap();
    assert_eq!(*stub.cancels.lock().unwrap(), vec![(Some("key-1".to_string()), json!({"tag": tag}))]);
    assert_eq!(runs(&state, &doc).await[0]["status"], "cancelled");
    assert!(state.hub.running_run_ids().await.is_empty());
    // Cancelling again is refused and doesn't reach the adapter.
    assert_eq!(state.ai.cancel(&doc, &run_id).await.unwrap_err().code, "invalid_state");
    assert_eq!(stub.cancels.lock().unwrap().len(), 1);
    let (status, _) = support::json_request(&api, "DELETE", &format!("/api/projects/{}", p.id), None).await;
    assert_eq!(status, 204);
    assert!(doc.is_closed() && other.is_closed());
}

#[tokio::test]
async fn stop_keeps_completed_design_steps_for_review_even_in_apply_mode() {
    stop_partial_design(false).await;
}

#[tokio::test]
async fn unplugging_the_volume_allows_stop_then_reconnect_saves_the_proposal() {
    stop_partial_design(true).await;
}

async fn stop_partial_design(disconnect: bool) {
    use vangogh_server::ai::{Reviewer, RunRequest};
    use vangogh_server::runs::RunMode;
    let dir = tempfile::tempdir().unwrap();
    let (url, stub) = stub_adapter().await;
    *stub.first.lock().unwrap() = Some(
        [
            json!({"type":"message_start","message":{"usage":{"input_tokens":12}}}),
            json!({"type":"claude_adapter_native","name":"Read","ok":true}),
            json!({"type":"content_block_start","index":0,"content_block":{
                "type":"tool_use","name":"text_create","id":"title",
                "input":{"parent":"1:1","characters":"Partial heading","x":18,"y":40}
            }}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use"}}),
            json!({"type":"message_stop"}),
        ]
        .iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect(),
    );
    let config = AdapterConfig::from(vangogh_adapters::claude::install_bridge(url, Some("local".into())));
    let volume = dir.path().canonicalize().unwrap().join("Drive");
    let away = dir.path().join("Away");
    std::fs::create_dir(&volume).unwrap();
    let workspace = vangogh_server::workspace::Workspace::launch(volume.clone(), true, None).await.unwrap();
    let state = AppState::from_workspace(workspace, config, "sonnet".into(), None).await.unwrap();
    let project = state.ws.create_project("Checkout", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Home")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let sid = state.hub.join(&doc).await.session;
    state.hub.exec(&doc, sid, "frame.create", json!({"device":"phone"}), None).await.unwrap();
    let before = state.hub.document(&doc).await;
    let req = RunRequest { prompt: "Add a heading".into(), mode: Some(RunMode::Apply), ..Default::default() };
    let (id, _) = state.ai.start_run(doc.clone(), &project.id, sid, req).await.unwrap();
    wait_for("the second model request", async || stub.message_tags.lock().unwrap().len() == 2).await;
    if disconnect {
        state.hub.snapshot(&doc).await.unwrap();
        std::fs::rename(&volume, &away).unwrap();
    }
    state.ai.cancel(&doc, &id).await.unwrap();
    wait_for("the stopped proposal", async || runs(&state, &doc).await[0]["status"] != "running").await;
    let run = &runs(&state, &doc).await[0];
    assert_eq!(run["status"], "awaitingReview", "{run}");
    assert_eq!(run["stoppedEarly"], "stopped by user");
    assert_eq!(run["stepCount"], 2);
    assert_eq!(run["work"]["state"], "partial");
    if disconnect {
        assert!(run["error"].as_str().unwrap().contains("only in memory"));
        assert!(!volume.exists(), "no recovery write may recreate an unplugged volume");
        std::fs::rename(&away, &volume).unwrap();
        let app = router(state.clone());
        let (status, response) = support::json_request(&app, "POST", "/api/workspace/reconnect", None).await;
        assert_eq!(status, 200, "{response}");
        let detail = state.sessions.detail(&project.id, run["sessionId"].as_str().unwrap()).await.unwrap();
        assert!(!detail.runs[0].info.error.as_deref().unwrap().contains("only in memory"));
        assert!(state.ws.drafts_dir(&file.id).await.unwrap().join(format!("{id}.json")).is_file());
    }
    assert_eq!(run["usage"]["inputTokens"], 12);
    assert!(run["verification"].is_object());
    assert_eq!(
        *stub.cancels.lock().unwrap(),
        vec![(Some("local".to_string()), json!({"tag":format!("vangogh-run:{id}")}))]
    );
    assert_eq!(state.hub.document(&doc).await, before);
    state.ai.accept_some(&doc, sid, &id, None, Reviewer::Person).await.unwrap();
    let accepted = &runs(&state, &doc).await[0];
    assert_eq!(accepted["work"]["state"], "partial");
    assert_eq!(accepted["stoppedEarly"], "stopped by user");
    let after = state.hub.document(&doc).await;
    assert!(after.nodes.values().any(|n| n.text.as_ref().is_some_and(|t| t.characters == "Partial heading")));
    state.hub.undo_redo_with(&doc, sid, false, None).await.unwrap();
    assert_eq!(state.hub.document(&doc).await.nodes, before.nodes);
}

#[tokio::test]
async fn runs_report_usage_windows_and_finished_runs_need_no_provider_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let mut turns = script("1:1");
    turns[0].usage_windows = vec![("five_hour".into(), 0.3), ("seven_day".into(), 0.12)];
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into()).await.unwrap();
    assert_eq!(serde_json::to_value(state.ai.status().await).unwrap()["usage"], json!({}));
    let p = state.ws.create_project("AI", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let editor = state.hub.join(&doc).await.session;
    let frame = state.hub.exec(&doc, editor, "frame.create", json!({"device": "phone", "name": "Login"}), None);
    assert_eq!(frame.await.unwrap().select.unwrap()[0].to_string(), "1:1");
    let req = vangogh_server::ai::RunRequest { prompt: "Add a heading".into(), scope: vec![], ..Default::default() };
    let (run_id, _) = state.ai.start_run(doc.clone(), &p.id, 1, req).await.unwrap();
    wait_for("the run to finish", async || runs(&state, &doc).await[0]["status"] == "awaitingReview").await;

    let run = &runs(&state, &doc).await[0];
    assert_eq!(run["usage"]["windows"], json!({"fiveHour": 0.3, "sevenDay": 0.12}));
    let status = serde_json::to_value(state.ai.status().await).unwrap();
    assert_eq!(status["usage"], json!({"fiveHour": 0.3, "sevenDay": 0.12}));
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    assert!(fake.tags.lock().unwrap().iter().all(|t| t.as_deref() == Some(format!("vangogh-run:{run_id}").as_str())));

    // Discarding a finished suggestion has nothing left to stop at the provider.
    state.ai.cancel(&doc, &run_id).await.unwrap();
    assert!(fake.cancels.lock().unwrap().is_empty());
}

/// H1 S9: Pause AI racing runs that are starting: once paused, no run is left running (a run
/// inserted after the pause collected the running ones used to keep going).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pausing_while_runs_start_leaves_none_running() {
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(Provider::new(vangogh_adapters::demo::DemoProvider { delay: Duration::from_millis(300) }));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("AI", "").await.unwrap();
    for round in 0..15 {
        state.ai.set_paused(false);
        let f = state.ws.create_file(&p.id, Some(&format!("F{round}"))).await.unwrap();
        let doc = state.hub.open(&f.id).await.unwrap();
        let starts: Vec<_> = (0..3)
            .map(|_| {
                let (state, doc, pid) = (state.clone(), doc.clone(), p.id.clone());
                tokio::spawn(async move {
                    let req = vangogh_server::ai::RunRequest { prompt: "Make it pop".into(), ..Default::default() };
                    state.ai.start_run(doc, &pid, 1, req).await
                })
            })
            .collect();
        // Pause AI exactly like the endpoint does, while the runs are starting.
        state.ai.set_paused(true);
        for (doc, run_id) in state.hub.running_run_ids().await {
            let _ = state.ai.cancel(&doc, &run_id).await;
        }
        for s in starts {
            let _ = s.await.unwrap(); // started (then stopped) or refused as paused
        }
        assert!(state.hub.running_run_ids().await.is_empty(), "round {round}: a run kept running after Pause AI");
    }
}

/// A decision sent as the page goes away (`sendBeacon`, the socket closing) lands like one over
/// the socket: an accept is an undo step on that person's session; partial ones re-stage the rest
/// (web review P2).
#[tokio::test]
async fn a_beaconed_decision_keeps_its_undo_step() {
    use tower::ServiceExt;
    let dir = tempfile::tempdir().unwrap();
    let turns = vec![
        tool_turn("1", "shape_createRectangle", json!({"x": 0, "y": 0, "w": 10, "h": 10})),
        tool_turn("2", "shape_createRectangle", json!({"x": 20, "y": 0, "w": 10, "h": 10})),
        tool_turn("3", "finish", json!({"summary": "Two squares."})),
    ];
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("F")).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let s = state.hub.join(&doc).await.session;
    let req = vangogh_server::ai::RunRequest { prompt: "Squares".into(), ..Default::default() };
    let (run, _) = state.ai.start_run(doc.clone(), &p.id, s, req).await.unwrap();
    let app = router(state.clone());
    let status = async || {
        let req = axum::http::Request::get(format!("/api/files/{}/runs/{run}", f.id)).body(axum::body::Body::empty());
        let res = app.clone().oneshot(req.unwrap()).await.unwrap();
        let bytes = http_body_util::BodyExt::collect(res.into_body()).await.unwrap().to_bytes();
        serde_json::from_slice::<Value>(&bytes).unwrap()["run"]["status"].as_str().unwrap().to_string()
    };
    wait_for("the suggestion", async || status().await == "awaitingReview").await;
    let shapes = async || {
        state.hub.document(&doc).await.nodes.values().filter(|n| n.kind == vangogh_schema::NodeKind::Rectangle).count()
    };
    let beacon = async |body: Value| {
        let req = axum::http::Request::post(format!("/api/files/{}/sessions/{s}/decision", f.id))
            .header("content-type", "application/json")
            .body(axum::body::Body::from(body.to_string()))
            .unwrap();
        app.clone().oneshot(req).await.unwrap().status().as_u16()
    };
    assert_eq!(beacon(json!({"runId": run, "kind": "maybe"})).await, 422);
    assert_eq!(beacon(json!({"runId": run, "kind": "accept"})).await, 204);
    assert_eq!((status().await.as_str(), shapes().await), ("applied", 2));
    state.hub.undo_redo_with(&doc, s, false, None).await.unwrap();
    assert_eq!(shapes().await, 0, "one undo on the person's session takes the accept back");
    assert_eq!(beacon(json!({"runId": run, "kind": "reject"})).await, 409, "decided already");
}

/// Runs used to end at 60 model turns.
#[tokio::test]
async fn a_run_goes_on_until_it_is_done() {
    let dir = tempfile::tempdir().unwrap();
    let mut turns = vec![Turn { kind: vangogh_ai::messages::TurnKind::Truncated, ..Default::default() }; 60];
    turns.push(tool_turn("done", "finish", json!({"summary": "Continued successfully."})));
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "opus".into()).await.unwrap();
    let p = state.ws.create_project("AI", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    let (mut a, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    recv(&mut a).await;
    send(&mut a, json!({"type":"ai.run","clientSeq":1,"prompt":"Finish the task"})).await;
    let mut seen = vec![];
    until(&mut a, "ai.started", &mut seen).await;
    let mut done = until(&mut a, "ai.run", &mut seen).await;
    while done["run"]["status"] == "running" {
        done = until(&mut a, "ai.run", &mut seen).await;
    }
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let turns = fake.requests.lock().unwrap().iter().filter(|r| r["max_tokens"] == 32_000).count();
    let run = &done["run"];
    assert_eq!((run["status"].as_str(), turns), (Some("completed"), 61), "{run}");
    assert_eq!(run["summary"], "Continued successfully.");
    assert!(run["error"].is_null());
}

/// Plan § 2: a provider that fails partway keeps what the run staged, for review: the run waits
/// for a person (even in Apply mode it isn't applied) and says why it stopped. A failure before
/// any change is a failed run.
#[tokio::test]
async fn a_provider_failure_keeps_the_staged_work_for_review() {
    let dir = tempfile::tempdir().unwrap();
    // One change, then the script runs out: the next request fails.
    let provider = Arc::new(Provider::new(FakeProvider::new(vec![tool_turn(
        "a",
        "text_create",
        json!({"parent": "1:1", "characters": "Welcome back", "x": 24, "y": 64}),
    )])));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("AI", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (mut a, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    recv(&mut a).await;
    send(
        &mut a,
        json!({"type":"exec","clientSeq":1,"command":"frame.create","args":{"device":"phone","name":"Login"}}),
    )
    .await;
    let mut seen = vec![];
    until(&mut a, "ack", &mut seen).await;

    send(&mut a, json!({"type":"ai.run","clientSeq":2,"prompt":"Add a heading","scope":["1:1"],"mode":"apply"})).await;
    let ended = loop {
        let m = until(&mut a, "ai.run", &mut seen).await;
        if m["run"]["status"] != "running" {
            break m;
        }
    };
    let run = &ended["run"];
    assert_eq!(run["status"], "awaitingReview", "{ended}");
    assert!(run["error"].as_str().unwrap().contains("stopped partway"), "{ended}");
    assert!(run["stoppedEarly"].as_str().unwrap().contains("script exhausted"), "{ended}");
    assert_eq!(run["stepCount"], 1);

    // Nothing staged before the failure: the run failed.
    send(&mut a, json!({"type":"ai.run","clientSeq":3,"prompt":"Again","scope":["1:1"]})).await;
    let ended = loop {
        let m = until(&mut a, "ai.run", &mut seen).await;
        if m["run"]["status"] != "running" && m["run"]["prompt"] == "Again" {
            break m;
        }
    };
    assert_eq!(ended["run"]["status"], "failed", "{ended}");
}

#[cfg(unix)]
mod codex {
    use super::*;
    use std::{fs, path::Path};
    use support::json_request;

    pub(super) async fn checkout(root: &Path) -> (AppState, Ws, String) {
        let peer = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/codex.py");
        let config =
            AdapterConfig::from(vangogh_adapters::codex::install(vangogh_adapters::codex::Codex::with_binary(peer)));
        let state = AppState::open_with_ai(root, config, "test".into()).await.unwrap();
        let project = state.ws.create_project("Checkout", "").await.unwrap();
        let file = state.ws.create_file(&project.id, Some("Payment")).await.unwrap();
        fs::write(root.join("Checkout/AGENTS.md"), "Disposable Checkout project").unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("ws://{}/api/files/{}/sync", listener.local_addr().unwrap(), file.id);
        let app = router(state.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
        recv(&mut ws).await;
        (state, ws, file.id)
    }

    #[tokio::test]
    async fn rejecting_the_rendered_proposal_keeps_native_files_and_receipt() {
        let dir = tempfile::tempdir().unwrap();
        let (state, mut ws, file) = checkout(dir.path()).await;
        let doc = state.hub.open(&file).await.unwrap();
        let mut seen = vec![];
        send(&mut ws, json!({"type":"exec","clientSeq":1,"command":"frame.create","args":{"device":"phone"}})).await;
        assert_eq!(until(&mut ws, "ack", &mut seen).await["select"][0], "1:1");
        send(&mut ws, json!({"type":"exec","clientSeq":2,"command":"frame.create","args":{"device":"phone"}})).await;
        assert_eq!(until(&mut ws, "ack", &mut seen).await["select"][0], "1:2");
        let before = state.hub.document(&doc).await;
        send(&mut ws, json!({"type":"ai.run","clientSeq":3,"prompt":"Research and propose a total","scope":["1:1"]}))
            .await;
        let review = loop {
            let msg = until(&mut ws, "ai.run", &mut seen).await;
            if msg["run"]["status"] != "running" {
                break msg["run"].clone();
            }
        };
        assert_eq!(review["status"], "awaitingReview", "{review}");
        assert!(review["error"].is_null(), "{review}");
        // The peer compares both PNGs and only sends this after the rendered image changes.
        assert_eq!(review["summary"], "Checked the proposal.");
        assert_eq!(review["usage"]["snapshots"], 2);
        assert!(review["verification"].is_object());
        assert!(seen.iter().any(|m| m["type"] == "ai.event"
            && m["event"]
                == json!({"kind":"toolStarted","name":"native.webSearch","native":{"effect":"web","label":"Web"}})));
        assert!(
            seen.iter()
                .any(|m| m["type"] == "ai.event" && m["event"] == json!({"kind":"toolStarted","name":"markup_apply"}))
        );
        assert!(seen.iter().any(|m| m["type"] == "ai.draft" && m["ops"][0]["op"] == "create"));
        assert_eq!(state.hub.document(&doc).await, before);

        let id = review["runId"].as_str().unwrap();
        send(&mut ws, json!({"type":"ai.reject","clientSeq":4,"runId":id})).await;
        until(&mut ws, "ack", &mut seen).await;
        assert_eq!(state.hub.document(&doc).await, before);
        assert_eq!(fs::read_to_string(dir.path().join("Checkout/assets/reference.txt")).unwrap(), "Visible total");
        let (code, receipt) = json_request(&router(state), "GET", &format!("/api/files/{file}/runs/{id}"), None).await;
        assert_eq!(code, 200);
        assert_eq!(receipt["run"]["status"], "rejected");
        assert_eq!(receipt["canRevert"], false);
        let steps = receipt["steps"].as_array().unwrap();
        let notes = dir.path().join("Checkout/.vangogh/research");
        let note = vangogh_ai::research::read_note(&notes, &json!({"id":"R-001"})).unwrap();
        assert!(note.contains("assets/reference.txt") && note.contains("https://example.invalid/pay"));
        assert!(!note.contains("token=private"));
        assert!(note.contains(review["sessionId"].as_str().unwrap()));
        for name in [
            "native.webSearch",
            "native.fileChange",
            "find_project_assets",
            "save_research_note",
            "read_research_note",
            "markup_apply",
            "get_snapshot",
        ] {
            let step =
                steps.iter().find(|s| s["tool"] == name).unwrap_or_else(|| panic!("{name} missing in {steps:?}"));
            assert_eq!(step["ok"], true);
            if name == "native.fileChange" {
                assert!(step["summary"].as_str().unwrap().contains("assets/reference.txt"), "{step}");
                assert_eq!(step["native"], json!({"effect":"files","label":"Files"}), "the adapter classes it");
            }
        }
    }

    #[tokio::test]
    async fn steer_confirms_the_original_turn_and_preserves_the_update_in_history() {
        let dir = tempfile::tempdir().unwrap();
        let (state, mut ws, file) = checkout(dir.path()).await;
        let project = state.ws.project_of_file(&file).await.unwrap();
        let other = state.ws.create_file(&project, Some("Other")).await.unwrap();
        let _other_doc = state.hub.open(&other.id).await.unwrap();
        let app = router(state);
        send(&mut ws, json!({"type":"ai.run","clientSeq":1,"prompt":"Steer checkout"})).await;
        let ready = support::until(&mut ws, |m| m["event"]["text"] == "Ready to steer.").await;
        let id = ready["runId"].as_str().unwrap();
        let path = format!("/api/files/{file}/runs/{id}/steer");
        let wrong = format!("/api/files/{}/runs/{id}/steer", other.id);
        let body = Some(json!({"text":"Keep the total visible."}));
        assert_eq!(json_request(&app, "POST", &wrong, body.clone()).await.0, 409);
        for invalid in [json!({"text":" "}), json!({"text":"a".repeat(16385)}), json!({"text":"hello","scope":[]})] {
            let code = json_request(&app, "POST", &path, Some(invalid)).await.0;
            assert!(matches!(code, 400 | 422));
        }
        assert_eq!(json_request(&app, "POST", &path, body.clone()).await.0, 204);
        let event = support::until(&mut ws, |m| m["event"]["kind"] == "steered").await;
        assert_eq!(event["event"], json!({"kind":"steered","index":0,"text":"Keep the total visible."}));
        let result = support::until(&mut ws, |m| m["run"]["status"] == "completed").await;
        assert_eq!(result["run"]["prompt"], "Steer checkout");
        assert_eq!(result["run"]["steering"], json!(["Keep the total visible."]));
        assert_eq!(json_request(&app, "POST", &path, body).await.0, 409);
        let receipt = json_request(&app, "GET", &format!("/api/files/{file}/runs/{id}"), None).await.1;
        assert_eq!(receipt["run"]["steering"], result["run"]["steering"]);
    }

    #[tokio::test]
    async fn native_requests_respect_denial_stop_and_run_ownership() {
        let dir = tempfile::tempdir().unwrap();
        let (state, mut ws, file) = checkout(dir.path()).await;
        let project = state.ws.project_of_file(&file).await.unwrap();
        let other = state.ws.create_file(&project, Some("Other")).await.unwrap();
        let _other_doc = state.hub.open(&other.id).await.unwrap();
        let app = router(state);
        for (seq, cancel) in [(1, false), (2, true)] {
            send(&mut ws, json!({"type":"ai.run","clientSeq":seq,"prompt":"Ask permission"})).await;
            let started = support::until(&mut ws, |m| m["type"] == "ai.started").await;
            let id = started["runId"].as_str().unwrap();
            let path = format!("/api/files/{file}/runs/{id}/requests");
            wait_for("native approval", async || json_request(&app, "GET", &path, None).await.1[0].is_object()).await;
            let pending = json_request(&app, "GET", &path, None).await.1;
            assert_eq!(pending[0]["method"], "item/commandExecution/requestApproval");
            assert_eq!(pending[0]["params"]["command"], "mkdir exports");
            let deny = Some(json!({"id":pending[0]["id"],"result":{"decision":"decline"}}));
            let wrong = format!("/api/files/{}/runs/{id}/requests", other.id);
            assert_eq!(json_request(&app, "GET", &wrong, None).await.1, json!([]));
            assert_eq!(json_request(&app, "POST", &wrong, deny.clone()).await.0, 409);
            if cancel {
                send(&mut ws, json!({"type":"ai.cancel","clientSeq":3,"runId":id})).await;
            } else {
                assert_eq!(json_request(&app, "POST", &path, deny.clone()).await.0, 204);
            }
            let end = support::until(&mut ws, |m| {
                m["type"] == "ai.run" && m["run"]["runId"] == id && m["run"]["status"] != "running"
            })
            .await;
            if cancel {
                assert_eq!(end["run"]["status"], "cancelled");
            } else {
                assert_eq!(end["run"]["status"], "failed");
                assert!(end["run"]["error"].as_str().unwrap().contains("Permission declined"), "{end}");
            }
            assert_eq!(json_request(&app, "GET", &path, None).await.1, json!([]));
            assert_eq!(json_request(&app, "POST", &path, deny).await.0, 409);
            // Stop can discard a draft but cannot reverse an earlier shell command.
            let receipt = json_request(&app, "GET", &format!("/api/files/{file}/runs/{id}"), None).await.1;
            assert_eq!(receipt["steps"][0]["tool"], "native.commandExecution");
            assert_eq!(receipt["steps"][0]["ok"], true);
            assert!(!receipt.to_string().contains("PRIVATE_ARG"));
            let pid: i32 = fs::read_to_string(dir.path().join("Checkout/peer.pid")).unwrap().parse().unwrap();
            // SAFETY: signal zero checks existence without sending a signal.
            wait_for("Codex peer to exit", async || unsafe { libc::kill(pid, 0) == -1 }).await;
        }
        send(&mut ws, json!({"type":"exec","clientSeq":4,"command":"frame.create","args":{"device":"phone"}})).await;
        let ack = support::until(&mut ws, |m| m["type"] == "ack" && m["clientSeq"] == 4).await;
        assert_eq!(ack["select"][0], "1:1", "manual editing still works");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn two_runtimes_keep_their_own_models_usage_callbacks_and_cancellation() {
    use support::json_request;
    use vangogh_server::ai::RunRequest;
    let dir = tempfile::tempdir().unwrap();
    let (url, stub) = stub_adapter().await;
    let config = AdapterConfig::Registry(vec![
        AdapterConfig::from(vangogh_adapters::claude::install_bridge(url, Some("local".into()))),
        AdapterConfig::from(vangogh_adapters::codex::install(vangogh_adapters::codex::Codex::with_binary(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/codex.py"),
        ))),
    ]);
    let state = AppState::open_with_ai(dir.path(), config, "haiku".into()).await.unwrap();
    let status = state.ai.status().await;
    assert_eq!(status.provider, Some("claude-adapter"));
    assert!(status.runtimes["codex"].report.available);
    let codex = &status.runtimes["codex"];
    assert_eq!(codex.report.usage, std::collections::BTreeMap::from([("fiveHour".into(), 0.12)]));
    assert_eq!(codex.report.usage_resets.as_ref().unwrap()["fiveHour"], 1_900_000_000);
    assert_eq!(codex.report.model_efforts.as_ref().unwrap()["test"], ["low", "high"]);
    assert!(codex.report.model_images.as_ref().unwrap()["test"]);
    assert_eq!(codex.report.catalog_default_model.as_deref(), Some("test"));
    assert!(codex.report.resolved_default_model.is_none());
    assert_eq!(codex.report.auth.as_deref(), Some("chatgpt"));
    assert_eq!(codex.report.plan, Some(vangogh_ai::controls::Plan::Personal));
    let claude = &status.runtimes["claude-adapter"];
    assert_eq!(claude.report.resolved_default_model.as_deref(), Some("haiku-reported"));
    assert_eq!(claude.report.model_resolutions.as_ref().unwrap()["default"], "account-default");
    assert_eq!(claude.report.usage["sevenDay"], 0.27);
    let resets = claude.report.usage_resets.as_ref().unwrap();
    assert_eq!(resets.len(), 2);
    assert_eq!(resets["fiveHour"], 1_900_000_000);
    assert_eq!(resets["sevenDay"], 1_901_000_000);
    let p = state.ws.create_project("Checkout", "").await.unwrap();
    std::fs::write(dir.path().join("Checkout/AGENTS.md"), "Disposable Checkout project").unwrap();
    let f = state.ws.create_file(&p.id, Some("Payment")).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let start = |provider: Option<&str>| {
        state.ai.start_run(
            doc.clone(),
            &p.id,
            1,
            RunRequest {
                provider: provider.map(str::to_owned),
                model: provider.map(|_| "test".into()),
                prompt: "Ask permission".into(),
                ..Default::default()
            },
        )
    };
    assert_eq!(start(Some("missing")).await.unwrap_err().code, "ai_unavailable");
    let (first, _) = start(None).await.unwrap();
    wait_for("Claude request", async || !stub.message_tags.lock().unwrap().is_empty()).await;
    let (second, _) = start(Some("codex")).await.unwrap();
    let app = router(state.clone());
    let path = format!("/api/files/{}/runs/{second}/requests", f.id);
    wait_for("Codex request", async || json_request(&app, "GET", &path, None).await.1[0].is_object()).await;
    state.ai.cancel(&doc, &second).await.unwrap();
    assert!(stub.cancels.lock().unwrap().is_empty());
    state.ai.cancel(&doc, &first).await.unwrap();
    assert_eq!(stub.cancels.lock().unwrap()[0].1["tag"], format!("vangogh-run:{first}"));
    let reopened = AppState::open(dir.path()).await.unwrap();
    let app = router(reopened);
    for (id, provider, model) in [(first, "claude-adapter", "haiku"), (second, "codex", "test")] {
        let path = format!("/api/files/{}/runs/{id}", f.id);
        let (code, record) = json_request(&app, "GET", &path, None).await;
        assert_eq!(code, 200);
        let run = &record["run"];
        assert_eq!(run["provider"], provider);
        assert_eq!(run["model"], model);
        assert_eq!(run["projectId"], p.id);
        assert!(run["inputRevision"].is_number());
        assert_eq!(run["status"], "cancelled");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn unavailable_runtimes_never_change_the_default() {
    for (codex_ready, claude_ready) in [(false, true), (true, false), (false, false)] {
        let dir = tempfile::tempdir().unwrap();
        let (url, _) = stub_adapter().await;
        let config = AdapterConfig::Registry(vec![
            AdapterConfig::from(vangogh_adapters::codex::install(vangogh_adapters::codex::Codex::with_binary(
                if codex_ready {
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/codex.py")
                } else {
                    dir.path().join("missing")
                },
            ))),
            AdapterConfig::from(vangogh_adapters::claude::install_bridge(
                if claude_ready { url } else { format!("{url}/missing") },
                Some("local".into()),
            )),
        ]);
        let state = AppState::open_with_ai(dir.path(), config, "codex-default".into()).await.unwrap();
        let status = state.ai.status().await;
        assert_eq!(status.provider, Some("codex"));
        assert_eq!(status.report.available, codex_ready);
        assert_eq!(status.runtimes["codex"].report.available, codex_ready);
        assert_eq!(status.runtimes["claude-adapter"].report.available, claude_ready);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_sign_in_failure_preserves_the_explicit_default_and_other_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let (url, _) = stub_adapter().await;
    let codex = dir.path().join("signed-out");
    std::os::unix::fs::symlink(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/codex.py"), &codex)
        .unwrap();
    let config = AdapterConfig::Registry(vec![
        AdapterConfig::from(vangogh_adapters::codex::install(vangogh_adapters::codex::Codex::with_binary(codex))),
        AdapterConfig::from(vangogh_adapters::claude::install_bridge(url, Some("local".into()))),
    ]);
    let state = AppState::open_with_ai(dir.path(), config, "codex-default".into()).await.unwrap();
    let status = state.ai.status().await;
    assert!(!status.report.available && status.provider == Some("codex"));
    assert!(status.report.message.contains("Sign in to Codex"), "{status:?}");
    assert!(status.runtimes["claude-adapter"].report.available);
}

/// Exercise two directions against one file and both handoff boundaries, with
/// private protocol peers. No shell access, provider credentials or network.
#[cfg(unix)]
#[tokio::test]
async fn checkout_keeps_the_manual_edit_and_shares_evidence_in_both_directions() {
    use axum::routing::{get, post};
    use support::json_request;
    use vangogh_schema::NodeId;
    use vangogh_server::ai::{Reviewer, RunRequest};

    let dir = tempfile::tempdir().unwrap();
    let requests = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let received = requests.clone();
    let main = Arc::new(std::sync::OnceLock::<NodeId>::new());
    let partner = main.clone();
    let app = axum::Router::new().route("/health", get(|| async { "ok" }))
        .route("/v1/adapter/status",get(|| async {axum::Json(json!({"finish_receipt":true,"auth":{"loggedIn":true,"authMethod":"api_key","apiProvider":"anthropic","programmatic":true}}))}))
        .route(
        "/v1/messages",
        post(move |axum::Json(data): axum::Json<Value>| {
            let received = received.clone();
            let component = *partner.get().expect("checkout seeded");
            async move {
                let index = {
                    let mut calls = received.lock().unwrap();
                    calls.push(data);
                    calls.len()
                };
                let tool =
                    |id: &str, name: &str, input: Value| json!({"type":"tool_use","id":id,"name":name,"input":input});
                let block = match index {
                    1 => tool("cite", "read_research_note", json!({"id":"R-001"})),
                    2 => {
                        tool("design", "text_create", json!({"parent":"1:1","characters":"Order total","x":24,"y":128,"fontSize":18}))
                    }
                    3 => tool("reuse", "run_command", json!({"command":"instance.create","args":{"component":component,"parent":"1:1","x":24,"y":180}})),
                    4 => tool("layout", "run_command", json!({"command":"autoLayout.add","args":{"ids":["1:1"],"mode":"vertical","gap":16,"padding":24}})),
                    5 => tool("render", "get_snapshot", json!({"node":"1:1"})),
                    6 => tool("finish", "finish", json!({"summary":"Total stays visible."})),
                    _ => json!({"type":"text","text":"Closing message."}),
                };
                let events = [
                    json!({"type":"message_start","message":{"model":"claude-test","usage":{"input_tokens":42}}}),
                    json!({"type":"content_block_start","index":0,"content_block":block}),
                    json!({"type":"content_block_stop","index":0}),
                    json!({"type":"message_delta","delta":{"stop_reason":if block["type"]=="tool_use" {"tool_use"}else{"end_turn"}}}),
                    json!({"type":"message_stop"}),
                ];
                let sse = events
                    .iter()
                    .map(|v| format!("event: {}\ndata: {v}\n\n", v["type"].as_str().unwrap()))
                    .collect::<String>();
                ([("content-type", "text/event-stream")], sse)
            }
        }),
    );
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", socket.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    let state = AppState::open_with_ai(
        dir.path(),
        AdapterConfig::Registry(vec![
            AdapterConfig::from(vangogh_adapters::codex::install(vangogh_adapters::codex::Codex::with_binary(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/codex.py"),
            ))),
            AdapterConfig::from(vangogh_adapters::claude::install_bridge(url, Some("local".into()))),
        ]),
        "test".into(),
    )
    .await
    .unwrap();
    let p = state.ws.create_project("Checkout", "").await.unwrap();
    std::fs::write(dir.path().join("Checkout/AGENTS.md"), "Disposable Checkout project").unwrap();
    let f = state.ws.create_file(&p.id, Some("Payment")).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let sid = state.hub.join(&doc).await.session;
    let frame = NodeId::new(sid, 1);
    for name in ["Checkout", "Other"] {
        state.hub.exec(&doc, sid, "frame.create", json!({"device":"phone","name":name}), None).await.unwrap();
    }
    state
        .hub
        .exec(&doc, sid, "text.create", json!({"parent":frame,"characters":"Payment","x":20,"y":12}), None)
        .await
        .unwrap();
    let create =
        async |cmd: &str, args: Value| state.hub.exec(&doc, sid, cmd, args, None).await.unwrap().select.unwrap()[0];
    let button = create(
        "frame.create",
        json!({"x":0,"y":-200,"w":144,"h":48,"name":"Payment action","screen":false,"fill":"#2540DD"}),
    )
    .await;
    let button = create("component.create", json!({"ids":[button]})).await;
    main.set(button).unwrap();
    let collection = create("variable.createCollection", json!({"name":"Theme"})).await;
    let color =
        create("variable.create", json!({"collection":collection,"name":"Action","type":"color","value":"#2540DD"}))
            .await;
    state
        .hub
        .exec(&doc, sid, "variable.bind", json!({"ids":[button],"path":"fills.0.color","variable":color}), None)
        .await
        .unwrap();
    let ask = |provider: &str, prompt: &str, session_id| {
        state.ai.start_run(
            doc.clone(),
            &p.id,
            sid,
            RunRequest {
                prompt: prompt.into(),
                provider: Some(provider.into()),
                session_id,
                scope: vec![frame],
                ..Default::default()
            },
        )
    };
    let finished = async |id: &str, expected: &str| {
        wait_for("design outcome", async || {
            runs(&state, &doc).await.iter().any(|r| r["runId"] == id && r["status"] != "running")
        })
        .await;
        let r = runs(&state, &doc).await.into_iter().find(|r| r["runId"] == id).unwrap();
        assert_eq!(r["status"], expected, "{r}");
        r
    };
    let started = std::time::Instant::now();
    let (first, thread) =
        ask("codex", &format!("Research and propose a total. Reuse component {button} with token {color}."), None)
            .await
            .unwrap();
    state
        .hub
        .apply_ops(
            &doc,
            sid,
            vec![vangogh_doc::Op::set(NodeId::new(sid, 3), "text.characters", "Secure payment")],
            "Edit headline",
        )
        .await
        .unwrap();
    let before = state.hub.document(&doc).await;
    finished(&first, "awaitingReview").await;
    eprintln!("Fake peer first direction including two renders: {:?}", started.elapsed());
    let (status, _) = json_request(
        &router(state.clone()),
        "POST",
        &format!("/api/projects/{}/guidance", p.id),
        Some(json!({"text":"Keep order total visible","source":"R-001"})),
    )
    .await;
    assert_eq!(status, 200);
    let (second, _) = ask("claude-adapter", "Second direction", Some(thread.clone())).await.unwrap();
    let proposal = finished(&second, "awaitingReview").await;
    assert_eq!(proposal["usage"]["snapshots"], 1);
    let input = requests.lock().unwrap()[0]["messages"].to_string();
    eprintln!("Claude first message bytes {}", input.len());
    for evidence in ["Keep order total visible", "R-001", "Checked the proposal.", "Secure payment"] {
        assert!(input.contains(evidence), "missing {evidence} in {input}");
    }
    assert!(!input.contains("tool_use_id"));
    assert!(!input.contains("Internal progress."));
    assert_eq!(state.hub.document(&doc).await, before);
    state.ai.decide(&doc, sid, &first, vangogh_server::ai::DecisionKind::Reject, None).await.unwrap();
    state.ai.accept_some(&doc, sid, &second, None, Reviewer::Person).await.unwrap();
    let after = state.hub.document(&doc).await;
    let action = after
        .nodes
        .values()
        .find(|n| n.parent == Some(frame) && n.instance.as_ref().is_some_and(|i| i.component_id == button))
        .expect("editable instance linked to our payment component");
    assert_eq!(action.size.w, 144.0);
    assert_eq!(after.nodes[&button].bound_variables.as_ref().unwrap()["fills.0.color"], color);
    let total = after.nodes.values().find(|n| n.text.as_ref().is_some_and(|t| t.characters == "Order total")).unwrap();
    assert_eq!(total.text.as_ref().unwrap().font_size, 18.);
    let headline = &after.nodes[&NodeId::new(sid, 3)];
    assert_eq!(headline.text.as_ref().unwrap().characters, "Secure payment");
    assert!(total.transform.f >= headline.transform.f + headline.size.h + 15.);
    assert!(action.transform.f >= total.transform.f + total.size.h + 15.);
    assert_eq!(after.nodes[&button], before.nodes[&button]);
    state.hub.undo_redo_with(&doc, sid, false, None).await.unwrap();
    assert_eq!(state.hub.document(&doc).await.nodes, before.nodes);
    state.hub.undo_redo_with(&doc, sid, true, None).await.unwrap();
    assert_eq!(state.hub.document(&doc).await.nodes, after.nodes);
    let (last, _) = ask("codex", "Confirm continuity", Some(thread)).await.unwrap();
    assert_eq!(finished(&last, "completed").await["summary"], "Found both.");

    // Follow-up edit by the designer. Preserve the component link as the
    // device changes and prove that the padding and gap remain editable.
    state.hub.exec(&doc, sid, "node.setLayout", json!({"ids":[action.id],"sizingH":"fill"}), None).await.unwrap();
    state.hub.exec(&doc, sid, "autoLayout.set", json!({"ids":[frame],"gap":24,"padding":20}), None).await.unwrap();
    for device in ["desktop", "phone"] {
        state.hub.exec(&doc, sid, "screen.setDevice", json!({"id":frame,"device":device}), None).await.unwrap();
        let resized = state.hub.document(&doc).await;
        let instance = &resized.nodes[&action.id];
        assert_eq!(instance.instance.as_ref().unwrap().component_id, button);
        assert_eq!(instance.size.w, resized.nodes[&frame].size.w - 40.);
        let label = &resized.nodes[&total.id];
        assert!(instance.transform.f >= label.transform.f + label.size.h + 23.);
        assert!(instance.transform.f + instance.size.h <= resized.nodes[&frame].size.h);
        assert_eq!(resized.nodes[&button], before.nodes[&button]);
    }
}

#[tokio::test]
async fn session_stays_busy_until_native_finish_is_acknowledged() {
    let dir = tempfile::tempdir().unwrap();
    let (url, stub) = stub_adapter().await;
    *stub.first.lock().unwrap() = Some(
        [
            json!({"type":"message_start","message":{"usage":{"input_tokens":12}}}),
            json!({"type":"content_block_start","index":0,"content_block":{
                "type":"tool_use","name":"finish","id":"done","input":{"summary":"Checked."}
            }}),
            json!({"type":"content_block_stop","index":0}),
            json!({"type":"message_delta","delta":{"stop_reason":"tool_use"}}),
            json!({"type":"message_stop"}),
        ]
        .iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect(),
    );
    let config = AdapterConfig::from(vangogh_adapters::claude::install_bridge(url, Some("local".into())));
    let state = AppState::open_with_ai(dir.path(), config, "sonnet".into()).await.unwrap();
    let project = state.ws.create_project("Checkout", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Home")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let request =
        |session_id| vangogh_server::ai::RunRequest { prompt: "Inspect".into(), session_id, ..Default::default() };
    let (_, sid) = state.ai.start_run(doc.clone(), &project.id, 1, request(None)).await.unwrap();
    wait_for("the native finish result", async || stub.message_tags.lock().unwrap().len() == 2).await;
    assert_eq!(runs(&state, &doc).await[0]["status"], "running");
    let retry = state.ai.start_run(doc.clone(), &project.id, 1, request(Some(sid.clone()))).await;
    assert_eq!(retry.unwrap_err().code, "session_busy");
    stub.release.notify_one();
    wait_for("native acknowledgement", async || {
        state.sessions.detail(&project.id, &sid).await.unwrap().runs[0].info.status
            == vangogh_server::runs::RunStatus::Completed
    })
    .await;
    assert_eq!(stub.message_tags.lock().unwrap().len(), 2);
    assert_eq!(state.sessions.detail(&project.id, &sid).await.unwrap().runs[0].info.usage.input_tokens, 12);
}

#[cfg(unix)]
#[tokio::test]
async fn pending_codex_login_survives_refetch_and_can_be_cancelled_in_app() {
    use support::json_request;
    let dir = tempfile::tempdir().unwrap();
    let peer = dir.path().join("login-wait");
    std::os::unix::fs::symlink(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../vangogh-ai/tests/fixtures/codex_cli.py"),
        &peer,
    )
    .unwrap();
    let codex = vangogh_adapters::codex::install(vangogh_adapters::codex::Codex::with_binary(peer.clone()));
    let state = AppState::open_with_ai(dir.path(), codex.into(), "codex-default".into()).await.unwrap();
    let app = router(state.clone());
    let login = "/api/ai/codex/login";
    assert_eq!(state.ai.status().await.report.auth.as_deref(), Some("signed_out"));
    let (code, response) = json_request(&app, "POST", login, Some(json!({}))).await;
    assert_eq!(code, 200);
    assert!(response["url"].as_str().unwrap().starts_with("https://auth.openai.com/"));
    assert!(!response.to_string().contains("loginId"));
    for _ in 0..2 {
        let (_, status) = json_request(&app, "GET", "/api/ai/status", None).await;
        assert_eq!(status["loginPending"], true);
        assert_eq!(status["auth"], "signed_out");
        assert!(!status.to_string().contains("auth.openai.com"));
    }
    let (code, response) = json_request(&app, "POST", &format!("{login}/cancel"), Some(json!({}))).await;
    assert_eq!((code, response["cancelled"].clone()), (200, json!(true)));
    assert!(peer.with_extension("cancelled").exists());
    assert!(!state.ai.status().await.report.login_pending);
}

#[cfg(unix)]
#[tokio::test]
async fn optional_codex_limits_cannot_hold_the_composer_or_model_list() {
    let dir = tempfile::tempdir().unwrap();
    let peer = dir.path().join("hold-limits");
    std::os::unix::fs::symlink(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../vangogh-ai/tests/fixtures/codex_cli.py"),
        &peer,
    )
    .unwrap();
    let installed = vangogh_adapters::codex::install(vangogh_adapters::codex::Codex::with_binary(peer.clone()));
    let vangogh_ai::controls::Installation::Managed(provider, _) = &installed else { unreachable!() };
    let provider = provider.clone();
    let state = AppState::open_with_ai(dir.path(), installed.into(), "codex-default".into()).await.unwrap();
    let app = router(state.clone());
    let (_, first) = support::json_request(&app, "GET", "/api/ai/status", None).await;
    assert_eq!(first["checking"], true);
    wait_for("delayed limit check", async || peer.with_extension("limits").exists()).await;
    let (_, pending) = support::json_request(&app, "GET", "/api/ai/status", None).await;
    assert_eq!(pending["available"], true);
    assert_eq!(pending["checking"], true);
    assert_eq!(pending["modelChoices"]["test"], "Test");
    let codex = provider.implementation::<vangogh_adapters::codex::Codex>().unwrap();
    let models = tokio::time::timeout(support::HANG, codex.models()).await.unwrap().unwrap();
    assert_eq!(models["test"], "Test");
    std::fs::write(peer.with_extension("released"), []).unwrap();
    let settled = state.ai.status().await;
    assert!(settled.report.available && !settled.report.checking);
    assert_eq!(settled.report.usage["fiveHour"], 0.42);
}

#[tokio::test]
async fn apply_mode_requires_a_checked_submission_on_the_final_draft() {
    use vangogh_server::ai::RunRequest;
    use vangogh_server::runs::RunMode;
    for (last, expected) in [
        (Turn::answer("Done."), "unverified"),
        (tool_turn("end", "finish", json!({"summary":"Done.","remaining":["Draw All Sessions"]})), "partial"),
        (tool_turn("end", "finish", json!({"summary":"Done."})), "checked"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let turns = vec![tool_turn("a", "node_setFill", json!({"ids":["1:1"],"color":"#F7F7F8"})), last];
        let p = Arc::new(Provider::new(FakeProvider::new(turns)));
        let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(p), "test".into()).await.unwrap();
        let project = state.ws.create_project("Checkout", "").await.unwrap();
        let file = state.ws.create_file(&project.id, Some("Home")).await.unwrap();
        let doc = state.hub.open(&file.id).await.unwrap();
        let sid = state.hub.join(&doc).await.session;
        state.hub.exec(&doc, sid, "frame.create", json!({"device":"phone"}), None).await.unwrap();
        let before = state.hub.document(&doc).await;
        let req = RunRequest { prompt: "Recolour Home".into(), mode: Some(RunMode::Apply), ..Default::default() };
        state.ai.start_run(doc.clone(), &project.id, sid, req).await.unwrap();
        wait_for("run decision", async || runs(&state, &doc).await[0]["status"] != "running").await;
        let run = &runs(&state, &doc).await[0];
        assert_eq!(run["work"]["state"], expected, "{run}");
        let applied = expected == "checked";
        assert_eq!(run["status"], if applied { "applied" } else { "awaitingReview" }, "{run}");
        assert_eq!(before != state.hub.document(&doc).await, applied);
    }
}
