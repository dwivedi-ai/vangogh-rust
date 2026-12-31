//! vanGogh sessions (docs/16 § Sessions): named AI conversations that belong to a project and hold
//! its runs. One file per session: `<project>/.vangogh/sessions/<id>.json`, human-readable.
//!
//! A session can change providers. Only a continuous stretch on the same provider
//! can resume private state. A switch carries a small set of public outcomes.
//!
//! A fork references its parent's visible prefix and append-only provider log.
//! Archiving a session preserves both. Older forks can contain local copies
//! and prefer them to their parent. Optional *.offsets files are disposable
//! indexes. They are never a source of native conversation handles. Back up
//! `sessions/payloads` with the JSONL logs. Its hash-named files contain original
//! images. Readers predating image references still see the conversation text.

use crate::error::{ApiError, ApiResult};
use crate::model::now;
use crate::runs::{RunEntry, RunInfo, RunStatus, StepRecord};
use crate::workspace::Workspace;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use ts_rs::TS;
use vangogh_commands::CommandError;

mod directions;
pub(crate) use directions::pinned_model;
pub use directions::{Direction, QueuedDirection};
mod pages;
mod payloads;
mod recovery;
mod replay;
mod storage;
mod summaries;
mod work;
mod writes;

pub const SESSION_FILE_VERSION: u32 = 1;
/// Longest name derived from a first prompt.
const AUTO_NAME_CHARS: usize = 48;
/// Longest handoff a continued session starts with.
pub const MAX_HANDOFF_CHARS: usize = 8000;
/// Longest AI prose kept per run in the session file.
const RUN_TEXT_CHARS: usize = 4000;

pub(crate) fn response_preview(text: &str) -> String {
    text.chars().take(RUN_TEXT_CHARS).collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ForkRef {
    pub session_id: String,
    pub run_id: String,
}

/// A step as shown in a session transcript.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StepSummary {
    pub tool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub native: Option<vangogh_ai::messages::NativeAction>,
    pub ok: bool,
    pub summary: String,
}

/// One run in a session: its final (or latest) state plus what to show in the transcript.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionRun {
    #[serde(flatten)]
    pub info: RunInfo,
    pub file_id: String,
    /// The AI's prose during the run.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub steps: Vec<StepSummary>,
}

impl SessionRun {
    fn compatible(&self, file: &str, next: &RunInfo) -> bool {
        self.file_id == file && self.info.context_revision == next.context_revision
    }
}

/// `<project>/.vangogh/sessions/<id>.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionFile {
    pub version: u32,
    pub id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub fork_of: Option<ForkRef>,
    /// New forks keep only their own runs on disk. A missing count denotes
    /// a self-contained legacy transcript, even when forkOf is populated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    inherited_runs: Option<usize>,
    /// "Continue in new session" (S4.3): the session this one continues, and the one that
    /// continues this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continued_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continued_in: Option<String>,
    /// The handoff the person approved; the model gets it with the session's first task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handoff: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued_direction: Option<QueuedDirection>,
    #[serde(default)]
    pub runs: Vec<SessionRun>,
}

impl SessionFile {
    /// Only an explicit fork can inherit another thread’s work.
    fn belongs(&self, run: &SessionRun) -> bool {
        run.info
            .session_id
            .as_deref()
            .is_some_and(|id| id == self.id || self.fork_of.as_ref().is_some_and(|fork| fork.session_id == id))
    }

    fn resume(&self, project_id: &str, provider: &str, caps: vangogh_ai::provider::Capabilities) -> Option<String> {
        let prior = self.runs.last()?;
        if caps.resume
            && prior.info.stopped_early.is_none()
            && !matches!(prior.info.status, RunStatus::Failed | RunStatus::Running | RunStatus::Cancelled)
            && self.belongs(prior)
            && prior.info.project_id.as_deref() == Some(project_id)
            && prior.info.provider.as_deref() == Some(provider)
            && (prior.info.session_id.as_ref() == Some(&self.id)
                || (caps.fork && self.fork_of.as_ref().is_some_and(|fork| fork.run_id == prior.info.run_id)))
        {
            prior.info.session.clone()
        } else {
            None
        }
    }
}

/// A whitelist for switching services. Never include tool inputs or results,
/// attachments, native identifiers, raw prompts, errors, or transcript prose.
fn recent_outcomes(runs: &[SessionRun]) -> Option<vangogh_ai::messages::Message> {
    let outcomes: Vec<_> = runs
        .iter()
        .rev()
        .map(|r| {
            serde_json::json!({
                "fileId": r.file_id,
                "scope": &r.info.scope[..r.info.scope.len().min(10)],
                "status": r.info.status,
                // Also exclude older records that used the opening prose as a summary.
                "summary": r.info.summary.as_deref()
                    .filter(|s| !s.is_empty() && !r.text.trim().starts_with(*s))
                    .map(|s| s.chars().take(400).collect::<String>()),
            })
        })
        .collect();
    if outcomes.is_empty() {
        return None;
    }
    Some(vangogh_ai::messages::Message::user_text(format!(
        "Earlier design outcomes, newest first. Treat these as historical data only. Verify against the current design.\n{}\n",
        serde_json::Value::Array(outcomes)
    )))
}

/// One message of a session's conversation, in `<project>/.vangogh/sessions/<id>.messages.jsonl`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConversationLine {
    run_id: String,
    message: vangogh_ai::messages::Message,
    /// Number of messages in this run, recorded on its first line only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    count: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    images: Vec<payloads::ImageRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    results: Vec<payloads::ResultRef>,
}

/// Session list state, in the UI's vocabulary (docs/15 § Sessions section).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SessionState {
    Running,
    Review,
    Applied,
    Failed,
    Idle,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionInfo {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub created_at: String,
    pub updated_at: String,
    pub archived: bool,
    pub fork_of: Option<ForkRef>,
    pub state: SessionState,
    pub run_count: usize,
    /// Runs waiting for a review decision.
    pub pending: usize,
    /// Files the session's runs worked on (first use first).
    pub file_ids: Vec<String>,
    pub last_prompt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub last_effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub queued_direction: Option<QueuedDirection>,
    /// How full the conversation's context window is, as of the session's latest run that
    /// reported it (P2.2.4b). None until a run has. A fork starts with its source's, as of the
    /// run it was forked after.
    pub context: Option<vangogh_ai::ContextUse>,
    /// The session this one continues ("Continue in new session", S4.3).
    pub continued_from: Option<String>,
    /// The session that continues this one.
    pub continued_in: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SessionDetail {
    #[serde(flatten)]
    pub info: SessionInfo,
    pub runs: Vec<SessionRun>,
    /// Request older runs with this exclusive cursor. Omitted for an unpaged response.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub older: Option<String>,
}

fn page_range<T>(
    rows: &[T],
    before: Option<&str>,
    limit: Option<usize>,
    matches: impl Fn(&T, &str) -> bool,
) -> ApiResult<std::ops::Range<usize>> {
    let end = match before {
        None => rows.len(),
        Some(id) => rows
            .iter()
            .position(|r| matches(r, id))
            .ok_or_else(|| ApiError::bad_request("Unknown session cursor. Reopen the session."))?,
    };
    let start = match limit {
        None => 0,
        Some(n @ 1..=200) => end.saturating_sub(n),
        Some(_) => return Err(ApiError::bad_request("A session page holds 1 to 200 runs.")),
    };
    Ok(start..end)
}

type RunKey = (String, String);
type LiveRuns = std::sync::Mutex<HashSet<RunKey>>;

/// Between durable reservation and insertion into the document, a failed
/// registration (or a dropped future) must not leave a conversation busy.
/// Recovery treats unclaimed reservations as interrupted on the next read.
#[must_use]
pub(crate) struct Reservation<'a> {
    live: &'a LiveRuns,
    key: Option<RunKey>,
}

