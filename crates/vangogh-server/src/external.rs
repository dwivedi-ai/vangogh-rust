//! External-agent runs (TODO P8.3.2; API: docs/api/local-server-api.md § External runs). An agent
//! outside vanGogh, for example through `vangogh-mcp`, does a run's work itself: it starts a
//! run the way `ai.run` does, sends tool calls that execute exactly like the in-app model's
//! ([`vangogh_ai::call_tool`]: draft, write scope, read policy, skill) and finishes it.
//! People watch it live and review it like any run.
//!
//! An agent may go on with its own suggestion while it waits for review (`continues`): the same run
//! works again with everything it staged ([`crate::drafts::carry_on`]).
//!
//! The server enforces the rules, not the agent. A run has no limit on its time or calls: it ends
//! when its agent finishes, when a person stops it, or when the connection its agent holds open
//! closes ([`Link`]), and what it staged is kept. An agent may accept only what Apply mode would
//! have committed anyway (H1 S14).

use crate::AppState;
use crate::ai::{AiService, Prepared, Reviewer, RunRequest, conclude};
use crate::docs::OpenDoc;
use crate::error::Json;
use crate::error::{ApiError, ApiResult};
use crate::policy::READ_CHANGED;
use crate::runs::{RunEntry, RunInfo, RunMode, RunStatus, StepRecord};
use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures::{StreamExt, stream};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::{oneshot, watch};
use vangogh_ai::agent::{StopSignal, is_project_read, read_project};
use vangogh_ai::{CallOutcome, FinishGate, RunConfig, RunOutcome, Spent, Step, Stop, call_tool};
use vangogh_commands::CommandError;
use vangogh_doc::{Doc, Draft, IdGen, Pick};
use vangogh_schema::NodeId;

/// External runs working on one file at once: each holds a copy of the design.
const MAX_RUNS_PER_FILE: usize = 8;

/// An attached run's hold on its agent: the answer to its start request, which stays open until the
/// run is over. The system closes it however the agent's process ends, and that drops this.
pub struct Link {
    _agent: oneshot::Sender<()>,
    over: watch::Receiver<()>,
    stopping: watch::Receiver<bool>,
}

impl Link {
    /// Wait until the run is over, or the server is stopping and needs its connections back.
    async fn released(mut self) {
        tokio::select! {
            _ = self.over.changed() => {}
            _ = self.stopping.wait_for(|stopping| *stopping) => {}
        }
    }
}

/// A run that just started, and what its agent should read first.
pub struct Started {
    pub run_id: String,
    pub session_id: String,
    /// The in-app model's first message, plus the skill's instructions.
    pub context: String,
    pub run: RunInfo,
    /// Present when the agent keeps its connection ([`StartBody::attached`]).
    pub link: Option<Link>,
}

/// The work side of a running external run. Its lock serializes the agent's requests.
pub(crate) struct ExternalRun {
    doc: Arc<OpenDoc>,
    cfg: RunConfig,
    /// None once the run ended: a request that waited for the lock then finds it over.
    draft: Option<Draft>,
    ids: IdGen,
    spent: Spent,
    steps: Vec<Step>,
    /// How many of `steps` need no recording: a run's agent went on with it, or they are on its record.
    recorded: usize,
    /// Events awaiting publication, including a batch whose caller went away.
    events: Vec<crate::wire::AiEvent>,
    context: String,
    /// The design as the run started: what its acceptance check at finish compares with.
    base: Doc,
    /// The acceptance check at finish (the same one in-app runs finish through).
    finish_gate: FinishGate,
}

impl ExternalRun {
    /// Why the run can't go on, once it was told to stop. A change of read access takes the grant
    /// before it stops the run; a person's stop leaves it.
    async fn halted(&self) -> Option<Stop> {
        if !self.cfg.stop.requested() {
            return None;
        }
        let granted = run_info(&self.doc, &self.cfg.run_id).await.is_some_and(|info| info.grant.is_some());
        Some(if granted { Stop::Interrupted } else { Stop::Failed(READ_CHANGED.into()) })
    }

    /// The answer to a call the run was stopped before.
    fn skipped(&self, call: &ToolCallBody) -> Option<Value> {
        self.cfg.stop.requested().then(|| refused(&call.name, "not run: the run was stopped"))
    }

    /// Record a call and answer it.
    fn answer(&mut self, call: &ToolCallBody, mut done: CallOutcome) -> Value {
        // A snapshot comes as a base64 PNG next to its text.
        let image = done.image.take().map(|png| {
            use base64::Engine;
            base64::engine::general_purpose::STANDARD.encode(png)
        });
        let answer = json!({
            "name": call.name, "ok": done.ok, "result": done.result, "summary": done.summary, "changed": done.changed,
            "image": image,
        });
        // (A run_command call is recorded as the command it ran.)
        self.record(done);
        answer
    }

    fn record(&mut self, mut done: CallOutcome) {
        self.events.push(crate::wire::AiEvent::Tool {
            name: done.tool.clone(),
            native: None,
            ok: done.ok,
            summary: done.summary.clone(),
            changed: std::mem::take(&mut done.changed),
        });
        self.steps.push(done.into_step());
    }

