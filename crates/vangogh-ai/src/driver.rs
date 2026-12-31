//! The turn driver both agent loops share (the design agent, [`crate::agent`], and the code
//! agent, [`crate::code`]): it owns the conversation and everything about a model turn — the
//! request, accounting, a truncated response's continuation, server-side tools, an approved
//! research budget, and how the run stops. The loops own only what their tools do.
//!
//! Every way a run ends is a [`Stop`], and none of them throws the run's work away: a provider
//! that fails mid-run ends it with [`Stop::Failed`], keeping what was staged
//! (`docs/research/16-harness-plan.md` § 2).

use crate::agent::{Closing, RequestStat, RunConfig, RunEvent, RunOutcome, Step, Stop};
use crate::completion::Effect;
use crate::history::without_tool_pictures;
use crate::messages::{Message, Request, Role, StreamEvent, ToolDef, ToolUse, Usage};
use crate::provider::{Close, Provider, SendCtx};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tracing::Instrument;

mod input;
use crate::messages::PROJECT_CONTEXT_TITLE;

/// A standalone user message starts another run during history trimming.
/// Keep updates with the active prompt or after its paired tool results.
fn steered(messages: &mut Vec<Message>, text: String, on_event: &mut (dyn FnMut(RunEvent) + Send)) {
    if let Some(last) = messages.last_mut().filter(|m| m.role == Role::User) {
        last.content.push(json!({"type":"text","text":text}));
    } else {
        messages.push(Message::user_text(&text));
    }
    on_event(RunEvent::Steered(text));
}

/// How long a reply that started within a research run's time may still take to end.
const TURN_GRACE: Duration = Duration::from_secs(180);
/// The share of its time after which a research run is told to bring the work to a clean end.
const WRAP_UP_AT: f64 = 0.8;

pub(crate) struct Driver<'a> {
    provider: &'a Provider,
    cfg: &'a RunConfig,
    system: String,
    tools: Vec<ToolDef>,
    /// The session's earlier conversation (replayed for providers that keep none).
    history: Vec<Message>,
    /// Included only in outbound copies, including the closing exchange.
    personal: Option<Value>,
    /// This run's conversation so far.
    pub messages: Vec<Message>,
    /// Results omitted from live continuations, indexed by the user message
    /// they belong to. Only allocated when a transport discards a cut call.
    deferred_results: Vec<(usize, Vec<Value>)>,
    pub out: RunOutcome,
    tag: String,
    web: bool,
    pub started: Instant,
    /// The newest reply's usage and model: the conversation's context use as of now.
    last_reply: Option<(Usage, Option<String>)>,
    /// This run's web evidence, including native tools and vanGogh's own page reads.
    pub research_spent: crate::research::Spent,
    /// The model was told to wrap up ([`Driver::wrap_up`]).
    wrap_up_sent: bool,
    /// The pictures the runtime has finished, being saved with the project's assets. Each save is a task
    /// of its own: stopping the run doesn't cut it off.
    pictures: Vec<tokio::task::JoinHandle<Result<(), String>>>,
}