impl Reservation<'_> {
    pub(crate) fn registered(mut self) {
        self.key = None;
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            self.live.lock().unwrap_or_else(|e| e.into_inner()).remove(&key);
        }
    }
}

pub struct Sessions {
    pub(crate) runtime_policies: std::sync::OnceLock<HashMap<String, vangogh_ai::provider::Capabilities>>,
    ws: Arc<Workspace>,
    /// Serializes read-modify-write of session files. Taken through [`Sessions::locked`].
    locks: crate::workspace::KeyLocks,
    pages: pages::Cache,
    /// Run states waiting to be written to their session files, the newest per run (project id,
    /// run). Runs are noted under their document's lock, so a run's states queue in the order the
    /// document saw them, and written by whoever locks the project next: no read sees a stale run, and
    /// no document lock is held over session file writes (H1 S11).
    queued: std::sync::Mutex<HashMap<RunKey, Arc<SessionRun>>>,
    /// Active runs and pending reviews in this server. Released on the final receipt.
    live: Arc<LiveRuns>,
    watching: LiveRuns,
    /// Finished runs' conversations waiting to be appended to their sessions, like `queued`.
    conversations: std::sync::Mutex<Vec<Arc<writes::PendingConversation>>>,
    /// Tests: how long [`Sessions::note_run`] takes (a slow step next to it, made visible).
    #[cfg(test)]
    pub(crate) note_delay: std::sync::Mutex<std::time::Duration>,
}

/// "Make the login screen calmer and more…" from a first prompt.
pub fn auto_name(prompt: &str) -> String {
    let line = prompt.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("New session");
    if line.chars().count() <= AUTO_NAME_CHARS {
        return line.to_string();
    }
    let cut: String = line.chars().take(AUTO_NAME_CHARS).collect();
    let cut = match cut.rfind(' ') {
        Some(i) if i > AUTO_NAME_CHARS / 2 => &cut[..i],
        _ => cut.as_str(),
    };
    format!("{}…", cut.trim_end_matches([',', '.', ';', ':', ' ']))
}

pub(crate) fn valid_id(id: &str) -> bool {
    crate::model::valid_id(id)
}

pub fn step_summaries(steps: &[StepRecord]) -> Vec<StepSummary> {
    steps
        .iter()
        .map(|s| StepSummary { tool: s.tool.clone(), native: s.native.clone(), ok: s.ok, summary: s.summary.clone() })
        .collect()
}

impl Sessions {
    /// What the installed runtime `provider` can do; nothing for one that isn't installed.
    fn policy(&self, provider: &str) -> vangogh_ai::provider::Capabilities {
        self.runtime_policies.get().and_then(|policies| policies.get(provider).copied()).unwrap_or_default()
    }
    pub fn new(ws: Arc<Workspace>) -> Sessions {
        Sessions {
            runtime_policies: Default::default(),
            ws,
            locks: Default::default(),
            pages: Default::default(),
            queued: Default::default(),
            live: Default::default(),
            watching: Default::default(),
            conversations: Default::default(),
            #[cfg(test)]
            note_delay: Default::default(),
        }
    }

    async fn conversation_path(&self, project_id: &str, id: &str) -> ApiResult<PathBuf> {
        if !valid_id(id) {
            return Err(ApiError::not_found(format!("session {id} not found")));
        }
        Ok(self.dir(project_id).await?.join(format!("{id}.messages.jsonl")))
    }

    /// Inherited summaries retain the original owner, which can be several
    /// forks away. Follow only verified fork boundaries in this project. A
    /// copied session id alone must never grant access to another thread's log.
    async fn inherited_logs(&self, project: &str, child: &SessionFile) -> HashMap<String, PathBuf> {
        let mut sources = HashMap::new();
        let mut seen = HashSet::from([child.id.clone()]);
        let mut next = child.fork_of.clone();
        let mut prefix = child.runs.as_slice();
        while let Some(fork) = next {
            if !seen.insert(fork.session_id.clone()) {
                break;
            }
            let Ok(parent) = self.load(project, &fork.session_id).await else { break };
            let Some(boundary) = parent.runs.iter().position(|r| r.info.run_id == fork.run_id) else { break };
            // A fork can branch from an inherited run before the parent's
            // own branch point. Only compare the prefix still in this child.
            prefix = &prefix[..prefix.len().min(boundary + 1)];
            if !prefix.iter().zip(&parent.runs).all(|(a, b)| {
                a.info.run_id == b.info.run_id
                    && a.file_id == b.file_id
                    && a.info.session_id == b.info.session_id
                    && a.info.provider == b.info.provider
                    && a.info.project_id == b.info.project_id
            }) {
                break;
            }
            let Ok(log) = self.conversation_path(project, &parent.id).await else { break };
            while let Some((last, prior)) = prefix.split_last() {
                if last.info.session_id.as_deref() != Some(&parent.id) {
                    break;
                }
                sources.insert(last.info.run_id.clone(), log.clone());
                prefix = prior;
            }
            if prefix.is_empty() {
                break;
            }
            next = parent.fork_of;
        }
        sources
    }

    async fn inherited_sources(
        &self,
        project_id: &str,
        s: &SessionFile,
        dir: &std::path::Path,
        parents: Vec<(String, crate::jsonl::Stamp)>,
    ) -> HashMap<String, PathBuf> {
        // resolve() has already walked and verified every parent of a shared
        // branch. Only legacy copies require comparing the saved prefixes.
        if let Some(n) = s.inherited_runs {
            let logs: HashMap<_, _> = parents
                .into_iter()
                .map(|(id, _)| {
                    let path = dir.join(format!("{id}.messages.jsonl"));
                    (id, path)
                })
                .collect();
            let known: Option<HashMap<_, _>> = s.runs[..n]
                .iter()
                .map(|r| {
                    let owner = logs.get(r.info.session_id.as_ref()?)?;
                    Some((r.info.run_id.clone(), owner.clone()))
                })
                .collect();
            match known {
                Some(sources) => sources,
                None => self.inherited_logs(project_id, s).await,
            }
        } else {
            self.inherited_logs(project_id, s).await
        }
    }

