//! The port to vanGogh: everything the MCP server needs from a running `vangogh-server`.
//!
//! [`crate::HttpBackend`] implements it over the local server API (docs/api/local-server-api.md);
//! `tests/support/fake.rs` implements it in memory for protocol tests. Wire types mirror the
//! server's JSON (camelCase) and ignore fields they don't know, so a newer server stays compatible.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::future::Future;
use vangogh_commands::CommandInfo;
use vangogh_schema::{Document, NodeId};

/// A failed request to vanGogh, with the server's error code when it gave one
/// (`not_found`, `policy`, `ai_paused`, `session_busy`, `invalid_state`, `out_of_scope`, …).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct BackendError {
    pub code: String,
    pub message: String,
}

impl BackendError {
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> BackendError {
        BackendError { code: code.into(), message: message.into() }
    }
}

pub type BackendResult<T> = Result<T, BackendError>;

/// `FileMeta` from `GET /api/files` (the fields the MCP server uses).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FileMeta {
    pub id: String,
    pub project_id: String,
    pub project_name: String,
    pub name: String,
    pub page_count: usize,
    pub screen_count: usize,
    pub updated_at: String,
}

/// `POST /api/projects` (the fields the MCP server uses).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Png,
    Jpg,
    /// A page for each layer.
    Pdf,
}

/// What to draw as one file.
#[derive(Debug, Clone, PartialEq)]
pub struct Export {
    /// The design as this run leaves it (None: as it is now).
    pub run: Option<String>,
    pub ids: Vec<NodeId>,
    pub format: ExportFormat,
    /// Pixels per layer unit (a PDF has none).
    pub scale: f64,
}

/// What a project's AI policy lets a run read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReadScope {
    #[default]
    File,
    Pages,
    Selection,
}

/// How much of a file one run may change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MaxScope {
    Selection,
    #[default]
    File,
}

/// `GET /api/projects/:id/ai-policy` (`<project>/.vangogh/config/ai-policy.json`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AiPolicy {
    pub allow_apply: bool,
    pub max_scope: MaxScope,
    pub confirm_deletes_from: usize,
    pub read_scope: ReadScope,
}

impl Default for AiPolicy {
    fn default() -> Self {
        AiPolicy { allow_apply: true, max_scope: MaxScope::File, confirm_deletes_from: 10, read_scope: ReadScope::File }
    }
}

/// Suggest (stage in a draft for a person to review) or apply (commit when the run finishes,
/// unless the destructive-change gate holds it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunMode {
    #[default]
    Suggest,
    Apply,
}

impl RunMode {
    pub fn as_str(self) -> &'static str {
        match self {
            RunMode::Suggest => "suggest",
            RunMode::Apply => "apply",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunStatus {
    Running,
    AwaitingReview,
    Completed,
    Applied,
    Rejected,
    Failed,
    Cancelled,
    Reverted,
    /// A status this version doesn't know (a newer server).
    #[serde(other)]
    Other,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RunStatus::Running => "running",
            RunStatus::AwaitingReview => "awaitingReview",
            RunStatus::Completed => "completed",
            RunStatus::Applied => "applied",
            RunStatus::Rejected => "rejected",
            RunStatus::Failed => "failed",
            RunStatus::Cancelled => "cancelled",
            RunStatus::Reverted => "reverted",
            RunStatus::Other => "other",
        }
    }
}

/// `RunInfo` (docs/api/local-server-api.md § AI over the sync socket).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunInfo {
    pub run_id: String,
    #[serde(default)]
    pub work: Option<vangogh_ai::completion::WorkReceipt>,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub scope: Vec<NodeId>,
    #[serde(default)]
    pub skill: Option<String>,
    #[serde(default)]
    pub mode: RunMode,
    /// Why the suggestion needs a person's explicit accept (destructive-change gate).
    #[serde(default)]
    pub gate: Option<String>,
    pub status: RunStatus,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub step_count: usize,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub finished_at: Option<String>,
}

