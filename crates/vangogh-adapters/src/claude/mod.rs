//! LLM providers. claude-adapter and the Anthropic API speak the same Messages API, so they
//! share one HTTP implementation; only headers and session handling differ.

use crate::messages::{Request, StreamEvent, Turn};
use base64::Engine;
use futures::StreamExt;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use wire::Accumulator;

const PROJECT_HEADER: &str = "x-claude-adapter-project";

/// Leave the choice to the installed CLI. Its literal "default" model
/// alias overrides user settings, environment and a resumed session.
pub const CLAUDE_DEFAULT: &str = "claude-default";
/// The Messages API needs a model ID; it has no alias for "the account's default".
pub const API_DEFAULT: &str = "claude-sonnet-5-5";

/// What a Claude Code tool did, for vanGogh's receipt.
fn native_action(tool: &str) -> crate::messages::NativeAction {
    use crate::messages::{NativeAction, NativeEffect};
    match tool {
        "Write" | "Edit" | "MultiEdit" | "NotebookEdit" => NativeAction::new(NativeEffect::Files, "Files"),
        "WebSearch" | "WebFetch" => NativeAction::new(NativeEffect::Web, "Web"),
        _ => NativeAction::new(NativeEffect::External, tool),
    }
}

fn loopback(url: &reqwest::Url) -> bool {
    matches!(url.scheme(), "http" | "https") && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

/// Check before sending even a status request with the editor's adapter key.
/// Standalone Messages clients can still choose a remote base URL explicitly.
pub fn check_project_endpoint(base: &str) -> Result<(), ProviderError> {
    if reqwest::Url::parse(base).is_ok_and(|u| {
        loopback(&u)
            && u.username().is_empty()
            && u.password().is_none()
            && u.query().is_none()
            && u.fragment().is_none()
    }) {
        return Ok(());
    }
    Err(ProviderError::Configuration(
        "The editor needs a local Claude bridge URL without credentials, a query or a fragment. Set its key separately.",
    ))
}

/// Request header: continue this claude-adapter (Claude Code) session.
pub const SESSION_HEADER: &str = "x-claude-adapter-session";
/// Request header: opaque correlation tag; claude-adapter stores it with the sessions the request
/// produces, so its sessions can be linked to (and cancelled by) a vanGogh run.
pub const TAG_HEADER: &str = "x-claude-adapter-tag";
/// Response header: latest subscription utilization per usage window (`five_hour=0.42;seven_day=0.18`).
pub const USAGE_HEADER: &str = "x-claude-adapter-usage";

/// claude-adapter's switch for the CLI's own (read-only) web tools.
pub const BUILTIN_TOOLS_HEADER: &str = "x-claude-adapter-builtin-tools";

#[cfg(test)]
use crate::FakeProvider;
use crate::provider::{
    Adapter, Capabilities, Close, Events, Provider, ProviderError, Replay, STREAM_IDLE, SendCtx,
    endpoint_client_builder,
};
mod controls;
mod sidecar;
mod status;
pub mod web;
pub mod wire;
use crate::messages::closes_a_run;
#[cfg(test)]
use crate::run_tag;
pub use controls::{install_api, install_bridge, install_managed};
/// A bridge response is not evidence that a model was called. Attribute
/// provider errors only to an explicit CLI report, including in-stream errors.
fn claude_error(status: Option<u16>, body: &serde_json::Value) -> ProviderError {
    let error = &body["error"];
    let origin = match error["origin"].as_str() {
        Some("claude_api") => "Claude Code reported a provider error",
        Some("claude_cli") => "Claude Code",
        _ => "Claude bridge",
    };
    let message = error["message"].as_str().unwrap_or("Unknown error. Check the Claude bridge.").to_owned();
    ProviderError::Adapter { origin, status, message }
}

fn bridge_error(message: impl Into<String>) -> ProviderError {
    ProviderError::Adapter { origin: "Claude bridge", status: None, message: message.into() }
}

#[derive(Clone)]
pub enum ProviderKind {
    /// Claude Code configured for programmatic use through the local adapter.
    ClaudeAdapter { base_url: String, api_key: Option<String>, managed: bool },
    /// The real Anthropic API for a configured API key.
    AnthropicApi { api_key: String },
}

impl std::fmt::Debug for ProviderKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ClaudeAdapter { .. } => "ClaudeAdapter",
            Self::AnthropicApi { .. } => "AnthropicApi",
        })
    }
}

fn unreachable(err: reqwest::Error) -> ProviderError {
    let url =
        err.url().map(|url| url.origin().ascii_serialization()).unwrap_or_else(|| "the configured endpoint".into());
    ProviderError::Unreachable { url, message: err.without_url().to_string() }
}

fn wrong_provider_key(key: &str) -> bool {
    ["sk-ant-oat", "sk-ant-ort", "sk-ant-admin", "sk-proj-", "sk-svcacct-"]
        .into_iter()
        .any(|prefix| key.starts_with(prefix))
}

/// Reject obvious credential mix-ups without presuming how future Developer keys are encoded.
/// Only the chosen API endpoint can verify access.
pub fn validate_console_key(key: &str) -> Result<(), ProviderError> {
    if !key.is_empty() && !wrong_provider_key(key) && key.bytes().all(|b| b.is_ascii_graphic()) {
        return Ok(());
    }
    Err(ProviderError::Configuration("Use an Anthropic Console API key for metered API access."))
}

fn sensitive_header(key: &str) -> Result<reqwest::header::HeaderValue, ProviderError> {
    let mut value = reqwest::header::HeaderValue::from_str(key)
        .map_err(|_| ProviderError::Configuration("Invalid characters in the configured key."))?;
    value.set_sensitive(true);
    Ok(value)
}

fn adapter_header(key: &str) -> Result<reqwest::header::HeaderValue, ProviderError> {
    let trimmed = key.trim();
    if trimmed.is_empty() || trimmed.starts_with("sk-ant-api") || wrong_provider_key(trimmed) {
        return Err(ProviderError::Configuration(
            "Set a separate local bridge secret in VANGOGH_ADAPTER_KEY. Never use a provider key or subscription token here.",
        ));
    }
    sensitive_header(key)
}

fn console_header(key: &str) -> Result<reqwest::header::HeaderValue, ProviderError> {
    validate_console_key(key)?;
    sensitive_header(key)
}

pub struct Http {
    pub kind: ProviderKind,
    client: Result<reqwest::Client, ProviderError>,
    /// Context windows the provider reported, per model ([`Provider::context_window`]).
    windows: Mutex<HashMap<String, u64>>,
    /// How long a response may send nothing before it counts as stalled ([`STREAM_IDLE`]).
    idle: Duration,
}
/// Never follow redirects carrying an API or adapter key, even off loopback.
pub fn adapter_http_client(base_url: &str) -> Result<reqwest::Client, ProviderError> {
    endpoint_client_builder(base_url)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|error| {
            let reason = std::error::Error::source(&error).unwrap_or(&error);
            ProviderError::Preflight(format!("Cannot initialize the HTTP client. {reason}"))
        })
}

