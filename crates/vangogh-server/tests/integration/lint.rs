//! Design lint over REST (`GET /api/files/:id/lint`) and the project's `lint.json`, which the
//! AI's `run_lint` follows too.

use serde_json::{Value, json};
use std::sync::Arc;
use vangogh_adapters::FakeProvider;
use vangogh_ai::Provider;
use vangogh_ai::messages::Turn;
use vangogh_server::ai::DecisionKind;
use vangogh_server::ai::{AdapterConfig, RunRequest};
use vangogh_server::{AppState, router};

use crate::support;

async fn call(app: &axum::Router, method: &str, uri: &str, body: Option<&str>) -> (u16, Value) {
    use tower::ServiceExt;
    let req = axum::http::Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map_or_else(axum::body::Body::empty, |b| axum::body::Body::from(b.to_string()));
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    let bytes = http_body_util::BodyExt::collect(res.into_body()).await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn get(app: &axum::Router, uri: &str) -> (u16, Value) {
    call(app, "GET", uri, None).await
}

fn tool(name: &str, input: Value) -> Turn {
    Turn {
        content: vec![json!({"type":"tool_use","id":name,"name":name,"input":input})],
        kind: vangogh_ai::messages::TurnKind::Tools,
        ..Default::default()
    }
}

#[tokio::test]
async fn files_are_linted_with_the_projects_rules() {
    let dir = tempfile::tempdir().unwrap();
    let turns = vec![tool("run_lint", json!({})), tool("finish", json!({"summary": "Checked."}))];
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let s = state.hub.join(&doc).await.session;
    let markup = "<Screen name=\"A\" device=\"phone\"><Text name=\"Hint\" x=24 y=24 size=14 fill=\"#E5E5E5\">Low contrast</Text></Screen><Screen name=\"B\" device=\"phone\" x=500/>";
    state.hub.exec(&doc, s, "markup.apply", json!({ "markup": markup }), None).await.unwrap();
    let app = router(state.clone());
    let base = format!("/api/files/{}/lint", f.id);

    let (status, report) = get(&app, &base).await;
    assert_eq!(status, 200, "{report}");
    let contrast = report["findings"].as_array().unwrap().iter().find(|f| f["rule"] == "contrast/text").unwrap();
    assert_eq!((contrast["nodeId"].as_str(), contrast["fix"]["command"].as_str()), (Some("1:2"), Some("node.setFill")));
    assert!(report["summary"]["score"].as_u64().unwrap() < 100);
    // Scoped to the other screen: nothing to report there.
    let (_, scoped) = get(&app, &format!("{base}?scope=1:3")).await;
    assert_eq!(scoped["summary"]["total"], 0, "{scoped}");
    assert_eq!(get(&app, &format!("{base}?scope=nope")).await.0, 400);
    assert_eq!(get(&app, &format!("{base}?scope=9:9")).await.0, 404);

    // The project's rules: a broken lint.json is reported, a valid one applies — to the AI too.
    let config = dir.path().join("P/.vangogh/config/lint.json");
    std::fs::create_dir_all(config.parent().unwrap()).unwrap();
    std::fs::write(&config, r#"{"rules": {"contrast/nope": "off"}}"#).unwrap();
    let (status, e) = get(&app, &base).await;
    assert_eq!(status, 400);
    assert!(e["error"]["message"].as_str().unwrap().contains("lint.json"), "{e}");
    assert_eq!(get(&app, &format!("/api/projects/{}/lint-config", p.id)).await.0, 400);
    std::fs::write(&config, r#"{"rules": {"contrast/text": "off"}}"#).unwrap();
    let (status, c) = get(&app, &format!("/api/projects/{}/lint-config", p.id)).await;
    assert_eq!((status, c["config"]["rules"]["contrast/text"].as_str()), (200, Some("off")), "{c}");
    assert!(c["rules"].as_array().unwrap().iter().any(|r| r["id"] == "naming/default-names"), "{c}");
    let (_, report) = get(&app, &base).await;
    assert!(report["findings"].as_array().unwrap().iter().all(|f| f["rule"] != "contrast/text"));
    let req = RunRequest { prompt: "Check the screen".into(), ..Default::default() };
    state.ai.start_run(doc.clone(), &p.id, s, req).await.unwrap();
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    support::wait_for("the run's second request", async || fake.requests.lock().unwrap().len() >= 2).await;
    let second = fake.requests.lock().unwrap()[1].clone();
    let result = second["messages"].as_array().unwrap().last().unwrap()["content"][0]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(result.starts_with("Health ") || result.starts_with("No problems"), "{result}");
    assert!(!result.contains("contrast/text"), "the AI follows lint.json too: {result}");
}

#[tokio::test]
async fn the_lint_panel_saves_the_projects_rules() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let s = state.hub.join(&doc).await.session;
    let markup = "<Screen name=\"A\" device=\"phone\"><Text name=\"Hint\" x=24 y=24 size=14 fill=\"#E5E5E5\">Low contrast</Text></Screen>";
    state.hub.exec(&doc, s, "markup.apply", json!({ "markup": markup }), None).await.unwrap();
    let app = router(state.clone());
    let url = format!("/api/projects/{}/lint-config", p.id);
    let file = dir.path().join("P/.vangogh/config/lint.json");
    let has_contrast = async |app: &axum::Router| {
        let (_, report) = get(app, &format!("/api/files/{}/lint", f.id)).await;
        report["findings"].as_array().unwrap().iter().any(|f| f["rule"] == "contrast/text")
    };
    assert!(has_contrast(&app).await);

    // Saved as sent (the folder is created), answered like GET, and the lint follows it.
    let (status, c) =
        call(&app, "PUT", &url, Some(r#"{"rules": {"contrast/text": "off"}, "tapTarget": {"minSize": 48}}"#)).await;
    assert_eq!(status, 200, "{c}");
    let rule = c["rules"].as_array().unwrap().iter().find(|r| r["id"] == "contrast/text").unwrap().clone();
    assert_eq!((rule["enabled"].as_bool(), c["config"]["tapTarget"]["minSize"].as_f64()), (Some(false), Some(48.0)));
    let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(saved, json!({"rules": {"contrast/text": "off"}, "tapTarget": {"minSize": 48}}));
    assert_eq!(c["saved"], saved, "the lint.json as saved, for editors to change (defaults stay unpinned)");
    assert_eq!(get(&app, &url).await, (200, c));
    assert!(!has_contrast(&app).await);

    // Refused, naming every problem; the saved file is left alone.
    let (status, e) =
        call(&app, "PUT", &url, Some(r#"{"rules": {"contrast/nope": "off"}, "tapTarget": {"minSize": 0}}"#)).await;
    let message = e["error"]["message"].as_str().unwrap();
    assert_eq!(status, 400, "{e}");
    assert!(message.contains("contrast/nope") && message.contains("tapTarget.minSize"), "{message}");
    for bad in [r#"{"spacing": {"base": "eight"}}"#, r#"{"rules": {"contrast/text": "loud"}}"#, "null", "[]"] {
        assert_eq!(call(&app, "PUT", &url, Some(bad)).await.0, 400, "{bad}");
    }
    // Bodies that aren't JSON (or the wrong shape) are answered in the API's error format too.
    let (status, e) = call(&app, "PUT", &url, Some("{")).await;
    assert_eq!((status, e["error"]["code"].as_str()), (400, Some("invalid_request")), "{e}");
    let policy = format!("/api/projects/{}/ai-policy", p.id);
    let (status, e) = call(&app, "PUT", &policy, Some(r#"{"confirmDeletesFrom": "ten"}"#)).await;
    assert_eq!((status, e["error"]["code"].as_str()), (422, Some("invalid_request")), "{e}");
    assert!(e["error"]["message"].as_str().unwrap().contains("confirmDeletesFrom"), "{e}");
    assert_eq!(serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap(), saved);

    // `{}` goes back to the defaults; unknown projects are 404.
    let (status, c) = call(&app, "PUT", &url, Some("{}")).await;
    assert_eq!((status, c["config"]["rules"].as_object().map(|r| r.len())), (200, Some(0)), "{c}");
    assert_eq!(c["saved"], json!({}));
    std::fs::remove_file(&file).unwrap();
    assert_eq!(get(&app, &url).await.1["saved"], json!({}), "no lint.json: nothing saved");
    assert!(has_contrast(&app).await);
    assert_eq!(call(&app, "PUT", "/api/projects/nope/lint-config", Some("{}")).await.0, 404);
}

/// S4.6b: a run's lint delta (verify before show) on what it changed, with the project's
/// design-sense settings silencing the hints of rules it turned off — there and in the lint.
#[tokio::test]
async fn a_runs_suggestion_carries_its_lint_delta() {
    let dir = tempfile::tempdir().unwrap();
    // Widen the body column past 75 characters per line (a new hint) and darken the faint
    // caption (a fixed contrast error), as two changes.
    let turns = vec![
        tool("node_resize", json!({"ids": ["1:2"], "w": 1000})),
        tool("node_setFill", json!({"ids": ["1:3"], "color": "#555555"})),
        tool("finish", json!({"summary": "Widened the column and darkened the caption."})),
    ];
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let s = state.hub.join(&doc).await.session;
    let body = "Reading is easier when lines are not too long. ".repeat(12);
    let markup = format!(
        "<Screen name=\"Article\" device=\"desktop\"><Text name=\"Body\" x=40 y=40 w=480 size=17 resize=\"autoHeight\" fill=\"#111111\">{body}</Text><Text name=\"Caption\" x=40 y=600 size=14 fill=\"#E5E5E5\">Faint caption</Text></Screen>"
    );
    state.hub.exec(&doc, s, "markup.apply", json!({ "markup": markup }), None).await.unwrap();
    let app = router(state.clone());

    let req = RunRequest { prompt: "Make it read better".into(), ..Default::default() };
    let (run_id, _) = state.ai.start_run(doc.clone(), &p.id, s, req).await.unwrap();
    let url = format!("/api/files/{}/runs/{run_id}", f.id);
    support::wait_for("the suggestion", async || get(&app, &url).await.1["run"]["status"] == "awaitingReview").await;
    let (_, view) = get(&app, &url).await;
    let lint = &view["run"]["verification"]["lint"];
    let new = lint["new"].as_array().unwrap();
    assert_eq!(new.len(), 1, "{lint}");
    assert_eq!((new[0]["rule"].as_str(), new[0]["nodeId"].as_str()), (Some("reading/measure"), Some("1:2")));
    assert_eq!(new[0]["severity"], "info");
    assert_eq!(new[0]["data"]["skillRule"], "read-measure");
    assert_eq!(new[0]["data"]["advanceSource"], "provider", "measured with the renderer's Geist: {}", new[0]["data"]);
    assert_eq!(lint["fixed"], 1, "{lint}");
    assert!(lint["layers"].as_u64().unwrap() >= 2, "{lint}");

    // Rejecting the caption change re-verifies what is left: the hint stays, nothing is fixed.
    let pick = vangogh_doc::Pick { id: "1:3".parse().unwrap(), paths: None };
    state.ai.decide(&doc, 0, &run_id, DecisionKind::Reject, Some(vec![pick])).await.unwrap();
    let (_, view) = get(&app, &url).await;
    let lint = &view["run"]["verification"]["lint"];
    assert_eq!((lint["new"].as_array().unwrap().len(), lint["fixed"].as_u64()), (1, Some(0)), "{lint}");

    // The owner turns read-measure off: the hint is silent in the Design check and on re-verify.
    let lint_url = format!("/api/files/{}/lint", f.id);
    let measure = async |app: &axum::Router| {
        get(app, &lint_url).await.1["findings"].as_array().unwrap().iter().any(|f| f["rule"] == "reading/measure")
    };
    // (The hint is on the draft; the live document's column is narrow. Widen it for real.)
    state.hub.exec(&doc, s, "node.resize", json!({ "ids": ["1:2"], "w": 1000 }), None).await.unwrap();
    assert!(measure(&app).await);
    let (status, _) = call(
        &app,
        "PUT",
        &format!("/api/projects/{}/design-sense", p.id),
        Some(r#"{"off": [{"rule": "read-measure", "note": "long lines are the look"}]}"#),
    )
    .await;
    assert_eq!(status, 200);
    assert!(!measure(&app).await, "silenced by design-sense.json");
}

/// Pause the review future after restaging. The live doc stays editable, and
/// the remainder must be checked against the newer revision when review resumes.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn re_verifying_a_restaged_draft_does_not_hold_the_document() {
    let dir = tempfile::tempdir().unwrap();
    let turns = vec![
        tool("node_resize", json!({"ids": ["1:2"], "w": 1000})),
        tool("node_setFill", json!({"ids": ["1:3"], "color": "#555555"})),
        tool("finish", json!({"summary": "Two changes."})),
    ];
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let s = state.hub.join(&doc).await.session;
    let markup = "<Screen name=\"A\" device=\"desktop\"><Text name=\"Body\" x=40 y=40 w=480 size=17>Body</Text><Text name=\"Caption\" x=40 y=600 size=14 fill=\"#E5E5E5\">Faint</Text></Screen>";
    state.hub.exec(&doc, s, "markup.apply", json!({ "markup": markup }), None).await.unwrap();
    let app = router(state.clone());
    let req = RunRequest { prompt: "Fix it".into(), ..Default::default() };
    let (run_id, _) = state.ai.start_run(doc.clone(), &p.id, s, req).await.unwrap();
    let url = format!("/api/files/{}/runs/{run_id}", f.id);
    support::wait_for("the suggestion", async || get(&app, &url).await.1["run"]["status"] == "awaitingReview").await;

    let pick = vangogh_doc::Pick { id: "1:3".parse().unwrap(), paths: None };
    let rejecting = state.ai.decide(&doc, 0, &run_id, DecisionKind::Reject, Some(vec![pick]));
    tokio::pin!(rejecting);
    // Advance to the first suspension after restaging, then keep that future
    // suspended until the unrelated edit completes. No sleeps or filesystem races.
    tokio::time::timeout(support::HANG, async {
        loop {
            let result = std::future::poll_fn(|cx| std::task::Poll::Ready(rejecting.as_mut().poll(cx))).await;
            assert!(result.is_pending(), "expected a pending review, got {result:?}");
            if get(&app, &url).await.1["run"]["verification"].is_null() {
                break;
            }
            tokio::task::yield_now().await;
        }
        state.hub.exec(&doc, s, "shape.createRectangle", json!({ "x": 900, "y": 0 }), None).await.unwrap();
    })
    .await
    .expect("the editor must stay responsive while a review is waiting for verification");
    rejecting.await.unwrap();
    let (_, view) = get(&app, &url).await;
    assert!(view["run"]["verification"]["lint"].is_object(), "{}", view["run"]);
    assert!(view["run"]["verification"]["stamp"].is_string());
    assert_eq!(view["run"]["work"]["state"], "unverified");
}