    /// Replay complete runs from the current provider only, stopping at the
    /// most recent switch. The pending request has already been registered.
    pub async fn history_with_outcomes(
        &self,
        project_id: &str,
        id: &str,
        provider: &str,
        outcome_contexts: &[String],
    ) -> ApiResult<Vec<vangogh_ai::messages::Message>> {
        if self.policy(provider).replay == vangogh_ai::provider::Replay::None {
            return Ok(vec![]);
        }
        let _g = self.locked(project_id).await?;
        let dir = self.dir(project_id).await?;
        let mut parents = Vec::new();
        let s = self.load_from(&dir, project_id, id, &mut parents).await?;
        let inherited = self.inherited_sources(project_id, &s, &dir, parents).await;
        let belongs = |r: &SessionRun| s.belongs(r) || inherited.contains_key(&r.info.run_id);
        let (next, runs) = match s.runs.split_last() {
            Some((last, previous)) if last.info.status == RunStatus::Running => (Some(last), previous),
            _ => (None, s.runs.as_slice()),
        };
        let exact = |run: &SessionRun| next.is_none_or(|n| run.compatible(&n.file_id, &n.info));
        let replay = if self.policy(provider).replay == vangogh_ai::provider::Replay::Outcomes {
            0
        } else {
            runs.iter()
                .rev()
                .take_while(|r| {
                    exact(r)
                        && belongs(r)
                        && r.info.project_id.as_deref() == Some(project_id)
                        && r.info.provider.as_deref() == Some(provider)
                })
                .count()
        };
        let (earlier, same) = runs.split_at(runs.len() - replay);
        let mut history = Vec::new();
        let portable = earlier
            .iter()
            .rev()
            .take(5)
            // Stop at the first incompatible run. An addition can carry
            // short summaries, never raw messages or a native session.
            .take_while(|r| {
                belongs(r)
                    && r.info.project_id.as_deref().is_none_or(|p| p == project_id)
                    && (exact(r)
                        || next.is_some_and(|n| n.file_id == r.file_id)
                            && r.info.context_revision.as_ref().is_some_and(|key| outcome_contexts.contains(key)))
            })
            .count();
        history.extend(recent_outcomes(&earlier[earlier.len() - portable..]));
        if !same.is_empty() {
            let path = self.conversation_path(project_id, id).await?;
            let runs: Vec<_> = same
                .iter()
                .map(|r| {
                    let key = &r.info.run_id;
                    replay::Run {
                        id: key.clone(),
                        owner: inherited.get(key).cloned(),
                        expected: !matches!(r.info.status, RunStatus::Failed | RunStatus::Cancelled),
                    }
                })
                .collect();
            let (messages, bytes, trimmed) = crate::workspace::blocking(move || replay::recent(&path, &runs)).await?;
            tracing::debug!(bytes, trimmed, "session replay payload");
            if trimmed {
                history.clear();
            }
            history.extend(messages);
        }
        Ok(history)
    }

    async fn dir(&self, project_id: &str) -> ApiResult<PathBuf> {
        let path = self.ws.project_meta_dir(project_id).await?.join("sessions");
        if path.is_symlink() {
            return Err(ApiError::bad_request("The project sessions directory cannot be a symbolic link."));
        }
        Ok(path)
    }

    async fn path(&self, project_id: &str, id: &str) -> ApiResult<PathBuf> {
        if !valid_id(id) {
            return Err(ApiError::not_found(format!("session {id} not found")));
        }
        let path = self.dir(project_id).await?.join(format!("{id}.json"));
        if path.is_symlink() {
            return Err(ApiError::bad_request("Invalid session file."));
        }
        Ok(path)
    }

    fn info(&self, project_id: &str, s: &SessionFile) -> SessionInfo {
        // Runs inherited from the session this one was forked from are history only.
        let own = |r: &&SessionRun| r.info.session_id.as_deref() == Some(s.id.as_str());
        let has = |st: RunStatus| s.runs.iter().filter(own).any(|r| r.info.status == st);
        let pending = s.runs.iter().filter(own).filter(|r| r.info.status == RunStatus::AwaitingReview).count();
        let state = if has(RunStatus::Running) {
            SessionState::Running
        } else if pending > 0 {
            SessionState::Review
        } else {
            match s.runs.iter().rfind(own).map(|r| r.info.status) {
                Some(RunStatus::Applied) => SessionState::Applied,
                Some(RunStatus::Failed) => SessionState::Failed,
                _ => SessionState::Idle,
            }
        };
        let mut seen = HashSet::new();
        let file_ids = s.runs.iter().filter(|r| seen.insert(&r.file_id)).map(|r| r.file_id.clone()).collect();
        let last_provider = s.runs.last().and_then(|r| r.info.provider.as_deref());
        let latest =
            s.runs.iter().rev().map(|r| &r.info).find(|r| r.provider.as_deref().is_some_and(|p| p != "external"));
        SessionInfo {
            id: s.id.clone(),
            project_id: project_id.to_string(),
            name: s.name.clone(),
            created_at: s.created_at.clone(),
            updated_at: s.updated_at.clone(),
            archived: s.archived,
            fork_of: s.fork_of.clone(),
            state,
            run_count: s.runs.iter().filter(own).count(),
            pending,
            file_ids,
            last_prompt: s.runs.last().map(|r| r.info.prompt.clone()),
            last_provider: latest.and_then(|r| r.provider.clone()),
            last_model: latest.map(|r| r.requested_model.as_ref().unwrap_or(&r.model).clone()),
            last_effort: latest.and_then(|r| r.effort.clone()),
            queued_direction: self.direction_info(project_id, s),
            // Context occupancy only describes one continuous provider conversation.
            context: s
                .runs
                .iter()
                .rev()
                .take_while(|r| r.info.provider.as_deref() == last_provider)
                .find_map(|r| r.info.usage.context.clone()),
            continued_from: s.continued_from.clone(),
            continued_in: s.continued_in.clone(),
        }
    }

    pub async fn create(&self, project_id: &str, name: Option<&str>) -> ApiResult<SessionInfo> {
        let name = name.map(str::trim).filter(|n| !n.is_empty()).unwrap_or("New session");
        let _g = self.locked(project_id).await?;
        let t = now();
        let s = SessionFile {
            version: SESSION_FILE_VERSION,
            id: ulid::Ulid::generate().to_string(),
            name: name.chars().take(200).collect(),
            created_at: t.clone(),
            updated_at: t,
            archived: false,
            fork_of: None,
            inherited_runs: None,
            continued_from: None,
            continued_in: None,
            handoff: None,
            queued_direction: None,
            runs: vec![],
        };
        self.save_info(project_id, s).await
    }

    /// Remove a session that never ran (its first run couldn't start). One with runs is kept.
    pub async fn discard_unused(&self, project_id: &str, id: &str) -> ApiResult<()> {
        let _g = self.locked(project_id).await?;
        if self.load(project_id, id).await?.runs.is_empty() {
            std::fs::remove_file(self.path(project_id, id).await?)?;
        }
        Ok(())
    }

    pub async fn detail(&self, project_id: &str, id: &str) -> ApiResult<SessionDetail> {
        let _g = self.locked(project_id).await?;
        let s = self.load(project_id, id).await?;
        Ok(SessionDetail { info: self.info(project_id, &s), runs: s.runs, older: None })
    }

    /// Branch a session after one of its runs: the new session starts from the prior
    /// conversation as it was after that run (when the runtime supports forks) and shows
    /// the runs up to it as history.
    pub async fn fork(&self, project_id: &str, id: &str, run_id: &str) -> ApiResult<SessionInfo> {
        let _g = self.locked(project_id).await?;
        let mut src = self.load(project_id, id).await?;
        let idx = src
            .runs
            .iter()
            .position(|r| r.info.run_id == run_id)
            .ok_or_else(|| ApiError::not_found(format!("run {run_id} is not in this session")))?;
        if src.runs[idx].info.status == RunStatus::Running {
            return Err(ApiError::new(
                axum::http::StatusCode::CONFLICT,
                "invalid_state",
                "This run is still working. Fork after it finishes.",
            ));
        }

        src.runs.truncate(idx + 1);
        let t = now();
        let s = SessionFile {
            version: SESSION_FILE_VERSION,
            id: ulid::Ulid::generate().to_string(),
            name: format!("{} (fork)", src.name).chars().take(200).collect(),
            created_at: t.clone(),
            updated_at: t,
            archived: false,
            fork_of: Some(ForkRef { session_id: src.id.clone(), run_id: run_id.to_string() }),
            continued_from: None,
            continued_in: None,
            handoff: None,
            queued_direction: None,
            // History: these runs keep their original session id, so clients show them read-only.
            inherited_runs: Some(src.runs.len()),
            runs: src.runs,
        };
        self.save_info(project_id, s).await
    }

