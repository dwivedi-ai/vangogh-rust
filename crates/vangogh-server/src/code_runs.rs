//! Interact's code runs (docs/api § Live apps: Run AI on all comments): the AI addresses the
//! comments left on a codebase's live app by editing the codebase's own files, in place.
//!
//! - `POST /api/files/:fileId/comments/fix {threadIds?}`: one run over the file's open comments
//!   (or those threads). Answers `{runId, sessionId, threads}`. The run is a normal run of a vanGogh
//!   session; it replies in each thread as it goes and links each reply to the run.
//! - `GET /api/files/:fileId/code-runs/:runId`: which files it changed for which thread (and
//!   which threads' changes were undone).
//! - `POST /api/files/:fileId/comments/:threadId/undo {runId}`: put back exactly what that run
//!   changed for that thread; files changed since are left alone and named.
//!
//! The changes are kept in `<project meta>/code-runs/<runId>.json` (the files before and after
//! each change).

use crate::AppState;
use crate::error::{ApiError, ApiResult, Json};
use axum::extract::{Path, State};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use ts_rs::TS;
use vangogh_ai::code::FileEdit;

/// A code run's changes, kept for undo.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeLog {
    pub file_id: String,
    /// The codebase's folder.
    pub root: String,
    pub edits: Vec<FileEdit>,
    /// Threads whose changes were undone.
    #[serde(default)]
    pub undone: Vec<String>,
}

impl CodeLog {
    fn path(dir: &std::path::Path, run_id: &str) -> Option<PathBuf> {
        // Run ids are ULIDs: nothing else names a file here.
        (!run_id.is_empty() && run_id.chars().all(|c| c.is_ascii_alphanumeric()))
            .then(|| dir.join(format!("{run_id}.json")))
    }

    pub fn save(&self, dir: &std::path::Path, run_id: &str) -> std::io::Result<()> {
        let p = Self::path(dir, run_id).ok_or_else(|| std::io::Error::other("bad run id"))?;
        crate::workspace::prepare_records(&p).map_err(std::io::Error::other)?;
        vangogh_io::write_atomic(&p, &serde_json::to_vec_pretty(self).expect("serializes"))
            .map_err(std::io::Error::other)
    }

    pub fn load(dir: &std::path::Path, run_id: &str) -> Option<CodeLog> {
        if dir.is_symlink() {
            return None;
        }
        let file = vangogh_store::fs::open_regular(&Self::path(dir, run_id)?).ok()?;
        serde_json::from_reader(std::io::BufReader::new(file)).ok()
    }
}

