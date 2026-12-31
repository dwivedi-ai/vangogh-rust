//! Token use from the latest observed reply and provider-reported capacity.
use crate::messages::Usage;
use crate::provider::Provider;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A conversation's context use as of its last reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContextUse {
    /// Tokens in the conversation: the last request's prompt plus its reply.
    #[ts(type = "number")]
    pub tokens: u64,
    /// The model's context window, in tokens.
    #[ts(type = "number")]
    pub window: u64,
    pub window_source: WindowSource,
    /// The model that answered (as the provider names it), when known.
    #[serde(default)]
    pub model: Option<String>,
}

/// Where a context window size comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum WindowSource {
    /// The provider reported it.
    Provider,
    /// vanGogh's per-model table (the adapter).
    Table,
    Unknown,
}

/// Tokens in context after a reply with this usage (see the module docs).
pub fn tokens_in_context(u: &Usage) -> u64 {
    u.input_tokens + u.cache_creation_input_tokens + u.cache_read_input_tokens + u.output_tokens
}

/// The context use after a reply with `usage` from `model`: the window as the provider reports it
/// (asked for at most a few seconds), else from the adapter.
pub async fn measure(provider: &Provider, usage: &Usage, model: &str) -> ContextUse {
    let reported =
        tokio::time::timeout(std::time::Duration::from_secs(5), provider.context_window(model)).await.ok().flatten();
    let (window, window_source) = match reported {
        Some(w) => (w, WindowSource::Provider),
        None => match provider.fallback_window(model) {
            Some(n) => (n, WindowSource::Table),
            None => (0, WindowSource::Unknown),
        },
    };
    ContextUse { tokens: tokens_in_context(usage), window, window_source, model: Some(model.to_string()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_whole_prompt_and_the_reply_count() {
        // Claude Code 2.1.295, one tiny request (haiku): message_start / message_delta usage.
        let u = Usage {
            input_tokens: 2,
            cache_creation_input_tokens: 4019,
            cache_read_input_tokens: 535,
            output_tokens: 4,
        };
        assert_eq!(tokens_in_context(&u), 4560);
    }
}
