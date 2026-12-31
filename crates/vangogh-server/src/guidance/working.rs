//! Explicit, bounded session notes. Editing or clearing a note never updates
//! project decisions, another conversation, or any native permission.
use crate::AppState;
use crate::error::{ApiError, ApiResult, Json};
use crate::workspace::blocking;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use std::io::ErrorKind;
use vangogh_ai::research::WorkingNote;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    text: String,
    revision: String,
}

pub async fn get(
    State(app): State<AppState>,
    Path((project, id)): Path<(String, String)>,
) -> ApiResult<Json<WorkingNote>> {
    app.sessions.detail(&project, &id).await?;
    let meta = app.ws.project_meta_dir(&project).await?;
    blocking(move || WorkingNote::current(&meta, &id)).await.map(Json)
}

pub async fn edit(
    State(app): State<AppState>,
    Path((project, id)): Path<(String, String)>,
    Json(edit): Json<Edit>,
) -> ApiResult<Json<WorkingNote>> {
    app.sessions.detail(&project, &id).await?;
    let meta = app.ws.project_meta_dir(&project).await?;
    blocking(move || {
        WorkingNote::save(&meta, &id, &edit.revision, &edit.text, None).map_err(|e| match e.kind() {
            ErrorKind::AlreadyExists => ApiError::new(StatusCode::CONFLICT, "stale_note", e.to_string()),
            ErrorKind::InvalidInput => ApiError::bad_request(e.to_string()),
            _ => ApiError::from(e),
        })
    })
    .await
    .map(Json)
}
