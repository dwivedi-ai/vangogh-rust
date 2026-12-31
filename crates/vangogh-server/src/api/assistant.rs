//! AI sessions, skills and review requests.
use crate::AppState;
pub use crate::ai::DecisionKind;
use crate::error::{ApiResult, Json};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct StatusQuery {
    refresh: Option<String>,
}

pub(crate) async fn ai_status(
    State(app): State<AppState>,
    axum::extract::Query(query): axum::extract::Query<StatusQuery>,
) -> ApiResult<Json<crate::ai::AiStatus>> {
    if let Some(name) = query.refresh {
        app.ai.refresh_runtime(&name)?;
    }
    Ok(Json(app.ai.discovery().await))
}

/// Credentials belong exclusively to the local runtime. Never reflect even
/// invalid request bodies back into a diagnostic.
pub(crate) async fn configure_billing(
    State(app): State<AppState>,
    Path(runtime): Path<String>,
    body: Result<Json<vangogh_ai::controls::BillingRequest>, crate::error::ApiError>,
) -> ApiResult<StatusCode> {
    use crate::error::ApiError;
    let Json(request) = body.map_err(|_| ApiError::bad_request("Invalid billing settings."))?;
    app.ai.configure_billing(&runtime, request).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginRequest {
    #[serde(default)]
    cancel: bool,
}

pub async fn runtime_login(
    State(app): State<AppState>,
    Path(name): Path<String>,
    Json(body): Json<LoginRequest>,
) -> ApiResult<impl axum::response::IntoResponse> {
    let url = app.ai.login(&name, body.cancel).await?;
    Ok((
        [(axum::http::header::CACHE_CONTROL, "no-store")],
        Json(serde_json::json!({"url":url,"cancelled":body.cancel})),
    ))
}

pub async fn cancel_login(
    State(app): State<AppState>,
    Path(name): Path<String>,
    Json(_): Json<LoginRequest>,
) -> ApiResult<Json<serde_json::Value>> {
    app.ai.login(&name, true).await?;
    Ok(Json(serde_json::json!({"cancelled":true})))
}

/// Native callbacks are short-lived and may include private command arguments.
pub async fn native_requests(
    State(app): State<AppState>,
    Path((file_id, run_id)): Path<(String, String)>,
) -> ApiResult<impl axum::response::IntoResponse> {
    let pending = match app.hub.loaded(&file_id).await {
        Some(doc) => app.ai.native_requests(&doc, &run_id).await?,
        None => vec![],
    };
    Ok(([(axum::http::header::CACHE_CONTROL, "no-store")], Json(pending)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeReply {
    id: String,
    result: serde_json::Value,
}

pub async fn native_reply(
    State(app): State<AppState>,
    Path((file_id, run_id)): Path<(String, String)>,
    Json(body): Json<NativeReply>,
) -> ApiResult<StatusCode> {
    if let Some(doc) = app.hub.loaded(&file_id).await
        && app.ai.native_reply(&doc, &run_id, &body.id, body.result).await?
    {
        return Ok(StatusCode::NO_CONTENT);
    }
    Err(crate::error::ApiError::new(
        StatusCode::CONFLICT,
        "request_expired",
        "This request was answered or the run stopped.",
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Steer {
    text: String,
}

/// Only text can follow the original turn. Its runtime, permissions and
/// design scope stay pinned, even if the next request targets another agent.
pub(crate) async fn steer(
    State(app): State<AppState>,
    Path((file_id, run_id)): Path<(String, String)>,
    Json(body): Json<Steer>,
) -> ApiResult<StatusCode> {
    use crate::error::ApiError;
    if body.text.trim().is_empty() {
        return Err(ApiError::bad_request("Enter a nonempty update."));
    }
    let doc = app.hub.loaded(&file_id).await.ok_or_else(|| ApiError::not_found("No active run for this file."))?;
    app.ai.steer(&doc, &run_id, &body.text).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn list_sessions(
    State(app): State<AppState>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<Vec<crate::sessions::SessionInfo>>> {
    Ok(Json(app.sessions.list(&project_id).await?))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct CreateSession {
    name: Option<String>,
}

pub async fn create_session(
    State(app): State<AppState>,
    Path(project_id): Path<String>,
    body: Option<Json<CreateSession>>,
) -> ApiResult<(StatusCode, Json<crate::sessions::SessionInfo>)> {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    Ok((StatusCode::CREATED, Json(app.sessions.create(&project_id, body.name.as_deref()).await?)))
}

#[derive(Deserialize)]
pub struct SessionQuery {
    before: Option<String>,
    limit: Option<usize>,
}

pub async fn get_session(
    State(app): State<AppState>,
    Path((project_id, id)): Path<(String, String)>,
    axum::extract::Query(query): axum::extract::Query<SessionQuery>,
) -> ApiResult<Json<crate::sessions::SessionDetail>> {
    Ok(Json(app.sessions.transcript_page(&project_id, &id, query.before.as_deref(), query.limit).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchSession {
    name: Option<String>,
    archived: Option<bool>,
}

pub async fn patch_session(
    State(app): State<AppState>,
    Path((project_id, id)): Path<(String, String)>,
    Json(body): Json<PatchSession>,
) -> ApiResult<Json<crate::sessions::SessionInfo>> {
    Ok(Json(app.sessions.update(&project_id, &id, body.name.as_deref(), body.archived).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ForkSession {
    run_id: String,
}

pub async fn fork_session(
    State(app): State<AppState>,
    Path((project_id, id)): Path<(String, String)>,
    Json(body): Json<ForkSession>,
) -> ApiResult<(StatusCode, Json<crate::sessions::SessionInfo>)> {
    Ok((StatusCode::CREATED, Json(app.sessions.fork(&project_id, &id, &body.run_id).await?)))
}

/// "Continue in new session" (S4.3): what the handoff card starts from.
pub async fn session_handoff(
    State(app): State<AppState>,
    Path((project_id, id)): Path<(String, String)>,
) -> ApiResult<Json<crate::handoff::SessionHandoff>> {
    Ok(Json(app.ai.session_handoff(&project_id, &id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ContinueSession {
    handoff: String,
}

/// "Continue in new session" (S4.3): a new session that continues this one from the handoff.
pub async fn continue_session(
    State(app): State<AppState>,
    Path((project_id, id)): Path<(String, String)>,
    Json(body): Json<ContinueSession>,
) -> ApiResult<(StatusCode, Json<crate::sessions::SessionInfo>)> {
    Ok((StatusCode::CREATED, Json(app.sessions.continue_in_new(&project_id, &id, &body.handoff).await?)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResumeDirection {
    revision: String,
}

pub async fn resume_direction(
    State(app): State<AppState>,
    Path((project, session, after)): Path<(String, String, String)>,
    Json(body): Json<ResumeDirection>,
) -> ApiResult<Json<serde_json::Value>> {
    use crate::error::ApiError;
    let detail = app.sessions.detail(&project, &session).await?;
    let changed = || ApiError::new(StatusCode::CONFLICT, "direction_changed", "Review the saved request again.");
    let next = detail
        .info
        .queued_direction
        .filter(|q| q.after_run_id == after && q.issue.is_some() && q.revision == body.revision)
        .ok_or_else(changed)?;
    let parent = detail
        .runs
        .last()
        .filter(|r| {
            r.info.run_id == after
                && r.file_id == next.file_id
                && r.info.session_id.as_deref() == Some(&session)
                && r.info.provider.is_some()
        })
        .ok_or_else(changed)?;
    if app.ws.project_of_file(&next.file_id).await? != project {
        return Err(changed());
    }
    let doc = app.hub.open(&next.file_id).await?;
    if doc.project_id != project {
        return Err(changed());
    }
    let req = crate::ai::RunRequest::next_direction(&parent.info, next.prompt);
    let (run_id, session_id) = app.ai.start_run(doc, &project, 0, req).await?;
    Ok(Json(serde_json::json!({"runId": run_id, "sessionId": session_id})))
}

pub async fn discard_direction(
    State(app): State<AppState>,
    Path((project, session, after)): Path<(String, String, String)>,
) -> ApiResult<StatusCode> {
    app.sessions.update_direction(&project, &session, &after, None).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn active_sessions(State(app): State<AppState>) -> Json<Vec<crate::status::ActiveSession>> {
    Json(crate::status::active_sessions(&app, 12).await)
}

/// `GET /api/sessions`: every session in the workspace (All sessions, Home's review queue).
pub async fn all_sessions(State(app): State<AppState>) -> Json<Vec<crate::status::ActiveSession>> {
    Json(crate::status::all_sessions(&app).await)
}

pub async fn list_skills(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<Vec<crate::skills::SkillInfo>>> {
    Ok(Json(app.skills.list(&id).await?))
}

pub async fn get_skill(
    State(app): State<AppState>,
    Path((id, name)): Path<(String, String)>,
) -> ApiResult<Json<crate::skills::SkillDetail>> {
    Ok(Json(app.skills.get(&id, &name).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillContent {
    content: String,
}

pub async fn put_skill(
    State(app): State<AppState>,
    Path((id, name)): Path<(String, String)>,
    Json(body): Json<SkillContent>,
) -> ApiResult<Json<crate::skills::SkillDetail>> {
    Ok(Json(app.skills.save(&id, &name, &body.content).await?))
}

pub async fn delete_skill(
    State(app): State<AppState>,
    Path((id, name)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    app.skills.delete(&id, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn validate_skill(
    State(app): State<AppState>,
    Json(body): Json<SkillContent>,
) -> Json<crate::wire::SkillValidation> {
    let problems = app.skills.validate(&body.content);
    Json(crate::wire::SkillValidation { ok: problems.is_empty(), problems })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pause {
    paused: bool,
}

/// "Pause AI" (kill switch, docs/16 § Safety): refuse new runs and stop the running ones (what
/// they staged is dropped); resume with `paused: false`.
pub async fn ai_pause(State(app): State<AppState>, Json(body): Json<Pause>) -> Json<crate::ai::AiStatus> {
    app.ai.pause_workspace(&app.hub, body.paused).await;
    Json(app.ai.discovery().await)
}

pub async fn get_ai_policy(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<crate::policy::AiPolicy>> {
    Ok(Json(crate::policy::AiPolicy::load(&app.ws.project_meta_dir(&id).await?)?))
}

pub async fn put_ai_policy(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Json(policy): Json<crate::policy::AiPolicy>,
) -> ApiResult<Json<crate::policy::AiPolicy>> {
    let dir = app.ws.project_meta_dir(&id).await?;
    policy.save(&dir)?;
    app.ai.enforce_read_scope(&app.hub, &id, policy.read_scope).await;
    Ok(Json(policy))
}

/// One run as recorded: info, steps and "what the AI saw".
pub async fn get_run(
    State(app): State<AppState>,
    Path((file_id, run_id)): Path<(String, String)>,
) -> ApiResult<Json<crate::wire::RunView>> {
    Ok(Json(crate::runs::view(&app, &file_id, &run_id).await?))
}

/// Compare a selected proposal's original dependencies to the current file.
pub async fn review_conflicts(
    State(app): State<AppState>,
    Path((file_id, run_id)): Path<(String, String)>,
) -> ApiResult<Json<crate::drafts::conflicts::ReviewConflicts>> {
    let doc = app.hub.open(&file_id).await?;
    doc.read_run(&run_id, |entry, live| Json(entry.review_conflicts(live)))
        .await?
        .ok_or_else(|| crate::error::ApiError::not_found("No such AI run in this file"))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DecisionBody {
    run_id: String,
    kind: DecisionKind,
    /// Only these changes (default: all that is left of the suggestion).
    #[serde(default)]
    only: Option<Vec<vangogh_doc::Pick>>,
}

/// `POST /api/files/:fileId/sessions/:session/decision` `{runId, kind, only?}`: a person's Accept
/// or Reject on behalf of editing session `session` — the decision a page sends with
/// `navigator.sendBeacon` when it goes away inside the decision's commit window (its socket is
/// closing). Exactly as over the socket: an accept is one undo step on that session's history
/// (the session outlives its socket for a while, and a reload resumes it). 204.
pub async fn decision(
    State(app): State<AppState>,
    Path((file_id, session)): Path<(String, u32)>,
    Json(body): Json<DecisionBody>,
) -> ApiResult<StatusCode> {
    let doc = app.hub.open(&file_id).await?;
    app.ai.decide(&doc, session, &body.run_id, body.kind, body.only).await?;
    Ok(StatusCode::NO_CONTENT)
}
