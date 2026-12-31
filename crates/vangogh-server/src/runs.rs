//! AI run records (docs/16 § The Run). Wire shape: docs/api/local-server-api.md § AI.

use serde::{Deserialize, Serialize};
pub(crate) mod index;
pub(crate) mod undo;
use std::path::Path;
use ts_rs::TS;
use vangogh_doc::Draft;
use vangogh_schema::NodeId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RunStatus {
    Running,
    /// Finished with staged changes waiting for a human decision.
    AwaitingReview,
    /// Finished without changing anything (e.g. it only answered a question).
    Completed,
    Applied,
    Rejected,
    Failed,
    Cancelled,
    /// Applied, then undone as one step ("Undo run").
    Reverted,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunUsage {
    #[ts(type = "number")]
    pub input_tokens: u64,
    #[ts(type = "number")]
    pub output_tokens: u64,
    /// Subscription utilization (0–1) per usage window as the runtime last reported it during
    /// the run (`fiveHour`, `sevenDay`, ...). Omitted when it reported none.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[ts(optional, as = "Option<vangogh_ai::controls::UsageWindows>")]
    pub windows: vangogh_ai::controls::UsageWindows,
    /// Of the prompt tokens: read from the provider's prompt cache, and written to it; omitted
    /// when the provider reported none.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    #[ts(optional, type = "number")]
    pub cache_read_tokens: u64,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    #[ts(optional, type = "number")]
    pub cache_write_tokens: u64,
    /// Model requests the run made (a turn can contain several); omitted when none.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[ts(optional, as = "Option<usize>")]
    pub requests: usize,
    /// Snapshot PNGs returned to the agent, including explicit resends.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[ts(optional, as = "Option<usize>")]
    pub snapshots: usize,
    /// Total raster pixels in those images, independent of provider billing.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    #[ts(optional, type = "number")]
    pub snapshot_pixels: u64,
    /// How full the session's context window was after the run's last reply (P2.2.4b); omitted
    /// when the provider reported no usage (or the run failed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub context: Option<vangogh_ai::ContextUse>,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn is_zero_u64(n: &u64) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RunInfo {
    /// Absent on records created before provider selection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub project_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub input_revision: Option<u64>,
    // The permission and personal context boundary controls unfinished tasks.
    // Full conversation reuse also requires the same guidance and settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub access_revision: Option<String>,
    /// Grant for this run. Absent on old records and after revocation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, inline)]
    pub grant: Option<crate::policy::RunGrant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub context_revision: Option<String>,
    /// Immutable input image hashes, in original composer order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<String>>")]
    pub images: Vec<String>,
    pub run_id: String,
    pub prompt: String,
    /// Follow-ups accepted during this run, in native acknowledgement order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<String>>")]
    pub steering: Vec<String>,
    /// The skill the run followed (`/name`), if any.
    #[serde(default)]
    pub skill: Option<String>,
    /// Suggest (stage for review) or apply (commit when done, unless the gate stops it).
    #[serde(default)]
    pub mode: RunMode,
    /// Why this suggestion needs an explicit accept (destructive-change gate), e.g. "Deletes 12 layers".
    #[serde(default)]
    pub gate: Option<String>,
    pub scope: Vec<NodeId>,
    /// Editing session that asked for the run.
    pub requested_by: u32,
    pub status: RunStatus,
    pub summary: Option<String>,
    pub error: Option<String>,
    /// Why the run ended before it finished, e.g. "stopped by user" or "external agent
    /// disconnected". Such a run waits for a person even in Apply mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stopped_early: Option<String>,
    /// Independent of review status. Keeping a partial proposal never completes the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub work: Option<vangogh_ai::completion::WorkReceipt>,
    /// vanGogh session (`.vangogh/sessions/<id>.json`) the run belongs to.
    #[serde(default)]
    pub session_id: Option<String>,
    /// Native continuation handle, scoped to this provider and session.
    pub session: Option<String>,
    /// The actual model when reported. Keep the user's choice (including aliases) separately.
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub requested_model: Option<String>,
    /// Stable selector for a later turn, distinct from the reported model.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub repeat_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub effort: Option<String>,
    /// Provider notices attached to this run, including recoverable continuation failures.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<String>>")]
    pub warnings: Vec<String>,
    /// What verifying the suggestion found before anyone saw it (the review card's lint delta:
    /// findings it introduces on what it changed, and how many it fixed). Set when a run ends
    /// with changes, and again when part of them is accepted or rejected; omitted otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub verification: Option<vangogh_ai::verify::Verification>,
    pub usage: RunUsage,
    pub step_count: usize,
    pub created_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RunMode {
    #[default]
    Suggest,
    Apply,
}

/// A step as recorded in the run log ("what the AI did").
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct StepRecord {
    pub tool: String,
    /// Set for an action the runtime took itself, as its adapter described it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub native: Option<vangogh_ai::messages::NativeAction>,
    #[ts(type = "unknown")]
    pub input: serde_json::Value,
    pub ok: bool,
    pub result: String,
    pub summary: String,
}

impl From<vangogh_ai::Step> for StepRecord {
    fn from(s: vangogh_ai::Step) -> Self {
        let native = s.effect.native();
        StepRecord { tool: s.tool, native, input: s.input, ok: s.ok, result: s.result, summary: s.summary }
    }
}

pub(crate) struct RunEntry {
    pub info: RunInfo,
    /// The working view is held only during completion or after a failed save.
    pub draft: Option<Draft>,
    /// A durable suggestion, without its private document.
    pub pending: Option<Box<crate::drafts::Replay>>,
    /// Set while its agent goes on with this run: what it left before.
    pub carried: Option<Carried>,
    pub steps: Vec<StepRecord>,
    /// The AI's prose during the run.
    pub text: String,
    pub project_id: String,
    /// Comment thread to reply to when the run ends.
    pub thread_id: Option<String>,
    pub abort: Option<tokio::task::AbortHandle>,
    /// Some of its changes were accepted already (partial review): rejecting the rest ends it as applied.
    pub accepted_some: bool,
    pub decisions: Vec<String>,
    /// What the model was shown first ("what the AI saw").
    pub context: String,
    /// Ops that undo what was applied from this run (latest first), for "Undo run".
    pub reverse: Vec<vangogh_doc::Op>,
    pub undo_guard: Option<String>,
    /// What a running run has staged so far, as streamed in `ai.draft` deltas (a client that
    /// joins mid-run gets it in its welcome).
    pub streamed: Streamed,
    /// Every model request the run made (time, tokens), for the run log.
    pub requests: Vec<vangogh_ai::RequestStat>,
}

/// What an earlier stint of a running run left.
pub(crate) struct Carried {
    /// Its saved copy, which stays on disk until the run ends.
    pub saved: Option<Box<crate::drafts::Replay>>,
    /// The changes refused then that nothing had made yet.
    pub refused: Vec<vangogh_ai::completion::Refused>,
}

/// [`RunInfo::stopped_early`] after a person's Stop or Pause AI.
pub(crate) const STOPPED_BY_PERSON: &str = "stopped by user";

/// The task and document share staged ops and a backup of native effects for Stop.
#[derive(Clone, Default)]
pub(crate) struct Streamed {
    /// Code workers must finish saving their undo log even when no canvas ops exist.
    pub code: bool,
    pub tracking: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub stop: std::sync::Arc<vangogh_ai::agent::StopSignal>,
    ops: std::sync::Arc<std::sync::Mutex<Vec<vangogh_doc::Op>>>,
    steering: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    native: std::sync::Arc<std::sync::Mutex<Vec<StepRecord>>>,
    /// Steps finished so far; they are saved when the run ends.
    steps: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

impl Streamed {
    /// For a run put back to work: it stops with `stop`, and starts with what was already `said` to it.
    pub fn resumed(stop: std::sync::Arc<vangogh_ai::agent::StopSignal>, said: &[String]) -> Self {
        Streamed { stop, steering: std::sync::Arc::new(said.to_vec().into()), ..Default::default() }
    }

    pub fn steer(&self, text: &str) -> usize {
        let mut sent = self.steering.lock().unwrap_or_else(|e| e.into_inner());
        sent.push(text.to_owned());
        sent.len() - 1
    }

    pub fn count_step(&self) {
        self.steps.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    pub fn note_native(&self, name: &str, action: vangogh_ai::messages::NativeAction, ok: bool, summary: &str) {
        self.native.lock().unwrap_or_else(|e| e.into_inner()).push(StepRecord {
            tool: name.into(),
            native: Some(action),
            input: serde_json::Value::Null,
            ok,
            result: String::new(),
            summary: summary.into(),
        });
    }

    pub fn take_native(&self) -> Vec<StepRecord> {
        std::mem::take(&mut *self.native.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Add ops a tool call staged; returns the `ai.draft` delta to broadcast: `from` = how many
    /// were staged before them (H1 S12: the whole list used to be re-sent each time).
    pub fn push(&self, run_id: &str, ops: &[vangogh_doc::Op]) -> serde_json::Value {
        let mut all = self.ops.lock().unwrap_or_else(|e| e.into_inner());
        let from = all.len();
        all.extend_from_slice(ops);
        crate::wire::ServerMessage::AiDraft {
            run_id: run_id.to_string(),
            from: Some(from),
            ops: ops.to_vec(),
            base: None,
        }
        .json()
    }

    pub fn ops(&self) -> Vec<vangogh_doc::Op> {
        self.ops.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn len(&self) -> usize {
        self.ops.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

impl RunInfo {
    /// Also forget access for later replay. Restoring a previous project
    /// setting must never resume a run interrupted by its revocation.
    pub(crate) fn revoke_access(&mut self) {
        self.grant = None;
        self.access_revision = None;
        self.context_revision = None;
    }

    /// This run, put back to work by its agent: `next` is what a new run would start with. The task
    /// people know it by stays, and the new one follows it like any follow-up.
    pub(crate) fn carried_on(&self, next: RunInfo) -> RunInfo {
        RunInfo {
            prompt: self.prompt.clone(),
            steering: self.steering.iter().cloned().chain([next.prompt]).collect(),
            step_count: self.step_count,
            usage: self.usage.clone(),
            warnings: self.warnings.clone(),
            ..next
        }
    }

    /// A missing owner in an older receipt cannot prove a conflict.
    pub(crate) fn session_conflicts(&self, other: &Self) -> bool {
        matches!((&self.session_id, &other.session_id), (Some(a), Some(b)) if a != b)
    }

    /// Pre-provider records have no project stamp. An explicit one always
    /// identifies the workspace manifest, independent of its absolute path.
    pub(crate) fn belongs_to(&self, project: &str) -> bool {
        self.project_id.as_deref().is_none_or(|id| id == project)
    }

    fn can_revert(&self, reverse: &[vangogh_doc::Op], guard: Option<&str>) -> bool {
        self.status == RunStatus::Applied && !reverse.is_empty() && guard.is_some_and(|g| g != "conflict")
    }

    /// Run by an external agent (`POST /api/files/:id/runs`), not by the in-app AI.
    pub fn is_external(&self) -> bool {
        self.provider.as_deref().map_or_else(|| self.model.starts_with("external:"), |p| p == "external")
    }
}

impl RunEntry {
    /// The proposal being verified has changed. In particular, a rechecked
    /// remainder can never describe the work that was already committed.
    pub(crate) fn invalidate_proposal(&mut self) {
        if let Some(work) = &mut self.info.work {
            work.invalidate();
        }
        self.info.verification = None;
        self.info.gate = None;
    }

    /// Shared by live acceptance and journal recovery, including older
    /// proposals whose verification predates the work receipt.
    pub(crate) fn check_accepted_evidence(&mut self, base: Option<u64>, partial: bool) {
        if partial
            || self.accepted_some
            || self.info.work.as_ref().is_some_and(|work| work.base != base)
            || self.info.verification.as_ref().is_some_and(|v| !v.fonts_current())
        {
            self.invalidate_proposal();
        }
    }

    /// Check at the point of delivery or review. A grant that went away
    /// cannot be restored by replacing the settings file again.
    pub(crate) fn current_policy(&mut self, dir: &Path) -> Option<crate::policy::AiPolicy> {
        let policy = self.info.grant?.current(dir);
        if policy.is_none() {
            self.revoke_active_access();
        }
        policy
    }

    /// Both the settings API and an observed on-disk change retire a live
    /// grant. A completed receipt keeps its original scope for later checks.
    pub(crate) fn revoke_active_access(&mut self) -> bool {
        if self.info.status != RunStatus::Running || self.info.grant.is_none() {
            return false;
        }
        self.info.revoke_access();
        self.streamed.stop.request();
        true
    }

    pub fn snapshot(&self) -> RunInfo {
        let mut info = self.info.clone();
        if info.status == RunStatus::Running {
            info.steering = self.streamed.steering.lock().unwrap_or_else(|e| e.into_inner()).clone();
            info.step_count = info.step_count.max(self.streamed.steps.load(std::sync::atomic::Ordering::Relaxed));
        }
        info
    }

    pub fn finish_stream(&mut self) {
        if self.info.status == RunStatus::Running {
            self.info.steering = std::mem::take(&mut *self.streamed.steering.lock().unwrap_or_else(|e| e.into_inner()));
        }
        self.streamed = Default::default();
        if let Some(Carried { saved: Some(saved), .. }) = self.carried.take() {
            self.pending = Some(saved);
        }
    }

    pub fn wire(&self) -> serde_json::Value {
        crate::wire::ServerMessage::AiRun { run: self.snapshot() }.json()
    }
}

pub(crate) mod receipts;
pub(crate) use receipts::{append_record, latest_receipt, queued_receipt, retry_receipts};

/// A run as recorded in the run log.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecord {
    /// A copied log or pending receipt must not grant Undo on another file.
    /// Older logs were identified by their path alone.
    #[serde(default)]
    pub file_id: Option<String>,
    /// Bounded assistant prose for recovery if a receipt outlives the
    /// in-memory run or reaches disk before its session update.
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub decisions: Vec<String>,
    pub run: RunInfo,
    #[serde(default)]
    pub steps: Vec<StepRecord>,
    /// The first message the model got ("what the AI saw").
    #[serde(default)]
    pub context: String,
    /// Ops that undo what was applied (empty unless applied).
    #[serde(default)]
    pub reverse: Vec<vangogh_doc::Op>,
    #[serde(default)]
    pub undo_guard: Option<String>,
    /// Every model request the run made (time, tokens).
    #[serde(default)]
    pub requests: Vec<vangogh_ai::RequestStat>,
}

impl RunRecord {
    pub(crate) fn belongs_to_log(&self, path: &Path) -> bool {
        self.file_id.as_deref().is_none_or(|id| path.file_stem() == Some(id.as_ref()))
    }
}

/// Every record in a run log, oldest first (unreadable lines are skipped).
pub fn read_records(path: &Path) -> Vec<RunRecord> {
    crate::jsonl::records::<RunRecord>(path).into_iter().filter(|r| r.belongs_to_log(path)).collect()
}

/// The latest record of a run in a log.
pub fn last_record(path: &Path, run_id: &str) -> Option<RunRecord> {
    index::detail(path, run_id)
}

/// Consult active drafts first, then durable run history. Code and design runs use this lookup.
pub(crate) async fn view(
    app: &crate::AppState,
    file_id: &str,
    run_id: &str,
) -> crate::error::ApiResult<crate::wire::RunView> {
    // Unfinished runs (running, awaiting review) aren't logged yet: they are in memory, or (after a
    // restart, before anyone opens the file) in a saved draft that opening the file restores.
    let mut doc = app.hub.loaded(file_id).await;
    if doc.is_none() && crate::drafts::exists(&app.ws.drafts_dir(file_id).await?, run_id) {
        doc = Some(app.hub.open(file_id).await?);
    }
    let live = |e: &RunEntry| crate::wire::RunView {
        run: e.info.clone(),
        steps: e.steps.clone(),
        context: e.context.clone(),
        can_revert: e.info.can_revert(&e.reverse, e.undo_guard.as_deref()),
    };
    if let Some(doc) = doc {
        if let Some(Some(view)) = doc
            .read_run(run_id, move |e, _| {
                matches!(e.info.status, RunStatus::Running | RunStatus::AwaitingReview).then(|| live(e))
            })
            .await?
        {
            return Ok(view);
        }
        // A failed append and fallback may leave the only receipt in the
        // open document. It can be newer than an Applied line on disk.
        let st = doc.state.lock().await;
        if st.unsaved_receipts.contains(run_id)
            && let Some(entry) = st.runs.get(run_id)
        {
            return Ok(live(entry));
        }
    }
    let path = app.ws.runs_log_path(file_id).await?;
    let project = app.ws.project_of_file(file_id).await?;
    let id = run_id.to_owned();
    let r = crate::workspace::blocking(move || {
        latest_receipt(&path, &id, &project)
            .ok_or_else(|| crate::error::ApiError::not_found(format!("run {id} not found in this file")))
    })
    .await?;
    let can_revert = r.run.can_revert(&r.reverse, r.undo_guard.as_deref());
    Ok(crate::wire::RunView { run: r.run, steps: r.steps, context: r.context, can_revert })
}
