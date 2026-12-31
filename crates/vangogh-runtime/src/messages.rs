//! Portable messages and tool events. Preserve opaque blocks for exact native replay.
pub const PROJECT_CONTEXT_TITLE: &str = "vanGogh project context";
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Message {
    pub role: Role,
    pub content: Vec<Value>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Assistant,
}

impl Message {
    pub fn user_text(text: impl Into<String>) -> Message {
        Message { role: Role::User, content: vec![json!({ "type": "text", "text": text.into() })] }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub model: String,
    pub max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    pub messages: Vec<Message>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<ToolDef>,
    pub stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_config: Option<Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Usage {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub cache_read_input_tokens: u64,
    #[serde(default)]
    pub cache_creation_input_tokens: u64,
}

impl Usage {
    pub fn add(&mut self, o: &Usage) {
        self.input_tokens += o.input_tokens;
        self.output_tokens += o.output_tokens;
        self.cache_read_input_tokens += o.cache_read_input_tokens;
        self.cache_creation_input_tokens += o.cache_creation_input_tokens;
    }
}

/// Whether `req` answers a successful `finish` (the closing request of a run).
pub fn closes_a_run(req: &Request) -> bool {
    let n = req.messages.len();
    if n < 2 || req.messages[n - 1].role != crate::messages::Role::User {
        return false;
    }
    let finishes: Vec<&str> = req.messages[n - 2]
        .content
        .iter()
        .filter(|b| b["type"] == "tool_use" && b["name"] == "finish")
        .filter_map(|b| b["id"].as_str())
        .collect();
    // (Only tool results: a stateless provider's next run sends them again, with its new task.)
    let last = &req.messages[n - 1].content;
    last.iter().all(|b| b["type"] == "tool_result")
        && last.iter().any(|b| {
            b["type"] == "tool_result"
                && b["is_error"] != true
                && b["tool_use_id"].as_str().is_some_and(|id| finishes.contains(&id))
        })
}

/// Adapters normalize native protocol stop reasons before returning a turn.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum TurnKind {
    #[default]
    Missing,
    Answer,
    Tools,
    Truncated,
}

/// One complete assistant response.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Turn {
    pub content: Vec<Value>,
    pub kind: TurnKind,
    pub usage: Usage,
    /// Latest context occupancy when distinct from newly billed tokens on this turn.
    pub context_usage: Option<Usage>,
    /// Effective model reported by the runtime.
    pub model: Option<String>,
    /// Resume handle from the runtime that owns this conversation.
    pub session_id: Option<String>,
    pub warnings: Vec<String>,
    /// Utilization (0–1) by usage window, when reported.
    pub usage_windows: Vec<(String, f64)>,
    /// Continuing a tool exchange within one model turn.
    pub continued: bool,
}

impl Turn {
    pub fn answer(text: impl Into<String>) -> Self {
        Self {
            content: vec![json!({"type":"text","text":text.into()})],
            kind: crate::messages::TurnKind::Answer,
            ..Self::default()
        }
    }

    pub fn calls(calls: impl IntoIterator<Item = ToolUse>) -> Self {
        Self {
            content: calls
                .into_iter()
                .map(|c| json!({"type":"tool_use","id":c.id,"name":c.name,"input":c.input}))
                .collect(),
            kind: crate::messages::TurnKind::Tools,
            ..Self::default()
        }
    }

    /// The visible assistant transcript joins adjacent text blocks in a
    /// single reply, with a blank line between turns that contain prose.
    pub fn append_text(&self, into: &mut String) {
        let text = self.text();
        let reply = text.trim();
        if !reply.is_empty() {
            if !into.is_empty() {
                into.push_str("\n\n");
            }
            into.push_str(reply);
        }
    }

    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("")
    }

    pub fn tool_uses(&self) -> Vec<ToolUse> {
        self.content
            .iter()
            .filter(|b| b["type"] == "tool_use")
            .map(|b| ToolUse {
                id: b["id"].as_str().unwrap_or_default().to_string(),
                name: b["name"].as_str().unwrap_or_default().to_string(),
                input: b["input"].clone(),
            })
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolUse {
    pub id: String,
    pub name: String,
    pub input: Value,
}

/// Progress while a response streams in.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    /// The model chosen by the provider. Capture it even if the turn fails.
    ReportedModel(String),
    /// User input accepted by the native provider during this turn.
    Steered(String),
    TextDelta(String),
    ToolUseStarted {
        id: String,
        name: String,
        /// Set when the runtime runs it itself.
        native: Option<NativeAction>,
    },
    Thinking,
    /// Sanitized receipt for an action executed by the provider itself.
    Native {
        name: String,
        action: NativeAction,
        ok: bool,
        summary: String,
        web: Option<crate::web::WebActivity>,
        /// The file of a picture it made, still in the runtime's own folder.
        picture: Option<std::path::PathBuf>,
    },
}

/// A runtime's own action as its adapter describes it. The host never interprets native names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[ts(export)]
pub struct NativeAction {
    pub effect: NativeEffect,
    /// The kind of action for people: "Files", "Command", "MCP".
    pub label: String,
}

impl NativeAction {
    pub fn new(effect: NativeEffect, label: impl Into<String>) -> Self {
        Self { effect, label: label.into() }
    }
}

/// What a runtime's own action did: the host groups receipts by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum NativeEffect {
    /// Wrote or edited files in the project. They stay when the run's canvas changes are undone.
    Files,
    /// Searched or read the web.
    Web,
    /// Anything else done outside vanGogh: a command, a tool, a delegated task.
    External,
}

/// Key of a tool call's input whose streamed JSON didn't parse: `{"INVALID_JSON": raw}`.
pub const INVALID_JSON: &str = "INVALID_JSON";
