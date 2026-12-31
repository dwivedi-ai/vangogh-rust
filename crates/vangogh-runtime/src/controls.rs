//! What an installed runtime reports about itself, and the optional controls for the process or
//! account it runs on. An adapter owns both; the host only shows the status and forwards requests.
use crate::provider::Provider;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use ts_rs::TS;

/// Utilization (0–1) per usage window, by camelCase window name (`fiveHour`, `sevenDay`, ...).
pub type UsageWindows = BTreeMap<String, f64>;

/// A runtime's readiness, account, models and usage, as it reports them.
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub available: bool,
    pub message: String,
    /// Who pays for use, when the runtime knows.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub plan: Option<Plan>,
    /// The host can ask the person to authorize metered credentials for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub billing: Option<MeteredStatus>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub checking: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub auth: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub login_error: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[ts(optional, as = "Option<bool>")]
    pub login_pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub model_message: Option<String>,
    /// Models offered by the runtime. Older runtimes may omit this catalog.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, string>")]
    pub model_choices: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, string[]>")]
    pub model_efforts: Option<BTreeMap<String, Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, boolean>")]
    pub model_images: Option<BTreeMap<String, bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub resolved_default_model: Option<String>,
    /// Suggested default from the runtime's catalog. Native and project settings can override it,
    /// even when vanGogh omits a model.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub catalog_default_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, string>")]
    pub model_resolutions: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "Record<string, number>")]
    pub usage_resets: Option<BTreeMap<String, i64>>,
    /// Provided only when the signed-in local CLI reports the usage credit setting.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub extra_usage_enabled: Option<bool>,
    /// Usage warning as reported by the runtime.
    pub usage_warning: Option<UsageWarning>,
    /// Utilization per usage window as the runtime last reported it. Empty when unknown.
    pub usage: UsageWindows,
}

/// Who pays for a runtime's use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Plan {
    /// The person's own subscription, within its limits.
    Personal,
    /// An account billed per request.
    Metered,
}

#[derive(Debug, Clone, Serialize, TS)]
#[ts(export)]
pub struct MeteredStatus {
    /// The current credential source, only when explicitly enabled.
    pub source: Option<String>,
}

/// A runtime's warning about an approaching usage limit.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UsageWarning {
    /// The limit, as a camelCase window name (`fiveHour`, `sevenDay`, `sevenDayOpus`, ...).
    pub limit: String,
    /// Its utilization (0–1), when reported.
    pub utilization: Option<f64>,
    /// When it resets (RFC 3339), when reported.
    pub resets_at: Option<String>,
}

/// `five_hour` → `fiveHour` (wire JSON is camelCase).
pub fn camel_window(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper = false;
    for c in name.chars() {
        if c == '_' || c == '-' {
            upper = !out.is_empty();
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// Usage windows by their wire names.
pub fn usage_windows<'a>(windows: impl IntoIterator<Item = (&'a str, f64)>) -> UsageWindows {
    windows.into_iter().map(|(name, util)| (camel_window(name), util)).collect()
}

/// A request to switch a runtime's credentials to a metered account, or back to its own sign-in.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BillingRequest {
    pub source: Option<String>,
    pub allow_metered: bool,
    pub console_key: Option<String>,
}

/// Why a control request didn't go through.
#[derive(Debug, Clone, thiserror::Error)]
pub enum ControlError {
    /// Not possible as asked; the message says what to do instead.
    #[error("{0}")]
    Refused(String),
    /// The runtime or the host couldn't carry it out.
    #[error("{0}")]
    Failed(String),
}

impl ControlError {
    pub fn refused(message: impl Into<String>) -> Self {
        Self::Refused(message.into())
    }
}

/// Reports a status while a check is still running (a partial answer; `checking` is set).
pub type Progress = Box<dyn FnOnce(RuntimeStatus) + Send>;

/// Optional integration for a runtime with a process, account or catalog to manage. A runtime
/// with none of those needs no controls.
#[async_trait::async_trait]
pub trait RuntimeControls: Send + Sync {
    /// Keep a supervised process running.
    async fn supervise(&self) -> Result<(), String> {
        Ok(())
    }
    async fn health(&self, provider: &Provider, refresh: bool, progress: Progress) -> RuntimeStatus;
    /// Start (or, with `cancel`, stop) signing in. A sign-in URL for the person, when there is one.
    async fn login(&self, _: &Provider, _cancel: bool) -> Result<Option<String>, ControlError> {
        Err(ControlError::refused("Sign in at the runtime's source."))
    }
    async fn billing(&self, _: &Provider, _: BillingRequest) -> Result<(), ControlError> {
        Err(ControlError::refused("This server does not manage those credentials."))
    }
    async fn shutdown(&self, _: &Provider) {}
}

/// A runtime as its adapter sets it up, for the host to register.
pub enum Installation {
    /// Ready, with controls for what it manages: its status comes from their health checks.
    Managed(Arc<Provider>, Arc<dyn RuntimeControls>),
    /// Ready, with nothing to manage: its status doesn't change.
    Embedded(Arc<Provider>, RuntimeStatus),
    /// Configured, but it can't run as given.
    Unavailable { id: &'static str, default_model: &'static str, status: RuntimeStatus },
}

impl Installation {
    /// A provider that needs no controls, described by `message`.
    pub fn embedded(provider: Arc<Provider>, message: impl Into<String>) -> Self {
        Self::Embedded(provider, RuntimeStatus { available: true, message: message.into(), ..Default::default() })
    }

    pub fn id(&self) -> &'static str {
        match self {
            Self::Managed(p, _) | Self::Embedded(p, _) => p.id(),
            Self::Unavailable { id, .. } => id,
        }
    }

    pub fn default_model(&self) -> &'static str {
        match self {
            Self::Managed(p, _) | Self::Embedded(p, _) => p.default_model(),
            Self::Unavailable { default_model, .. } => default_model,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_names_are_camel_case_on_the_wire() {
        let w = usage_windows([("five_hour", 0.5), ("seven_day_opus", 0.25), ("weekly", 0.1), ("seven-day", 0.2)]);
        let names: Vec<_> = w.keys().map(String::as_str).collect();
        assert_eq!(names, ["fiveHour", "sevenDay", "sevenDayOpus", "weekly"]);
        assert_eq!(camel_window("_leading"), "leading");
    }
}