/// Who is driving a run (shown in vanGogh next to the run; the MCP client's `clientInfo`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// Body of `POST /api/files/:fileId/runs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartRun {
    /// The task, as people will see it on the run card.
    pub prompt: String,
    /// Layers the run may change; empty = the whole file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scope: Vec<NodeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<RunMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// Go on with this run of the agent's, which waits for review. It keeps its scope, skill and
    /// session, and waits for review again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continues: Option<String>,
    pub agent: AgentInfo,
}

/// Response of `POST /api/files/:fileId/runs`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunStarted {
    pub run_id: String,
    pub session_id: String,
    /// The run's first message: design outline, style digest, open comments, scope rules and the
    /// task ("what the AI saw"), exactly as the in-app AI gets it.
    pub context: String,
    pub run: RunInfo,
}

/// One tool call inside a run (a Toolset name: a command tool such as `node_setFill`, or
/// `get_outline` / `get_node` / `find_layers`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub name: String,
    pub input: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallResult {
    pub name: String,
    pub ok: bool,
    /// What the model would get back: an outline, node JSON, `ok: …; created 3:4`, or an error
    /// such as `out_of_scope: 2:9 is outside the layers you may change`.
    pub result: String,
    /// One line for people (the session transcript).
    #[serde(default)]
    pub summary: String,
    /// Layers this call created, changed or moved in the draft.
    #[serde(default)]
    pub changed: Vec<NodeId>,
    /// `get_snapshot`: the PNG, base64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// Response of `POST /api/files/:fileId/runs/:runId/calls`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallsResult {
    /// One per call, in order. Calls the server did not get to (the run was
    /// stopped) are `ok: false` with the reason.
    pub results: Vec<CallResult>,
    /// The run after the calls (no longer `running` when it was stopped).
    pub run: RunInfo,
}

/// A person's (or an apply-mode agent's) decision on a suggestion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Accept,
    Reject,
    Cancel,
}

/// Every method is one request to vanGogh. Implementations must be cheap to call repeatedly; the
/// MCP server holds no document state of its own and always reads fresh.
pub trait Backend: Send + Sync {
    /// Base URL or a description, for messages.
    fn describe(&self) -> String;
    /// `GET /api/files`.
    fn files(&self) -> impl Future<Output = BackendResult<Vec<FileMeta>>> + Send;
    /// `GET /api/projects`.
    fn projects(&self) -> impl Future<Output = BackendResult<Vec<Project>>> + Send;
    /// `POST /api/projects`.
    fn create_project(&self, name: &str) -> impl Future<Output = BackendResult<Project>> + Send;
    /// `POST /api/projects/:projectId/files`: a new file with one empty page.
    fn create_file(&self, project_id: &str, name: &str) -> impl Future<Output = BackendResult<FileMeta>> + Send;
    /// `POST /api/files/:fileId/export` or `…/export/pdf`.
    fn export(&self, file_id: &str, export: &Export) -> impl Future<Output = BackendResult<Vec<u8>>> + Send;
    /// `GET /api/files/:fileId/document` (the live document).
    fn document(&self, file_id: &str) -> impl Future<Output = BackendResult<Document>> + Send;
    /// `GET /api/commands`.
    fn commands(&self) -> impl Future<Output = BackendResult<Vec<CommandInfo>>> + Send;
    /// `GET /api/projects/:projectId/ai-policy`.
    fn ai_policy(&self, project_id: &str) -> impl Future<Output = BackendResult<AiPolicy>> + Send;
    /// `GET /api/projects/:projectId/lint-config`: the project's lint rules (`lint.json`).
    fn lint_config(&self, project_id: &str) -> impl Future<Output = BackendResult<vangogh_lint::Config>> + Send;
    /// The agent's side of a run's connection, kept while it works. When it closes, however that
    /// happens, vanGogh ends the run and keeps what it staged.
    type Link: Send;
    /// `POST /api/files/:fileId/runs`: start an external run (draft opened, run tracked).
    fn start_run(
        &self,
        file_id: &str,
        req: &StartRun,
    ) -> impl Future<Output = BackendResult<(RunStarted, Self::Link)>> + Send;
    /// `GET /api/files/:fileId/runs?agent=`: the agent's suggestions it may go on with.
    fn waiting_runs(&self, file_id: &str, agent: &str) -> impl Future<Output = BackendResult<Vec<RunInfo>>> + Send;
    /// `POST /api/files/:fileId/runs/:runId/calls`: run tool calls in the run's draft.
    fn call_tools(
        &self,
        file_id: &str,
        run_id: &str,
        calls: &[ToolCall],
    ) -> impl Future<Output = BackendResult<CallsResult>> + Send;
    /// `POST /api/files/:fileId/runs/:runId/finish`.
    fn finish_run(
        &self,
        file_id: &str,
        run_id: &str,
        submission: &vangogh_ai::completion::Submission,
    ) -> impl Future<Output = BackendResult<RunInfo>> + Send;
    /// The run as it is now (running, awaiting review or finished).
    fn get_run(&self, file_id: &str, run_id: &str) -> impl Future<Output = BackendResult<RunInfo>> + Send;
    /// Accept / reject (optionally only some changes: `only` is a list of `Pick`s) or cancel.
    fn review(
        &self,
        file_id: &str,
        run_id: &str,
        decision: Decision,
        only: Option<Value>,
    ) -> impl Future<Output = BackendResult<()>> + Send;
}