impl<'a> Driver<'a> {
    /// `first` is the run's first message; `context` is what the run log keeps of it.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        provider: &'a Provider,
        cfg: &'a RunConfig,
        tag: String,
        web: bool,
        system: String,
        tools: Vec<ToolDef>,
        mut first: Message,
        context: String,
    ) -> Driver<'a> {
        let mut history = crate::history::for_replay(&cfg.history);
        provider.prepare_replay(&mut history);
        let mut warnings = vec![];
        if cfg.project_dir.is_some()
            && let Some(authored) = cfg.user_prompt_bytes
            && provider.capabilities().authored_input
        {
            input::separate(&mut history, &mut first, authored, &mut warnings);
        }
        Driver {
            provider,
            cfg,
            system,
            tools,
            history,
            personal: cfg.personal.as_ref().map(|defaults| {
                let data = defaults.quoted();
                if provider.capabilities().authored_input {
                    input::document(&data)
                } else {
                    json!({"type":"text","text":data})
                }
            }),
            messages: vec![first],
            deferred_results: Vec::new(),
            out: RunOutcome {
                reported_model: None,
                stop: Stop::EndTurn,
                summary: None,
                text: String::new(),
                steps: vec![],
                usage: Usage::default(),
                turns: 0,
                session_id: cfg.session.clone(),
                warnings,
                usage_windows: vec![],
                context_use: None,
                context,
                snapshots: 0,
                snapshot_pixels: 0,
                messages: vec![],
                requests: vec![],
                first_change_ms: None,
                closing: None,
            },
            tag,
            web,
            started: Instant::now(),
            last_reply: None,
            research_spent: Default::default(),
            wrap_up_sent: false,
            pictures: vec![],
        }
    }

    fn request(&self, max_tokens: u32, output_config: Option<Value>) -> Request {
        Request {
            model: self.cfg.model.clone(),
            max_tokens,
            system: Some(self.system.clone()),
            messages: self.unsent(),
            tools: self.tools.clone(),
            stream: true,
            output_config,
        }
    }

    /// What the provider has yet to see: the whole conversation, or only the newest message when it
    /// holds its turn open ([`crate::provider::Capabilities::holds_turn`]).
    fn unsent(&self) -> Vec<Message> {
        let runtime = self.provider.capabilities();
        match self.messages.as_slice() {
            [_, .., newest] if runtime.holds_turn => vec![newest.clone()],
            run => conversation(&self.history, run, self.personal.as_ref(), runtime.holds_pictures),
        }
    }

    /// The time a person approved for a research run. Every other run works until it is done.
    fn time_limit(&self) -> Option<Duration> {
        self.cfg.research.as_ref().map(|r| r.budget.time())
    }

    /// Release any active work for this run at the provider.
    async fn stop_provider(&self) {
        match tokio::time::timeout(Duration::from_secs(2), self.provider.cancel(&self.tag)).await {
            Ok(Ok(_)) => {}
            Ok(Err(e)) => tracing::warn!(run = %self.cfg.run_id, "stopping the provider's work failed: {e}"),
            Err(_) => tracing::warn!(run = %self.cfg.run_id, "stopping the provider's work timed out"),
        }
    }

    /// Ask the model for its next response. `Some(calls)`: the tool calls to run, then answer
    /// with [`Driver::answer`]. `None`: the run stops here ([`RunOutcome::stop`] says why).
    pub async fn next(&mut self, on_event: &mut (dyn FnMut(RunEvent) + Send)) -> Option<Vec<ToolUse>> {
        let stop = &self.cfg.stop;
        let over_limit = tokio::sync::Notify::new();
        let calls = tokio::select! {
            biased;
            _ = stop.interrupted() => {
                self.out.stop = Stop::Interrupted;
                return None;
            }
            _ = over_limit.notified() => None,
            next = self.next_response(on_event, &over_limit) => next,
        };
        // The calls that came with them can already look for them.
        self.pictures_saved().await;
        if let Some(why) = self.web_limit() {
            if let Some(calls) = calls.filter(|c| !c.is_empty()) {
                self.answer(calls.iter().map(|c| skipped(c, &why)).collect());
            }
            self.out.stop = Stop::Budget(why);
            return None;
        }
        calls
    }

    /// Once a research run has used [`WRAP_UP_AT`] of its time, tell the model, once, with the next
    /// tool results, so it ends the work cleanly instead of being stopped partway.
    pub fn wrap_up(&mut self, results: &mut Vec<Value>) {
        let Some(limit) = self.time_limit() else { return };
        let used = self.started.elapsed();
        if self.wrap_up_sent || used < limit.mul_f64(WRAP_UP_AT) {
            return;
        }
        self.wrap_up_sent = true;
        results.push(json!({"type": "text", "text": format!(
            "Time note from vanGogh: about {} of this run's approved time is left. Bring the work to a clean \
             stopping point now, then call finish with a summary of what is done and what is left for a \
             follow-up. Do not start new work.",
            duration_words(limit.saturating_sub(used))
        )}));
    }

    fn web_limit(&self) -> Option<String> {
        self.cfg.research.as_ref().and_then(|r| self.research_spent.over(&r.budget))
    }

    async fn next_response(
        &mut self,
        on_event: &mut (dyn FnMut(RunEvent) + Send),
        over_limit: &tokio::sync::Notify,
    ) -> Option<Vec<ToolUse>> {
        loop {
            let limit = self.time_limit();
            if let Some(limit) = limit.filter(|limit| self.started.elapsed() >= *limit) {
                self.out.stop = Stop::Budget(format!("ran for its time limit of {}", duration_words(limit)));
                return None;
            }
            if let Err(reason) = self.cfg.authorize_project().await {
                self.out.stop = Stop::Failed(reason);
                return None;
            }
            let req = self.request(self.cfg.max_tokens, self.cfg.output_config());
            // Only the very first request may continue an earlier session; within a run the
            // adapter recognises its own history.
            let session = if self.out.requests.is_empty() { self.cfg.session.as_deref() } else { None };
            let request_started = Instant::now();
            let ctx = SendCtx { cwd: self.cfg.project_dir.as_deref(), session, tag: Some(&self.tag), web: self.web };
            let span = tracing::debug_span!("model_request", run = %self.cfg.run_id, turn = self.out.turns);
            let assets = self.cfg.assets.as_ref().filter(|_| crate::agent::takes_pictures(self.cfg));
            let mut notify = |e| match e {
                StreamEvent::ReportedModel(model) => self.out.reported_model = Some(model),
                StreamEvent::Steered(text) => steered(&mut self.messages, text, on_event),
                StreamEvent::TextDelta(t) => on_event(RunEvent::Text(t)),
                StreamEvent::ToolUseStarted { name, native, .. } => on_event(RunEvent::ToolStarted { name, native }),
                StreamEvent::Thinking => on_event(RunEvent::Thinking),
                // Preserve completed effects even if the turn later fails or times out.
                StreamEvent::Native { name, action, ok, summary, web, picture } => {
                    if let Some((file, assets)) = picture.zip(assets.cloned()) {
                        let run = self.cfg.run_id.clone();
                        self.pictures.push(tokio::spawn(async move {
                            // A cancelled run has nobody left to show its warning to.
                            assets
                                .save_picture(file)
                                .await
                                .inspect_err(|e| tracing::warn!(%run, "a generated picture could not be saved: {e}"))
                        }));
                    }
                    let mut result = String::new();
                    if let Some(web) = web {
                        result = self.research_spent.record(web);
                        if self.cfg.research.as_ref().is_some_and(|r| self.research_spent.over(&r.budget).is_some()) {
                            over_limit.notify_one();
                        }
                    }
                    self.out.steps.push(Step {
                        effect: Effect::Native(action.clone()),
                        tool: name.clone(),
                        input: Value::Null,
                        ok,
                        result,
                        summary: summary.clone(),
                    });
                    let native = Some(action);
                    on_event(RunEvent::ToolFinished { name, native, ok, summary, changed: vec![], ops: vec![] });
                }
            };
            let reply = self.provider.send(&req, ctx, &mut notify).instrument(span);
            // The limit is checked between replies: one that is under way gets time to end.
            let sent = match limit {
                Some(limit) => {
                    tokio::time::timeout(limit.saturating_sub(self.started.elapsed()) + TURN_GRACE, reply).await
                }
                None => Ok(reply.await),
            };
            let turn = match sent {
                Ok(Ok(turn)) => turn,
                Ok(Err(e)) => {
                    tracing::warn!(run = %self.cfg.run_id, "AI run failed: {e}");
                    self.out.stop = Stop::Failed(e.to_string());
                    return None;
                }
                Err(_) => {
                    self.out.stop = Stop::Budget(format!(
                        "its reply ran {} past the run's time limit of {}",
                        duration_words(TURN_GRACE),
                        duration_words(limit.unwrap_or_default()),
                    ));
                    return None;
                }
            };
            // A tool exchange may continue the current model turn.
            if !turn.continued {
                self.out.turns += 1;
            }
            self.out.usage.add(&turn.usage);
            self.out.requests.push(RequestStat::of(request_started, &turn.usage, false));
            if turn.model.is_some() {
                self.out.reported_model = turn.model.clone();
            }
            self.last_reply = Some((turn.context_usage.as_ref().unwrap_or(&turn.usage).clone(), turn.model.clone()));
            turn.append_text(&mut self.out.text);
            if turn.session_id.is_some() {
                self.out.session_id = turn.session_id.clone();
            }
            self.out.warnings.extend(turn.warnings.iter().cloned());
            if !turn.usage_windows.is_empty() {
                self.out.usage_windows = turn.usage_windows.clone();
            }
            self.messages.push(Message { role: Role::Assistant, content: turn.content.clone() });
            if turn.kind == crate::messages::TurnKind::Truncated {
                self.continue_truncated(&turn)?;
                if self.web_limit().is_some() {
                    return None;
                }
                continue;
            }
            // A completed response may arrive in the same poll as its final web
            // action. Keep its usage, and never start another task past the limit.
            if self.web_limit().is_some() {
                return Some(turn.tool_uses());
            }
            let calls = turn.tool_uses();
            if turn.kind != crate::messages::TurnKind::Tools || calls.is_empty() {
                self.out.stop = Stop::EndTurn;
                return None;
            }
            return Some(calls);
        }
    }

    /// Wait until the finished pictures are in the project's assets, or say why one isn't.
    async fn pictures_saved(&mut self) {
        for save in std::mem::take(&mut self.pictures) {
            if let Err(e) = save.await.unwrap_or_else(|e| Err(e.to_string())) {
                self.out.warnings.push(format!("A generated picture could not be saved. {e}"));
            }
        }
    }

    /// Never execute an incomplete turn. Preserve the transport's prefix until
    /// closing, then pair any discarded calls before saving the transcript.
    fn continue_truncated(&mut self, turn: &crate::messages::Turn) -> Option<()> {
        let discarded = self.provider.capabilities().drops_truncated_calls;
        let mut ids = std::collections::HashSet::new();
        let mut names = Vec::new();
        let mut content = Vec::new();
        for call in turn.content.iter().filter(|b| b["type"] == "tool_use") {
            let Some(id) = call["id"].as_str().filter(|id| !id.trim().is_empty() && ids.insert(*id)) else {
                // No valid result can be addressed to an ambiguous ID. Keep
                // earlier exchanges and prose, without an orphaned tool use.
                let reply = self.messages.last_mut().unwrap();
                reply.content.retain(|b| b["type"] != "tool_use");
                if reply.content.is_empty() {
                    self.messages.pop();
                }
                self.out.session_id = None;
                self.out.stop =
                    Stop::Failed("The runtime returned a truncated call with a missing or duplicate ID.".into());
                return None;
            };
            if discarded {
                names.push(call["name"].as_str().unwrap_or("unnamed tool"));
            }
            content.push(json!({
                "type": "tool_result", "tool_use_id": id, "is_error": true,
                "content": "Not executed: the response reached the provider's output limit. Send this tool call again in full."
            }));
        }
        let mut text = "Continue the unfinished task from where you stopped. The previous response reached the provider's output limit; do not repeat completed edits.".to_owned();
        if discarded && !content.is_empty() {
            self.deferred_results.push((self.messages.len(), std::mem::take(&mut content)));
            text.push_str(&format!(
                " Your last tool call ({}) was cut off and not executed; send it again in full, or in smaller parts.",
                names.join(", ")
            ));
        }
        content.push(json!({"type": "text", "text": text}));
        self.answer(content);
        Some(())
    }

    /// Answer the last response's tool calls (one `tool_result` per call, in order).
    pub fn answer(&mut self, results: Vec<Value>) {
        self.messages.push(Message { role: Role::User, content: results });
    }

    /// The model finished (its `finish` was accepted): the run stops, and a provider that keeps a
    /// conversation gets the request that closes it ([`Closing`]), sent later by the caller.
    pub fn finish(&mut self) {
        self.out.stop = Stop::Finished;
        if self.provider.needs_closing() {
            self.out.closing = Some(Closing {
                project_context: self.cfg.project_context.clone(),
                cwd: self.cfg.project_dir.clone(),
                // A project finish acknowledges a tool on the existing CLI
                // process. Keep its request shape, including reasoning and
                // token settings. A standalone wrap-up can be a short reply.
                request: if self.cfg.project_dir.is_some() && self.provider.capabilities().authored_input {
                    self.request(self.cfg.max_tokens, self.cfg.output_config())
                } else {
                    self.request(200, None)
                },
                tag: self.tag.clone(),
                web: self.web,
            });
        }
    }

    /// The run's outcome, with the conversation's context use as of its last reply.
    pub async fn end(mut self, on_event: &mut (dyn FnMut(RunEvent) + Send)) -> RunOutcome {
        self.pictures_saved().await;
        // A research run may exhaust its budget while the provider is still waiting for
        // a tool response. User interruption is separately owned by the host.
        if matches!(self.out.stop, Stop::Budget(_) | Stop::Failed(_)) {
            self.stop_provider().await;
        }
        // A dynamic tool response would start another model generation. Once
        // finish succeeds, interrupt the native turn and collect final usage.
        if matches!(self.out.stop, Stop::Finished) && self.provider.capabilities().close == Close::Finalize {
            let mut notify = |event| {
                if let StreamEvent::Steered(text) = event {
                    // This arrived after the last tool result. It could not be acted on.
                    self.out.steps.push(Step {
                        effect: Default::default(),
                        tool: "pending_update".into(),
                        input: Value::Null,
                        ok: true,
                        result: String::new(),
                        summary: "Update received while closing. Still outstanding.".into(),
                    });
                    steered(&mut self.messages, text, on_event);
                }
            };
            match self.provider.finalize(&self.tag, &mut notify).await {
                Ok(turn) => {
                    if turn.model.is_some() {
                        self.out.reported_model = turn.model;
                    }
                    self.out.usage.add(&turn.usage);
                    if let Some(request) = self.out.requests.last_mut() {
                        request.add_usage(&turn.usage);
                    }
                    if let Some(usage) = turn.context_usage {
                        self.last_reply = Some((usage, self.out.reported_model.clone()));
                    }
                    if !turn.usage_windows.is_empty() {
                        self.out.usage_windows = turn.usage_windows;
                    }
                    self.out.warnings.extend(turn.warnings);
                }
                Err(e) => {
                    self.out.session_id = None;
                    self.out.stop = Stop::Failed(format!("The runtime could not confirm completion. {e}"));
                    self.out.warnings.push(format!(
                        "The runtime could not close the turn. The next message will use saved history. {e}"
                    ));
                }
            }
        }
        if !self.cfg.stop.requested()
            && let Some((usage, model)) = self.last_reply.take()
            && crate::context_use::tokens_in_context(&usage) > 0
        {
            let model = model.unwrap_or_else(|| self.cfg.model.clone());
            self.out.context_use = Some(crate::context_use::measure(self.provider, &usage, &model).await);
        }
        tracing::debug!(
            run = %self.cfg.run_id,
            stop = %self.out.stop.label(),
            turns = self.out.turns,
            requests = self.out.requests.len(),
            "run ended"
        );
        for (index, results) in self.deferred_results {
            self.messages[index].content.splice(..0, results);
        }
        self.provider.redact_history(&mut self.messages);
        crate::research::web::prepare_history(&mut self.messages, &mut self.out.steps);
        self.out.messages = self.messages;
        self.out
    }
}

