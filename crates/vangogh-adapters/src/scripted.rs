//! Scripted adapter for deterministic test runs.
use crate::messages::{NativeAction, NativeEffect, Request, StreamEvent, Turn};
use crate::provider::{Adapter, Capabilities, Close, Events, ProviderError, SendCtx};
use std::collections::VecDeque;
use std::sync::Mutex;
/// Returns scripted turns in order; panics in tests if it runs out.
#[derive(Default)]
pub struct FakeProvider {
    script: Mutex<VecDeque<Turn>>,
    pub requests: Mutex<Vec<serde_json::Value>>,
    /// The correlation tag of each request, in order.
    pub tags: Mutex<Vec<Option<String>>>,
    /// Whether each request turned the web tools on.
    pub webs: Mutex<Vec<bool>>,
    /// Tags passed to [`crate::provider::Provider::cancel`].
    pub cancels: Mutex<Vec<String>>,
    /// Behave like the Anthropic API: keep no conversation between runs.
    pub stateless: bool,
    /// Behave like Codex: remember the run's conversation while a tool call is answered.
    pub holds_turn: bool,
    /// Behave like Claude Code: keep the pictures of earlier tool results.
    pub holds_pictures: bool,
    /// Behave like Codex: make this picture before each turn, and report its file.
    pub makes_picture: Option<std::path::PathBuf>,
    /// The context window it reports for every model ([`crate::provider::Provider::context_window`]); None: it
    /// reports none.
    pub context_window: Option<u64>,
}

impl FakeProvider {
    pub fn new(turns: Vec<Turn>) -> FakeProvider {
        FakeProvider { script: Mutex::new(turns.into()), ..Default::default() }
    }

    /// Add a turn to the script (tests that learn ids only after the provider exists).
    pub fn push(&self, turn: Turn) {
        self.script.lock().unwrap().push_back(turn);
    }

    /// Like the Anthropic API: it keeps no conversation between runs.
    pub fn stateless(turns: Vec<Turn>) -> FakeProvider {
        FakeProvider { stateless: true, ..FakeProvider::new(turns) }
    }

    fn next(
        &self,
        req: &Request,
        ctx: SendCtx<'_>,
        on_event: &mut (dyn FnMut(StreamEvent) + Send),
    ) -> Result<Turn, ProviderError> {
        self.requests.lock().unwrap().push(serde_json::to_value(req).unwrap());
        self.tags.lock().unwrap().push(ctx.tag.map(str::to_string));
        self.webs.lock().unwrap().push(ctx.web);
        // Final tool-result acknowledgements are protocol traffic. Keep
        // them in the request log without consuming a scripted model turn.
        if crate::messages::closes_a_run(req) {
            return Ok(Turn {
                content: vec![serde_json::json!({ "type": "text", "text": "Done." })],
                kind: crate::messages::TurnKind::Answer,
                ..Default::default()
            });
        }
        let turn = self
            .script
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| ProviderError::Protocol("fake provider: script exhausted".into()))?;
        if let Some(picture) = &self.makes_picture {
            on_event(StreamEvent::Native {
                name: "native.imageGeneration".into(),
                action: NativeAction::new(NativeEffect::External, "Image generation"),
                ok: true,
                summary: "Generated image".into(),
                web: None,
                picture: Some(picture.clone()),
            });
        }
        let text = turn.text();
        if !text.is_empty() {
            on_event(StreamEvent::TextDelta(text));
        }
        for event in turn.content.iter().filter_map(super::claude::web::server_result) {
            on_event(event);
        }
        for t in turn.tool_uses() {
            on_event(StreamEvent::ToolUseStarted { id: t.id, name: t.name, native: None });
        }
        Ok(turn)
    }
}

#[async_trait::async_trait]
impl Adapter for FakeProvider {
    fn id(&self) -> &'static str {
        "custom"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            resume: !self.stateless,
            holds_turn: self.holds_turn,
            holds_pictures: self.holds_pictures,
            pictures: self.makes_picture.is_some(),
            fork: true,
            web: true,
            text_only: true,
            close: if self.stateless { Close::None } else { Close::Acknowledge },
            ..Default::default()
        }
    }
    fn prepare_replay(&self, messages: &mut [crate::messages::Message]) {
        super::claude::prepare_replay(messages)
    }
    fn redact_history(&self, messages: &mut [crate::messages::Message]) {
        super::claude::web::redact(messages)
    }
    fn fallback_window(&self, model: &str) -> Option<u64> {
        Some(super::claude::table_window(model))
    }
    async fn context_window(&self, _: &str) -> Option<u64> {
        self.context_window
    }
    async fn send(&self, req: &Request, ctx: SendCtx<'_>, notify: &mut Events<'_>) -> Result<Turn, ProviderError> {
        self.next(req, ctx, notify)
    }
    async fn cancel(&self, tag: &str) -> Result<usize, ProviderError> {
        self.cancels.lock().unwrap().push(tag.into());
        Ok(0)
    }
}
