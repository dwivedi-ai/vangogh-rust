//! Thread and reply requests.
use crate::AppState;
use crate::ai::RuntimeChoice;
use crate::error::{ApiResult, Json};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;

use crate::comments::{Anchor, Thread, mentions_ai, start_thread_run};

pub async fn list_comments(State(app): State<AppState>, Path(file_id): Path<String>) -> ApiResult<Json<Vec<Thread>>> {
    Ok(Json(app.comments.list(&file_id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateComment {
    anchor: Anchor,
    body: String,
    /// Who answers an `@ai` in the body. Without one the comment is posted and no run starts.
    runtime: Option<RuntimeChoice>,
}

/// A thread (or reply) as returned to the client, with the AI run it started, if any.
#[derive(serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ThreadResponse {
    #[serde(flatten)]
    thread: Thread,
    /// Set when `@ai` started a run.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    ai: Option<crate::wire::ThreadAi>,
}

async fn changed(app: &AppState, file_id: &str, thread_id: &str) {
    app.hub
        .publish(file_id, crate::wire::ServerMessage::CommentsChanged { thread_id: thread_id.to_string() }.json())
        .await;
}

async fn respond(
    app: &AppState,
    file_id: &str,
    thread: Thread,
    runtime: Option<RuntimeChoice>,
) -> ApiResult<ThreadResponse> {
    let ask_ai = runtime.is_some();
    let ai = match runtime {
        Some(choice) => start_thread_run(app, file_id, &thread, choice).await,
        None => None,
    };
    changed(app, file_id, &thread.id).await;
    // Re-read: starting a run links the thread to its session (or adds an error reply).
    let thread = if ask_ai { app.comments.get(file_id, &thread.id).await? } else { thread };
    Ok(ThreadResponse { thread, ai })
}

pub async fn create_comment(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Json(body): Json<CreateComment>,
) -> ApiResult<(StatusCode, Json<ThreadResponse>)> {
    app.ws.file_meta(&file_id).await?;
    let thread = app.comments.create(&file_id, body.anchor, &body.body).await?;
    let runtime = body.runtime.filter(|_| mentions_ai(&body.body));
    Ok((StatusCode::CREATED, Json(respond(&app, &file_id, thread, runtime).await?)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplyComment {
    body: String,
    /// As for a new thread.
    runtime: Option<RuntimeChoice>,
}

pub async fn reply_comment(
    State(app): State<AppState>,
    Path((file_id, thread_id)): Path<(String, String)>,
    Json(body): Json<ReplyComment>,
) -> ApiResult<Json<ThreadResponse>> {
    let thread = app.comments.reply(&file_id, &thread_id, &body.body).await?;
    let runtime = body.runtime.filter(|_| mentions_ai(&body.body));
    Ok(Json(respond(&app, &file_id, thread, runtime).await?))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThreadRequest {
    #[serde(default)]
    runtime: RuntimeChoice,
}

pub async fn thread_ai(
    State(app): State<AppState>,
    Path((file_id, thread_id)): Path<(String, String)>,
    body: Option<Json<ThreadRequest>>,
) -> ApiResult<Json<ThreadResponse>> {
    let thread = app.comments.get(&file_id, &thread_id).await?;
    Ok(Json(respond(&app, &file_id, thread, Some(body.map(|Json(b)| b.runtime).unwrap_or_default())).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PatchThread {
    resolved: Option<bool>,
    anchor: Option<Anchor>,
}

pub async fn patch_thread(
    State(app): State<AppState>,
    Path((file_id, thread_id)): Path<(String, String)>,
    Json(body): Json<PatchThread>,
) -> ApiResult<Json<Thread>> {
    let t = app.comments.update(&file_id, &thread_id, body.resolved, body.anchor).await?;
    changed(&app, &file_id, &thread_id).await;
    Ok(Json(t))
}

pub async fn delete_thread(
    State(app): State<AppState>,
    Path((file_id, thread_id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    app.comments.delete(&file_id, &thread_id).await?;
    changed(&app, &file_id, &thread_id).await;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn delete_reply(
    State(app): State<AppState>,
    Path((file_id, thread_id, comment_id)): Path<(String, String, String)>,
) -> ApiResult<Json<Thread>> {
    let t = app.comments.delete_reply(&file_id, &thread_id, &comment_id).await?;
    changed(&app, &file_id, &thread_id).await;
    Ok(Json(t))
}