/// The picker also needs version, model and sign-in hints when generation is unavailable.
pub async fn adapter_diagnostics(
    client: &reqwest::Client,
    base: &str,
    key: Option<&str>,
    refresh: bool,
) -> Result<serde_json::Value, ProviderError> {
    let url = format!("{base}/v1/adapter/status");
    let mut request = client.get(&url).timeout(Duration::from_secs(18));
    if refresh {
        request = request.header("cache-control", "no-cache");
    }
    if let Some(key) = key {
        request = request.header("x-api-key", adapter_header(key)?);
    }
    let response = request.send().await.map_err(unreachable)?;
    if !response.status().is_success() {
        return Err(ProviderError::Preflight(format!("Claude bridge status check failed ({})", response.status())));
    }
    let status: serde_json::Value =
        response.json().await.map_err(|_| ProviderError::Preflight("Invalid Claude adapter status".into()))?;
    Ok(status)
}

/// Only the locally supervised child is allowed to drive the user's own CLI
/// sign-in. A supplied adapter URL cannot opt itself in via its status JSON.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaudeTransport {
    Messages,
    LocalTurn,
}

pub fn project_transport(
    status: &serde_json::Value,
    url: &str,
    key: Option<&str>,
    managed: bool,
) -> Result<ClaudeTransport, ProviderError> {
    check_project_endpoint(url)?;
    let auth = &status["auth"];
    let transport = if managed
        && status["local_turn"] == true
        && auth["loggedIn"] == true
        && auth["programmatic"] == true
        && auth["authMethod"] == "claude.ai"
        && auth["apiProvider"] == "firstParty"
        && auth["nativeAuth"] == "subscription"
    {
        ClaudeTransport::LocalTurn
    } else {
        check_adapter_auth(auth)?;
        if status["local_turn"] == true {
            return Err(ProviderError::Preflight("Unexpected credentials on the local project channel.".into()));
        }
        ClaudeTransport::Messages
    };
    if key.is_none_or(str::is_empty) {
        return Err(ProviderError::Preflight(
            "The editor needs a local Claude bridge with an adapter key for permissions.".into(),
        ));
    }
    if status["finish_receipt"] != true {
        return Err(ProviderError::Preflight(
            "Update the Claude bridge and Claude Code to support verified project completion.".into(),
        ));
    }
    if let Some(message) = status["usage"]["blocked"].as_str().filter(|s| !s.is_empty()) {
        return Err(ProviderError::Preflight(message.into()));
    }
    Ok(transport)
}

fn check_adapter_auth(auth: &serde_json::Value) -> Result<(), ProviderError> {
    let method = auth["authMethod"].as_str();
    let provider = auth["apiProvider"].as_str();
    if auth["programmatic"] == true
        && auth["loggedIn"] == true
        && matches!(
            (method, provider),
            (Some("api_key"), Some("anthropic")) | (Some("third_party"), Some("bedrock" | "vertex" | "foundry"))
        )
    {
        return Ok(());
    }
    let message = if auth["programmatic"].is_boolean() {
        auth["message"].as_str().unwrap_or("Configure an API key or supported cloud provider for Claude Code.")
    } else {
        "Update the Claude bridge and configure an API key or supported cloud provider."
    };
    Err(ProviderError::Preflight(message.into()))
}

/// Callback input can contain secrets. Never relay the response body, raw URL or submitted answer in an error.
async fn callback_json(req: reqwest::RequestBuilder) -> Result<serde_json::Value, ProviderError> {
    let response = req
        .send()
        .await
        .map_err(|_| bridge_error("Could not reach the Claude bridge for an agent question. Check its status."))?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let message = match status {
            400 | 422 => "Check the requested fields in this answer.",
            401 | 403 => "The Claude bridge refused access to agent questions. Check the adapter key.",
            _ => "Claude Code could not handle this agent question. Check the bridge status.",
        };
        return Err(ProviderError::Adapter { origin: "Claude bridge", status: Some(status), message: message.into() });
    }
    response.json().await.map_err(|_| bridge_error("Invalid callback response."))
}

impl Http {
    /// Interactive callbacks are only enabled on authenticated loopback adapters.
    fn callback(&self, tag: &str, method: reqwest::Method) -> Option<reqwest::RequestBuilder> {
        let Http { kind: ProviderKind::ClaudeAdapter { base_url, api_key: Some(key), .. }, client, .. } = self else {
            return None;
        };
        if key.is_empty() || check_project_endpoint(base_url).is_err() {
            return None;
        }
        Some(
            client
                .as_ref()
                .ok()?
                .request(method, format!("{base_url}/v1/adapter/requests"))
                .header("x-api-key", adapter_header(key).ok()?)
                .header(TAG_HEADER, tag)
                .timeout(Duration::from_secs(5)),
        )
    }

    /// Ask only a supervised local CLI bridge whether the saved reference
    /// belongs to this project and profile. No prompt is submitted. A network
    /// or protocol failure must never trigger a second attempt or switch.
    pub async fn can_resume_claude(&self, cwd: &std::path::Path, session: &str) -> Result<bool, ProviderError> {
        let Http { kind: ProviderKind::ClaudeAdapter { base_url, api_key, managed: true }, client, .. } = self else {
            // Standalone adapters own their own continuation semantics.
            return Ok(true);
        };
        check_project_endpoint(base_url)?;
        validate_managed_headers(&SendCtx { cwd: Some(cwd), session: Some(session), ..Default::default() })?;
        let error =
            || bridge_error("Could not check the saved Claude session. Check the local bridge before sending again.");
        let res = client
            .as_ref()
            .map_err(Clone::clone)?
            .get(format!("{base_url}/v1/adapter/session"))
            .header("x-api-key", adapter_header(api_key.as_deref().unwrap_or_default())?)
            .header(
                PROJECT_HEADER,
                base64::engine::general_purpose::STANDARD.encode(cwd.as_os_str().as_encoded_bytes()),
            )
            .header(SESSION_HEADER, session)
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|_| error())?;
        if res.status() != reqwest::StatusCode::OK {
            return Err(error());
        }
        res.json::<serde_json::Value>().await.map_err(|_| error())?["available"].as_bool().ok_or_else(error)
    }
}
pub fn claude_adapter(base_url: impl Into<String>, api_key: Option<String>) -> Provider {
    bridge(base_url.into(), api_key, false)
}

/// For the private, loopback child owned by the workspace server.
pub fn managed_claude(base_url: String, api_key: String) -> Provider {
    bridge(base_url, Some(api_key), true)
}

fn bridge(base_url: String, api_key: Option<String>, managed: bool) -> Provider {
    let base_url = base_url.trim_end_matches('/').to_string();
    let client = adapter_http_client(&base_url);
    Provider::new(Http {
        kind: ProviderKind::ClaudeAdapter { base_url, api_key, managed },
        client,
        windows: Default::default(),
        idle: STREAM_IDLE,
    })
}

pub fn anthropic(api_key: impl Into<String>) -> Provider {
    Provider::new(Http {
        kind: ProviderKind::AnthropicApi { api_key: api_key.into() },
        client: adapter_http_client("https://api.anthropic.com"),
        windows: Default::default(),
        idle: STREAM_IDLE,
    })
}

pub fn with_stream_idle(mut provider: Provider, limit: Duration) -> Provider {
    if let Some(adapter) = provider.implementation_mut::<Http>() {
        adapter.idle = limit;
    }
    provider
}

pub(crate) fn prepare_replay(messages: &mut [crate::messages::Message]) {
    if let Some(block) = messages.last_mut().and_then(|m| m.content.last_mut()) {
        block["cache_control"] = serde_json::json!({"type":"ephemeral"});
    }
}

#[async_trait::async_trait]
impl Adapter for Http {
    fn is_refusal(&self, value: &serde_json::Value) -> bool {
        value == &serde_json::json!({"decision":"decline"}) || value == &serde_json::json!({"decision":"cancel"})
    }
    fn prepare_replay(&self, messages: &mut [crate::messages::Message]) {
        prepare_replay(messages)
    }
    fn redact_history(&self, messages: &mut [crate::messages::Message]) {
        web::redact(messages)
    }

