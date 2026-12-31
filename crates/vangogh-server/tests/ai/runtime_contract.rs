//! An adapter and its optional controls use only public APIs.
use super::*;
use vangogh_ai::controls::{Installation, MeteredStatus, Plan, Progress, RuntimeControls, RuntimeStatus};
use vangogh_ai::messages::{Request, ToolUse, TurnKind};
use vangogh_ai::provider::{Adapter, Capabilities, Events, ProviderError, SendCtx};
use vangogh_server::ai::RunRequest;
use vangogh_server::runs::RunStatus;

#[derive(Default)]
struct Studio {
    id: &'static str,
    script: FakeProvider,
    drops_truncated_calls: bool,
}

#[async_trait::async_trait]
impl Adapter for Studio {
    fn id(&self) -> &'static str {
        self.id
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            resume: true,
            drops_truncated_calls: self.drops_truncated_calls,
            explicit_selection: true,
            ..Default::default()
        }
    }
    async fn send(&self, req: &Request, ctx: SendCtx<'_>, events: &mut Events<'_>) -> Result<Turn, ProviderError> {
        self.script.send(req, ctx, events).await
    }
}

struct Controls;

#[async_trait::async_trait]
impl RuntimeControls for Controls {
    async fn health(&self, _: &Provider, _: bool, _: Progress) -> RuntimeStatus {
        RuntimeStatus {
            available: true,
            plan: Some(Plan::Metered),
            billing: Some(MeteredStatus { source: Some("studio".into()) }),
            ..Default::default()
        }
    }
}

#[tokio::test]
async fn a_resumable_third_runtime_can_replay_after_a_truncated_call_without_a_native_handle() {
    check_replay(false).await;
}

#[tokio::test]
async fn discarded_calls_are_paired_on_replay_but_omitted_from_the_live_exchange() {
    check_replay(true).await;
}

async fn check_replay(drops_truncated_calls: bool) {
    let mut cut =
        Turn::calls([ToolUse { id: "cut".into(), name: "node_delete".into(), input: json!({"ids":["1:1"]}) }]);
    cut.kind = TurnKind::Truncated;
    let finish =
        Turn::calls([ToolUse { id: "done".into(), name: "finish".into(), input: json!({"summary":"Inspected."}) }]);
    let script = FakeProvider::new(vec![cut, finish, Turn::answer("Follow-up done.")]);
    let provider = Arc::new(Provider::new(Studio { id: "studio-local", script, drops_truncated_calls }));
    let config = Installation::Managed(provider.clone(), Arc::new(Controls)).into();
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open_with_ai(dir.path(), config, "design".into()).await.unwrap();
    let status = state.ai.status().await;
    assert_eq!(status.provider, Some("studio-local"));
    assert_eq!(status.report.plan, Some(Plan::Metered));
    assert_eq!(status.report.billing.unwrap().source.as_deref(), Some("studio"));
    assert!(status.runtime.unwrap().explicit_selection);

    let project = state.ws.create_project("Contract", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Canvas")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let session = state.hub.join(&doc).await.session;
    let send = async |prompt: &str, session_id| {
        let req = RunRequest {
            provider: Some("studio-local".into()),
            prompt: prompt.into(),
            session_id,
            ..Default::default()
        };
        let (run, thread) = state.ai.start_run(doc.clone(), &project.id, session, req).await.unwrap();
        wait_for("the completed run", async || {
            let detail = state.sessions.detail(&project.id, &thread).await.unwrap();
            detail.runs.iter().any(|r| r.info.run_id == run && r.info.status == RunStatus::Completed)
        })
        .await;
        thread
    };
    let thread = send("Inspect", None).await;
    let history = state.sessions.history_with_outcomes(&project.id, &thread, "studio-local", &[]).await.unwrap();
    assert_eq!(history[1].content[0]["id"], "cut");
    assert_eq!(history[2].content[0]["tool_use_id"], "cut");
    assert_eq!(history[2].content[0]["is_error"], true);
    assert_eq!(send("Follow up", Some(thread.clone())).await, thread);
    let requests = provider.implementation::<Studio>().unwrap().script.requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    let live = requests[1]["messages"][2]["content"].as_array().unwrap();
    if drops_truncated_calls {
        assert_eq!(live.len(), 1);
        assert!(live[0]["text"].as_str().unwrap().contains("(node_delete) was cut off"));
    } else {
        assert_eq!(live[0], history[2].content[0]);
    }
    assert_eq!(requests[2]["messages"][2]["content"][0], history[2].content[0]);
}

#[tokio::test]
async fn reserved_and_duplicate_ids_cannot_route_to_a_runtime_or_another_account() {
    let adapters = ["external", "off", "", "studio", "studio", "other"]
        .map(|id| AdapterConfig::Provider(Arc::new(Provider::new(Studio { id, ..Default::default() }))));
    let dir = tempfile::tempdir().unwrap();
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Registry(adapters.into()), "design".into()).await.unwrap();
    let status = state.ai.status().await;
    assert!(!status.report.available, "a reserved primary must not select the next account");
    assert!(status.runtimes["other"].report.available);
    assert!(status.runtimes["studio"].report.message.contains("Duplicate runtime ID"));
    let project = state.ws.create_project("Contract", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Canvas")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let session = state.hub.join(&doc).await.session;
    for name in ["external", "off", "", "studio"] {
        let runtime = &status.runtimes[name];
        assert!(!runtime.report.available && runtime.runtime.is_none(), "{name}");
        let req = RunRequest { provider: Some(name.into()), prompt: "Inspect".into(), ..Default::default() };
        assert_eq!(
            state.ai.start_run(doc.clone(), &project.id, session, req).await.unwrap_err().code,
            "ai_unavailable"
        );
    }
}

/// A turn waiting on the user. No transport or provider-specific messages.
struct Waiting(tokio::sync::Notify);

#[async_trait::async_trait]
impl Adapter for Waiting {
    fn id(&self) -> &'static str {
        "waiting"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities { steer: true, ..Default::default() }
    }
    async fn send(&self, _: &Request, _: SendCtx<'_>, _: &mut Events<'_>) -> Result<Turn, ProviderError> {
        self.0.notify_one();
        std::future::pending().await
    }
    async fn steer(&self, _: &str, _: &str) -> Result<(), ProviderError> {
        Ok(())
    }
    fn is_refusal(&self, value: &Value) -> bool {
        value == false
    }
    async fn native_reply(&self, _: &str, _: &str, _: Value) -> Result<bool, ProviderError> {
        Ok(true)
    }
}