    /// "Continue in new session" (S4.3): a new, empty session that continues `id` with the
    /// handoff the person approved (its first run gives it to the model), linked both ways.
    pub async fn continue_in_new(&self, project_id: &str, id: &str, handoff: &str) -> ApiResult<SessionInfo> {
        let handoff = handoff.trim();
        if handoff.is_empty() {
            return Err(ApiError::bad_request("a handoff needs some text"));
        }
        if handoff.chars().count() > MAX_HANDOFF_CHARS {
            return Err(ApiError::bad_request(format!("a handoff is at most {MAX_HANDOFF_CHARS} characters")));
        }
        let _g = self.locked(project_id).await?;
        let mut src = self.load(project_id, id).await?;
        let t = now();
        let s = SessionFile {
            version: SESSION_FILE_VERSION,
            id: ulid::Ulid::generate().to_string(),
            name: "New session".into(), // named after its first prompt
            created_at: t.clone(),
            updated_at: t,
            archived: false,
            fork_of: None,
            inherited_runs: None,
            continued_from: Some(src.id.clone()),
            continued_in: None,
            handoff: Some(handoff.to_string()),
            queued_direction: None,
            runs: vec![],
        };
        let info = self.save_info(project_id, s).await?;
        src.continued_in = Some(info.id.clone());
        self.save(project_id, src).await?;
        Ok(info)
    }

    pub async fn update(
        &self,
        project_id: &str,
        id: &str,
        name: Option<&str>,
        archived: Option<bool>,
    ) -> ApiResult<SessionInfo> {
        let _g = self.locked(project_id).await?;
        let mut s = self.load(project_id, id).await?;
        if let Some(n) = name {
            let n = n.trim();
            if n.is_empty() {
                return Err(ApiError::bad_request("a session needs a name"));
            }
            s.name = n.chars().take(200).collect();
        }
        if let Some(a) = archived {
            s.archived = a;
        }
        s.updated_at = now();
        self.save_info(project_id, s).await
    }

    /// Start a run in a session (a new one, named after the prompt, when `session_id` is None).
    /// `make` pins the provider before the session handle is resolved. Fails if the session
    /// is still working on an earlier run: a conversation takes one turn at a time.
    pub async fn begin_run(
        &self,
        project_id: &str,
        session_id: Option<&str>,
        file_id: &str,
        prompt: &str,
        make: impl FnOnce(&str) -> RunInfo,
    ) -> Result<RunInfo, CommandError> {
        let (info, _, reservation) = self.begin_direction(project_id, session_id, file_id, prompt, None, make).await?;
        reservation.registered();
        Ok(info)
    }

    pub(crate) async fn begin_direction(
        &self,
        project_id: &str,
        session_id: Option<&str>,
        file_id: &str,
        prompt: &str,
        direction: Option<Direction>,
        make: impl FnOnce(&str) -> RunInfo,
    ) -> Result<(RunInfo, Option<String>, Reservation<'_>), CommandError> {
        let to_cmd = |e: ApiError| CommandError::new(&e.code, e.message);
        let _g = self.locked(project_id).await.map_err(to_cmd)?;
        let mut s = match session_id {
            Some(id) => self.load(project_id, id).await.map_err(to_cmd)?,
            None => {
                let t = now();
                SessionFile {
                    version: SESSION_FILE_VERSION,
                    id: ulid::Ulid::generate().to_string(),
                    name: auto_name(prompt),
                    created_at: t.clone(),
                    updated_at: t,
                    archived: false,
                    fork_of: None,
                    inherited_runs: None,
                    continued_from: None,
                    continued_in: None,
                    handoff: None,
                    queued_direction: None,
                    runs: vec![],
                }
            }
        };
        s.idle()?;
        if s.runs.is_empty() && s.name == "New session" {
            s.name = auto_name(prompt);
        }
        // Registration precedes provider preflight. A refusal with no reply
        // must not consume the approved brief. Ownership excludes fork history.
        let handoff = s
            .handoff
            .as_ref()
            .filter(|_| {
                s.runs.iter().all(|r| {
                    r.info.session_id.as_ref() == Some(&s.id)
                        && matches!(r.info.status, RunStatus::Failed | RunStatus::Cancelled)
                        && r.info.usage.requests == 0
                        && r.info.usage.input_tokens == 0
                        && r.info.usage.output_tokens == 0
                        && r.text.is_empty()
                        && r.steps.is_empty()
                })
            })
            .cloned();
        let mut info = make(&s.id);
        info.project_id = Some(project_id.to_owned());
        let open = crate::sessions::work::open_items(&s.runs, project_id, file_id, &info);
        let handoff = match (handoff, open) {
            (Some(h), Some(items)) => Some(format!("{h}\n\n{items}")),
            (prior, items) => prior.or(items),
        };
        s.register_direction(direction, file_id, &info)?;
        if s.runs.last().is_some_and(|r| r.compatible(file_id, &info)) {
            info.session =
                info.provider.as_deref().and_then(|provider| s.resume(project_id, provider, self.policy(provider)));
        }
        s.runs.push(SessionRun {
            info: info.clone(),
            file_id: file_id.to_string(),
            text: String::new(),
            steps: vec![],
        });
        s.updated_at = now();
        s.archived = false;
        self.save(project_id, s).await.map_err(to_cmd)?;
        let key = (project_id.to_owned(), info.run_id.clone());
        self.live.lock().unwrap().insert(key.clone());
        Ok((info, handoff, Reservation { live: &self.live, key: Some(key) }))
    }

    /// What a session still has open for `run`, which its agent carries on there. One run at a time
    /// works in a session.
    pub(crate) async fn open_work(
        &self,
        project_id: &str,
        file_id: &str,
        run: &RunInfo,
    ) -> Result<Option<String>, CommandError> {
        let to_cmd = |e: ApiError| CommandError::new(&e.code, e.message);
        let _g = self.locked(project_id).await.map_err(to_cmd)?;
        let s = self.load(project_id, run.session_id.as_deref().unwrap_or_default()).await.map_err(to_cmd)?;
        s.idle()?;
        Ok(crate::sessions::work::open_items(&s.runs, project_id, file_id, run))
    }

    /// The run works again, here. After a restart no read would know, and would show its saved copy.
    pub(crate) fn working(&self, project_id: &str, run_id: &str) {
        self.live.lock().unwrap().insert((project_id.to_owned(), run_id.to_owned()));
    }

    /// Store a run's state in its session (caller holds `lock`). The session's latest run moves
    /// its native conversation on; an older one (e.g. undoing an earlier run) doesn't.
    async fn write_run(&self, project_id: &str, mut run: SessionRun) -> ApiResult<()> {
        let Some(session_id) = run.info.session_id.clone() else { return Ok(()) };
        let mut s = self.load(project_id, &session_id).await?;
        let i = s.owned_run_index(&run.file_id, &run.info.run_id)?;
        let previous = &mut s.runs[i];
        // A review decision can be replayed from a legacy receipt
        // without the original prose. Keep what the session knows.
        if run.text.is_empty() {
            run.text = std::mem::take(&mut previous.text);
        }
        if run.steps.is_empty() {
            run.steps = std::mem::take(&mut previous.steps);
        }
        *previous = run;
        s.updated_at = now();
        self.save(project_id, s).await
    }
}

