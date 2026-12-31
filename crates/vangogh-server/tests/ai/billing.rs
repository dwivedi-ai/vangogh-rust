use super::*;
use axum::body::Body;
use axum::http::Request;
use support::json_request;
use tower::ServiceExt;

const CLAUDE: &str = "/api/ai/claude-adapter/billing";
const CODEX: &str = "/api/ai/codex/billing";
const KEY: &str = "sk-ant-api03-test-only-123456789";

#[tokio::test]
async fn credentials_require_local_consent_and_never_appear_in_errors_or_files() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = AdapterConfig::from(vangogh_adapters::claude::install_managed(
        dir.path().join("bridge"),
        dir.path().join("bridge.log"),
    ));
    let state = AppState::open_with_ai(dir.path(), cfg, "sonnet".into()).await.unwrap();
    let app = router(state);
    let connect = json!({"allowMetered":true,"source":"anthropic","consoleKey":KEY});
    for origin in ["https://foreign.invalid", "null"] {
        let req = Request::post(CLAUDE)
            .header("host", "127.0.0.1:8765")
            .header("origin", origin)
            .header("content-type", "application/json")
            .body(Body::from(connect.to_string()))
            .unwrap();
        let status = app.clone().oneshot(req).await.unwrap().status();
        assert_eq!(status, 403);
    }
    for bad in [
        json!({"source":"anthropic","consoleKey":KEY}),
        json!({"source":"anthropic","allowMetered":false,"consoleKey":KEY}),
        json!({"source":null,"allowMetered":true,"consoleKey":KEY}),
        json!({"source":"bedrock","allowMetered":true,"consoleKey":KEY}),
        json!({"source":"anthropic","allowMetered":true,"consoleKey":"sk-ant-oat01-subscription-example"}),
        json!({"source":"anthropic","allowMetered":true,"consoleKey":format!("{KEY} ")}),
        json!({"allowMetered":true,(KEY):"invalid"}),
        json!({"source":"anthropic","allowMetered":true,"consoleKey":KEY.repeat(200)}),
    ] {
        let (status, body) = json_request(&app, "POST", CLAUDE, Some(bad)).await;
        assert_eq!(status, 400);
        assert!(!body.to_string().contains("sk-ant"));
    }
    assert_eq!(json_request(&app, "POST", CLAUDE, Some(connect)).await.0, 204);
    assert_eq!(json_request(&app, "POST", CLAUDE, Some(json!({"allowMetered":false}))).await.0, 204);
    fn inspect(path: &std::path::Path) {
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                inspect(&path);
            } else {
                assert!(!std::fs::read(path).unwrap().windows(KEY.len()).any(|s| s == KEY.as_bytes()));
            }
        }
    }
    inspect(dir.path());
}

#[cfg(unix)]
#[tokio::test]
async fn codex_consent_is_bound_to_the_account_type_and_revocable() {
    let dir = tempfile::tempdir().unwrap();
    let peer = dir.path().join("metered");
    std::os::unix::fs::symlink(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../vangogh-ai/tests/fixtures/codex_cli.py"),
        &peer,
    )
    .unwrap();
    let cfg = AdapterConfig::from(vangogh_adapters::codex::install(vangogh_adapters::codex::Codex::with_binary(peer)));
    let state = AppState::open_with_ai(dir.path(), cfg, "codex-default".into()).await.unwrap();
    let app = router(state.clone());
    let status = state.ai.status().await;
    assert_eq!(status.report.auth.as_deref(), Some("apiKey"));
    let post = |body| json_request(&app, "POST", CODEX, Some(body));
    assert_eq!(post(json!({"allowMetered":false})).await.0, 204);
    assert!(!state.ai.status().await.report.available);
    for body in [
        json!({"source":"apiKey","allowMetered":false}),
        json!({"source":"apiKey","allowMetered":true,"consoleKey":KEY}),
        json!({"source":"chatgpt","allowMetered":true}),
        json!({"source":"external","allowMetered":true}),
    ] {
        assert_eq!(post(body).await.0, 400);
    }
    assert!(!state.ai.status().await.report.available);
    assert_eq!(post(json!({"source":"apiKey","allowMetered":true})).await.0, 204);
    let status = state.ai.status().await;
    assert!(status.report.available, "{}", status.report.message);
    assert_eq!(status.report.plan, Some(vangogh_ai::controls::Plan::Metered));
    assert_eq!(status.report.billing.unwrap().source.as_deref(), Some("apiKey"));
    assert_eq!(post(json!({"allowMetered":false})).await.0, 204);
    assert!(!state.ai.status().await.report.available);
}

#[tokio::test]
async fn generation_reserves_billing_until_the_last_turn_is_done() {
    let dir = tempfile::tempdir().unwrap();
    let (url, stub) = stub_adapter().await;
    let cfg = AdapterConfig::from(vangogh_adapters::claude::install_bridge(url, Some("local".into())));
    let state = AppState::open_with_ai(dir.path(), cfg, "sonnet".into()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("Checkout", "").await.unwrap();
    let file = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let command = json!({"allowMetered":false});
    let req = vangogh_server::ai::RunRequest { prompt: "Inspect".into(), ..Default::default() };
    let (_, sid) = state.ai.start_run(doc, &p.id, 1, req).await.unwrap();
    wait_for("model request", async || !stub.message_tags.lock().unwrap().is_empty()).await;
    let (status, body) = json_request(&app, "POST", CLAUDE, Some(command.clone())).await;
    assert_eq!(status, 409);
    assert_eq!(body["error"]["code"], "agent_busy");
    stub.release.notify_one();
    wait_for("complete", async || {
        state.sessions.detail(&p.id, &sid).await.unwrap().runs[0].info.status
            == vangogh_server::runs::RunStatus::Completed
    })
    .await;
    // Credentials of an externally operated bridge remain its operator's concern.
    assert_eq!(json_request(&app, "POST", CLAUDE, Some(command)).await.0, 400);
}
