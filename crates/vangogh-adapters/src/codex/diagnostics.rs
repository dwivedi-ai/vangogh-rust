//! Errors can reach both the browser and a saved project receipt. Provider
//! messages, stderr, URLs and arbitrary JSON details may contain credentials.
//! Translate structured errors locally and never copy diagnostic text out.
use super::*;

pub(super) fn reason(text: &str) -> Option<&'static str> {
    let lower = text.to_ascii_lowercase();
    let has = |key: &str| lower.contains(key);
    if has("unreachable") || has("connection refused") || has("failed to connect") {
        Some("error: the configured model provider is unreachable")
    } else if has("permission declined") || has("approval denied") {
        Some("Permission declined.")
    } else if has("unauthorized") || has("not logged in") || has("authentication failed") {
        Some("Check Codex sign-in in Settings → AI.")
    } else if has("config.toml") {
        Some("Check the native Codex configuration in config.toml.")
    } else if has("context window") || has("context length") {
        Some("The Codex context is full. Continue in a new session.")
    } else if has("rate limit") || has("usage limit") {
        Some("Codex reached a usage limit. Check usage in Settings → AI.")
    } else {
        None
    }
}

pub(super) fn failure(method: &str, err: &Value) -> ProviderError {
    let kind = err.get("codexErrorInfo").or_else(|| err.pointer("/data/codexErrorInfo"));
    let key = kind.and_then(|v| v.as_str().or_else(|| v.as_object()?.keys().next().map(String::as_str)));
    error(match key {
        Some("contextWindowExceeded") => "The Codex context is full. Continue in a new session.",
        Some("usageLimitExceeded" | "rateLimitExceeded") => {
            "Codex reached a usage limit. Check usage in Settings → AI."
        }
        Some(
            "sessionBudgetExceeded"
            | "apiKeySpendLimitExceeded"
            | "projectSpendLimitExceeded"
            | "organizationSpendLimitExceeded",
        ) => "Codex reached its configured spending limit.",
        Some("serverOverloaded" | "flexUnavailable" | "policyCapacityUnavailable" | "internalServerError") => {
            "Codex is temporarily unavailable. Retry later."
        }
        Some("modelNotFound") => "Refresh Codex in Settings → AI and select an available model.",
        Some("unauthorized") => "Check Codex sign-in in Settings → AI.",
        Some("sandboxError") => "Codex could not run this task in its sandbox. Check the native permissions.",
        Some(
            "inferenceHookDenied" | "cyberPolicy" | "bioPolicy" | "misalignmentPolicyViolation" | "tooManyDenials",
        ) => "Codex policy declined the request.",
        Some(
            "httpConnectionFailed"
            | "responseStreamConnectionFailed"
            | "responseStreamDisconnected"
            | "responseTooManyFailedAttempts",
        ) => "Codex lost its connection. Check the network before retrying.",
        _ => reason(err["message"].as_str().unwrap_or_default()).unwrap_or(match method {
            "account/read" => "Codex could not verify the active account. Check sign-in in Settings → AI.",
            "model/list" => "Codex could not load available models. Refresh in Settings → AI.",
            "thread/start" => "Codex could not open this project. Check native project access and configuration.",
            "initialize" => "Codex initialization failed. Check the installed version and native configuration.",
            "turn" => "Codex stopped before completing this request.",
            _ => "Codex rejected the request. Check the installed version and native configuration.",
        }),
    })
}

/// Native warnings may include paths, raw configuration or tool output.
/// Only relay recognized diagnoses or a category-specific notice.
pub(super) fn warning(kind: &str, params: &Value) -> &'static str {
    let message = params["message"].as_str().or_else(|| params["summary"].as_str()).unwrap_or_default();
    reason(message).unwrap_or(match kind {
        "configWarning" => "Codex reported a configuration warning. Check your native settings.",
        "guardianWarning" => "Codex reported a safety warning. Review the requested operation.",
        _ => "Codex reported a runtime warning. Check the native configuration.",
    })
}
