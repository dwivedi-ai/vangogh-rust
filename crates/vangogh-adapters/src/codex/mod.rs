//! Embedded Codex app-server. A native turn can yield multiple design calls.
//! Each stays on the same private connection while the agent edits the draft.
mod catalog;
mod controls;
mod diagnostics;
mod effects;
mod executable;
mod input;
mod limits;
mod login;
mod requests;
mod rpc;
mod session;
mod steering;
#[cfg(test)]
mod tests;

pub use catalog::{Catalog, check_auth};
pub use controls::install;
pub use session::compatible_session;
pub use steering::MAX_STEER_BYTES;

use crate::messages::{Request, StreamEvent, Turn, Usage};
use crate::provider::{ProviderError, SendCtx};
use executable::Executable;
use input::input_block;
use requests::{Callbacks, Inbox};
use rpc::Rpc;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

fn error(e: impl ToString) -> ProviderError {
    ProviderError::Native(format!("Codex: {}", e.to_string()))
}

struct Waiting {
    rpc: Rpc,
    rpc_id: Value,
    call_id: String,
}

enum Run {
    Active { stop: Arc<Notify>, steer: Option<steering::Sender> },
    Waiting(Box<Waiting>),
}

struct Active<'a> {
    codex: &'a Codex,
    tag: &'a str,
    stop: Arc<Notify>,
}

impl Drop for Active<'_> {
    fn drop(&mut self) {
        let mut runs = self.codex.runs.lock().unwrap();
        if matches!(runs.get(self.tag),Some(Run::Active { stop, .. }) if Arc::ptr_eq(stop,&self.stop)) {
            runs.remove(self.tag);
        }
    }
}

/// Releases a pending tool exchange on every exit, including a cancelled run future.
pub(crate) struct RunGuard<'a>(pub &'a Codex, pub &'a str);
impl Drop for RunGuard<'_> {
    fn drop(&mut self) {
        self.0.cancel(self.1);
    }
}

pub struct Codex {
    binary: PathBuf,
    inbox: Inbox,
    runs: Mutex<HashMap<String, Run>>,
    catalog: tokio::sync::Mutex<Option<Box<catalog::Cached>>>,
    login: tokio::sync::Mutex<Option<login::Login>>,
    login_error: Mutex<Option<String>>,
    windows: Mutex<HashMap<String, u64>>,
    metered: Mutex<catalog::Metered>,
}

impl Default for Codex {
    fn default() -> Self {
        Self {
            inbox: Inbox::default(),
            binary: PathBuf::from("codex"),
            runs: Default::default(),
            catalog: Default::default(),
            login: Default::default(),
            login_error: Default::default(),
            windows: Default::default(),
            metered: Default::default(),
        }
    }
}

impl std::fmt::Debug for Codex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Codex")
    }
}

impl Codex {
    pub fn with_binary(binary: PathBuf) -> Self {
        Self { binary, ..Default::default() }
    }
    pub fn pending(&self, tag: &str) -> Vec<Value> {
        self.inbox.list(tag)
    }
    pub fn reply(&self, tag: &str, id: &str, result: Value) -> bool {
        self.inbox.reply(tag, id, result)
    }

    pub fn cancel(&self, tag: &str) -> usize {
        let Some(run) = self.runs.lock().unwrap().remove(tag) else { return 0 };
        if let Run::Active { stop, .. } = run {
            stop.notify_one();
        }
        1
    }