    fn id(&self) -> &'static str {
        match self.kind {
            ProviderKind::AnthropicApi { .. } => "anthropic",
            _ => "claude-adapter",
        }
    }
    fn label(&self) -> &'static str {
        match self.kind {
            ProviderKind::AnthropicApi { .. } => "Anthropic API",
            _ => "Claude Code",
        }
    }
    fn default_model(&self) -> &'static str {
        match self.kind {
            ProviderKind::ClaudeAdapter { managed: true, .. } => CLAUDE_DEFAULT,
            ProviderKind::ClaudeAdapter { managed: false, .. } => "sonnet",
            ProviderKind::AnthropicApi { .. } => API_DEFAULT,
        }
    }
    fn capabilities(&self) -> Capabilities {
        match self.kind {
            ProviderKind::ClaudeAdapter { .. } => Capabilities {
                resume: true,
                drops_truncated_calls: true,
                holds_pictures: true,
                fork: true,
                replay: Replay::Outcomes,
                close: Close::Acknowledge,
                authored_input: true,
                web: true,
                usage_probe: true,
                explicit_selection: true,
                native_default: matches!(self.kind, ProviderKind::ClaudeAdapter { managed: true, .. }),
                concurrency: std::num::NonZeroUsize::new(2),
                ..Default::default()
            },
            ProviderKind::AnthropicApi { .. } => {
                Capabilities { text_only: true, explicit_selection: true, ..Default::default() }
            }
        }
    }
    fn fallback_window(&self, model: &str) -> Option<u64> {
        Some(table_window(model))
    }
    async fn can_resume(
        &self,
        cwd: &std::path::Path,
        session: &str,
        _: bool,
        _: &[crate::messages::ToolDef],
    ) -> Result<bool, ProviderError> {
        self.can_resume_claude(cwd, session).await
    }
    async fn native_requests(&self, tag: &str) -> Result<Vec<serde_json::Value>, ProviderError> {
        let Some(req) = self.callback(tag, reqwest::Method::GET) else { return Ok(vec![]) };
        match callback_json(req).await? {
            serde_json::Value::Array(rows)
                if rows.iter().all(|r| r["id"].is_string() && r["method"].is_string() && r["params"].is_object()) =>
            {
                Ok(rows)
            }
            _ => Err(bridge_error("Invalid Claude Code agent questions.")),
        }
    }

    /// Only a request that is no longer pending returns false. Never retry a submitted decision.
    async fn native_reply(&self, tag: &str, id: &str, result: serde_json::Value) -> Result<bool, ProviderError> {
        let Some(req) = self.callback(tag, reqwest::Method::POST) else { return Ok(false) };
        match callback_json(req.json(&serde_json::json!({"id":id, "result":result}))).await {
            Ok(body) if body["ok"] == true => Ok(true),
            Ok(_) => Err(bridge_error("Claude Code did not confirm the answer.")),
            Err(ProviderError::Adapter { status: Some(409), .. }) => Ok(false),
            Err(error) => Err(error),
        }
    }

    async fn context_window(&self, model: &str) -> Option<u64> {
        let Http { kind, client, windows, .. } = self;
        if model == CLAUDE_DEFAULT && matches!(kind, ProviderKind::ClaudeAdapter { managed: true, .. }) {
            return None;
        }
        if let Some(w) = windows.lock().unwrap().get(model) {
            return Some(*w);
        }
        let client = client.as_ref().ok()?;
        let id = model.replace('[', "%5B").replace(']', "%5D").replace('/', "%2F");
        let builder = match kind {
            ProviderKind::ClaudeAdapter { base_url, api_key, .. } => {
                let b = client.get(format!("{base_url}/v1/models/{id}"));
                match api_key {
                    Some(k) => b.header("x-api-key", adapter_header(k).ok()?),
                    None => b,
                }
            }
            ProviderKind::AnthropicApi { api_key } => client
                .get(format!("https://api.anthropic.com/v1/models/{id}"))
                .header("x-api-key", console_header(api_key).ok()?),
        };
        let resp = builder.header("anthropic-version", "2023-06-01").timeout(Duration::from_secs(5)).send().await;
        let body: serde_json::Value = match resp {
            Ok(r) if r.status().is_success() => r.json().await.ok()?,
            _ => return None,
        };
        let window = body["max_input_tokens"].as_u64().filter(|w| *w > 0)?;
        windows.lock().unwrap().insert(model.to_string(), window);
        Some(window)
    }
    async fn send(&self, req: &Request, ctx: SendCtx<'_>, on_event: &mut Events<'_>) -> Result<Turn, ProviderError> {
        send_http(&self.kind, self.client.as_ref().map_err(Clone::clone)?, self.idle, req, ctx, on_event).await
    }
    async fn cancel(&self, tag: &str) -> Result<usize, ProviderError> {
        match self {
            Http { kind: ProviderKind::AnthropicApi { .. }, .. } => Ok(0),
            Http { kind: ProviderKind::ClaudeAdapter { base_url, api_key, .. }, client, .. } => {
                let url = format!("{base_url}/v1/adapter/cancel");
                let mut b = client
                    .as_ref()
                    .map_err(Clone::clone)?
                    .post(&url)
                    .timeout(Duration::from_secs(10))
                    .json(&serde_json::json!({ "tag": tag }));
                if let Some(k) = api_key {
                    b = b.header("x-api-key", adapter_header(k)?);
                }
                let resp = b.send().await.map_err(unreachable)?;
                let status = resp.status();
                let body: serde_json::Value = resp.json().await.unwrap_or_default();
                if !status.is_success() {
                    return Err(claude_error(Some(status.as_u16()), &body));
                }
                body["cancelled"].as_u64().map(|n| n as usize).ok_or_else(|| bridge_error("unexpected cancel response"))
            }
        }
    }
}

/// claude-adapter request headers for `ctx` (besides the API key).
fn adapter_headers(ctx: SendCtx<'_>) -> Vec<(&'static str, &str)> {
    let mut out = vec![];
    if let Some(s) = ctx.session {
        out.push((SESSION_HEADER, s));
    }
    if let Some(t) = ctx.tag {
        out.push((TAG_HEADER, t));
    }
    if ctx.web {
        out.push((BUILTIN_TOOLS_HEADER, "WebSearch,WebFetch"));
    }
    out
}

/// Parse `x-claude-adapter-usage` (`five_hour=0.42;seven_day=0.18`). Malformed parts are skipped.
pub fn parse_usage_header(value: &str) -> Vec<(String, f64)> {
    value
        .split(';')
        .filter_map(|part| {
            let (name, util) = part.split_once('=')?;
            let (name, util) = (name.trim(), util.trim().parse::<f64>().ok()?);
            (!name.is_empty() && util.is_finite()).then(|| (name.to_string(), util.clamp(0.0, 1.0)))
        })
        .collect()
}

fn validate_managed_headers(ctx: &SendCtx<'_>) -> Result<(), ProviderError> {
    let valid = |s: &str| !s.is_empty() && s.len() <= 512 && s.bytes().all(|b| b.is_ascii_graphic());
    if ctx.session.is_some_and(|id| !valid(id)) {
        return Err(ProviderError::Preflight(
            "The saved Claude session reference is invalid. Send again here to continue from project history.".into(),
        ));
    }
    if ctx.tag.is_some_and(|tag| !valid(tag)) {
        return Err(ProviderError::Preflight("Invalid Claude Code run identifier.".into()));
    }
    if ctx.cwd.is_some_and(|p| !p.is_absolute() || p.to_str().is_none()) {
        return Err(ProviderError::Preflight("Claude Code needs an absolute UTF-8 project path.".into()));
    }
    Ok(())
}