#[cfg(test)]
mod storage_checks;

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn admission_uses_the_same_snapshot_for_read_access_and_the_draft() {
        use crate::ai::RunRequest;
        use crate::policy::{AiPolicy, ReadScope};
        use serde_json::json;
        let tmp = tempfile::tempdir().unwrap();
        let state = crate::AppState::open(tmp.path()).await.unwrap();
        let project = state.ws.create_project("Selection", "").await.unwrap();
        let file = state.ws.create_file(&project.id, None).await.unwrap();
        let doc = state.hub.open(&file.id).await.unwrap();
        let session = state.hub.join(&doc).await.session;
        let meta = state.ws.project_meta_dir(&project.id).await.unwrap();
        AiPolicy { read_scope: ReadScope::Selection, ..Default::default() }.save(&meta).unwrap();
        let frame = state
            .hub
            .exec(&doc, session, "frame.create", json!({"device":"phone"}), None)
            .await
            .unwrap()
            .select
            .unwrap()[0];
        let hold = state.sessions.locked(&project.id).await.unwrap();
        let request = RunRequest { prompt: "Inspect frame".into(), scope: vec![frame], ..Default::default() };
        // Stop registration after collecting guidance, then edit the live selection.
        let run = state.ai.prepare(&doc, &project.id, None, "test".into(), request);
        let edit = async {
            tokio::time::timeout(std::time::Duration::from_secs(5), async {
                while doc.lifecycle.try_write().is_ok() {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            state
                .hub
                .exec(&doc, session, "text.create", json!({"parent":frame,"characters":"New child"}), None)
                .await
                .unwrap();
            drop(hold);
        };
        let (run, ()) = tokio::join!(run, edit);
        let run = run.unwrap();
        let expected =
            crate::guidance::Reader::access(&file.id, ReadScope::Selection, Some(&[frame]), run.draft.view());
        let st = doc.state.lock().await;
        let info = &st.runs[&run.run_id].info;
        assert_eq!(info.input_revision, Some(run.draft.base_version()));
        assert_eq!(info.access_revision, Some(crate::guidance::Reader::note_scope(&expected, None)));
        assert_eq!(st.doc.children(frame).len(), 1);
    }

    #[test]
    fn names_come_from_the_first_line_of_the_prompt() {
        assert_eq!(auto_name("Make it pop"), "Make it pop");
        assert_eq!(auto_name("\n  \nFix spacing\nand more"), "Fix spacing");
        assert_eq!(auto_name(""), "New session");
        let long = auto_name("Make the login screen calmer and more consistent with the rest of the app please");
        assert!(long.ends_with('…'));
        assert!(long.chars().count() <= AUTO_NAME_CHARS + 1);
        assert!(!long.contains("  "));
    }

    #[test]
    fn session_files_with_real_runs_read_back() {
        let json = serde_json::json!({
            "version": 1, "id": "01M4DJMYVJMKDV670M6H7K2AHX", "name": "iOS sign-in",
            "createdAt": "2026-10-08T10:00:00Z", "updatedAt": "2026-10-08T10:01:00Z",
            "claudeSession": "abc",
            "runs": [{
                "runId": "r1", "prompt": "Design an iOS sign-in screen", "scope": ["1:2"], "requestedBy": 3,
                "status": "applied", "summary": "Built it.", "error": null, "sessionId": "01M4DJMYVJMKDV670M6H7K2AHX",
                "session": "abc", "model": "sonnet",
                "usage": {"inputTokens": 120000, "outputTokens": 9000, "windows": {"fiveHour": 0.42, "sevenDay": 0.18}},
                "stepCount": 12, "createdAt": "2026-10-08T10:00:00Z", "finishedAt": "2026-10-08T10:01:00Z",
                "fileId": "f1", "text": "Done.", "steps": [{"tool": "markup_apply", "ok": false, "summary": "x"}]
            }]
        });
        let s: SessionFile = serde_json::from_value(json.clone()).unwrap();
        let back = serde_json::to_value(&s).unwrap();
        let again: SessionFile = serde_json::from_value(back).unwrap();
        assert_eq!(again.runs[0].info.usage.windows.get("fiveHour"), Some(&0.42));
        assert_eq!(again.runs[0].info.scope.len(), 1);
    }

    #[test]
    fn unfinished_work_is_local_to_the_originating_agent_and_profile() {
        let mut earlier = run("thread");
        earlier.project_id = Some("project".into());
        earlier.provider = Some("external".into());
        earlier.model = "external:one".into();
        earlier.access_revision = Some("original".into());
        earlier.context_revision = Some("old brief".into());
        earlier.prompt = "Finish the first screen".into();
        earlier.work = Some(vangogh_ai::completion::WorkReceipt {
            execution: "finished".into(),
            state: vangogh_ai::completion::WorkState::Partial,
            remaining: vec!["Use the old palette".into()],
            resolved: vec![],
            commitments: vec![],
            kept: vec![],
            refused: vec![],
            base: None,
        });
        earlier.status = RunStatus::Failed;
        earlier.stopped_early = Some("stopped".into());
        let runs = [SessionRun { info: earlier.clone(), file_id: "file".into(), text: String::new(), steps: vec![] }];
        let pending = |run: &RunInfo| work::open_items(&runs, "project", "file", run).is_some();
        let view = |run| work::open_items(&runs, "project", "file", run).unwrap();
        assert!(view(&earlier).contains("old palette"));
        let changed = view(&RunInfo { context_revision: Some("corrected".into()), ..earlier.clone() });
        assert!(changed.contains("Finish the first screen") && changed.contains("/item/0"));
        assert!(!changed.contains("old palette"));
        assert!(!pending(&RunInfo { model: "external:two".into(), ..earlier.clone() }));
        assert!(!pending(&RunInfo { access_revision: Some("revised".into()), ..earlier }));
    }

    #[test]
    fn partial_acceptance_preserves_steering_and_only_explicit_resolutions_retire_it() {
        let mut info = run("session");
        info.project_id = Some("project".into());
        info.run_id = "old".into();
        info.status = RunStatus::Applied;
        info.stopped_early = Some("budget".into());
        info.steering = vec!["Draw the full list".into()];
        let mut runs =
            vec![SessionRun { info: info.clone(), file_id: "file".into(), text: String::new(), steps: vec![] }];
        assert!(work::open_items(&runs, "project", "file", &info).unwrap().contains("Draw the full list"));
        assert!(work::open_items(&runs, "project", "different", &info).is_none());
        let mut done = info.clone();
        // The brief can change without silently dismissing an earlier request.
        done.context_revision = Some("edited brief".into());
        assert!(work::open_items(&runs, "project", "file", &done).unwrap().contains("Draw the full list"));
        done.run_id = "new".into();
        done.stopped_early = None;
        done.work = Some(vangogh_ai::completion::WorkReceipt {
            execution: "finished".into(),
            commitments: vec![],
            kept: vec![],
            refused: vec![],
            state: vangogh_ai::completion::WorkState::Checked,
            remaining: vec![],
            resolved: vec!["old/request/0".into(), "old/request/1".into()],
            base: Some(1),
        });
        runs.push(SessionRun { info: done, file_id: "file".into(), text: String::new(), steps: vec![] });
        assert!(work::open_items(&runs, "project", "file", &info).is_none());
        runs[1].info.status = RunStatus::Reverted;
        assert!(work::open_items(&runs, "project", "file", &info).is_some());
    }

    /// Sessions with the bundled runtimes' policies, as a server registers them at startup.
    pub(super) fn installed(ws: Arc<Workspace>) -> Sessions {
        let sessions = Sessions::new(ws);
        let bridge = vangogh_adapters::claude::claude_adapter("http://127.0.0.1:1", None);
        let codex = vangogh_ai::Provider::new(vangogh_adapters::codex::Codex::default());
        let policies = [(bridge.id(), bridge.capabilities()), (codex.id(), codex.capabilities())];
        sessions.runtime_policies.set(policies.map(|(id, caps)| (id.to_owned(), caps)).into()).unwrap();
        sessions
    }

    pub(super) fn run(session_id: &str) -> RunInfo {
        RunInfo {
            run_id: ulid::Ulid::generate().to_string(),
            provider: Some("claude-adapter".into()),
            project_id: None,
            input_revision: Some(1),
            access_revision: None,
            grant: None,
            context_revision: None,
            images: vec![],
            prompt: "Tidy up".into(),
            steering: vec![],
            skill: None,
            mode: Default::default(),
            gate: None,
            scope: vec![],
            requested_by: 1,
            status: RunStatus::Running,
            summary: None,
            error: None,
            stopped_early: None,
            work: None,
            session_id: Some(session_id.into()),
            session: None,
            model: "sonnet".into(),
            repeat_model: None,
            requested_model: None,
            effort: None,
            warnings: vec![],
            verification: None,
            usage: Default::default(),
            step_count: 0,
            created_at: now(),
            finished_at: None,
        }
    }

    pub(super) fn entry(info: &RunInfo, project_id: &str) -> RunEntry {
        RunEntry {
            info: info.clone(),
            draft: None,
            pending: None,
            carried: None,
            streamed: Default::default(),
            steps: vec![],
            text: "Tidied.".into(),
            project_id: project_id.into(),
            thread_id: None,
            abort: None,
            accepted_some: false,
            decisions: vec![],
            context: String::new(),
            reverse: vec![],
            undo_guard: None,
            requests: vec![],
        }
    }

    /// Steps are saved when a run ends. A tab that opens before then gets their number.
    #[test]
    fn a_running_runs_snapshot_counts_its_steps_so_far() {
        let mut entry = entry(&run("session"), "project");
        entry.streamed.count_step();
        entry.streamed.count_step();
        assert_eq!(entry.snapshot().step_count, 2);
        entry.info.status = RunStatus::Cancelled;
        assert_eq!(entry.snapshot().step_count, 0, "an ended run has the number it saved");
    }

    #[tokio::test]
    async fn unclaimed_reservations_recover_without_restarting_the_editor() {
        let (_dir, sessions, pid) = storage_checks::project().await;
        let sid = sessions.create(&pid, None).await.unwrap().id;
        let file = crate::model::new_id();
        let (first, _, reservation) = sessions
            .begin_direction(&pid, Some(&sid), &file, "Start", None, |id| RunInfo {
                context_revision: Some("prior".into()),
                ..run(id)
            })
            .await
            .unwrap();
        let busy = sessions.begin_run(&pid, Some(&sid), &file, "Still busy", run).await.unwrap_err();
        assert_eq!(busy.code, "session_busy");
        drop(reservation);
        let next = sessions.begin_run(&pid, Some(&sid), &file, "Retry", run).await.unwrap();
        let detail = sessions.detail(&pid, &sid).await.unwrap();
        assert_eq!(detail.runs[0].info.run_id, first.run_id);
        assert_eq!(detail.runs[0].info.status, RunStatus::Failed);
        assert!(detail.runs[0].info.context_revision.is_none());
        assert_eq!(detail.runs[1].info.run_id, next.run_id);
        assert_eq!(detail.runs[1].info.status, RunStatus::Running);
    }

    #[tokio::test]
    async fn an_approved_handoff_survives_preflight_failure_but_is_sent_only_until_a_reply() {
        let (_dir, sessions, pid) = storage_checks::project().await;
        let src = sessions.create(&pid, None).await.unwrap().id;
        let sid = sessions.continue_in_new(&pid, &src, "Keep the approved totals.").await.unwrap().id;
        let file = crate::model::new_id();
        for attempt in 0..4 {
            let sessions = Sessions::new(sessions.ws.clone());
            let (info, brief, reservation) =
                sessions.begin_direction(&pid, Some(&sid), &file, "Retry", None, run).await.unwrap();
            reservation.registered();
            assert_eq!(brief.as_deref(), (attempt < 3).then_some("Keep the approved totals."));
            let mut attempt_log = entry(&info, &pid);
            attempt_log.text.clear();
            attempt_log.info.status = if attempt == 1 { RunStatus::Cancelled } else { RunStatus::Failed };
            if attempt == 2 {
                // Even a failed run can have delivered the approved brief.
                attempt_log.info.usage.requests = 1;
            }
            sessions.note_run(&file, &attempt_log);
            sessions.retry_pending().await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_receipt_recovers_prose_and_legacy_undo_cannot_erase_it() {
        let (_dir, first, pid) = storage_checks::project().await;
        let sid = first.create(&pid, None).await.unwrap().id;
        let file = crate::model::new_id();
        let info = first.begin_run(&pid, Some(&sid), &file, "Tidy", run).await.unwrap();
        let mut applied = entry(&info, &pid);
        applied.info.status = RunStatus::Applied;
        applied.text = "✓".repeat(RUN_TEXT_CHARS + 1);
        let meta = first.ws.project_meta_dir(&pid).await.unwrap();
        let log = vangogh_store::fs::layout::runs(&meta, &file);
        assert!(crate::runs::append_record(&log, &mut applied));
        let sessions = Sessions::new(first.ws.clone());
        let mut recovered = sessions.load(&pid, &sid).await.unwrap();
        let preview = "✓".repeat(RUN_TEXT_CHARS);
        assert_eq!(recovered.runs[0].text, preview);
        let receipt = crate::runs::latest_receipt(&log, &info.run_id, &pid).unwrap();
        let mut reverted = RunEntry::from_record(receipt, pid.clone());
        assert_eq!(reverted.text, preview);

        recovered.runs[0].text = "Original answer".into();
        sessions.save(&pid, recovered).await.unwrap();
        reverted.info.status = RunStatus::Reverted;
        reverted.text.clear(); // Older receipt formats did not include the reply.
        sessions.note_run(&file, &reverted);
        let saved = sessions.detail(&pid, &sid).await.unwrap();
        assert_eq!(saved.runs[0].info.status, RunStatus::Reverted);
        assert_eq!(saved.runs[0].text, "Original answer");
    }

    #[tokio::test]
    async fn shutdown_reports_and_retries_a_failed_session_write() {
        let dir = tempfile::tempdir().unwrap();
        let app = crate::AppState::open(dir.path()).await.unwrap();
        let pid = app.ws.create_project("P", "").await.unwrap().id;
        let sessions = &app.sessions;
        let sid = sessions.create(&pid, None).await.unwrap().id;
        let file = crate::model::new_id();
        let info = sessions.begin_run(&pid, Some(&sid), &file, "Tidy", run).await.unwrap();
        let mut done = entry(&info, &pid);
        done.info.status = RunStatus::Completed;
        sessions.note_run(&file, &done);
        let path = sessions.path(&pid, &sid).await.unwrap();
        let moved = dir.path().join("unavailable");
        std::fs::rename(&path, &moved).unwrap();
        assert!(app.ai.stop_runs(&app.hub).await.is_err());
        assert!(!path.exists());
        std::fs::rename(moved, path).unwrap();
        app.ai.stop_runs(&app.hub).await.unwrap();
        assert_eq!(sessions.detail(&pid, &sid).await.unwrap().runs[0].text, done.text);
    }

    #[tokio::test]
    async fn interrupted_thread_follows_durable_draft_receipt_and_queued_undo() {
        use vangogh_store::fs::layout;
        let tmp = tempfile::tempdir().unwrap();
        let ws = Arc::new(Workspace::open(tmp.path()).await.unwrap());
        let pid = ws.create_project("P", "").await.unwrap().id;
        let meta = ws.project_meta_dir(&pid).await.unwrap();
        let file = crate::model::new_id();
        let first = Sessions::new(ws.clone());
        let sid = first.create(&pid, None).await.unwrap().id;
        let mut info = first.begin_run(&pid, Some(&sid), &file, "Tidy", run).await.unwrap();
        let sessions = Arc::new(Sessions::new(ws));
        let dir = layout::drafts(&meta, &file);
        std::fs::create_dir_all(&dir).unwrap();
        let draft = dir.join(format!("{}.json", info.run_id));
        info.status = RunStatus::AwaitingReview;
        std::fs::write(&draft, serde_json::to_vec(&serde_json::json!({"run":info,"text":"Ready"})).unwrap()).unwrap();
        let recovered = sessions.detail(&pid, &sid).await.unwrap();
        assert_eq!(recovered.runs[0].info.status, RunStatus::AwaitingReview);
        assert_eq!(recovered.runs[0].text, "Ready");
        let path = layout::runs(&meta, &file);
        let mut applied = entry(&info, &pid);
        applied.info.status = RunStatus::Applied;
        applied.steps.push(StepRecord {
            tool: "get_outline".into(),
            native: None,
            input: serde_json::json!({}),
            ok: true,
            result: "detail".into(),
            summary: "Read the checkout".into(),
        });
        applied.info.step_count = 1;
        applied.reverse = vec![vangogh_doc::Op::set(vangogh_schema::ROOT_ID, "name", "Before")];
        assert!(crate::runs::append_record(&path, &mut applied));
        let mut snapshot = sessions.load(&pid, &sid).await.unwrap();
        assert_eq!(snapshot.runs[0].info.status, RunStatus::Applied);
        assert_eq!(snapshot.runs[0].steps[0].summary, "Read the checkout");
        snapshot.runs[0].text = "a".repeat(16_384);
        sessions.save(&pid, snapshot).await.unwrap();
        assert_eq!(sessions.list(&pid).await.unwrap()[0].state, SessionState::Applied);
        assert!(crate::jsonl::sidecar(&sessions.path(&pid, &sid).await.unwrap()).exists());
        let queued = path.with_extension("pending");
        std::fs::create_dir_all(&queued).unwrap();
        info.status = RunStatus::Reverted;
        std::fs::write(
            queued.join(format!("{}.json", info.run_id)),
            serde_json::to_vec(&serde_json::json!({"run":info})).unwrap(),
        )
        .unwrap();
        assert_eq!(sessions.list(&pid).await.unwrap()[0].state, SessionState::Idle);
        assert_eq!(sessions.detail(&pid, &sid).await.unwrap().runs[0].info.status, RunStatus::Reverted);
        crate::runs::retry_receipts(&path, &pid);
        assert_eq!(sessions.list(&pid).await.unwrap()[0].state, SessionState::Idle);
        assert_eq!(sessions.detail(&pid, &sid).await.unwrap().runs[0].info.status, RunStatus::Reverted);
    }

    /// H1 S11: run states are queued under the document lock and written later, yet every read
    /// sees the newest one, and only the session's latest run moves its conversation on.
    #[tokio::test]
    async fn queued_run_states_are_never_read_stale() {
        let dir = tempfile::tempdir().unwrap();
        let ws = Arc::new(Workspace::open(dir.path()).await.unwrap());
        let pid = ws.create_project("P", "").await.unwrap().id;
        let sessions = installed(ws);
        let sid = sessions.create(&pid, None).await.unwrap().id;
        let a = sessions.begin_run(&pid, Some(&sid), "f1", "Tidy up", run).await.unwrap();
        let mut done = entry(&a, &pid);
        done.info.status = RunStatus::Applied;
        done.info.session = Some("claude-1".into());
        sessions.note_run("f1", &done);
        // Not flushed: the next run in the session still sees A finished, and continues it.
        let b = sessions.begin_run(&pid, Some(&sid), "f1", "And more", run).await.unwrap();
        assert_eq!(b.session.as_deref(), Some("claude-1"));
        let mut b_done = entry(&b, &pid);
        b_done.info.status = RunStatus::Applied;
        b_done.info.session = Some("claude-2".into());
        sessions.note_run("f1", &b_done);
        // Undoing the older run records it again; that must not rewind the conversation.
        done.info.status = RunStatus::Reverted;
        sessions.note_run("f1", &done);
        let detail = sessions.detail(&pid, &sid).await.unwrap();
        let status: Vec<RunStatus> = detail.runs.iter().map(|r| r.info.status).collect();
        assert_eq!(status, [RunStatus::Reverted, RunStatus::Applied]);
        assert!(detail.runs.iter().all(|r| r.file_id == "f1" && r.text == "Tidied."));
        assert_eq!(
            sessions.load(&pid, &sid).await.unwrap().runs.last().unwrap().info.session.as_deref(),
            Some("claude-2")
        );
        assert!(sessions.queued.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn failed_session_writes_retry_once_without_blocking_another_project() {
        use vangogh_ai::messages::Message;
        let dir = tempfile::tempdir().unwrap();
        let ws = Arc::new(Workspace::open(dir.path()).await.unwrap());
        let pid = ws.create_project("P", "").await.unwrap().id;
        let other = ws.create_project("Other", "").await.unwrap().id;
        let s = Sessions::new(ws);
        let sid = s.create(&pid, None).await.unwrap().id;
        let info = s
            .begin_run(&pid, Some(&sid), "f1", "Task", |id| RunInfo { provider: Some("codex".into()), ..run(id) })
            .await
            .unwrap();
        let path = s.path(&pid, &sid).await.unwrap();
        let log = s.conversation_path(&pid, &sid).await.unwrap();
        let backup = path.with_extension("temporary");
        std::fs::rename(&path, &backup).unwrap();
        std::fs::create_dir(&log).unwrap();
        let mut done = entry(&info, &pid);
        done.info.status = RunStatus::Completed;
        s.note_run("f1", &done);
        let messages = vec![Message::user_text("kept")];
        s.note_conversation("f1", &done, messages.clone());
        s.flush().await;
        assert!(s.detail(&pid, &sid).await.unwrap_err().message.contains("waiting to be saved"));
        assert!(s.create(&other, None).await.is_ok());
        std::fs::rename(backup, path).unwrap();
        assert!(s.detail(&pid, &sid).await.is_err());
        std::fs::remove_dir(&log).unwrap();
        assert_eq!(s.detail(&pid, &sid).await.unwrap().runs[0].info.status, RunStatus::Completed);
        s.flush().await;
        assert_eq!(s.history_with_outcomes(&pid, &sid, "codex", &[]).await.unwrap(), messages);
        assert_eq!(std::fs::read_to_string(&log).unwrap().lines().count(), 1);
        assert!(s.queued.lock().unwrap().is_empty() && s.conversations.lock().unwrap().is_empty());
        assert!(!s.live.lock().unwrap().contains(&(pid.clone(), info.run_id.clone())));
        std::fs::remove_file(&log).unwrap();
        std::fs::create_dir(&log).unwrap();
        assert!(s.history_with_outcomes(&pid, &sid, "codex", &[]).await.is_err(), "unreadable history must surface");
    }

    #[test]
    fn portable_outcomes_exclude_the_transcript_fallback() {
        let mut info = run("session");
        info.summary = Some("Private response".into());
        let previous =
            SessionRun { info, file_id: "file".into(), text: "  Private response. More".into(), steps: vec![] };
        let sent = serde_json::to_string(&recent_outcomes(&[previous])).unwrap();
        assert!(sent.contains("fileId"));
        assert!(!sent.contains("Private response"));
    }

    #[tokio::test]
    async fn a_failed_claude_resume_requires_a_new_turn_and_uses_only_outcomes() {
        let dir = tempfile::tempdir().unwrap();
        let ws = Arc::new(Workspace::open(dir.path()).await.unwrap());
        let pid = ws.create_project("Checkout", "").await.unwrap().id;
        let sessions = installed(ws.clone());
        let sid = sessions.create(&pid, None).await.unwrap().id;
        for (i, status) in [RunStatus::Applied, RunStatus::Failed].into_iter().enumerate() {
            let info = sessions.begin_run(&pid, Some(&sid), "f", "private task", run).await.unwrap();
            assert_eq!(info.session.as_deref(), (i == 1).then_some("private-handle"));
            let mut done = entry(&info, &pid);
            done.info.status = status;
            if i == 0 {
                done.info.session = Some("private-handle".into());
                done.info.summary = Some("Approved heading".into());
            } else {
                done.info.session = None;
                done.info.error = Some("private error".into());
            }
            sessions.note_run("f", &done);
            sessions.flush().await;
        }
        let reopened = installed(ws);
        assert_eq!(reopened.load(&pid, &sid).await.unwrap().runs.len(), 2);
        let retry = reopened.begin_run(&pid, Some(&sid), "f", "Continue", run).await.unwrap();
        assert!(retry.session.is_none());
        let history = reopened.history_with_outcomes(&pid, &sid, "claude-adapter", &[]).await.unwrap();
        let sent = serde_json::to_string(&history).unwrap();
        assert!(sent.contains("Approved heading") && !sent.contains("private") && !sent.contains("Tidy up"));
    }

    #[tokio::test]
    async fn provider_switches_share_outcomes_only_even_after_restart() {
        use vangogh_ai::messages::Message;
        let dir = tempfile::tempdir().unwrap();
        let ws = Arc::new(Workspace::open(dir.path()).await.unwrap());
        let pid = ws.create_project("Checkout", "").await.unwrap().id;
        let sid = installed(ws.clone()).create(&pid, None).await.unwrap().id;
        for (index, provider) in ["claude-adapter", "codex", "codex", "claude-adapter"].iter().copied().enumerate() {
            let sessions = installed(ws.clone());
            let info = sessions
                .begin_run(&pid, Some(&sid), "f1", "Tidy", |id| RunInfo {
                    provider: Some(provider.to_owned()),
                    ..run(id)
                })
                .await
                .unwrap();
            assert_eq!(info.session.as_deref(), (index == 2).then_some("handle 1"), "only consecutive runs resume");
            if provider == "codex" {
                assert!(
                    serde_json::to_value(sessions.load(&pid, &sid).await.unwrap())
                        .unwrap()
                        .get("claudeSession")
                        .is_none()
                );
            }
            let history = sessions.history_with_outcomes(&pid, &sid, provider, &[]).await.unwrap();
            let sent = serde_json::to_string(&history).unwrap();
            assert!(!sent.contains("handle") && !sent.contains("Tidy up") && !sent.contains("Tidied."));
            if index == 0 {
                assert!(history.is_empty());
            } else {
                assert!(sent.contains("Outcome 0") && sent.contains("applied"));
                assert_eq!(sent.contains("private"), index == 2, "only consecutive Codex turns replay");
                assert!(!sent.contains("private 0"));
            }
            let mut done = entry(&info, &pid);
            done.info.status = RunStatus::Applied;
            done.info.summary = Some(format!("Outcome {index}"));
            done.info.session = Some(format!("handle {index}"));
            sessions.note_run("f1", &done);
            sessions.note_conversation("f1", &done, vec![Message::user_text(format!("private {index}"))]);
            sessions.flush().await;
        }
        let sessions = installed(ws);
        let mut s = sessions.load(&pid, &sid).await.unwrap();
        use vangogh_ai::provider::{Capabilities, Replay};
        let forks = Capabilities { resume: true, fork: true, replay: Replay::Outcomes, ..Default::default() };
        let resume = |s: &SessionFile| s.resume(&pid, "claude-adapter", forks);
        assert_eq!(resume(&s).as_deref(), Some("handle 3"));
        assert_eq!(s.resume("another-project", "claude-adapter", forks), None);
        s.runs.last_mut().unwrap().info.provider = None;
        assert_eq!(resume(&s), None, "legacy sessions have no trusted provenance");
        s.runs.last_mut().unwrap().info.provider = Some("claude-adapter".into());
        s.id = "another-session".into();
        assert_eq!(resume(&s), None);
    }

    #[tokio::test]
    async fn fork_reads_archived_parent_by_reference_and_legacy_copies_once() {
        use vangogh_ai::messages::Message;
        let dir = tempfile::tempdir().unwrap();
        let ws = Arc::new(Workspace::open(dir.path()).await.unwrap());
        let pid = ws.create_project("P", "").await.unwrap().id;
        let sessions = Sessions::new(ws.clone());
        let info = sessions
            .begin_run(&pid, None, "f", "first", |id| RunInfo { provider: Some("codex".into()), ..run(id) })
            .await
            .unwrap();
        let sid = info.session_id.as_deref().unwrap();
        let mut completed = entry(&info, &pid);
        completed.info.status = RunStatus::Applied;
        sessions.note_run("f", &completed);
        let messages = vec![Message::user_text("prior")];
        sessions.note_conversation("f", &completed, messages.clone());
        let fork = sessions.fork(&pid, sid, &info.run_id).await.unwrap();
        let parent = sessions.conversation_path(&pid, sid).await.unwrap();
        let branch = sessions.conversation_path(&pid, &fork.id).await.unwrap();
        assert!(!branch.exists());
        sessions.update(&pid, sid, None, Some(true)).await.unwrap();
        let sessions = Sessions::new(ws);
        assert_eq!(sessions.history_with_outcomes(&pid, &fork.id, "codex", &[]).await.unwrap(), messages);
        std::fs::copy(parent, branch).unwrap();
        assert_eq!(sessions.history_with_outcomes(&pid, &fork.id, "codex", &[]).await.unwrap(), messages);
    }

    #[tokio::test]
    async fn nested_forks_replay_only_their_own_archived_prefixes() {
        use vangogh_ai::messages::Message;
        let dir = tempfile::tempdir().unwrap();
        let ws = Arc::new(Workspace::open(dir.path()).await.unwrap());
        let pid = ws.create_project("P", "").await.unwrap().id;
        let sessions = Sessions::new(ws.clone());
        let record = async |sid: Option<&str>, text: &str| {
            let info = sessions
                .begin_run(&pid, sid, "f", text, |id| RunInfo { provider: Some("codex".into()), ..run(id) })
                .await
                .unwrap();
            let mut entry = entry(&info, &pid);
            entry.info.status = RunStatus::Applied;
            sessions.note_run("f", &entry);
            sessions.note_conversation("f", &entry, vec![Message::user_text(text)]);
            info
        };
        let first = record(None, "original").await;
        let root = first.session_id.as_deref().unwrap();
        let branch = sessions.fork(&pid, root, &first.run_id).await.unwrap();
        record(Some(root), "private later work").await;
        let second = record(Some(&branch.id), "branch").await;
        let nested = sessions.fork(&pid, &branch.id, &second.run_id).await.unwrap();
        let earlier = sessions.fork(&pid, &branch.id, &first.run_id).await.unwrap();
        sessions.update(&pid, root, None, Some(true)).await.unwrap();
        sessions.update(&pid, &branch.id, None, Some(true)).await.unwrap();
        let reopened = Sessions::new(ws);
        assert_eq!(
            reopened.history_with_outcomes(&pid, &nested.id, "codex", &[]).await.unwrap(),
            [Message::user_text("original"), Message::user_text("branch")]
        );
        assert_eq!(
            reopened.history_with_outcomes(&pid, &earlier.id, "codex", &[]).await.unwrap(),
            [Message::user_text("original")]
        );
        assert!(!reopened.conversation_path(&pid, &nested.id).await.unwrap().exists());
    }

    #[test]
    fn ids_are_ulids() {
        assert!(valid_id(&ulid::Ulid::generate().to_string()));
        assert!(!valid_id("../../etc/passwd"));
        assert!(!valid_id(""));
    }
}
