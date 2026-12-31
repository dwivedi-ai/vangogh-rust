//! REST handlers. Contract: docs/api/local-server-api.md.

mod assistant;
mod comments;
mod routes;

pub use crate::export::http::*;
pub use assistant::*;
pub use comments::*;
pub use routes::router;

use crate::AppState;
use crate::error::Json;
use crate::error::{ApiError, ApiResult};
use crate::model::{FileMeta, Project, ProjectDetail};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::Deserialize;

pub async fn health() -> Json<crate::wire::Health> {
    Json(crate::wire::Health { ok: true, version: env!("CARGO_PKG_VERSION").into() })
}

pub async fn workspace(State(app): State<AppState>) -> Json<crate::wire::WorkspaceInfo> {
    Json(crate::wire::WorkspaceInfo { root: app.ws.root().display().to_string(), name: app.ws.name() })
}

pub async fn list_projects(State(app): State<AppState>) -> Json<Vec<Project>> {
    Json(app.ws.list_projects().await)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateProject {
    name: String,
    #[serde(default)]
    description: String,
}

pub async fn create_project(
    State(app): State<AppState>,
    Json(body): Json<CreateProject>,
) -> ApiResult<(StatusCode, Json<Project>)> {
    Ok((StatusCode::CREATED, Json(app.ws.create_project(&body.name, &body.description).await?)))
}

pub async fn get_project(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<ProjectDetail>> {
    Ok(Json(app.ws.project_detail(&id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchProject {
    name: Option<String>,
    description: Option<String>,
}

pub async fn patch_project(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PatchProject>,
) -> ApiResult<Json<Project>> {
    Ok(Json(app.ws.update_project(&id, body.name.as_deref(), body.description.as_deref()).await?))
}

pub async fn delete_project(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let _move = app.hub.lifecycle.write().await;
    let detail = app.ws.project_detail(&id).await?;
    let files: Vec<_> = detail.files.iter().map(|f| f.id.as_str()).collect();
    check_active_apps(&app, &files)?;
    app.hub.close_for_move(&files, app.ws.trash_project(&id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct CreateFile {
    name: Option<String>,
}

pub async fn create_file(
    State(app): State<AppState>,
    Path(project_id): Path<String>,
    body: Option<Json<CreateFile>>,
) -> ApiResult<(StatusCode, Json<FileMeta>)> {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    Ok((StatusCode::CREATED, Json(app.ws.create_file(&project_id, body.name.as_deref()).await?)))
}

#[derive(Deserialize, Default)]
pub struct FilesQuery {
    #[serde(default)]
    starred: bool,
}

pub async fn list_files(State(app): State<AppState>, Query(q): Query<FilesQuery>) -> Json<Vec<FileMeta>> {
    Json(app.ws.all_files(q.starred).await)
}

pub async fn recent_files(State(app): State<AppState>) -> Json<Vec<FileMeta>> {
    Json(app.ws.recent_files().await)
}

pub async fn get_file(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<FileMeta>> {
    Ok(Json(app.ws.file_meta(&id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchFile {
    name: Option<String>,
    starred: Option<bool>,
}

pub async fn patch_file(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<PatchFile>,
) -> ApiResult<Json<FileMeta>> {
    Ok(Json(app.ws.update_file(&id, body.name.as_deref(), body.starred).await?))
}

pub async fn duplicate_file(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<(StatusCode, Json<FileMeta>)> {
    let meta = app.ws.file_meta(&id).await?;
    let doc = app.hub.open(&id).await?;
    let document = app.hub.document(&doc).await;
    if !doc.carried.is_empty() {
        // A read-only source may have never cached its own images.
        crate::blobs::pin_carried(&*app.storage.blobs, &meta.project_id, &document, &doc.carried).await?;
    }
    let copy = app.ws.create_file_from(&meta.project_id, &format!("{} copy", meta.name), &document).await?;
    Ok((StatusCode::CREATED, Json(copy)))
}

fn check_active_apps(app: &AppState, files: &[&str]) -> ApiResult<()> {
    if app.lens.capturing(files) || app.live.running(files) {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "run_active",
            "Stop the running preview or finish the Lens import before moving this design.",
        ));
    }
    Ok(())
}

pub async fn delete_file(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let _move = app.hub.lifecycle.write().await;
    app.ws.file_meta(&id).await?;
    check_active_apps(&app, &[&id])?;
    app.hub.close_for_move(&[&id], app.ws.trash_file(&id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_document(
    State(app): State<AppState>,
    Path(id): Path<String>,
) -> ApiResult<Json<vangogh_schema::Document>> {
    let doc = app.hub.open(&id).await?;
    app.ws.mark_opened(&id).await?;
    Ok(Json(app.hub.document(&doc).await))
}

pub async fn commands(State(app): State<AppState>) -> Json<Vec<vangogh_commands::CommandInfo>> {
    Json(app.registry.list())
}

pub async fn files_status(
    State(app): State<AppState>,
) -> Json<std::collections::BTreeMap<String, crate::status::FileStatus>> {
    Json(crate::status::file_status(&app).await)
}

pub async fn fallback() -> ApiError {
    ApiError::not_found("no such endpoint")
}

pub async fn list_trash(State(app): State<AppState>) -> Json<crate::model::TrashList> {
    Json(app.ws.list_trash().await)
}

pub async fn restore_trashed_file(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<FileMeta>> {
    Ok(Json(app.ws.restore_file(&id).await?))
}

pub async fn purge_trashed_file(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    let project_id = app.ws.purge_file(&id).await?;
    // Its images may be unused now.
    crate::blobs::sweep(&app, &project_id).await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn restore_trashed_project(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<Project>> {
    Ok(Json(app.ws.restore_project(&id).await?))
}

pub async fn purge_trashed_project(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    app.ws.purge_project(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn empty_trash(State(app): State<AppState>) -> ApiResult<Json<crate::wire::TrashEmptied>> {
    Ok(Json(crate::wire::TrashEmptied { removed: app.ws.empty_trash().await? }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct OpenFolder {
    path: String,
    /// Open it as a vanGogh folder although it looks like a codebase (the person chose that, after a
    /// 409 `looks_like_codebase`).
    #[serde(default)]
    as_folder: bool,
    /// Only reconnect a known link. Never create a new project as recovery.
    #[serde(default)]
    reconnect: bool,
    /// The reviewed location and manifest from a moved_project response.
    relink: Option<String>,
}

pub async fn open_folder(State(app): State<AppState>, Json(body): Json<OpenFolder>) -> ApiResult<Json<Project>> {
    if let Some(revision) = body.relink {
        if body.reconnect || body.as_folder {
            return Err(ApiError::bad_request("Choose a single folder action."));
        }
        return Ok(Json(app.ws.relink_folder(&body.path, &revision).await?));
    }
    if body.reconnect {
        let project = app.ws.reconnect_folder(&body.path).await?;
        app.hub.retry_pending(&app.sessions).await?;
        app.sessions.retry_pending().await?;
        return Ok(Json(project));
    }
    Ok(Json(app.ws.open_folder(&body.path, body.as_folder).await?))
}

#[derive(Deserialize, Default)]
pub struct DirsQuery {
    path: Option<String>,
}

pub async fn list_dirs(Query(q): Query<DirsQuery>) -> ApiResult<Json<crate::fsbrowse::DirListing>> {
    Ok(Json(crate::fsbrowse::list_dirs(q.path.as_deref())?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reveal {
    project_id: Option<String>,
    file_id: Option<String>,
}

pub async fn reveal(State(app): State<AppState>, Json(body): Json<Reveal>) -> ApiResult<StatusCode> {
    let path = app.ws.reveal_path(body.project_id.as_deref(), body.file_id.as_deref()).await?;
    crate::fsbrowse::reveal(&path)?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn get_profile(State(app): State<AppState>) -> Json<crate::model::Profile> {
    Json(app.ws.profile())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchProfile {
    name: String,
}

pub async fn patch_profile(
    State(app): State<AppState>,
    Json(body): Json<PatchProfile>,
) -> ApiResult<Json<crate::model::Profile>> {
    Ok(Json(app.ws.set_profile(&body.name)?))
}

/// Home → Recent screens: up to 12 screens from the most recently opened files (3 per file).
pub async fn recent_screens(State(app): State<AppState>) -> Json<Vec<crate::model::RecentScreen>> {
    Json(crate::status::recent_screens(&app).await)
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ActivityParams {
    kind: Option<crate::activity::Kind>,
    offset: Option<usize>,
    project_id: Option<String>,
    file_id: Option<String>,
    limit: Option<usize>,
}

/// AI runs and comment threads, newest first (workspace, one project, or one file).
pub async fn activity(
    State(app): State<AppState>,
    Query(q): Query<ActivityParams>,
) -> ApiResult<Json<Vec<crate::activity::ActivityItem>>> {
    let query = crate::activity::ActivityQuery {
        project_id: q.project_id.as_deref(),
        file_id: q.file_id.as_deref(),
        limit: q.limit.unwrap_or(200).clamp(1, 2000),
    };
    Ok(Json(crate::activity::page(&app.ws, query, q.offset.unwrap_or_default(), q.kind).await?))
}

#[derive(Deserialize)]
pub struct HistoryParams {
    node: String,
    /// Include changes to the layers inside it.
    #[serde(default)]
    deep: bool,
    limit: Option<usize>,
}

/// A layer's change history (TODO P2.6.2): who changed it, what and when, newest first. AI changes
/// name their run (prompt, status) so the UI can link to it.
pub async fn file_history(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Query(q): Query<HistoryParams>,
) -> ApiResult<Json<crate::wire::LayerHistory>> {
    let node: vangogh_schema::NodeId =
        q.node.parse().map_err(|_| ApiError::bad_request(format!("{:?} is not a node id", q.node)))?;
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    Ok(Json(crate::history::layer_history(&app, &file_id, node, q.deep, limit).await?))
}
