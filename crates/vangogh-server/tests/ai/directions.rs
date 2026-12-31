use super::*;
use support::json_request;
use vangogh_server::{
    ai::{RunRequest, RunTuning},
    runs::RunStatus,
    sessions::Direction,
};

fn briefs() -> RunRequest {
    RunRequest {
        provider: Some("claude-adapter".into()),
        prompt: "Compact checkout".into(),
        model: Some("sonnet".into()),
        direction: Some(Direction::Queue("More space".into())),
        ..Default::default()
    }
}

#[tokio::test]
async fn server_starts_the_second_direction_once_without_any_attached_client() {
    let dir = tempfile::tempdir().unwrap();
    let (url, stub) = stub_adapter().await;
    let cfg = AdapterConfig::from(vangogh_adapters::claude::install_bridge(url, Some("local".into())));
    let state = AppState::open_with_ai(dir.path(), cfg, "haiku".into()).await.unwrap();
    let p = state.ws.create_project("Checkout", "").await.unwrap();
    let file = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let (a, sid) = state.ai.start_run(doc, &p.id, 2, briefs()).await.unwrap();
    wait_for("first model request", async || stub.message_tags.lock().unwrap().len() == 1).await;
    let session = state.sessions.detail(&p.id, &sid).await.unwrap();
    let next = session.info.queued_direction.unwrap();
    assert_eq!(next.after_run_id, a);
    assert_eq!(next.prompt, "More space");
    assert_eq!(next.file_id, file.id);
    assert!(next.issue.is_none());
    let endpoint = format!("/api/projects/{}/sessions/{sid}/direction/{a}", p.id);
    let app = router(state.clone());
    let resume = json!({"revision":next.revision});
    assert_eq!(json_request(&app, "POST", &endpoint, Some(resume.clone())).await.0, 409);
    state.ai.set_tuning(RunTuning { effort: Some("high".into()), ..Default::default() });
    stub.release.notify_one();
    wait_for("second model request", async || stub.message_tags.lock().unwrap().len() == 2).await;
    let session = state.sessions.detail(&p.id, &sid).await.unwrap();
    assert!(session.info.queued_direction.is_none());
    assert_eq!(session.runs.len(), 2);
    let second = &session.runs[1].info;
    assert_eq!(second.status, RunStatus::Running);
    assert_eq!(second.requested_model.as_deref(), Some("sonnet"));
    assert_eq!(second.provider.as_deref(), Some("claude-adapter"));
    assert_eq!(second.prompt, "More space");
    assert!(second.effort.is_none());
    assert_eq!(json_request(&app, "POST", &endpoint, Some(resume)).await.0, 409);
    assert_eq!(json_request(&app, "DELETE", &endpoint, None).await.0, 404);
    stub.release.notify_one();
    wait_for("second direction complete", async || {
        state.sessions.detail(&p.id, &sid).await.unwrap().runs[1].info.status == RunStatus::Completed
    })
    .await;
    assert_eq!(stub.message_tags.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn dropping_the_queue_while_a_runs_preserves_a() {
    let dir = tempfile::tempdir().unwrap();
    let (url, stub) = stub_adapter().await;
    let cfg = AdapterConfig::from(vangogh_adapters::claude::install_bridge(url, Some("local".into())));
    let state = AppState::open_with_ai(dir.path(), cfg, "haiku".into()).await.unwrap();
    let p = state.ws.create_project("Checkout", "").await.unwrap();
    let file = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let (a, sid) = state.ai.start_run(doc, &p.id, 1, briefs()).await.unwrap();
    wait_for("first direction", async || !stub.message_tags.lock().unwrap().is_empty()).await;
    let endpoint = format!("/api/projects/{}/sessions/{sid}/direction/{a}", p.id);
    let app = router(state.clone());
    assert_eq!(json_request(&app, "DELETE", &endpoint, None).await.0, 204);
    stub.release.notify_one();
    wait_for("receipt", async || {
        state.sessions.detail(&p.id, &sid).await.unwrap().runs[0].info.status == RunStatus::Completed
    })
    .await;
    let session = state.sessions.detail(&p.id, &sid).await.unwrap();
    assert!(session.info.queued_direction.is_none());
    assert_eq!(session.runs.len(), 1);
    assert_eq!(stub.message_tags.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn stopped_direction_requires_explicit_resume_and_the_reviewed_inputs_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let (url, stub) = stub_adapter().await;
    // A restart installs the runtime again.
    let cfg = || AdapterConfig::from(vangogh_adapters::claude::install_bridge(url.clone(), Some("local".into())));
    let (project, file, a, sid) = {
        let state = AppState::open_with_ai(dir.path(), cfg(), "haiku".into()).await.unwrap();
        let p = state.ws.create_project("Checkout", "").await.unwrap();
        let file = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
        let doc = state.hub.open(&file.id).await.unwrap();
        let (a, sid) = state.ai.start_run(doc.clone(), &p.id, 3, briefs()).await.unwrap();
        wait_for("first direction", async || !stub.message_tags.lock().unwrap().is_empty()).await;
        state.ai.cancel(&doc, &a).await.unwrap();
        wait_for("stopped direction", async || {
            let detail = state.sessions.detail(&p.id, &sid).await.unwrap();
            detail.info.queued_direction.is_some_and(|q| q.issue.is_some())
        })
        .await;
        state.hub.flush_all().await.unwrap();
        (p.id, file.id, a, sid)
    };
    let state = AppState::open_with_ai(dir.path(), cfg(), "haiku".into()).await.unwrap();
    let app = router(state.clone());
    let doc = state.hub.open(&file).await.unwrap();
    let endpoint = format!("/api/projects/{project}/sessions/{sid}/direction/{a}");
    let before = state.sessions.detail(&project, &sid).await.unwrap();
    let queue = before.info.queued_direction.unwrap();
    assert!(queue.issue.is_some());
    assert_eq!(queue.prompt, "More space");
    let altered = RunRequest {
        prompt: "Unreviewed".into(),
        direction: Some(Direction::Continue { after: a }),
        session_id: Some(sid.clone()),
        ..briefs()
    };
    let err = state.ai.start_run(doc.clone(), &project, 1, altered).await.unwrap_err();
    assert_eq!(err.code, "direction_changed");
    let stale = json!({"revision":"stale"});
    assert_eq!(json_request(&app, "POST", &endpoint, Some(stale)).await.0, 409);
    assert_eq!(stub.message_tags.lock().unwrap().len(), 1);
    let resume = json!({"revision":queue.revision});
    let (left, right) = tokio::join!(
        json_request(&app, "POST", &endpoint, Some(resume.clone())),
        json_request(&app, "POST", &endpoint, Some(resume)),
    );
    let mut codes = [left.0, right.0];
    codes.sort_unstable();
    assert_eq!(codes, [200, 409]);
    wait_for("one explicit resume", async || stub.message_tags.lock().unwrap().len() == 2).await;
    stub.release.notify_waiters();
    wait_for("resumed receipt", async || {
        let runs = state.sessions.detail(&project, &sid).await.unwrap().runs;
        runs.len() == 2 && runs[1].info.status == RunStatus::Completed
    })
    .await;
}