async fn send_http(
    kind: &ProviderKind,
    client: &reqwest::Client,
    idle: Duration,
    req: &Request,
    ctx: SendCtx<'_>,
    on_event: &mut (dyn FnMut(StreamEvent) + Send),
) -> Result<Turn, ProviderError> {
    let mut builder = match kind {
        ProviderKind::ClaudeAdapter { base_url, api_key, managed } => {
            if ctx.cwd.is_some() || *managed {
                check_project_endpoint(base_url)?;
            }
            if *managed {
                validate_managed_headers(&ctx)?;
            }
            let status = adapter_diagnostics(client, base_url, api_key.as_deref(), false).await?;
            let transport = if ctx.cwd.is_some() {
                project_transport(&status, base_url, api_key.as_deref(), *managed)?
            } else {
                check_adapter_auth(&status["auth"])?;
                ClaudeTransport::Messages
            };
            if *managed && req.model == CLAUDE_DEFAULT && (ctx.cwd.is_none() || status["native_default"] != true) {
                return Err(ProviderError::Preflight(
                    "Update the local Claude bridge or select a specific model.".into(),
                ));
            }
            let url = match transport {
                ClaudeTransport::LocalTurn => {
                    if ctx.tag.is_none_or(|t| !t.starts_with("vangogh-run:")) {
                        return Err(ProviderError::Preflight("A local Claude Code turn needs a project run.".into()));
                    }
                    format!("{base_url}/v1/adapter/turn")
                }
                ClaudeTransport::Messages => format!("{base_url}/v1/messages"),
            };
            let mut b = client.post(&url);
            if let Some(k) = api_key {
                b = b.header("x-api-key", adapter_header(k)?);
            }
            if let Some(path) = ctx.cwd {
                if req.stream && ctx.tag.is_some() && !closes_a_run(req) {
                    b = b.header("x-claude-adapter-interactive", "1");
                }
                b = b.header(
                    PROJECT_HEADER,
                    base64::engine::general_purpose::STANDARD.encode(path.as_os_str().as_encoded_bytes()),
                );
            }
            for (name, value) in adapter_headers(ctx) {
                b = b.header(name, value);
            }
            b
        }
        ProviderKind::AnthropicApi { api_key } => {
            client.post("https://api.anthropic.com/v1/messages").header("x-api-key", console_header(api_key)?)
        }
    };
    builder = builder.header("anthropic-version", "2023-06-01");
    // claude-adapter (Claude Code) manages its own caching; for the API we mark the prefix.
    builder = match kind {
        ProviderKind::AnthropicApi { .. } => {
            builder.json(&with_prompt_caching(serde_json::to_value(req).expect("requests serialize")))
        }
        ProviderKind::ClaudeAdapter { .. } => builder.json(req),
    };
    let protocol = |message: String| match kind {
        ProviderKind::ClaudeAdapter { .. } => bridge_error(message),
        ProviderKind::AnthropicApi { .. } => ProviderError::Protocol(message),
    };
    let stalled = || protocol(format!("the AI endpoint sent nothing for {} s; the response stalled", idle.as_secs()));
    let resp = tokio::time::timeout(idle, builder.send()).await.map_err(|_| stalled())?.map_err(unreachable)?;
    let status = resp.status();
    let header = |name: &str| resp.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_string);
    let session_id = header("x-claude-adapter-session-id");
    let warnings: Vec<String> = header("x-claude-adapter-warning")
        .map(|w| w.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    let usage_windows = header(USAGE_HEADER).map(|v| parse_usage_header(&v)).unwrap_or_default();
    if status.as_u16() == 429 && matches!(kind, ProviderKind::AnthropicApi { .. }) {
        let retry_after = header("retry-after").and_then(|v| v.parse().ok());
        return Err(ProviderError::RateLimited { retry_after });
    }
    if !status.is_success() {
        let body: serde_json::Value = resp.json().await.unwrap_or_default();
        if matches!(kind, ProviderKind::ClaudeAdapter { .. }) {
            return Err(claude_error(Some(status.as_u16()), &body));
        }
        let message = body["error"]["message"].as_str().unwrap_or("unknown error").to_string();
        return Err(ProviderError::Api { status: status.as_u16(), message });
    }
    if ctx.cwd.is_some() && warnings.iter().any(|w| w == "project-trust-unconfirmed") {
        return Err(bridge_error(
            "Claude Code did not confirm the project. Update the Claude bridge and review trust in vanGogh.",
        ));
    }
    let mut acc = Accumulator::default();
    let mut buf: Vec<u8> = Vec::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = tokio::time::timeout(idle, stream.next()).await.map_err(|_| stalled())? {
        let chunk = chunk.map_err(|e| protocol(e.without_url().to_string()))?;
        buf.extend_from_slice(&chunk);
        for data in wire::drain_sse_bytes(&mut buf) {
            let v: serde_json::Value = serde_json::from_str(&data).map_err(|e| protocol(e.to_string()))?;
            if matches!(kind, ProviderKind::ClaudeAdapter { .. }) && v["type"] == "error" {
                return Err(claude_error(None, &v));
            }
            if matches!(kind, ProviderKind::ClaudeAdapter { .. })
                && v["type"] == "claude_adapter_native"
                && let (Some(tool), Some(ok)) = (v["name"].as_str(), v["ok"].as_bool())
            {
                let summary = if ok { format!("{tool} completed") } else { format!("{tool} was denied or failed") };
                let action = native_action(tool);
                on_event(StreamEvent::Native {
                    name: format!("native.{tool}"),
                    action,
                    ok,
                    summary,
                    web: None,
                    picture: None,
                });
                continue;
            }
            if let Some(ev) = acc.push(&v).map_err(protocol)? {
                on_event(ev);
            }
        }
    }
    let mut turn = acc.finish();
    if turn.kind == crate::messages::TurnKind::Missing {
        return Err(protocol("stream ended before the response was complete".into()));
    }
    turn.session_id = session_id;
    turn.warnings = warnings;
    turn.usage_windows = usage_windows;
    Ok(turn)
}

/// Prompt caching for the Anthropic API: cache breakpoints after the tools + system prompt (the
/// same every turn of a run) and after the newest message (so each turn re-reads the last one's
/// prefix from the cache). Agent loops resend the whole conversation every turn, so this cuts
/// input cost and latency a lot.
pub fn with_prompt_caching(mut req: serde_json::Value) -> serde_json::Value {
    let mark = || serde_json::json!({ "type": "ephemeral" });
    if let Some(system) = req.get("system").and_then(|s| s.as_str()).map(str::to_string) {
        req["system"] = serde_json::json!([{ "type": "text", "text": system, "cache_control": mark() }]);
    } else if let Some(last) = req.get_mut("tools").and_then(|t| t.as_array_mut()).and_then(|t| t.last_mut()) {
        last["cache_control"] = mark();
    }
    if let Some(block) = req
        .get_mut("messages")
        .and_then(|m| m.as_array_mut())
        .and_then(|m| m.last_mut())
        .and_then(|m| m.get_mut("content"))
        .and_then(|c| c.as_array_mut())
        .and_then(|c| c.last_mut())
    {
        block["cache_control"] = mark();
    }
    req
}