async fn log_dir(app: &AppState, file_id: &str) -> ApiResult<PathBuf> {
    let project = app.ws.project_of_file(file_id).await?;
    Ok(app.ws.project_meta_dir(&project).await?.join("code-runs"))
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FixBody {
    #[serde(default)]
    runtime: crate::ai::RuntimeChoice,
    /// Only these threads (default: every open one).
    thread_ids: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeRunStarted {
    pub run_id: String,
    pub session_id: String,
    /// How many comments it works on.
    pub threads: usize,
}

/// What a file was opened from (docs/api § Live apps): the web app shows Interact's code actions
/// only for a codebase it can change.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileCodebase {
    /// The folder (or `.html` file) it was opened from, or the address.
    pub source: String,
    /// A folder on this machine whose code the AI can change (not an address).
    pub editable: bool,
}

/// `GET /api/files/:fileId/codebase` (null: not opened from a codebase).
pub async fn codebase(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
) -> ApiResult<Json<Option<FileCodebase>>> {
    let Some(origin) = crate::lens::file_origin(&app, &file_id).await? else {
        return Ok(Json(None));
    };
    Ok(Json(Some(match origin {
        crate::lens::LensSource::Url { url } => FileCodebase { source: url, editable: false },
        crate::lens::LensSource::Path { path } => {
            let editable = crate::lens::source_available(&path);
            FileCodebase { source: path, editable }
        }
    })))
}

/// The codebase a file's app comes from, or why there isn't one to change.
pub(crate) async fn codebase_of(app: &AppState, file_id: &str) -> ApiResult<PathBuf> {
    let src = crate::lens::file_source(app, file_id).await?;
    match src.root {
        Some(root) if root.is_dir() => Ok(root),
        _ => Err(ApiError::bad_request("This file's app runs from an address, so there's no code here to change")),
    }
}

/// Start a code run over `threads` (with the names of the screens they're on).
pub(crate) async fn start(
    app: &AppState,
    file_id: &str,
    threads: Vec<crate::comments::Thread>,
    session: Option<String>,
    runtime: crate::ai::RuntimeChoice,
) -> ApiResult<(String, String)> {
    let root = codebase_of(app, file_id).await?;
    let doc = app.hub.open(file_id).await?;
    let project = app.ws.project_of_file(file_id).await?;
    let named = {
        let st = doc.state.lock().await;
        threads
            .into_iter()
            .map(|t| {
                let screen = t.anchor.node_id.and_then(|id| st.doc.get(id)).map(|n| n.name.clone());
                (t, screen)
            })
            .collect::<Vec<_>>()
    };
    app.ai.start_code_run(doc, &project, root, named, session, runtime).await.map_err(ApiError::from)
}

/// `POST /api/files/:fileId/comments/fix`.
pub async fn fix(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    body: Option<Json<FixBody>>,
) -> ApiResult<Json<CodeRunStarted>> {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let threads: Vec<_> = app
        .comments
        .list(&file_id)
        .await?
        .into_iter()
        .filter(|t| !t.resolved)
        .filter(|t| body.thread_ids.as_ref().is_none_or(|ids| ids.contains(&t.id)))
        .collect();
    if threads.is_empty() {
        return Err(ApiError::bad_request("There are no open comments to work on"));
    }
    let n = threads.len();
    let (run_id, session_id) = start(&app, &file_id, threads, None, body.runtime).await?;
    Ok(Json(CodeRunStarted { run_id, session_id, threads: n }))
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeChange {
    pub thread: String,
    pub path: String,
    /// The run made the file (undo deletes it).
    pub created: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeRunChanges {
    pub run_id: String,
    pub changes: Vec<CodeChange>,
    /// Threads whose changes were undone.
    pub undone: Vec<String>,
}

/// `GET /api/files/:fileId/code-runs/:runId`.
pub async fn changes(
    State(app): State<AppState>,
    Path((file_id, run_id)): Path<(String, String)>,
) -> ApiResult<Json<Option<CodeRunChanges>>> {
    let Some(log) = CodeLog::load(&log_dir(&app, &file_id).await?, &run_id).filter(|l| l.file_id == file_id) else {
        // Design runs have no code log. Validate the run so unknown runs still return 404.
        crate::runs::view(&app, &file_id, &run_id).await?;
        return Ok(Json(None));
    };
    let mut changes: Vec<CodeChange> = vec![];
    for e in &log.edits {
        if !changes.iter().any(|c| c.thread == e.thread && c.path == e.path) {
            let created =
                log.edits.iter().find(|x| x.thread == e.thread && x.path == e.path).is_some_and(|x| x.before.is_none());
            changes.push(CodeChange { thread: e.thread.clone(), path: e.path.clone(), created });
        }
    }
    Ok(Json(Some(CodeRunChanges { run_id, changes, undone: log.undone })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UndoBody {
    run_id: String,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CodeUndone {
    pub restored: Vec<String>,
    /// Changed since the run: left as they are.
    pub conflicts: Vec<String>,
}

/// `POST /api/files/:fileId/comments/:threadId/undo`.
pub async fn undo(
    State(app): State<AppState>,
    Path((file_id, thread_id)): Path<(String, String)>,
    Json(body): Json<UndoBody>,
) -> ApiResult<Json<CodeUndone>> {
    let dir = log_dir(&app, &file_id).await?;
    let mut log = CodeLog::load(&dir, &body.run_id)
        .filter(|l| l.file_id == file_id)
        .ok_or_else(|| ApiError::not_found("this run changed no code"))?;
    if log.undone.contains(&thread_id) {
        return Err(ApiError::bad_request("These changes were undone already"));
    }
    if !log.edits.iter().any(|e| e.thread == thread_id) {
        return Err(ApiError::not_found("this run changed no code for this comment"));
    }
    // A portable log can refer to another computer's files. Only undo in
    // the source currently bound to this file by the local Lens workspace.
    let root = codebase_of(&app, &file_id).await?;
    if root != std::path::Path::new(&log.root) {
        return Err(ApiError::bad_request(
            "The codebase has changed. Reconnect the original Lens source before undoing.",
        ));
    }
    if !app.comments.list(&file_id).await?.iter().any(|thread| thread.id == thread_id) {
        return Err(ApiError::not_found("The original comment is missing."));
    }
    crate::workspace::prepare_records(&CodeLog::path(&dir, &body.run_id).expect("loaded record"))?;
    let edits = log.edits.clone();
    let t = thread_id.clone();
    let (restored, conflicts) =
        crate::workspace::blocking(move || Ok::<_, ApiError>(vangogh_ai::code::undo(&root, &edits, &t))).await?;
    if conflicts.is_empty() {
        log.undone.push(thread_id.clone());
        log.save(&dir, &body.run_id)?;
    }
    let list = |v: &[String]| v.iter().map(|p| format!("`{p}`")).collect::<Vec<_>>().join(", ");
    let note = match (restored.is_empty(), conflicts.is_empty()) {
        (_, true) => format!("Undone: put back {}.", list(&restored)),
        (true, false) => format!("Couldn't undo: {} changed since, so I left it as it is.", list(&conflicts)),
        (false, false) => format!(
            "Partly undone: put back {}; {} changed since, so I left it as it is.",
            list(&restored),
            list(&conflicts)
        ),
    };
    app.comments.ai_reply(&file_id, &thread_id, &note, None).await?;
    app.hub
        .publish(&file_id, crate::wire::ServerMessage::CommentsChanged { thread_id: thread_id.clone() }.json())
        .await;
    Ok(Json(CodeUndone { restored, conflicts }))
}