    /// Publish the same ordered suffix for the live view and run details.
    /// A cancellation clears the draft on every client. Never revive it.
    async fn publish(&mut self) -> Result<RunInfo, CommandError> {
        let doc = &self.doc;
        let run_id = &self.cfg.run_id;
        let mut st = doc.state.lock().await;
        let entry = st.runs.get_mut(run_id).ok_or_else(|| gone("the run is gone"))?;
        if entry.info.status != RunStatus::Running {
            return Err(invalid_state(entry.info.status));
        }
        for event in self.events.drain(..) {
            doc.publish(crate::wire::ServerMessage::AiEvent { run_id: run_id.clone(), event }.json());
        }
        let draft = self.draft.as_ref().expect("still running");
        let staged = &draft.staged_ops()[entry.streamed.len()..];
        if !staged.is_empty() {
            doc.publish(entry.streamed.push(run_id, staged));
        }
        entry.steps.extend(self.steps[self.recorded..].iter().cloned().map(StepRecord::from));
        self.recorded = self.steps.len();
        entry.info.step_count = entry.steps.len();
        Ok(entry.info.clone())
    }
}

type Handle = Arc<tokio::sync::Mutex<ExternalRun>>;

struct Active {
    file: Arc<str>,
    handle: Handle,
    /// Tells this stint from an earlier one of the same run.
    stop: Arc<StopSignal>,
    /// Dropped with the registration: tells the watcher and the agent's connection it is over.
    _over: watch::Sender<()>,
}

#[derive(Default)]
pub(crate) struct ExternalRegistry {
    runs: HashMap<String, Active>,
    /// A start owns its file slot until it fails, is dropped, or hands it to
    /// the active run. Reclaim expired slots at admission, under the same lock.
    slots: Vec<Weak<str>>,
}

impl ExternalRegistry {
    /// Whether a run has started and not ended: its watcher ends it when told to stop.
    pub(crate) fn holds(&self, run_id: &str) -> bool {
        self.runs.contains_key(run_id)
    }

    /// It was decided on: nobody goes on with it.
    pub(crate) fn remove(&mut self, run_id: &str) {
        self.runs.remove(run_id);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    fn reserve(&mut self, file: &str) -> Result<Arc<str>, CommandError> {
        let mut working = 0;
        self.slots.retain(|slot| {
            let Some(id) = slot.upgrade() else { return false };
            if id.as_ref() == file {
                working += 1;
            }
            true
        });
        if working >= MAX_RUNS_PER_FILE {
            return Err(CommandError::new(
                "too_many_runs",
                format!("{working} agent runs are already working on this file; finish or cancel one first"),
            ));
        }
        let slot: Arc<str> = file.into();
        self.slots.push(Arc::downgrade(&slot));
        Ok(slot)
    }
}

pub(crate) type ExternalRuns = Arc<Mutex<ExternalRegistry>>;

/// In-flight batches still check the document under its lock before publishing.
/// Its agent may be going on with it already, in a new stint with its own registration.
fn forget(runs: &ExternalRuns, run: &ExternalRun) {
    let mut registry = runs.lock().unwrap();
    if registry.runs.get(&run.cfg.run_id).is_some_and(|active| Arc::ptr_eq(&active.stop, &run.cfg.stop)) {
        registry.runs.remove(&run.cfg.run_id);
    }
}

/// Who the agent is (shown on the run as `model: "external:<name>"`).
#[derive(Debug, Deserialize)]
pub struct AgentInfo {
    pub name: String,
    #[serde(default)]
    pub version: Option<String>,
}

/// The request bodies refuse unknown fields: a misspelled `scope` or `only` would otherwise widen
/// the run or the review to everything.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartBody {
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub scope: Vec<NodeId>,
    #[serde(default)]
    pub mode: Option<RunMode>,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub skill: Option<String>,
    pub agent: AgentInfo,
    /// The agent reads the answer as a JSON line and keeps the connection open while it works. The
    /// run ends when that closes. Without it, only a finish or a person ends the run.
    #[serde(default)]
    pub attached: bool,
    /// Go on with this run of the agent's own, which waits for review, instead of starting a new one.
    /// It keeps its scope, skill and session, and waits for review again whatever its mode was, so all
    /// four are left out; `prompt` says what is next.
    #[serde(default)]
    pub continues: Option<String>,
}