/// Models with a 1M-token context window (Anthropic's model overview, 2026-10): the current
/// generation. Older models (Claude 3.x, Sonnet/Opus 4–4.5, Haiku 4.5) have 200k unless asked for
/// their 1M variant (`[1m]`, as Claude Code names it).
const MILLION: &[&str] = &[
    "claude-fable-5",
    "claude-mythos-5",
    "claude-opus-5",
    "claude-sonnet-5",
    "claude-haiku-5-5",
    "claude-opus-4-8",
    "claude-opus-4-7",
    "claude-opus-4-6",
    "claude-sonnet-4-6",
];

/// The context window for `model` when the provider doesn't say: 1M for the models in
/// [`MILLION`] (including later point releases, `claude-opus-5-5`) and `[1m]` variants, otherwise
/// 200k (Claude's long-standing default).
pub fn table_window(model: &str) -> u64 {
    let m = model.trim().to_ascii_lowercase();
    let m = m.strip_prefix("anthropic.").unwrap_or(&m);
    if m.ends_with("[1m]") || MILLION.iter().any(|p| m == *p || m.starts_with(&format!("{p}-"))) {
        1_000_000
    } else {
        200_000
    }
}

#[cfg(test)]
mod model_tests {
    use super::*;
    #[test]
    fn the_table_knows_current_models_and_1m_variants() {
        for m in [
            "claude-opus-5-5",
            "claude-sonnet-5",
            "claude-sonnet-5-5",
            "claude-haiku-5-5",
            "claude-fable-5-1",
            "claude-opus-4-6",
        ] {
            assert_eq!(table_window(m), 1_000_000, "{m}");
        }
        for m in ["claude-haiku-4-5-20251001", "claude-sonnet-4-5", "claude-3-7-sonnet-latest", "sonnet", "demo", ""] {
            assert_eq!(table_window(m), 200_000, "{m}");
        }
        assert_eq!(table_window("claude-sonnet-4-5[1m]"), 1_000_000);
        assert_eq!(table_window("anthropic.claude-opus-5-5"), 1_000_000);
        // A name that merely starts like a known one isn't it.
        assert_eq!(table_window("claude-opus-50"), 200_000);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::Message;
    use serde_json::json;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Project prompts require a private control channel and a bridge that ends the native turn
    /// at finish (without native login).
    fn check_project_adapter(status: &serde_json::Value, url: &str, key: Option<&str>) -> Result<(), ProviderError> {
        project_transport(status, url, key, false).map(drop)
    }

    #[test]
    fn both_bridges_discard_truncated_calls_but_the_direct_api_requires_results() {
        let url = "http://127.0.0.1:1";
        assert!(claude_adapter(url, None).capabilities().drops_truncated_calls);
        assert!(managed_claude(url.into(), "test".into()).capabilities().drops_truncated_calls);
        assert!(!anthropic("test").capabilities().drops_truncated_calls);
    }

    // Use a subprocess so other provider tests retain their own trust store.
    #[cfg(target_os = "linux")]
    #[test]
    fn local_http_survives_an_empty_system_trust_store() {
        const CHILD: &str = "VANGOGH_TEST_EMPTY_CA";
        if std::env::var_os(CHILD).is_none() {
            let root = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "adapters::claude::tests::local_http_survives_an_empty_system_trust_store"])
                .env(CHILD, "1")
                .env("SSL_CERT_DIR", root.path())
                .env("SSL_CERT_FILE", root.path().join("missing.pem"))
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        for base in ["http://127.0.0.1:7410", "http://localhost", "http://[::1]"] {
            adapter_http_client(base).unwrap();
        }
        for base in ["https://localhost", "https://example.invalid"] {
            assert!(matches!(adapter_http_client(base), Err(ProviderError::Preflight(_))));
        }
    }

    #[test]
    fn project_runs_require_private_callbacks_and_a_bounded_finish() {
        let mut status =
            json!({"auth":{"loggedIn":true,"programmatic":true,"authMethod":"api_key","apiProvider":"anthropic"}});
        let url = "http://127.0.0.1:4500";
        assert!(matches!(check_project_adapter(&status, url, Some("key")), Err(ProviderError::Preflight(_))));
        status["finish_receipt"] = json!(true);
        assert!(matches!(check_project_adapter(&status, url, None), Err(ProviderError::Preflight(_))));
        assert!(check_project_adapter(&status, "https://example.invalid", Some("key")).is_err());
        status["usage"] = json!({"windows":{"five_hour":1.0}});
        assert!(check_project_adapter(&status, url, Some("key")).is_ok());
        status["usage"]["blocked"] = json!("Claude Code reached its usage limit.");
        assert!(matches!(check_project_adapter(&status, url, Some("key")), Err(ProviderError::Preflight(_))));
        status["usage"]["blocked"] = json!(null);
        assert!(check_project_adapter(&status, url, Some("key")).is_ok());
    }

    #[test]
    fn native_login_is_scoped_to_the_supervised_local_project_transport() {
        let mut status = json!({
            "local_turn":true, "finish_receipt":true,
            "auth":{"loggedIn":true,"programmatic":true,"authMethod":"claude.ai","apiProvider":"firstParty","nativeAuth":"subscription"}
        });
        let url = "http://127.0.0.1:4200";
        let key = Some("private");
        assert!(check_adapter_auth(&status["auth"]).is_err());
        assert!(check_project_adapter(&status, url, key).is_err());
        assert!(project_transport(&status, "https://example.invalid", key, true).is_err());
        assert!(project_transport(&status, url, None, true).is_err());
        assert_eq!(project_transport(&status, url, key, true).unwrap(), ClaudeTransport::LocalTurn);
        for (field, bad) in [
            ("apiProvider", json!("bedrock")),
            ("authMethod", json!("oauth_token")),
            ("loggedIn", json!(false)),
            ("programmatic", json!(false)),
            ("nativeAuth", json!("api_key")),
        ] {
            let mut changed = status.clone();
            changed["auth"][field] = bad;
            assert!(project_transport(&changed, url, key, true).is_err());
        }
        status["local_turn"] = json!(false);
        assert!(project_transport(&status, url, key, true).is_err());
    }

    #[test]
    fn a_login_alone_is_not_programmatic_auth() {
        for auth in [
            json!({"loggedIn": true, "authMethod":"claude.ai"}),
            json!({"loggedIn": true,"programmatic":true,"authMethod":"oauth","apiProvider":"anthropic"}),
            json!({"loggedIn":false,"programmatic":true,"authMethod":"api_key","apiProvider":"anthropic"}),
            json!({"loggedIn":true,"programmatic":false,"authMethod":"api_key","apiProvider":"anthropic"}),
        ] {
            assert!(check_adapter_auth(&auth).is_err());
        }
        for cloud in ["vertex", "bedrock", "foundry"] {
            check_adapter_auth(
                &json!({"loggedIn":true,"programmatic":true,"authMethod":"third_party","apiProvider":cloud}),
            )
            .unwrap();
        }
    }

    async fn allow_programmatic(listener: &tokio::net::TcpListener) {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = [0; 4096];
        let n = sock.read(&mut buf).await.unwrap();
        assert!(buf[..n].starts_with(b"GET /v1/adapter/status "));
        let body = json!({"finish_receipt":true,"auth":{"loggedIn":true,"programmatic":true,"authMethod":"api_key","apiProvider":"anthropic"}});
        sock.write_all(json_response("200 OK", &body.to_string()).as_bytes()).await.unwrap();
    }