/// "20 minutes", "3 minutes", "45 seconds": a limit as people say it.
pub(crate) fn duration_words(d: Duration) -> String {
    let secs = d.as_secs();
    if secs >= 60 && secs.is_multiple_of(60) {
        let m = secs / 60;
        format!("{m} minute{}", if m == 1 { "" } else { "s" })
    } else if secs >= 60 {
        format!("{:.0} minutes", d.as_secs_f64() / 60.0)
    } else {
        format!("{secs} seconds")
    }
}

/// Even a skipped tool must have a paired answer in saved conversation history.
pub(crate) fn skipped(call: &ToolUse, why: &str) -> Value {
    json!({
        "type": "tool_result", "tool_use_id": call.id,
        "content": [{ "type": "text", "text": format!("not run: the run stopped ({why})") }],
        "is_error": true,
    })
}

/// The conversation to send: the session's earlier turns, then this run's; consecutive messages
/// of one role become one (an earlier run that stopped mid-turn ends with tool results). A runtime
/// that `holds_pictures` gets only the newest message's.
fn conversation(history: &[Message], run: &[Message], personal: Option<&Value>, holds_pictures: bool) -> Vec<Message> {
    let mut out: Vec<Message> = Vec::with_capacity(history.len() + run.len());
    let newest = (history.len() + run.len()).saturating_sub(1);
    for (i, m) in history.iter().chain(run).enumerate() {
        if out.last().is_none_or(|last| last.role != m.role) {
            out.push(Message { role: m.role, content: Vec::with_capacity(m.content.len()) });
        }
        let content = &mut out.last_mut().unwrap().content;
        if i == history.len()
            && let Some(block) = personal
        {
            content.push(block.clone());
        }
        if holds_pictures && i < newest {
            content.extend(m.content.iter().map(without_tool_pictures));
        } else {
            content.extend(m.content.iter().cloned());
        }
    }
    out
}