/// A shared backend (several sessions, or a test keeping a handle on it).
impl<B: Backend> Backend for std::sync::Arc<B> {
    fn describe(&self) -> String {
        (**self).describe()
    }
    fn files(&self) -> impl Future<Output = BackendResult<Vec<FileMeta>>> + Send {
        (**self).files()
    }
    fn projects(&self) -> impl Future<Output = BackendResult<Vec<Project>>> + Send {
        (**self).projects()
    }
    fn create_project(&self, name: &str) -> impl Future<Output = BackendResult<Project>> + Send {
        (**self).create_project(name)
    }
    fn create_file(&self, project_id: &str, name: &str) -> impl Future<Output = BackendResult<FileMeta>> + Send {
        (**self).create_file(project_id, name)
    }
    fn export(&self, file_id: &str, export: &Export) -> impl Future<Output = BackendResult<Vec<u8>>> + Send {
        (**self).export(file_id, export)
    }
    fn waiting_runs(&self, file_id: &str, agent: &str) -> impl Future<Output = BackendResult<Vec<RunInfo>>> + Send {
        (**self).waiting_runs(file_id, agent)
    }
    fn document(&self, file_id: &str) -> impl Future<Output = BackendResult<Document>> + Send {
        (**self).document(file_id)
    }
    fn commands(&self) -> impl Future<Output = BackendResult<Vec<CommandInfo>>> + Send {
        (**self).commands()
    }
    fn ai_policy(&self, project_id: &str) -> impl Future<Output = BackendResult<AiPolicy>> + Send {
        (**self).ai_policy(project_id)
    }
    fn lint_config(&self, project_id: &str) -> impl Future<Output = BackendResult<vangogh_lint::Config>> + Send {
        (**self).lint_config(project_id)
    }
    type Link = B::Link;
    fn start_run(
        &self,
        file_id: &str,
        req: &StartRun,
    ) -> impl Future<Output = BackendResult<(RunStarted, B::Link)>> + Send {
        (**self).start_run(file_id, req)
    }
    fn call_tools(
        &self,
        file_id: &str,
        run_id: &str,
        calls: &[ToolCall],
    ) -> impl Future<Output = BackendResult<CallsResult>> + Send {
        (**self).call_tools(file_id, run_id, calls)
    }
    fn finish_run(
        &self,
        file_id: &str,
        run_id: &str,
        submission: &vangogh_ai::completion::Submission,
    ) -> impl Future<Output = BackendResult<RunInfo>> + Send {
        (**self).finish_run(file_id, run_id, submission)
    }
    fn get_run(&self, file_id: &str, run_id: &str) -> impl Future<Output = BackendResult<RunInfo>> + Send {
        (**self).get_run(file_id, run_id)
    }
    fn review(
        &self,
        file_id: &str,
        run_id: &str,
        decision: Decision,
        only: Option<Value>,
    ) -> impl Future<Output = BackendResult<()>> + Send {
        (**self).review(file_id, run_id, decision, only)
    }
}
