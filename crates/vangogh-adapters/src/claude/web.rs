//! Transient hosted web results. Only sanitized source facts enter the host journal.
use crate::messages::{Message, NativeAction, NativeEffect, StreamEvent};
use serde_json::Value;
use vangogh_runtime::web::WebActivity;

/// Only a completed server result can establish success. A server_tool_use
/// alone can be refused, interrupted or unanswered.
pub(crate) fn server_result(block: &Value) -> Option<StreamEvent> {
    let content = &block["content"];
    let (name, web) = match block["type"].as_str()? {
        "web_search_tool_result" => (
            "web_search",
            content.as_array().map(|items| {
                WebActivity::search(
                    1,
                    items
                        .iter()
                        .filter(|item| item["type"] == "web_search_result")
                        .filter_map(|item| item["url"].as_str()),
                )
            }),
        ),
        "web_fetch_tool_result" => (
            "web_fetch",
            (content["type"] == "web_fetch_result").then(|| WebActivity::page(content["url"].as_str(), true)),
        ),
        _ => return None,
    };
    let web = web.filter(|_| block["is_error"] != true);
    let summary = web.as_ref().map(WebActivity::summary).unwrap_or_else(|| format!("{name} failed"));
    let action = NativeAction::new(NativeEffect::Web, "Web");
    Some(StreamEvent::Native { name: name.into(), action, ok: web.is_some(), summary, web, picture: None })
}

pub fn redact(messages: &mut [Message]) {
    for m in messages {
        m.content.retain(|b| match b["type"].as_str() {
            Some("server_tool_use") => !matches!(b["name"].as_str(), Some("web_search" | "web_fetch")),
            Some("web_search_tool_result" | "web_fetch_tool_result") => false,
            _ => true,
        });
    }
}
