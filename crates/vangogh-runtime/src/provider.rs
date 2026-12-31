//! Open adapter contract shared by all host run modes. No native runtime dispatch here.
use crate::messages::{Request, StreamEvent, ToolDef, Turn};
use serde_json::Value;
use std::any::Any;
use std::time::Duration;
/// The correlation tag vanGogh sends on every adapter request of a run.
pub fn run_tag(run_id: &str) -> String {
    format!("vangogh-run:{run_id}")
}

/// Per-request options for [`Provider::send`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SendCtx<'a> {
    pub cwd: Option<&'a std::path::Path>,
    /// Continue this adapter session (only the first request of a run may).
    pub session: Option<&'a str>,
    /// Correlation tag (see [`run_tag`]).
    pub tag: Option<&'a str>,
    /// Whether the project permits native web tools.
    pub web: bool,
}
#[derive(Clone, Debug, thiserror::Error)]
pub enum ProviderError {
    #[error("{0}")]
    Configuration(&'static str),
    #[error("{0}")]
    Native(String),
    #[error("could not reach the AI endpoint at {url}: {message}")]
    Unreachable { url: String, message: String },
    /// Usage limit reached; `retry_after` seconds if the provider said.
    #[error("usage limit reached{}", .retry_after.map(|s| format!("; try again in {s}s")).unwrap_or_default())]
    RateLimited { retry_after: Option<u64> },
    #[error("vanGogh preflight: {0}")]
    Preflight(String),
    #[error("{origin}{}: {message}", .status.map(|s| format!(" ({s})")).unwrap_or_default())]
    Adapter { origin: &'static str, status: Option<u16>, message: String },
    #[error("the AI provider rejected the request ({status}): {message}")]
    Api { status: u16, message: String },
    #[error("bad response from the AI provider: {0}")]
    Protocol(String),
}

/// How long a transport that answers promptly, or sends keepalives while it works, may be silent
/// before it counts as broken.
pub const STREAM_IDLE: Duration = Duration::from_secs(180);

/// A dedicated loopback connection never uses system proxies or follows redirects.
/// Plain HTTP needs no system CA store. An empty trust store rejects any TLS peer.
/// HTTPS, including localhost, always uses the system verifier.
pub fn endpoint_client_builder(base: &str) -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    let Ok(url) = reqwest::Url::parse(base) else { return builder };
    let local = url.host_str().is_some_and(|host| {
        host == "localhost"
            || host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
    });
    if !local {
        return builder;
    }
    let builder = builder.no_proxy().redirect(reqwest::redirect::Policy::none());
    if url.scheme() == "http" { builder.tls_certs_only([]) } else { builder }
}

/// What can safely be supplied after losing a native session.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Replay {
    #[default]
    Transcript,
    Outcomes,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Close {
    #[default]
    None,
    Acknowledge,
    Finalize,
}

/// The safe defaults describe a stateless model without local tool access.
#[derive(Debug, Clone, Copy, Default)]
pub struct Capabilities {
    pub resume: bool,
    /// An output limit discards pending calls. Continue with text only on the
    /// live transport, while retaining paired error results in saved history.
    pub drops_truncated_calls: bool,
    /// A tool call leaves the turn open in the runtime, which remembers everything before it: the
    /// next request needs only the call's result.
    pub holds_turn: bool,
    /// The runtime keeps the pictures in tool results, so each is sent once, with its result.
    pub holds_pictures: bool,
    pub fork: bool,
    pub replay: Replay,
    pub close: Close,
    pub authored_input: bool,
    pub web: bool,
    /// It can make pictures, and reports each one's file.
    pub pictures: bool,
    pub steer: bool,
    pub text_only: bool,
    pub usage_probe: bool,
    pub pin_resolved: bool,
    pub native_default: bool,
    pub explicit_selection: bool,
    pub concurrency: Option<std::num::NonZeroUsize>,
}

pub type Events<'a> = dyn FnMut(StreamEvent) + Send + 'a;

#[async_trait::async_trait]
pub trait Adapter: Send + Sync + Any {
    /// Stable runtime identity. The server reserves empty IDs, `off` and `external`.
    fn id(&self) -> &'static str;
    fn label(&self) -> &'static str {
        self.id()
    }
    fn default_model(&self) -> &'static str {
        "default"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }
    /// A cache hint belongs only on a private copy of the replay.
    fn prepare_replay(&self, _history: &mut [crate::messages::Message]) {}
    /// Remove transient private data before the host persists the transcript.
    fn redact_history(&self, _messages: &mut [crate::messages::Message]) {}
    /// Only a strictly recognized refusal may bypass a workspace write check.
    fn is_refusal(&self, _value: &Value) -> bool {
        false
    }
    fn run_guard<'a>(&'a self, _tag: &'a str) -> Option<Box<dyn Send + 'a>> {
        None
    }
    fn fallback_window(&self, _model: &str) -> Option<u64> {
        None
    }
    async fn context_window(&self, _model: &str) -> Option<u64> {
        None
    }
    async fn can_resume(
        &self,
        _cwd: &std::path::Path,
        _session: &str,
        _web: bool,
        _tools: &[ToolDef],
    ) -> Result<bool, ProviderError> {
        Ok(self.capabilities().resume)
    }
    async fn send(&self, req: &Request, ctx: SendCtx<'_>, notify: &mut Events<'_>) -> Result<Turn, ProviderError>;
    async fn finalize(&self, _tag: &str, _notify: &mut Events<'_>) -> Result<Turn, ProviderError> {
        Ok(Turn::default())
    }
    async fn cancel(&self, _tag: &str) -> Result<usize, ProviderError> {
        Ok(0)
    }
    async fn steer(&self, _tag: &str, _text: &str) -> Result<(), ProviderError> {
        Err(ProviderError::Configuration("This runtime does not accept steering."))
    }
    async fn native_requests(&self, _tag: &str) -> Result<Vec<Value>, ProviderError> {
        Ok(Vec::new())
    }
    async fn native_reply(&self, _tag: &str, _id: &str, _result: Value) -> Result<bool, ProviderError> {
        Ok(false)
    }
}

pub struct Provider(Box<dyn Adapter>);

impl Provider {
    pub fn new(adapter: impl Adapter) -> Self {
        Self(Box::new(adapter))
    }
    /// For adapter-owned configuration and diagnostics only.
    pub fn implementation<T: Adapter>(&self) -> Option<&T> {
        (self.0.as_ref() as &dyn Any).downcast_ref()
    }
    pub fn implementation_mut<T: Adapter>(&mut self) -> Option<&mut T> {
        (self.0.as_mut() as &mut dyn Any).downcast_mut()
    }
    pub fn keeps_conversations(&self) -> bool {
        self.capabilities().resume
    }
    pub fn has_web_tools(&self) -> bool {
        self.capabilities().web
    }
    pub fn needs_closing(&self) -> bool {
        self.capabilities().close == Close::Acknowledge
    }
}

impl std::ops::Deref for Provider {
    type Target = dyn Adapter;
    fn deref(&self) -> &Self::Target {
        self.0.as_ref()
    }
}