    /// A successful finish is terminal for vanGogh. Supplying a tool result
    /// would give Codex another generation and could run more native tools.
    /// Interrupt instead, then wait for the last usage and rollout commit.
    pub(crate) async fn finish(
        &self,
        tag: &str,
        notify: &mut (dyn FnMut(StreamEvent) + Send),
    ) -> Result<Turn, ProviderError> {
        let Some(Run::Waiting(waiting)) = self.runs.lock().unwrap().remove(tag) else {
            return Err(error("no pending Codex finish tool"));
        };
        let mut rpc = waiting.rpc;
        let mut turn = rpc.turn(true);
        tokio::time::timeout(Duration::from_secs(5), async {
            rpc.callbacks = None;
            let params = rpc.active.clone().ok_or_else(|| error("missing active turn"))?;
            rpc.call_observing("turn/interrupt", params, notify).await?;
            loop {
                let msg = match rpc.early.pop_front() {
                    Some(msg) => msg,
                    None => rpc.next().await?,
                };
                if rpc.steering.resolve(&msg, notify) {
                    continue;
                }
                let p = &msg["params"];
                if rpc.active.as_ref().is_some_and(|active| !belongs_to_turn(active, p)) {
                    continue;
                }
                match msg["method"].as_str() {
                    Some("model/rerouted") => {
                        rpc.reroute(p, &mut turn)?;
                    }
                    Some("thread/tokenUsage/updated") => self.observe_tokens(&mut rpc, &mut turn, &p["tokenUsage"]),
                    Some("account/rateLimits/updated") => self.observe_limits(&mut turn, &p["rateLimits"]),
                    Some("turn/completed") => {
                        rpc.active = None;
                        if !matches!(p["turn"]["status"].as_str(), Some("interrupted" | "completed"))
                            || p["turn"]["error"].is_object()
                        {
                            return Err(diagnostics::failure("turn", &p["turn"]["error"]));
                        }
                        return Ok(turn);
                    }
                    _ => {}
                }
            }
        })
        .await
        .map_err(|_| error("Codex took too long to close its turn"))?
    }

    pub async fn send(
        &self,
        req: &Request,
        tag: &str,
        notify: &mut (dyn FnMut(StreamEvent) + Send),
    ) -> Result<Turn, ProviderError> {
        self.send_in(req, SendCtx { web: true, ..Default::default() }, tag, notify).await
    }

    pub(crate) async fn send_in(
        &self,
        req: &Request,
        ctx: SendCtx<'_>,
        tag: &str,
        notify: &mut (dyn FnMut(StreamEvent) + Send),
    ) -> Result<Turn, ProviderError> {
        let active = Active { codex: self, tag, stop: Arc::new(Notify::new()) };
        let waiting = {
            let mut runs = self.runs.lock().unwrap();
            if matches!(runs.get(tag), Some(Run::Active { .. })) {
                return Err(error("a Codex request is already active for this run"));
            }
            match runs.insert(tag.into(), Run::Active { stop: active.stop.clone(), steer: None }) {
                Some(Run::Waiting(previous)) => Some(previous),
                _ => None,
            }
        };
        tokio::select! {
            biased;
            _=active.stop.notified()=>Err(error("turn interrupted")),
            result=self.exchange(req,ctx,&active,waiting,notify)=>result,
        }
    }