/// A tool call; other fields (a forwarded `tool_use` block's `type`, `id`) are ignored.
#[derive(Debug, Deserialize)]
pub struct ToolCallBody {
    pub name: String,
    #[serde(default)]
    pub input: Value,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CallsBody {
    pub calls: Vec<ToolCallBody>,
}

pub use vangogh_ai::completion::Submission as FinishBody;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewBody {
    #[serde(default)]
    pub only: Option<Vec<Pick>>,
}

/// Most calls one request may carry.
const MAX_CALLS_PER_REQUEST: usize = 50;

fn gone(message: impl Into<String>) -> CommandError {
    CommandError::new("not_found", message)
}

fn invalid_state(status: RunStatus) -> CommandError {
    CommandError::new("invalid_state", format!("this run is {}, not running", status_name(status)))
}

/// [`invalid_state`] for a run that ended, with why when it stopped early.
fn over(info: &RunInfo) -> CommandError {
    let mut error = invalid_state(info.status);
    if let Some(why) = &info.stopped_early {
        error.message.push_str(&format!(" ({why})"));
    }
    error
}

pub(crate) fn status_name(s: RunStatus) -> String {
    serde_json::to_value(s).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

/// A long-running editor can already have released the completed entry.
async fn run_info(doc: &OpenDoc, run_id: &str) -> Option<RunInfo> {
    let state = doc.state.lock().await;
    if let Some(entry) = state.runs.get(run_id) {
        return Some(entry.info.clone());
    }
    let path = state.runs_log.clone();
    drop(state);
    crate::runs::latest_receipt(&path, run_id, &doc.project_id).map(|r| r.run)
}

enum Access {
    Active(tokio::sync::OwnedMutexGuard<ExternalRun>),
    Revoked(Box<RunInfo>),
}

/// Keep the normal per-call protocol even for a client that missed the
/// stop event. Return no images or diagnostics from an earlier grant.
fn denied(name: &str) -> Value {
    refused(name, &format!("policy: {READ_CHANGED}"))
}

fn refused(name: &str, why: &str) -> Value {
    json!({"name": name, "ok": false, "result": why, "summary": "", "changed": []})
}

impl AiService {
    /// Start a run whose work an external agent does.
    pub async fn start_external(
        &self,
        doc: Arc<OpenDoc>,
        project_id: &str,
        body: StartBody,
    ) -> Result<Started, CommandError> {
        let name = body.agent.name.trim();
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err(CommandError::invalid("agent.name: 1–64 printable characters, e.g. \"design-assistant\""));
        }
        if let Some(v) = &body.agent.version {
            tracing::info!(agent = name, version = v, "external agent starting a run");
        }
        let file = self.external.lock().unwrap().reserve(&doc.file_id)?;
        let model = format!("external:{name}");
        let (req, reopened) = match body.continues {
            None => {
                let req = RunRequest {
                    prompt: body.prompt,
                    scope: body.scope,
                    session_id: body.session_id,
                    skill: body.skill,
                    mode: body.mode,
                    ..Default::default()
                };
                (req, None)
            }
            Some(_)
                if !body.scope.is_empty()
                    || body.mode.is_some()
                    || body.skill.is_some()
                    || body.session_id.is_some() =>
            {
                let why = "continues: the run keeps its own scope, mode, skill and session; leave them out";
                return Err(CommandError::invalid(why));
            }
            Some(id) => {
                let agent = model.clone();
                let read = move |entry: &RunEntry, live: &Doc| {
                    entry.may_carry_on(&agent)?;
                    Ok((entry.info.clone(), entry.reopened(live)?))
                };
                let found: Option<Result<(RunInfo, Draft), CommandError>> = doc.read_run(&id, read).await?;
                let (info, draft) = found.ok_or_else(|| gone(format!("no run {id} waits in this file")))??;
                let req = RunRequest {
                    prompt: body.prompt,
                    scope: info.scope.clone(),
                    session_id: info.session_id.clone(),
                    skill: info.skill.clone(),
                    // Once it waits for a person, it is theirs to accept.
                    mode: Some(RunMode::Suggest),
                    continues: Some(Box::new(info)),
                    ..Default::default()
                };
                (req, Some(draft))
            }
        };
        let before = req.continues.clone();
        let Prepared { run_id, session_id, prompt, cfg, draft, ids, mut info, .. } =
            self.prepare(&doc, project_id, None, model, req).await?;
        let view = reopened.as_ref().unwrap_or(&draft).view();
        let mut context = vangogh_ai::context::for_run(view, &cfg, &prompt);
        let work = before.as_ref().and_then(|run| run.work.as_ref());
        let (mut spent, declared) = Spent::resumed(work.map_or(&[], |work| &work.commitments), view, &cfg);
        let finish_gate = FinishGate::resumed(work.map_or(&[], |work| &work.refused));
        if let Some(run) = &before {
            let said = run.summary.as_deref().unwrap_or("no summary");
            let mut earlier = format!(
                "You go on with your run {run_id}. Everything it staged is in the design below. Its summary: {said}\n"
            );
            for open in run.work.iter().flat_map(|work| &work.remaining) {
                earlier.push_str(&format!("Still open: {open}\n"));
            }
            for item in &declared {
                let vangogh_ai::completion::Effect::Work(item) = &item.effect else { continue };
                earlier.push_str(&format!("Declared: {}\n", item.report()));
            }
            context.insert_str(0, &(earlier + "\n"));
        }
        if let Some(guidance) = &cfg.guidance {
            context.insert_str(0, &format!("{guidance}\n\n"));
        }
        for skill in &cfg.loaded {
            context.push_str(&skill.loaded_block(&cfg.rules));
        }
        if let Some(ds) = &cfg.design_system {
            context.push_str(ds);
        }
        if let Some(skill) = &cfg.skill {
            context.push_str(&skill.system_block());
        }
        (spent.snapshots, spent.snapshot_pixels) = (info.usage.snapshots, info.usage.snapshot_pixels);
        let mut work = ExternalRun {
            doc: doc.clone(),
            base: draft.view().clone(),
            finish_gate,
            draft: Some(draft),
            ids,
            spent,
            recorded: declared.len(),
            steps: declared,
            events: vec![],
            context: context.clone(),
            cfg,
        };
        let (over, finished) = watch::channel(());
        let (agent, left) = oneshot::channel();
        let link =
            body.attached.then(|| Link { _agent: agent, over: finished.clone(), stopping: self.stopping.subscribe() });
        let left = link.is_some().then_some(left);
        let mut stopping = self.stopping.subscribe();
        let (stop, run);
        let info = {
            // A tab can cancel on the first announcement during preparation.
            // Register under the same document lock as the cancellation.
            let mut st = doc.state.lock().await;
            if before.is_some() {
                // A new run is added while nothing can close its file. This one was there already.
                if let Some(closed) = doc.refuses() {
                    return Err(closed);
                }
                info.input_revision = Some(st.doc.version());
                let draft = st.carry_on(info, work.cfg.stop.clone())?;
                work.base = st.doc.clone();
                let entry = &st.runs[&run_id];
                self.sessions.working(project_id, &run_id);
                crate::ai::announce(&self.sessions, &doc, entry);
                doc.publish(entry.streamed.push(&run_id, draft.staged_ops()));
                work.draft = Some(draft);
            }
            let entry = st.runs.get_mut(&run_id).ok_or_else(|| CommandError::new("invalid_state", "the run ended"))?;
            if entry.info.status != RunStatus::Running {
                return Err(invalid_state(entry.info.status));
            }
            if entry.streamed.stop.requested() {
                drop(st);
                let _ = self.cancel_if(&doc, &run_id, &[RunStatus::Running]).await;
                return Err(CommandError::new("policy", READ_CHANGED));
            }
            entry.context = context.clone();
            stop = entry.streamed.stop.clone();
            run = Arc::new(tokio::sync::Mutex::new(work));
            let registration = Active { file, handle: run.clone(), stop: stop.clone(), _over: over };
            self.external.lock().unwrap().runs.insert(run_id.clone(), registration);
            entry.info.clone()
        };
        tokio::spawn(watch(
            Arc::downgrade(&self.external),
            self.sessions.clone(),
            self.comments.clone(),
            stop,
            run,
            finished,
            async move {
                match left {
                    Some(left) => drop(left.await),
                    None => drop(stopping.wait_for(|stopping| *stopping).await),
                }
            },
        ));
        // Pause AI may have collected the running runs before this one existed (as in H1 S9). It may
        // also have ended this one already: what an agent went on with then waits for review again.
        if self.is_paused() {
            let _ = self.cancel_if(&doc, &run_id, &[RunStatus::Running]).await;
            return Err(CommandError::new("ai_paused", "AI is paused. Resume it from the AI menu in the top bar."));
        }
        Ok(Started { run_id, session_id, context, run: info, link })
    }

    /// Check the grant once per request. Settings changes also signal
    /// in-flight batches and the watcher through the shared stop.
    async fn external_run(&self, doc: &OpenDoc, run_id: &str) -> Result<Access, CommandError> {
        let found = self
            .external
            .lock()
            .unwrap()
            .runs
            .get(run_id)
            .filter(|active| active.file.as_ref() == doc.file_id)
            .map(|active| active.handle.clone());
        let active = match found {
            Some(handle) => Some(handle.lock_owned().await),
            None => None,
        };
        let mut info = run_info(doc, run_id)
            .await
            .filter(RunInfo::is_external)
            .ok_or_else(|| gone(format!("no external run {run_id} in this file")))?;
        if let Some(mut run) = active
            && info.status == RunStatus::Running
            && run.draft.is_some()
        {
            if !run.cfg.stop.requested()
                && run.cfg.authorize_project().await.is_err()
                && let Some(entry) = doc.state.lock().await.runs.get_mut(run_id)
            {
                entry.revoke_active_access();
            }
            let Some(stop) = run.halted().await else { return Ok(Access::Active(run)) };
            info = self.end(&mut run, stop, None).await.ok_or_else(|| gone("the run is gone"))?;
        }
        if info.grant.is_none() && info.stopped_early.is_some() {
            return Ok(Access::Revoked(Box::new(info)));
        }
        Err(over(&info))
    }

    /// Run an external agent's tool calls in its run, in order. Calls after a stop come back
    /// `ok: false` ("not run: …") and the run ends, keeping what it staged.
    pub async fn external_calls(
        &self,
        doc: &OpenDoc,
        run_id: &str,
        calls: Vec<ToolCallBody>,
    ) -> Result<(Vec<Value>, RunInfo), CommandError> {
        if calls.is_empty() || calls.len() > MAX_CALLS_PER_REQUEST {
            return Err(CommandError::invalid(format!("calls: 1 to {MAX_CALLS_PER_REQUEST} tool calls")));
        }
        if calls.iter().any(|c| c.name == "finish") {
            return Err(CommandError::invalid("finish a run with …/finish, not as a tool call"));
        }
        let mut run = match self.external_run(doc, run_id).await? {
            Access::Active(run) => run,
            Access::Revoked(info) => return Ok((calls.iter().map(|c| denied(&c.name)).collect(), *info)),
        };
        // Keep the run lock and call order across async inventory reads. Group adjacent
        // canvas tools on a blocking thread (lint and code generation can be expensive).
        // If policy withdraws the whole reply, no PNG from this batch will
        // reach the external agent.
        let delivered = (run.spent.snapshots, run.spent.snapshot_pixels);
        let mut results = Vec::with_capacity(calls.len());
        let mut calls = calls.into_iter().peekable();
        while let Some(call) = calls.next() {
            if is_project_read(&call.name) {
                let answer = match run.skipped(&call) {
                    Some(answer) => answer,
                    None => {
                        let draft = run.draft.as_ref().expect("checked: still running");
                        let done = read_project(&run.cfg, draft.view(), &call.name, &call.input).await;
                        run.answer(&call, done)
                    }
                };
                results.push(answer);
                continue;
            }
            let mut group = vec![call];
            while let Some(next) = calls.next_if(|c| !is_project_read(&c.name)) {
                group.push(next);
            }
            let (registry, tools) = (self.registry.clone(), self.tools.clone());
            (run, results) = tokio::task::spawn_blocking(move || {
                for call in group {
                    let answer = run.skipped(&call).unwrap_or_else(|| {
                        let ExternalRun { cfg, draft, ids, spent, .. } = &mut *run;
                        let draft = draft.as_mut().expect("checked: still running");
                        let done = call_tool(&registry, &tools, cfg, draft, ids, spent, &call.name, &call.input);
                        run.answer(&call, done)
                    });
                    results.push(answer);
                }
                (run, results)
            })
            .await
            .map_err(|e| CommandError::new("internal", format!("the tool calls failed: {e}")))?;
        }
        let mut info = run.publish().await?;
        if let Some(stop) = run.halted().await {
            if matches!(stop, Stop::Failed(_)) {
                (run.spent.snapshots, run.spent.snapshot_pixels) = delivered;
            }
            info = self.end(&mut run, stop, None).await.ok_or_else(|| invalid_state(RunStatus::Cancelled))?;
        }
        // A policy change while a blocking group was running also
        // invalidates earlier results from the same batch.
        if info.grant.is_none() {
            for result in &mut results {
                *result = denied(result["name"].as_str().unwrap_or_default());
            }
        }
        Ok((results, info))
    }

    /// The agent is done: stage the result for review — or, in Apply mode, commit it unless the
    /// destructive-change gate holds it.
    pub async fn external_finish(
        &self,
        doc: &OpenDoc,
        run_id: &str,
        submission: &FinishBody,
    ) -> Result<RunInfo, CommandError> {
        let summary = submission.summary.trim();
        if summary.is_empty() {
            return Err(CommandError::invalid("summary: one sentence about what you changed and why"));
        }
        let mut run = match self.external_run(doc, run_id).await? {
            Access::Active(run) => run,
            Access::Revoked(info) => return Ok(*info),
        };
        // Recorded like the model's own `finish` call ("what the AI did").
        let input = json!(submission);
        let ExternalRun { cfg, draft, ids, spent, base, finish_gate, steps, .. } = &mut *run;
        let draft = draft.as_mut().expect("checked: still running");
        // The acceptance check every run finishes through: the first finish of a draft that adds
        // lint errors is refused with the list, and the run goes on (H: plan § 3).
        if let Some(why) = finish_gate.check(base, draft, cfg, steps, &input) {
            let refusal = why.refusal(&input);
            let error = CommandError::new("not_finished", refusal.result.clone());
            run.record(refusal);
            run.publish().await?;
            if matches!(run.halted().await, Some(Stop::Failed(_))) {
                return Err(CommandError::new("policy", READ_CHANGED));
            }
            return Err(error);
        }
        let mut done = call_tool(&self.registry, &self.tools, cfg, draft, ids, spent, "finish", &input);
        if !done.ok && matches!(done.effect, vangogh_ai::completion::Effect::WorkOpen) {
            // A declared deliverable is unmet: the agent's to settle, like a refused gate.
            let error = CommandError::new("not_finished", done.result.clone());
            run.record(done);
            run.publish().await?;
            return Err(error);
        }
        if !done.ok {
            return Err(CommandError::invalid(done.result));
        }
        finish_gate.record(&mut done, cfg);
        run.record(done);
        run.publish().await?;
        let info = match self.end(&mut run, Stop::Finished, Some(summary.to_string())).await {
            Some(info) => info,
            None => run_info(doc, run_id).await.ok_or_else(|| gone("the run is gone"))?,
        };
        Ok(info)
    }

    /// Accept, reject or cancel an external run on behalf of its agent. Agents review only
    /// external runs, and accept only what Apply mode would have committed (H1 S14).
    pub async fn external_review(
        &self,
        doc: &OpenDoc,
        run_id: &str,
        decision: &str,
        only: Option<Vec<Pick>>,
    ) -> Result<RunInfo, CommandError> {
        let info = run_info(doc, run_id)
            .await
            .filter(|i| i.is_external())
            .ok_or_else(|| gone(format!("no external run {run_id} in this file")))?;
        match decision {
            "cancel" => {
                self.cancel_for(doc, run_id, &[RunStatus::Running, RunStatus::AwaitingReview], Reviewer::Agent).await?
            }
            "reject" => self.reject_for(doc, run_id, only, 0, Reviewer::Agent).await?,
            _ => {
                self.accept_some(doc, info.requested_by, run_id, only, Reviewer::Agent).await?;
            }
        }
        let mut info = agent_status(doc, run_id).await?;
        if decision != "accept" {
            info.verification = None;
        }
        Ok(info)
    }

    /// The design as an external run leaves it, staged work included, for its agent to export
    /// `layers` from while it works or the suggestion waits for review.
    pub(crate) async fn external_view(
        &self,
        doc: &OpenDoc,
        run_id: &str,
        layers: &[NodeId],
    ) -> Result<Doc, CommandError> {
        let working = self.external.lock().unwrap().runs.get(run_id).map(|active| active.handle.clone());
        let mut staged = match working {
            Some(run) => run.lock().await.draft.as_ref().map(|draft| draft.view().clone()),
            None => None,
        };
        let info = agent_status(doc, run_id).await?;
        let grant = info.grant.ok_or_else(|| CommandError::new("policy", READ_CHANGED))?;
        if staged.is_none() && info.status == RunStatus::AwaitingReview {
            let read = |entry: &RunEntry, live: &Doc| entry.review_draft(live).map(|draft| draft.view().clone());
            staged = doc.read_run(run_id, read).await?.transpose()?;
        }
        let view = staged.ok_or_else(|| over(&info))?;
        let roots = grant.read_scope.roots(&view, &info.scope);
        if let Some(out) = layers.iter().find(|id| !vangogh_ai::context::readable(&view, roots.as_deref(), **id)) {
            let why = format!("{out} is outside what this project lets the AI read");
            return Err(CommandError::new("out_of_scope", why));
        }
        Ok(view)
    }

    async fn end(&self, run: &mut ExternalRun, stop: Stop, summary: Option<String>) -> Option<RunInfo> {
        let info = end(&self.sessions, &self.comments, run, stop, summary).await;
        forget(&self.external, run);
        info
    }
}

/// End an external run with what it staged ([`conclude`], like a model run).
async fn end(
    sessions: &crate::sessions::Sessions,
    comments: &crate::comments::Comments,
    run: &mut ExternalRun,
    stop: Stop,
    summary: Option<String>,
) -> Option<RunInfo> {
    // A caller that went away left its last batch unpublished. (Nothing is left otherwise.)
    let _ = run.publish().await;
    let draft = run.draft.take()?;
    let out = RunOutcome {
        reported_model: None,
        stop,
        summary,
        text: String::new(),
        steps: std::mem::take(&mut run.steps),
        usage: Default::default(),
        turns: 0,
        session_id: None,
        warnings: vec![],
        usage_windows: vec![],
        // An external agent's context window is its own business.
        context_use: None,
        context: run.context.clone(),
        snapshots: run.spent.snapshots,
        snapshot_pixels: run.spent.snapshot_pixels,
        // An external agent keeps its own conversation.
        messages: vec![],
        requests: vec![],
        first_change_ms: None,
        closing: None,
    };
    conclude(sessions, comments, &run.doc, &run.cfg, out, draft).await
}

/// Ends a run its agent no longer can: a person stopped it, its read access changed, or its agent
/// `left`. Every other end drops the registration and `finished` with it.
async fn watch(
    runs: Weak<Mutex<ExternalRegistry>>,
    sessions: Arc<crate::sessions::Sessions>,
    comments: Arc<crate::comments::Comments>,
    stop: Arc<StopSignal>,
    handle: Handle,
    mut finished: watch::Receiver<()>,
    left: impl Future<Output = ()>,
) {
    tokio::select! {
        _ = finished.changed() => return,
        _ = stop.interrupted() => {}
        _ = left => {}
    }
    // A batch under way keeps the lock until its calls are recorded.
    let mut run = tokio::select! {
        _ = finished.changed() => return,
        run = handle.lock() => run,
    };
    // Without a draft this stint is over, even when the run works again in a new one.
    if run.draft.is_some() && run_info(&run.doc, &run.cfg.run_id).await.is_some_and(|i| i.status == RunStatus::Running)
    {
        let why = run.halted().await.unwrap_or(Stop::Interrupted);
        end(&sessions, &comments, &mut run, why, None).await;
    }
    if let Some(runs) = runs.upgrade() {
        forget(&runs, &run);
    }
}

// ---- REST handlers -----------------------------------------------------------------------------

async fn open(app: &AppState, file_id: &str) -> ApiResult<(Arc<OpenDoc>, String)> {
    let doc = app.hub.open(file_id).await?;
    let project_id = app.ws.project_of_file(file_id).await?;
    Ok((doc, project_id))
}

/// The editor can show the full record. After revocation, give the
/// caller only enough to retire its active run. A narrow grant must
/// also exclude file-wide verification and unrelated layer names.
fn receipt(mut info: RunInfo) -> Value {
    match info.grant.map(|g| g.read_scope) {
        None => {
            return json!({"runId":info.run_id, "status":info.status, "error":READ_CHANGED,
                "stoppedEarly":info.stopped_early.map(|_| READ_CHANGED)});
        }
        Some(crate::policy::ReadScope::File) => {}
        Some(_) => info.verification = None,
    }
    json!(info)
}

async fn agent_status(doc: &OpenDoc, run_id: &str) -> Result<RunInfo, CommandError> {
    let mut state = doc.state.lock().await;
    let crate::docs::DocState { runs, meta_dir, .. } = &mut *state;
    if let Some(entry) = runs.get_mut(run_id).filter(|e| e.info.is_external()) {
        let current = entry.current_policy(meta_dir).is_some();
        let mut info = entry.info.clone();
        if !current {
            info.revoke_access();
        }
        return Ok(info);
    }
    let log = state.runs_log.clone();
    let dir = state.meta_dir.clone();
    drop(state);
    let mut info = crate::runs::latest_receipt(&log, run_id, &doc.project_id)
        .map(|r| r.run)
        .filter(RunInfo::is_external)
        .ok_or_else(|| gone("no such external run"))?;
    if info.grant.and_then(|g| g.current(&dir)).is_none() {
        info.revoke_access();
    }
    Ok(info)
}

/// Never send the editor's private transcript or the initial document context.
pub async fn status(
    State(app): State<AppState>,
    Path((file_id, run_id)): Path<(String, String)>,
) -> ApiResult<Json<Value>> {
    let (doc, _) = open(&app, &file_id).await?;
    let info = agent_status(&doc, &run_id).await?;
    Ok(Json(json!({"run":receipt(info)})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaitingQuery {
    agent: String,
}

/// `GET /api/files/:fileId/runs?agent=`: the suggestions of that agent it may go on with.
pub async fn waiting(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Query(query): Query<WaitingQuery>,
) -> ApiResult<Json<Value>> {
    let (doc, _) = open(&app, &file_id).await?;
    let model = format!("external:{}", query.agent.trim());
    let st = doc.state.lock().await;
    let readable = |entry: &&RunEntry| entry.info.grant.is_some_and(|grant| grant.current(&st.meta_dir).is_some());
    let mine = st.runs.values().filter(|entry| entry.may_carry_on(&model).is_ok()).filter(readable);
    Ok(Json(json!({ "runs": mine.map(|entry| receipt(entry.info.clone())).collect::<Vec<_>>() })))
}

/// `POST /api/files/:fileId/runs`. An attached agent gets the answer as one JSON line on a response
/// that stays open while the run works ([`Link`]).
pub async fn start(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Json(body): Json<StartBody>,
) -> ApiResult<Response> {
    let (doc, project_id) = open(&app, &file_id).await?;
    let Started { run_id, session_id, context, run, link } = app.ai.start_external(doc, &project_id, body).await?;
    let answer = json!({ "runId": run_id, "sessionId": session_id, "context": context, "run": receipt(run) });
    let Some(link) = link else { return Ok((StatusCode::CREATED, Json(answer)).into_response()) };
    let line = stream::iter([Ok::<_, Infallible>(format!("{answer}\n"))]);
    let held = stream::once(link.released()).map(|()| Ok(String::new()));
    let kind = [(header::CONTENT_TYPE, "application/x-ndjson")];
    Ok((StatusCode::CREATED, kind, Body::from_stream(line.chain(held))).into_response())
}

/// `POST /api/files/:fileId/runs/:runId/calls`
pub async fn calls(
    State(app): State<AppState>,
    Path((file_id, run_id)): Path<(String, String)>,
    Json(body): Json<CallsBody>,
) -> ApiResult<Json<Value>> {
    let (doc, _) = open(&app, &file_id).await?;
    let (results, run) = app.ai.external_calls(&doc, &run_id, body.calls).await?;
    Ok(Json(json!({ "results": results, "run": receipt(run) })))
}

/// `POST /api/files/:fileId/runs/:runId/finish`
pub async fn finish(
    State(app): State<AppState>,
    Path((file_id, run_id)): Path<(String, String)>,
    Json(body): Json<FinishBody>,
) -> ApiResult<Json<Value>> {
    let (doc, _) = open(&app, &file_id).await?;
    let run = app.ai.external_finish(&doc, &run_id, &body).await?;
    Ok(Json(json!({ "run": receipt(run) })))
}

/// `POST /api/files/:fileId/runs/:runId/{accept,reject,cancel}`
pub async fn review(
    State(app): State<AppState>,
    Path((file_id, run_id, decision)): Path<(String, String, String)>,
    body: Option<Json<ReviewBody>>,
) -> ApiResult<Json<Value>> {
    if !matches!(decision.as_str(), "accept" | "reject" | "cancel") {
        return Err(ApiError::not_found("no such endpoint"));
    }
    let only = body.and_then(|Json(b)| b.only);
    if decision == "cancel" && only.is_some() {
        return Err(ApiError::bad_request("cancel takes no only"));
    }
    let (doc, _) = open(&app, &file_id).await?;
    let run = app.ai.external_review(&doc, &run_id, &decision, only).await?;
    Ok(Json(json!({ "run": receipt(run) })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reservations_count_preparing_runs_and_release_on_drop_independently_per_file() {
        let mut registry = ExternalRegistry::default();
        let mut held: Vec<_> = (0..MAX_RUNS_PER_FILE).map(|_| registry.reserve("first").unwrap()).collect();
        let _other = registry.reserve("second").unwrap();
        assert_eq!(registry.reserve("first").unwrap_err().code, "too_many_runs");
        held.pop();
        let _retry = registry.reserve("first").unwrap();
        assert_eq!(registry.slots.len(), MAX_RUNS_PER_FILE + 1);
    }

    /// A run on a new file, started by an agent that keeps its connection.
    struct Running {
        app: AppState,
        doc: Arc<OpenDoc>,
        id: String,
        link: Option<Link>,
        _dir: tempfile::TempDir,
    }

    impl Running {
        async fn start() -> Running {
            let dir = tempfile::tempdir().unwrap();
            let app = AppState::open(dir.path()).await.unwrap();
            let project = app.ws.create_project("Shop", "").await.unwrap();
            let file = app.ws.create_file(&project.id, None).await.unwrap();
            let doc = app.hub.open(&file.id).await.unwrap();
            let body = json!({"agent":{"name":"test"},"prompt":"Draw","attached":true});
            let body = serde_json::from_value(body).unwrap();
            let Started { run_id, link, .. } = app.ai.start_external(doc.clone(), &project.id, body).await.unwrap();
            Running { app, doc, id: run_id, link, _dir: dir }
        }

        /// The lease a batch of calls holds while it works.
        async fn batch(&self) -> tokio::sync::OwnedMutexGuard<ExternalRun> {
            let handle = self.app.ai.external.lock().unwrap().runs[&self.id].handle.clone();
            handle.lock_owned().await
        }

        /// Add a screen as a batch does before it is published.
        fn draw(&self, batch: &mut ExternalRun) {
            let call = ToolCallBody { name: "frame_create".into(), input: json!({"device":"phone"}) };
            let (registry, tools) = (&self.app.ai.registry, &self.app.ai.tools);
            let ExternalRun { cfg, draft, ids, spent, .. } = &mut *batch;
            let draft = draft.as_mut().unwrap();
            let done = call_tool(registry, tools, cfg, draft, ids, spent, &call.name, &call.input);
            assert!(done.ok, "{}", done.result);
            batch.answer(&call, done);
        }

        async fn status(&self) -> RunStatus {
            run_info(&self.doc, &self.id).await.unwrap().status
        }

        /// The run's status once it is over.
        async fn ended(&self) -> RunStatus {
            tokio::time::timeout(std::time::Duration::from_secs(60), async {
                while self.status().await == RunStatus::Running {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("the run ends");
            self.status().await
        }
    }

    /// The old stint's cleanup and watcher can come after the run works again.
    #[tokio::test]
    async fn the_end_of_one_stint_leaves_the_next_one_alone() {
        let run = Running::start().await;
        let ai = &run.app.ai;
        let mut batch = run.batch().await;
        let old = tokio::sync::OwnedMutexGuard::mutex(&batch).clone();
        run.draw(&mut batch);
        drop(batch);
        let done = serde_json::from_value(json!({"summary":"Drew it.","remaining":["Copy"]})).unwrap();
        assert_eq!(ai.external_finish(&run.doc, &run.id, &done).await.unwrap().status, RunStatus::AwaitingReview);
        let body = json!({"agent":{"name":"test"},"prompt":"Go on","attached":true,"continues":run.id});
        let project = run.doc.project_id.clone();
        let next = ai.start_external(run.doc.clone(), &project, serde_json::from_value(body).unwrap()).await.unwrap();

        forget(&ai.external, &*old.lock().await);
        assert!(ai.external.lock().unwrap().holds(&run.id));
        let (_over, finished) = watch::channel(());
        let late = std::future::ready(());
        let runs = Arc::downgrade(&ai.external);
        super::watch(runs, ai.sessions.clone(), ai.comments.clone(), Default::default(), old, finished, late).await;
        assert_eq!(run.status().await, RunStatus::Running);
        run.draw(&mut *run.batch().await);
        drop(next.link);
        assert_eq!(run.ended().await, RunStatus::AwaitingReview);
        let steps = run_info(&run.doc, &run.id).await.unwrap().step_count;
        assert_eq!(steps, 3, "both drawings and the finish between them");
    }

    #[tokio::test]
    async fn an_agent_that_cancels_its_run_releases_the_watcher_and_the_draft() {
        let run = Running::start().await;
        let work = Arc::downgrade(&run.app.ai.external.lock().unwrap().runs[&run.id].handle);
        // Cancellation must signal a batch under way and close the publication path immediately.
        let mut batch = run.batch().await;
        run.app.ai.external_review(&run.doc, &run.id, "cancel", None).await.unwrap();
        assert!(batch.cfg.stop.requested());
        assert_eq!(batch.publish().await.unwrap_err().code, "invalid_state");
        drop(batch);
        tokio::time::timeout(std::time::Duration::from_secs(60), async {
            while work.strong_count() != 0 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("cancel must release the draft");
    }

    /// Even the first batch, which nobody has seen yet, and whatever the agent asks afterwards.
    #[tokio::test]
    async fn a_persons_stop_keeps_the_work() {
        let run = Running::start().await;
        let mut batch = run.batch().await;
        run.draw(&mut batch);
        run.app.ai.cancel(&run.doc, &run.id).await.unwrap();
        let cancel = async || run.app.ai.external_review(&run.doc, &run.id, "cancel", None).await.unwrap_err();
        assert_eq!(cancel().await.code, "invalid_state", "it is stopping");
        drop(batch);
        assert_eq!(run.ended().await, RunStatus::AwaitingReview);
        assert_eq!(cancel().await.code, "policy", "it waits for a person");
        assert_eq!(run.status().await, RunStatus::AwaitingReview);

        // With nothing staged there is nothing to keep.
        let idle = Running::start().await;
        idle.app.ai.cancel(&idle.doc, &idle.id).await.unwrap();
        assert_eq!(idle.ended().await, RunStatus::Cancelled);
    }

    /// An agent killed during a call never hears its answer, and nobody else publishes it.
    #[tokio::test]
    async fn a_disconnect_publishes_the_last_batch() {
        let mut run = Running::start().await;
        let mut tab = run.app.hub.join(&run.doc).await.events;
        let mut batch = run.batch().await;
        run.draw(&mut batch);
        run.link = None;
        drop(batch);
        assert_eq!(run.ended().await, RunStatus::AwaitingReview);
        let mut seen = 0;
        while let Ok(event) = tab.try_recv() {
            if let crate::docs::DocEvent::Message(m) = &*event
                && m["type"] == "ai.draft"
            {
                assert!(m["from"].as_u64().unwrap() as usize <= seen, "a tab can't fill a gap: {m}");
                seen = m["from"].as_u64().unwrap() as usize + m["ops"].as_array().unwrap().len();
            }
        }
        assert!(seen > 0, "the tab has the screen");
    }
}