    #[tokio::test]
    async fn legacy_login_gets_no_project_context() {
        let (url, received) =
            stub(json_response("200 OK", r#"{"auth":{"loggedIn":true,"authMethod":"claude.ai"}}"#)).await;
        let request = Request {
            model: "haiku".into(),
            max_tokens: 50,
            system: None,
            messages: vec![Message::user_text("private-prompt")],
            tools: vec![],
            stream: true,
            output_config: None,
        };
        let ctx = SendCtx {
            cwd: Some(std::path::Path::new("/private-project")),
            session: Some("private-session"),
            ..Default::default()
        };
        let err = claude_adapter(url, None).send(&request, ctx, &mut |_| {}).await.unwrap_err();
        assert!(matches!(err, ProviderError::Preflight(_)));
        let raw = received.await.unwrap();
        assert!(raw.starts_with("GET /v1/adapter/status "));
        assert!(!raw.contains("private-"));
    }

    /// A one-shot HTTP server: answers the first request with `response` and returns the raw
    /// request (head + body) it received.
    async fn stub(response: String) -> (String, tokio::task::JoinHandle<String>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let handle = tokio::spawn(async move {
            if response.contains("text/event-stream") {
                allow_programmatic(&listener).await;
            }
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = sock.read(&mut buf).await.unwrap();
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text[..end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().to_string())
                        })
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(0);
                    if raw.len() >= end + 4 + len {
                        break;
                    }
                }
                assert!(n > 0, "client closed early");
            }
            sock.write_all(response.as_bytes()).await.unwrap();
            sock.shutdown().await.unwrap();
            String::from_utf8_lossy(&raw).to_string()
        });
        (url, handle)
    }

    fn header<'a>(raw: &'a str, name: &str) -> Option<&'a str> {
        raw.split("\r\n\r\n").next()?.lines().find_map(|l| {
            let (n, v) = l.split_once(':')?;
            n.eq_ignore_ascii_case(name).then(|| v.trim())
        })
    }

    #[test]
    fn managed_claude_headers_validate_opaque_identifiers_and_project_bytes() {
        let path = std::env::temp_dir().join("Été 付款");
        let mut ctx = SendCtx { cwd: Some(&path), session: Some("session-1"), tag: Some("vangogh-run:A"), web: false };
        validate_managed_headers(&ctx).unwrap();
        for bad in ["", "α", "x\r\nsecret: foo", "\0"] {
            ctx.session = Some(bad);
            assert!(matches!(validate_managed_headers(&ctx), Err(ProviderError::Preflight(_))));
        }
        ctx.session = None;
        ctx.tag = Some("x\ninvalid");
        assert!(validate_managed_headers(&ctx).is_err());
        ctx.tag = None;
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let bytes = std::ffi::OsStr::from_bytes(b"/tmp/\xff");
            ctx.cwd = Some(std::path::Path::new(bytes));
            assert!(validate_managed_headers(&ctx).is_err());
        }
    }

    #[test]
    fn adapter_headers_carry_the_session_and_the_tag() {
        assert!(adapter_headers(SendCtx::default()).is_empty());
        let tag = run_tag("01K7RUN");
        assert_eq!(tag, "vangogh-run:01K7RUN");
        assert_eq!(
            adapter_headers(SendCtx { cwd: None, session: Some("s-1"), tag: Some(&tag), web: false }),
            vec![(SESSION_HEADER, "s-1"), (TAG_HEADER, "vangogh-run:01K7RUN")]
        );
        // Web tools only when a (research) run asks.
        assert_eq!(
            adapter_headers(SendCtx { web: true, ..Default::default() }),
            vec![(BUILTIN_TOOLS_HEADER, "WebSearch,WebFetch")]
        );
    }

    #[test]
    fn usage_header_parses_windows_and_skips_junk() {
        assert_eq!(
            parse_usage_header("five_hour=0.42;seven_day=0.18"),
            vec![("five_hour".to_string(), 0.42), ("seven_day".to_string(), 0.18)]
        );
        assert_eq!(
            parse_usage_header(" five_hour = 1.5 ; =0.3; seven_day; weekly=abc; x=NaN; opus=-0.1 ;"),
            vec![("five_hour".to_string(), 1.0), ("opus".to_string(), 0.0)]
        );
        assert!(parse_usage_header("").is_empty());
    }

    #[tokio::test]
    async fn claude_adapter_requests_send_the_tag_and_read_the_usage_header() {
        let sse = [
            // As Claude Code 2.1.295 streams it (trimmed).
            json!({"type": "message_start", "message": {"model": "claude-haiku-5-5", "usage": {
                "input_tokens": 2, "cache_creation_input_tokens": 4019, "cache_read_input_tokens": 535,
                "output_tokens": 1, "service_tier": "standard"}}}),
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Hi"}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {
                "input_tokens": 2, "cache_creation_input_tokens": 4019, "cache_read_input_tokens": 535, "output_tokens": 4}}),
            json!({"type": "claude_adapter_native", "name": "Bash", "ok":false}),
            json!({"type": "message_stop"}),
        ]
        .iter()
        .map(|e| format!("event: {}\ndata: {e}\n\n", e["type"].as_str().unwrap()))
        .collect::<String>();
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\
             x-claude-adapter-session-id: sess-2\r\nx-claude-adapter-tag: vangogh-run:R1\r\n\
             x-claude-adapter-usage: five_hour=0.42;seven_day=0.18\r\n\
             x-claude-adapter-warning: usage-five_hour-85pct\r\n\r\n{sse}"
        );
        let (url, server) = stub(response).await;
        let provider = claude_adapter(url, Some("key-1".into()));
        let req = Request {
            model: "haiku".into(),
            max_tokens: 50,
            system: None,
            messages: vec![Message::user_text("hi")],
            tools: vec![],
            stream: true,
            output_config: None,
        };
        let tag = run_tag("R1");
        let mut events = vec![];
        let turn = provider
            .send(
                &req,
                SendCtx {
                    cwd: Some(std::path::Path::new("/tmp/Été")),
                    session: Some("sess-1"),
                    tag: Some(&tag),
                    web: false,
                },
                &mut |e| events.push(e),
            )
            .await
            .unwrap();
        let raw = server.await.unwrap();
        assert!(raw.starts_with("POST /v1/messages "), "{raw}");
        assert_eq!(header(&raw, "x-claude-adapter-tag"), Some("vangogh-run:R1"));
        assert_eq!(header(&raw, "x-claude-adapter-session"), Some("sess-1"));
        assert_eq!(header(&raw, "x-claude-adapter-interactive"), Some("1"));
        assert_eq!(
            header(&raw, PROJECT_HEADER),
            Some(base64::engine::general_purpose::STANDARD.encode("/tmp/Été").as_str())
        );
        assert!(events.iter().any(|e| matches!(e, StreamEvent::Native {name,ok:false,..} if name=="native.Bash")));
        assert_eq!(header(&raw, "x-api-key"), Some("key-1"));
        assert_eq!(turn.text(), "Hi");
        assert_eq!(turn.session_id.as_deref(), Some("sess-2"));
        assert_eq!(turn.warnings, vec!["usage-five_hour-85pct".to_string()]);
        assert_eq!(turn.usage_windows, vec![("five_hour".to_string(), 0.42), ("seven_day".to_string(), 0.18)]);
        assert_eq!(turn.model.as_deref(), Some("claude-haiku-5-5"));
        assert_eq!(vangogh_ai::context_use::tokens_in_context(&turn.usage), 2 + 4019 + 535 + 4);
    }

    fn json_response(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    #[tokio::test]
    async fn the_context_window_comes_from_the_models_endpoint() {
        // claude-adapter lists what Claude Code reported (modelUsage.contextWindow) as max_input_tokens.
        let body = r#"{"type":"model","id":"claude-sonnet-5[1m]","max_input_tokens":1000000,"max_tokens":64000}"#;
        let (url, server) = stub(json_response("200 OK", body)).await;
        let provider = claude_adapter(url, Some("key-1".into()));
        assert_eq!(provider.context_window("claude-sonnet-5[1m]").await, Some(1_000_000));
        let raw = server.await.unwrap();
        assert!(raw.starts_with("GET /v1/models/claude-sonnet-5%5B1m%5D "), "{raw}");
        assert_eq!(header(&raw, "x-api-key"), Some("key-1"));
        // Remembered: no second request (the stub answers only once).
        assert_eq!(provider.context_window("claude-sonnet-5[1m]").await, Some(1_000_000));

        // Not reported (yet): None, and asked again next time.
        let (url, server) =
            stub(json_response("404 Not Found", r#"{"type":"error","error":{"message":"model"}}"#)).await;
        let provider = claude_adapter(url, None);
        assert_eq!(provider.context_window("claude-new").await, None);
        server.await.unwrap();
        let (url, server) = stub(json_response("200 OK", r#"{"type":"model","id":"claude-test"}"#)).await;
        let provider = claude_adapter(url, None);
        assert_eq!(provider.context_window("claude-test").await, None, "no max_input_tokens listed");
        server.await.unwrap();
        // Nothing listening: None, not an error.
        let provider = claude_adapter("http://127.0.0.1:9", None);
        assert_eq!(provider.context_window("claude-test").await, None);
    }

    #[tokio::test]
    async fn portable_claude_history_requires_explicit_local_ownership_response() {
        let path = std::env::temp_dir().join("Checkout é");
        for (status, body, result) in [
            ("200 OK", r#"{"available":true}"#, Some(true)),
            ("200 OK", r#"{"available":false}"#, Some(false)),
            ("200 OK", r#"{"available":"false"}"#, None),
            ("503 Service Unavailable", r#"{"available":false}"#, None),
        ] {
            let (url, server) = stub(json_response(status, body)).await;
            let managed = managed_claude(url, "bridge-secret".into());
            assert_eq!(
                managed.implementation::<Http>().unwrap().can_resume_claude(&path, "local-handle").await.ok(),
                result
            );
            let raw = server.await.unwrap();
            assert!(raw.starts_with("GET /v1/adapter/session HTTP/1.1\r\n"));
            assert_eq!(header(&raw, "x-api-key"), Some("bridge-secret"));
            assert_eq!(header(&raw, SESSION_HEADER), Some("local-handle"));
            let encoded = base64::engine::general_purpose::STANDARD.encode(path.as_os_str().as_encoded_bytes());
            assert_eq!(header(&raw, PROJECT_HEADER), Some(encoded.as_str()));
            assert!(raw.ends_with("\r\n\r\n"));
        }
        let standalone = claude_adapter("http://127.0.0.1:9", None);
        assert!(standalone.implementation::<Http>().unwrap().can_resume_claude(&path, "local-handle").await.unwrap());
    }

    #[tokio::test]
    async fn provider_keys_cannot_be_mistaken_for_bridge_secrets() {
        let console = "sk-ant-api03-00000000000000000000";
        assert!(console_header(console).unwrap().is_sensitive());
        assert!(console_header("legacy-synthetic-key").is_ok());
        assert!(adapter_header("private-bridge-secret").unwrap().is_sensitive());
        for key in ["", "sk-ant-oat01-subscription", "sk-ant-admin01-private", "sk-proj-private", "bad\nvalue"] {
            assert!(console_header(key).is_err());
            assert!(adapter_header(key).is_err());
        }
        let provider = claude_adapter("http://127.0.0.1:0", Some(console.into()));
        assert!(matches!(provider.cancel("test").await, Err(ProviderError::Configuration(_))));
        assert!(provider.implementation::<Http>().unwrap().callback("test", reqwest::Method::GET).is_none());
    }

    #[tokio::test]
    async fn endpoint_diagnostics_never_echo_credentials() {
        for url in [
            "http://account:private@127.0.0.1/",
            "http://localhost/?key=private",
            "http://[::1]/#private",
            "https://example.invalid/bridge",
        ] {
            assert!(check_project_endpoint(url).is_err());
        }
        for url in ["https://localhost/bridge", "http://127.0.0.1:8765", "http://[::1]/"] {
            check_project_endpoint(url).unwrap();
        }
        let (url, server) = stub("not an HTTP response".into()).await;
        let base = format!("{url}/private?token=private");
        let provider = claude_adapter(&base, Some("private".into()));
        let err = provider.cancel("test").await.unwrap_err();
        server.await.unwrap();
        assert!(matches!(err, ProviderError::Unreachable { .. }));
        assert!(!format!("{err:?} {err}").contains("private"));
        for provider in [provider, anthropic("private")] {
            let kind = &provider.implementation::<Http>().unwrap().kind;
            assert!(!format!("{kind:?}").contains("private"));
        }
    }

    #[tokio::test]
    async fn claude_adapter_keys_do_not_follow_redirects() {
        let (url, server) = stub(
            "HTTP/1.1 307 Temporary Redirect\r\nLocation: /other\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .into(),
        )
        .await;
        let status =
            adapter_http_client(&url).unwrap().get(url).header("x-api-key", "test").send().await.unwrap().status();
        assert_eq!(status.as_u16(), 307);
        assert_eq!(header(&server.await.unwrap(), "x-api-key"), Some("test"));
    }

    #[tokio::test]
    async fn claude_callbacks_require_authenticated_loopback_and_a_run_tag() {
        let tag = run_tag("approval");
        for url in ["https://example.org", "http://localhost.example.org"] {
            assert!(
                claude_adapter(url, Some("k".into()))
                    .implementation::<Http>()
                    .unwrap()
                    .callback(&tag, reqwest::Method::GET)
                    .is_none()
            );
        }
        assert!(
            claude_adapter("http://localhost", None)
                .implementation::<Http>()
                .unwrap()
                .callback(&tag, reqwest::Method::GET)
                .is_none()
        );
        let (url, server) =
            stub(json_response("200 OK", r#"[{"id":"opaque","method":"claude/canUseTool","params":{}}]"#)).await;
        let provider = claude_adapter(url, Some("k".into()));
        assert_eq!(provider.native_requests(&tag).await.unwrap()[0]["id"], "opaque");
        let raw = server.await.unwrap();
        assert!(raw.starts_with("GET /v1/adapter/requests "));
        assert_eq!(header(&raw, TAG_HEADER), Some(tag.as_str()));
        assert_eq!(header(&raw, "x-api-key"), Some("k"));
        let (url, server) = stub(json_response("200 OK", r#"{"ok":true}"#)).await;
        let provider = claude_adapter(url, Some("k".into()));
        assert!(provider.native_reply(&tag, "opaque", json!({"decision":"decline"})).await.unwrap());
        let raw = server.await.unwrap();
        assert!(raw.starts_with("POST /v1/adapter/requests "));
        assert_eq!(header(&raw, TAG_HEADER), Some(tag.as_str()));
        assert!(raw.contains(r#""decision":"decline""#));
    }

    #[tokio::test]
    async fn claude_errors_distinguish_local_checks_and_native_reports() {
        let (url, server) = stub(json_response("403 Forbidden", "private diagnostic")).await;
        let error = adapter_diagnostics(&adapter_http_client(&url).unwrap(), &url, None, false).await.unwrap_err();
        let label = error.to_string();
        assert!(matches!(error, ProviderError::Preflight(_)));
        assert!(label.contains("403") && !label.contains("private diagnostic") && !label.contains("provider"));
        server.await.unwrap();

        for (origin, expected) in [
            ("adapter", "Claude bridge"),
            ("unknown", "Claude bridge"),
            ("claude_cli", "Claude Code"),
            ("claude_api", "Claude Code reported a provider error"),
        ] {
            let report = json!({"type":"error","error":{"origin":origin,"message":"example"}});
            assert_eq!(claude_error(Some(403), &report).to_string(), format!("{expected} (403): example"));
            assert_eq!(claude_error(None, &report).to_string(), format!("{expected}: example"));
        }
    }

    #[tokio::test]
    async fn claude_callback_failures_are_distinct_from_expiry() {
        let tag = run_tag("decision");
        for (status, body) in [
            ("400 Bad Request", "private-input"),
            ("401 Unauthorized", "private-input"),
            ("503 Unavailable", "private-input"),
            ("409 Conflict", "private-input"),
            ("200 OK", "private-input"),
            ("200 OK", "[{}]"),
            ("200 OK", r#"{"ok":false}"#),
        ] {
            let (url, server) = stub(json_response(status, body)).await;
            let provider = claude_adapter(url, Some("k".into()));
            let error = provider.native_requests(&tag).await.unwrap_err();
            assert!(matches!(error, ProviderError::Adapter { origin: "Claude bridge", .. }));
            assert!(!error.to_string().contains("private-input"));
            server.await.unwrap();
            let (url, server) = stub(json_response(status, body)).await;
            let provider = claude_adapter(url, Some("k".into()));
            let reply = provider.native_reply(&tag, "opaque", json!({"decision":"decline"})).await;
            if status == "409 Conflict" {
                assert!(!reply.unwrap());
            } else {
                assert!(!reply.unwrap_err().to_string().contains("private-input"));
            }
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn claude_rejects_unconfirmed_project_even_on_session_resume() {
        let response = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\
                        x-claude-adapter-warning: project-trust-unconfirmed\r\n\r\n";
        let (url, server) = stub(response.into()).await;
        let provider = claude_adapter(url, Some("k".into()));
        let req = Request {
            model: "haiku".into(),
            max_tokens: 50,
            system: None,
            messages: vec![Message::user_text("hi")],
            tools: vec![],
            stream: true,
            output_config: None,
        };
        let ctx = SendCtx {
            cwd: Some(std::path::Path::new("/test")),
            session: Some("previous"),
            tag: Some("test"),
            web: false,
        };
        let error = provider.send(&req, ctx, &mut |_| panic!("untrusted response")).await.unwrap_err();
        assert!(error.to_string().contains("review trust in vanGogh"));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn cancel_posts_the_tag_to_claude_adapter() {
        let body = r#"{"cancelled":2}"#;
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let (url, server) = stub(response).await;
        let provider = claude_adapter(url, Some("key-1".into()));
        assert_eq!(provider.cancel("vangogh-run:R1").await.unwrap(), 2);
        let raw = server.await.unwrap();
        assert!(raw.starts_with("POST /v1/adapter/cancel "), "{raw}");
        assert_eq!(header(&raw, "x-api-key"), Some("key-1"));
        let sent: serde_json::Value = serde_json::from_str(raw.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        assert_eq!(sent, json!({"tag": "vangogh-run:R1"}));

        // An adapter error is reported, not swallowed.
        let body = r#"{"type":"error","error":{"type":"invalid_request_error","message":"tag: must be"}}"#;
        let response = format!(
            "HTTP/1.1 400 Bad Request\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        let (url, _server) = stub(response).await;
        let err = claude_adapter(url, None).cancel("x").await.unwrap_err();
        assert!(
            matches!(err, ProviderError::Adapter { status: Some(400), ref message, .. } if message == "tag: must be"),
            "{err}"
        );
    }

    /// A response that goes quiet mid-stream fails after the stall limit instead of hanging.
    #[tokio::test]
    async fn a_stalled_stream_fails_after_the_idle_limit() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            allow_programmatic(&listener).await;
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await.unwrap();
            let start = json!({"type": "message_start", "message": {"model": "m", "usage": {"input_tokens": 1}}});
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\nevent: message_start\ndata: {start}\n\n"
            );
            sock.write_all(head.as_bytes()).await.unwrap();
            // Then nothing, with the connection open.
            tokio::time::sleep(Duration::from_secs(60)).await;
        });
        let provider = with_stream_idle(claude_adapter(url, None), Duration::from_millis(200));
        let req = Request {
            model: "m".into(),
            max_tokens: 10,
            system: None,
            messages: vec![Message::user_text("hi")],
            tools: vec![],
            stream: true,
            output_config: None,
        };
        let started = std::time::Instant::now();
        let err = provider.send(&req, SendCtx::default(), &mut |_| {}).await.unwrap_err();
        assert!(matches!(err, ProviderError::Adapter { origin: "Claude bridge", .. }));
        assert!(err.to_string().contains("sent nothing"), "{err}");
        assert!(started.elapsed() < Duration::from_secs(30), "it gave up before the server did");
        server.abort();
    }

    #[tokio::test]
    async fn cancel_is_a_no_op_without_server_side_state() {
        assert_eq!(anthropic("k").cancel("vangogh-run:R1").await.unwrap(), 0);
        assert_eq!(Provider::new(crate::demo::DemoProvider::default()).cancel("vangogh-run:R1").await.unwrap(), 0);
        let fake = Provider::new(FakeProvider::default());
        assert_eq!(fake.cancel("vangogh-run:R1").await.unwrap(), 0);
        let f = fake.implementation::<crate::FakeProvider>().unwrap();
        assert_eq!(*f.cancels.lock().unwrap(), vec!["vangogh-run:R1".to_string()]);
    }

    #[test]
    fn prompt_caching_marks_the_stable_prefix_and_the_newest_message() {
        let req = json!({
            "model": "m", "max_tokens": 1, "stream": true,
            "system": "You are vanGogh's design agent.",
            "tools": [{"name": "a"}, {"name": "b"}],
            "messages": [
                {"role": "user", "content": [{"type": "text", "text": "hi"}]},
                {"role": "assistant", "content": [{"type": "tool_use", "id": "t1", "name": "a", "input": {}}]},
                {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "t1", "content": "ok"}]}
            ]
        });
        let out = with_prompt_caching(req);
        assert_eq!(
            out["system"],
            json!([{"type": "text", "text": "You are vanGogh's design agent.", "cache_control": {"type": "ephemeral"}}])
        );
        assert!(out["tools"][1].get("cache_control").is_none(), "the system breakpoint already covers the tools");
        assert_eq!(out["messages"][2]["content"][0]["cache_control"], json!({"type": "ephemeral"}));
        assert!(out["messages"][0]["content"][0].get("cache_control").is_none());
        // No system prompt: the tools carry the breakpoint.
        let out = with_prompt_caching(json!({"tools": [{"name": "a"}], "messages": []}));
        assert_eq!(out["tools"][0]["cache_control"], json!({"type": "ephemeral"}));
    }
}