    async fn exchange(
        &self,
        req: &Request,
        ctx: SendCtx<'_>,
        active: &Active<'_>,
        waiting: Option<Box<Waiting>>,
        notify: &mut (dyn FnMut(StreamEvent) + Send),
    ) -> Result<Turn, ProviderError> {
        let continued = waiting.is_some();
        let mut rpc = if let Some(mut w) = waiting {
            let result = req
                .messages
                .last()
                .and_then(|m| m.content.iter().find(|b| b["tool_use_id"] == w.call_id))
                .ok_or_else(|| error("missing result for the pending design tool"))?;
            let mut items = Vec::new();
            for b in result["content"].as_array().ok_or_else(|| error("invalid tool result"))? {
                items.push(input_block(b, true)?);
            }
            // Notices and steering can accompany a result. The native continuation
            // takes one content list. Do not discard the host notice or send other tools' results.
            for block in req.messages.last().into_iter().flat_map(|m| &m.content) {
                if block["type"] == "text" {
                    items.push(input_block(block, true)?);
                }
            }
            w.rpc
                .write(json!({"id":w.rpc_id,"result":{"success":result["is_error"] != true,"contentItems":items}}))
                .await?;
            w.rpc
        } else {
            self.begin(req, ctx, active.tag, notify).await?
        };
        {
            let mut runs = self.runs.lock().unwrap();
            let Some(Run::Active { stop, steer }) = runs.get_mut(active.tag) else {
                return Err(error("turn interrupted"));
            };
            if !Arc::ptr_eq(stop, &active.stop) {
                return Err(error("turn interrupted"));
            }
            *steer = Some(rpc.steering.listen());
        }
        let mut turn = rpc.turn(continued);
        loop {
            let msg = match rpc.early.pop_front() {
                Some(msg) => msg,
                None => rpc.next().await?,
            };
            if rpc.steering.resolve(&msg, notify) {
                continue;
            }
            let p = &msg["params"];
            // Child agents share this private stream. Route their requests and
            // effects normally, but only the initiating turn owns the answer.
            let method = msg["method"].as_str();
            if (matches!(
                method,
                Some(
                    "turn/completed"
                        | "error"
                        | "thread/tokenUsage/updated"
                        | "item/agentMessage/delta"
                        | "model/rerouted"
                        | "warning"
                        | "guardianWarning"
                        | "configWarning"
                )
            ) || (method == Some("item/completed") && p["item"]["type"] == "agentMessage"))
                && rpc.active.as_ref().is_some_and(|active| !belongs_to_turn(active, p))
            {
                continue;
            }
            match method {
                Some("model/rerouted") => {
                    let model = rpc.reroute(p, &mut turn)?;
                    notify(StreamEvent::ReportedModel(model));
                }
                Some(kind @ ("warning" | "guardianWarning" | "configWarning")) => {
                    let warning = diagnostics::warning(kind, p);
                    if !turn.warnings.iter().any(|w| w == warning) {
                        turn.warnings.push(warning.into());
                    }
                }
                Some("item/tool/call") => {
                    let id = p["callId"].as_str().ok_or_else(|| error("missing tool call id"))?.to_owned();
                    let name = p["tool"].as_str().ok_or_else(|| error("missing tool name"))?;
                    if name == "finish" && rpc.active.as_ref().is_some_and(|active| !belongs_to_turn(active, p)) {
                        // A delegated task can work in the same draft, but the parent
                        // decides when the entire design run is ready to finish.
                        rpc.write(json!({"id":msg["id"], "result":{"success":false, "contentItems":[
                            {"type":"inputText","text":"Return your findings to the parent. Only it can finish this run."}
                        ]}})).await?;
                        continue;
                    }
                    notify(StreamEvent::ToolUseStarted { id: id.clone(), name: name.into(), native: None });
                    turn.content.push(json!({"type":"tool_use","id":id,"name":name,"input":p["arguments"]}));
                    turn.kind = crate::messages::TurnKind::Tools;
                    let mut runs = self.runs.lock().unwrap();
                    if !matches!(runs.get(active.tag),Some(Run::Active{stop, ..}) if Arc::ptr_eq(stop,&active.stop)) {
                        return Err(error("turn interrupted"));
                    }
                    rpc.steering.suspend();
                    let waiting = Waiting { rpc, rpc_id: msg["id"].clone(), call_id: id };
                    runs.insert(active.tag.into(), Run::Waiting(Box::new(waiting)));
                    return Ok(turn);
                }
                Some("item/agentMessage/delta") => {
                    if let Some(s) = p["delta"].as_str() {
                        notify(StreamEvent::TextDelta(s.into()));
                    }
                }
                Some("item/completed") if p["item"]["type"] == "agentMessage" => {
                    turn.content.push(json!({"type":"text","text":p["item"]["text"]}));
                }
                Some("item/started" | "item/fileChange/patchUpdated") => {
                    let item = &p["item"];
                    if item["type"] == "reasoning" {
                        notify(StreamEvent::Thinking);
                    }
                    if let Some(event) = effects::started(item) {
                        notify(event)
                    }
                }
                Some("item/completed") => {
                    if let Some(event) = effects::completed(&p["item"]) {
                        turn.warnings.extend(effects::lost_picture(&event));
                        notify(event)
                    }
                }
                Some("serverRequest/resolved") => {
                    if let Some(c) = &rpc.callbacks {
                        c.resolved(&p["requestId"]);
                    }
                }
                Some("thread/tokenUsage/updated") => {
                    self.observe_tokens(&mut rpc, &mut turn, &p["tokenUsage"]);
                }
                Some("account/rateLimits/updated") => self.observe_limits(&mut turn, &p["rateLimits"]),
                Some("error") if p["willRetry"] == false => {
                    return Err(diagnostics::failure("turn", &p["error"]));
                }
                Some("turn/completed") => {
                    rpc.active = None;
                    if p["turn"]["status"] == "interrupted" && !p["turn"]["error"].is_object() {
                        return Err(error("turn interrupted"));
                    }
                    if p["turn"]["status"] != "completed" {
                        return Err(diagnostics::failure("turn", &p["turn"]["error"]));
                    }
                    turn.kind = crate::messages::TurnKind::Answer;
                    return Ok(turn);
                }
                _ if msg.get("id").is_some() => {
                    rpc.request(msg)?;
                }
                _ => {}
            }
        }
    }
}

