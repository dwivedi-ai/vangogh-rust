//! Workspace-wide AI and review status for the Home page (docs/15 § 1): sessions that are
//! working or waiting for review, and per-file badges (suggestions to review, AI runs working,
//! open comments).

use crate::AppState;
use crate::sessions::{SessionInfo, SessionState};
use serde::Serialize;
use std::collections::BTreeMap;
use ts_rs::TS;

#[derive(Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ActiveSession {
    #[serde(flatten)]
    pub session: SessionInfo,
    pub project_name: String,
}

#[derive(Debug, Default, Serialize, PartialEq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileStatus {
    /// AI suggestions waiting for a review decision.
    pub pending_suggestions: usize,
    /// AI runs working on the file right now.
    pub running_runs: usize,
    /// Unresolved comment threads.
    pub open_comments: usize,
}

/// Most recently active sessions that are running or need review, across all projects.
pub async fn active_sessions(app: &AppState, limit: usize) -> Vec<ActiveSession> {
    let mut out = vec![];
    for p in app.ws.list_projects().await {
        let Ok(list) = app.sessions.list(&p.id).await else { continue };
        out.extend(
            list.into_iter()
                .filter(|s| !s.archived && matches!(s.state, SessionState::Running | SessionState::Review))
                .map(|s| ActiveSession { session: s, project_name: p.name.clone() }),
        );
    }
    out.sort_by(|a, b| b.session.updated_at.cmp(&a.session.updated_at));
    out.truncate(limit);
    out
}

/// Every session in the workspace (All sessions), most recently updated first.
pub async fn all_sessions(app: &AppState) -> Vec<ActiveSession> {
    let mut out = vec![];
    for p in app.ws.list_projects().await {
        let Ok(list) = app.sessions.list(&p.id).await else { continue };
        out.extend(
            list.into_iter()
                .filter(|s| !s.archived)
                .map(|s| ActiveSession { session: s, project_name: p.name.clone() }),
        );
    }
    out.sort_by(|a, b| b.session.updated_at.cmp(&a.session.updated_at));
    out
}

/// Badges for every file that has something to show.
pub async fn file_status(app: &AppState) -> BTreeMap<String, FileStatus> {
    let running = app.hub.running_runs().await;
    let mut out = BTreeMap::new();
    for (_, _, file_id) in app.ws.file_index().await {
        let mut s = FileStatus { running_runs: running.get(&file_id).copied().unwrap_or(0), ..Default::default() };
        if let Ok(dir) = app.ws.drafts_dir(&file_id).await {
            s.pending_suggestions = std::fs::read_dir(dir)
                .map(|d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).count())
                .unwrap_or(0);
        }
        if let Ok(threads) = app.comments.list(&file_id).await {
            s.open_comments = threads.iter().filter(|t| !t.resolved).count();
        }
        if s != FileStatus::default() {
            out.insert(file_id, s);
        }
    }
    out
}

/// Home → Recent screens: up to 12 screens from the most recently opened files (3 per file).
pub(crate) async fn recent_screens(app: &AppState) -> Vec<crate::model::RecentScreen> {
    let mut out = vec![];
    // Screen counts in the metadata can lag edits made outside vanGogh, so look at the documents.
    for f in app.ws.recent_files().await.into_iter().take(8) {
        let id = f.id.clone();
        let Ok(screens) = app.hub.inspect_document(&id, move |doc| first_screens(doc, &f)).await else { continue };
        out.extend(screens);
        if out.len() >= 12 {
            break;
        }
    }
    out.truncate(12);
    out
}

/// A file's first three visible screens, read in place: a large document is never copied for them.
fn first_screens(doc: &vangogh_doc::Doc, file: &crate::model::FileMeta) -> Vec<crate::model::RecentScreen> {
    doc.pages()
        .into_iter()
        .flat_map(|p| doc.children(p).iter().copied())
        .filter(|id| doc.is_screen(*id))
        .filter_map(|id| doc.get(id).filter(|n| n.visible).map(|n| (id, n)))
        .take(3)
        .map(|(id, n)| crate::model::RecentScreen {
            id: id.to_string(),
            file_id: file.id.clone(),
            file_name: file.name.clone(),
            project_name: file.project_name.clone(),
            name: n.name.clone(),
            // Like the screen headers: the stored device until the width no longer fits it.
            device: serde_json::to_value(vangogh_schema::display_device(n.screen.as_ref(), n.size.w))
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_else(|| "custom".into()),
            w: n.size.w,
            h: n.size.h,
        })
        .collect()
}
