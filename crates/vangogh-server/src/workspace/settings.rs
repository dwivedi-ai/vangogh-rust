//! Workspace selection lives outside the workspace. Saving a preference never
//! retargets a running server or moves its open files.
pub use super::preferences::{Preference, launch_root};
use super::{Workspace, blocking, mount, preferences, usage};
use crate::AppState;
use crate::error::{ApiError, ApiResult, Json};
use crate::model::PROJECT_CONFIG;
use anyhow::{Context, Result};
use axum::extract::{Query, Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Lease the actual directory on Unix, so replacing a manifest or renaming
/// the project cannot release a writer. Windows does not lock directories.
/// Use a stable, per-user lock there, outside potentially read-only projects.
/// Locks go away when the last handle closes (including after a crash).
pub fn writer_lock(root: &Path) -> Result<fs::File> {
    #[cfg(unix)]
    let file = fs::File::open(root)?;
    #[cfg(not(unix))]
    let file = {
        let canonical = root.canonicalize()?;
        let key = vangogh_store::sha256_hex(canonical.as_os_str().as_encoded_bytes());
        let path = std::env::temp_dir().join(format!("vangogh-{key}.lock"));
        fs::OpenOptions::new().create(true).truncate(false).write(true).open(path)?
    };
    file.try_lock().with_context(|| format!("cannot lock {}, check for another server", root.display()))?;
    Ok(file)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    root: PathBuf,
    root_disconnected: bool,
    issue: Option<String>,
    read_only: bool,
    read_only_projects: Vec<PathBuf>,
    read_only_files: Vec<String>,
    saved_root: Option<PathBuf>,
    saved_root_missing: bool,
    #[serde(rename = "override")]
    overridden: bool,
    restart_required: bool,
    disconnected: Vec<PathBuf>,
    storage_bytes: Option<u64>,
    storage: Option<usage::Summary>,
}

fn settings(ws: &Workspace, projects: Vec<super::ProjectEntry>, storage: bool) -> ApiResult<Settings> {
    let root = ws.root().to_owned();
    let mut issue = ws.ensure_root().err().map(|e| e.message);
    let root_disconnected = issue.is_some();
    let saved = match preferences::saved(ws.user_dir.as_deref()) {
        Ok(p) => p,
        Err(err) => {
            issue = Some(format!(
                "Could not read the workspace preference ({err}). Choose a workspace. A damaged settings file is preserved before replacement."
            ));
            None
        }
    };
    let saved_root_missing = saved.as_ref().is_some_and(|p| {
        !p.root.is_dir()
            || !mount::canonical(&p.root)
            || p.workspace_id
                .as_ref()
                .is_some_and(|id| preferences::identity(&p.root).ok().flatten().as_ref() != Some(id))
    });
    let saved_root = saved.map(|p| p.root);
    let mut read_only_projects = vec![];
    let mut read_only_files = vec![];
    let mut writable = std::collections::HashMap::new();
    let mut disconnected = ws.busy_projects.lock().unwrap_or_else(|err| err.into_inner()).clone();
    if !root_disconnected {
        for project in projects {
            if project.connected().is_err() {
                disconnected.push(project.dir);
                continue;
            }
            let super::ProjectEntry { dir, config, manifest, .. } = project;
            for (file_id, file) in &config.files {
                if mount::read_only(&dir.join(&file.file_name)) {
                    read_only_files.push(file_id.clone());
                }
            }
            if manifest.protected
                || mount::read_only(&dir)
                || mount::read_only(&dir.join(PROJECT_CONFIG))
                || mount::read_only(&dir.join(".vangogh"))
            {
                read_only_projects.push(dir);
            } else if storage && dir.parent() == Some(&root) && !dir.join(super::backup::CHECKSUM).exists() {
                writable.insert(dir, config);
            }
        }
        match super::Links::load(ws) {
            Ok(links) => {
                for dir in links.paths {
                    if !dir.join(PROJECT_CONFIG).is_file() {
                        disconnected.push(dir);
                    }
                }
            }
            Err(e) => issue = Some(e.message),
        }
    }
    disconnected.sort();
    disconnected.dedup();
    let storage = if root_disconnected || !storage {
        None
    } else {
        match usage::measure(&root, &writable) {
            Ok(sizes) => Some(sizes),
            Err(err) => {
                issue.get_or_insert_with(|| format!("Unable to measure workspace storage. {err}"));
                None
            }
        }
    };
    Ok(Settings {
        root_disconnected,
        issue,
        read_only: !root_disconnected && ws.writable_root().is_err(),
        read_only_projects,
        read_only_files,
        restart_required: saved_root.as_ref().is_some_and(|p| p != &root),
        saved_root_missing,
        saved_root,
        overridden: ws.launch_override,
        disconnected,
        storage_bytes: storage.as_ref().map(usage::Summary::total),
        storage,
        root,
    })
}

#[derive(Deserialize)]
pub struct SettingsQuery {
    storage: Option<bool>,
}

pub async fn get(State(app): State<AppState>, Query(query): Query<SettingsQuery>) -> ApiResult<Json<Settings>> {
    info(app, query.storage.unwrap_or(true)).await
}

async fn info(app: AppState, storage: bool) -> ApiResult<Json<Settings>> {
    let projects = app.ws.projects.lock().await.values().cloned().collect();
    blocking(move || settings(&app.ws, projects, storage).map(Json)).await
}

pub async fn clear_cache(State(app): State<AppState>) -> ApiResult<Json<Settings>> {
    let ws = app.ws.clone();
    blocking(move || usage::clear(&ws)).await?;
    info(app, true).await
}

/// Reconnect only the already chosen path. Selecting a different root still
/// requires a restart so an active editor can never change workspaces underneath.
pub async fn reconnect(State(app): State<AppState>) -> ApiResult<Json<Settings>> {
    app.ws.reconnect_root().await?;
    let documents = app.hub.retry_pending(&app.sessions).await;
    let sessions = app.sessions.retry_pending().await;
    let metadata = app.ws.flush_metadata(None).await;
    documents.and(sessions).and(metadata)?;
    info(app, true).await
}

/// Save and check the selected project before backup or the whole workspace
/// before switching. Persisted review proposals can stay pending on disk.
pub(super) async fn ensure_idle(app: &AppState, project: Option<&str>, flush: bool) -> ApiResult<()> {
    let busy = || {
        if project.is_some() {
            ApiError::new(
                StatusCode::CONFLICT,
                "backup_conflict",
                "Finish active runs and resolve pending saves before backing up this project.",
            )
        } else {
            ApiError::new(
                StatusCode::CONFLICT,
                "workspace_busy",
                "Finish active runs and save pending edits or reviews before changing workspace.",
            )
        }
    };
    if app.lens.busy(project) {
        return Err(busy());
    }
    for file in app.hub.loaded_file_ids().await {
        let Some(doc) = app.hub.loaded(&file).await.filter(|d| project.is_none_or(|id| d.project_id == id)) else {
            continue;
        };
        if flush {
            app.hub.retry_file(&doc, &app.sessions).await?;
        }
        let st = doc.state.lock().await;
        if st.dirty
            || st.disk_conflict.is_some()
            || !st.unsaved_receipts.is_empty()
            || st.runs.values().any(|r| {
                r.info.status == crate::runs::RunStatus::Running
                    || r.draft.is_some()
                    || (r.pending.is_some() && !crate::drafts::exists(&st.drafts_dir, &r.info.run_id))
            })
        {
            return Err(busy());
        }
    }
    if flush {
        match project {
            Some(id) => app.sessions.retry_pending_for(id).await?,
            None => app.sessions.retry_pending().await?,
        }
        app.ws.flush_metadata(project).await?;
        // A previously accepted run can still have a queued version commit.
        app.hub.versions.flush().await;
    }
    Ok(())
}

pub async fn put(State(app): State<AppState>, Json(preference): Json<Preference>) -> ApiResult<Json<Settings>> {
    let user = app.ws.user_dir.as_ref().ok_or_else(|| ApiError::bad_request("A user directory is required."))?;
    let root = preference.root;
    if !root.is_absolute() || !root.is_dir() {
        return Err(ApiError::bad_request("Choose an existing folder using its full path."));
    }
    let root = root.canonicalize()?;
    if root.ancestors().any(|p| p.join(PROJECT_CONFIG).exists())
        || root.starts_with(user)
        || super::backup::inside_backup(&root)
    {
        return Err(ApiError::bad_request("Choose a workspace folder outside projects and personal settings."));
    }
    if mount::read_only(&root) || fs::read_dir(&root).is_err() {
        return Err(ApiError::bad_request("Choose a readable, writable workspace folder."));
    }
    ensure_idle(&app, None, true).await?;
    let user = user.clone();
    blocking(move || preferences::save(&user, root)).await?;
    info(app, true).await
}

/// Leave local settings and provider discovery available while disconnected.
/// API operations with side effects require the right volume, even for Lens,
/// which can write outside a project. Socket edits are checked per message too.
pub async fn guard(State(app): State<AppState>, req: Request, next: Next) -> ApiResult<Response> {
    use axum::http::Method;
    let path = req.uri().path().trim_start_matches('/');
    let path = path.strip_prefix("api/").unwrap_or(path);
    // Image and PDF exports take a JSON selection in a POST body. Both read
    // the design and return bytes to the caller without writing the project.
    let reads = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS)
        || (*req.method() == Method::POST
            && (matches!(path, "lens/probe" | "skills/validate")
                || path
                    .strip_prefix("files/")
                    .and_then(|file| file.split_once('/'))
                    .is_some_and(|(_, op)| matches!(op, "export" | "export/pdf"))));
    let independent = matches!(path, "health" | "workspace" | "workspace/settings" | "workspace/reconnect" | "fs/dirs")
        || path.starts_with("ai/")
        || path.starts_with("fonts")
        || (path.starts_with("lens/runs/") && path.ends_with("/cancel"))
        || (path.starts_with("live/") && path.ends_with("/stop"))
        || (path.starts_with("files/")
            && path.contains("/runs/")
            && (path.ends_with("/requests") || path.ends_with("/cancel")))
        || (reads && matches!(path, "profile" | "commands"));
    if !independent {
        app.ws.ensure_root()?;
        if !reads {
            let mut parts = path.split('/');
            match (parts.next(), parts.next()) {
                (Some("files"), Some(id)) if crate::model::valid_id(id) => app.ws.ensure_file_writable(id).await?,
                (Some("projects"), Some(id)) if crate::model::valid_id(id) => {
                    let operation = parts.next();
                    if operation != Some("backup") && (*req.method() != Method::DELETE || operation.is_some()) {
                        app.ws.ensure_project_writable(id).await?;
                    }
                }
                _ => app.ws.writable_root()?,
            }
        }
    }
    if independent || reads {
        return Ok(next.run(req).await);
    }
    // The caller can disconnect after a change to the live document but
    // before the durable append, rollback or broadcast. Finish the transaction
    // independently. Body extraction still rejects a truncated upload.
    let permit = app.pending_writes.clone().read_owned().await;
    tokio::spawn(async move {
        let _permit = permit;
        next.run(req).await
    })
    .await
    .map_err(|error| {
        tracing::error!(%error, "workspace request failed");
        ApiError::internal("The workspace operation was interrupted. Check the project before retrying.")
    })
}