impl Rpc {
    fn reroute(&mut self, params: &Value, turn: &mut Turn) -> Result<String, ProviderError> {
        let model = params["toModel"]
            .as_str()
            .filter(|name| !name.is_empty() && name.len() <= 256 && !name.contains(char::is_control))
            .ok_or_else(|| error("Codex rerouted the turn without reporting its model."))?;
        self.model = Some(model.to_owned());
        turn.model.clone_from(&self.model);
        turn.warnings.push("Codex rerouted this turn. Your model preference is unchanged.".into());
        Ok(model.to_owned())
    }

    fn turn(&self, continued: bool) -> Turn {
        Turn {
            model: self.model.clone(),
            session_id: self.session.clone(),
            continued,
            context_usage: self.context_usage.clone(),
            ..Default::default()
        }
    }
}

// Older peers omit IDs on some notifications. Only reject explicit mismatches.
fn belongs_to_turn(active: &Value, params: &Value) -> bool {
    let turn = params["turnId"].as_str().or_else(|| params["turn"]["id"].as_str());
    params["threadId"].as_str().is_none_or(|id| active["threadId"] == id)
        && turn.zip(active["turnId"].as_str()).is_none_or(|(id, current)| id == current)
}

#[async_trait::async_trait]
impl crate::provider::Adapter for Codex {
    fn id(&self) -> &'static str {
        "codex"
    }
    fn label(&self) -> &'static str {
        "Codex"
    }
    fn default_model(&self) -> &'static str {
        "codex-default"
    }
    fn capabilities(&self) -> crate::provider::Capabilities {
        crate::provider::Capabilities {
            resume: true,
            holds_turn: true,
            close: crate::provider::Close::Finalize,
            authored_input: true,
            web: true,
            pictures: true,
            steer: true,
            usage_probe: true,
            pin_resolved: true,
            native_default: true,
            ..Default::default()
        }
    }
    fn run_guard<'a>(&'a self, tag: &'a str) -> Option<Box<dyn Send + 'a>> {
        Some(Box::new(RunGuard(self, tag)))
    }
    async fn context_window(&self, model: &str) -> Option<u64> {
        Codex::context_window(self, model)
    }
    async fn can_resume(
        &self,
        cwd: &std::path::Path,
        handle: &str,
        web: bool,
        tools: &[crate::messages::ToolDef],
    ) -> Result<bool, ProviderError> {
        Ok(compatible_session(handle, cwd, web, tools))
    }
    async fn send(
        &self,
        req: &Request,
        ctx: SendCtx<'_>,
        notify: &mut crate::provider::Events<'_>,
    ) -> Result<Turn, ProviderError> {
        self.send_in(req, ctx, ctx.tag.ok_or_else(|| error("missing run tag"))?, notify).await
    }
    async fn finalize(&self, tag: &str, notify: &mut crate::provider::Events<'_>) -> Result<Turn, ProviderError> {
        self.finish(tag, notify).await
    }
    async fn cancel(&self, tag: &str) -> Result<usize, ProviderError> {
        Ok(Codex::cancel(self, tag))
    }
    async fn steer(&self, tag: &str, text: &str) -> Result<(), ProviderError> {
        if text.len() > MAX_STEER_BYTES {
            return Err(ProviderError::Configuration("Update too large."));
        }
        Codex::steer(self, tag, text).await
    }
    async fn native_requests(&self, tag: &str) -> Result<Vec<Value>, ProviderError> {
        Ok(self.pending(tag))
    }
    fn is_refusal(&self, value: &Value) -> bool {
        use serde_json::json;
        matches!(value.get("decision").and_then(|v| v.as_str()), Some("decline" | "cancel"))
            && value.as_object().is_some_and(|r| r.len() == 1)
            || value == &json!({"permissions": {}, "scope": "turn"})
            || value == &json!({"answers": {}})
            || value == &json!({"decision":{"denied":{"rejection":"Declined by user"}}})
            || value == &json!({"action":"decline", "content":null, "_meta":null})
    }
    async fn native_reply(&self, tag: &str, id: &str, result: Value) -> Result<bool, ProviderError> {
        Ok(self.reply(tag, id, result))
    }
}