#[tokio::test]
async fn each_delivery_rechecks_the_running_grant_but_a_refusal_can_always_pass() {
    use vangogh_server::policy::{AiPolicy, ReadScope};
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(Provider::new(Waiting(tokio::sync::Notify::new())));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "design".into()).await.unwrap();
    let app = router(state.clone());
    let project = state.ws.create_project("Live", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Canvas")).await.unwrap();
    let meta = state.ws.project_meta_dir(&project.id).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let session = state.hub.join(&doc).await.session;
    for endpoint in ["steer", "requests"] {
        let req = RunRequest { prompt: "Review".into(), ..Default::default() };
        let (id, thread) = state.ai.start_run(doc.clone(), &project.id, session, req).await.unwrap();
        tokio::time::timeout(support::HANG, provider.implementation::<Waiting>().unwrap().0.notified()).await.unwrap();
        let path = format!("/api/files/{}/runs/{id}", file.id);
        let post = async |route: &str, body| {
            support::json_request(&app, "POST", &format!("{path}/{route}"), Some(body)).await.0
        };
        let message = if endpoint == "steer" { json!({"text":"Urgent"}) } else { json!({"id":"a","result":true}) };
        assert_eq!(post(endpoint, message.clone()).await, 204);
        AiPolicy { read_scope: ReadScope::Selection, ..Default::default() }.save(&meta).unwrap();
        assert_eq!(post("requests", json!({"id":"b","result":false})).await, 204);
        assert_eq!(post(endpoint, message).await, 409);
        AiPolicy::default().save(&meta).unwrap();
        wait_for("the interrupted run", async || {
            let detail = state.sessions.detail(&project.id, &thread).await.unwrap();
            detail
                .runs
                .iter()
                .any(|r| r.info.run_id == id && r.info.status == RunStatus::Failed && r.info.grant.is_none())
        })
        .await;
    }
}
