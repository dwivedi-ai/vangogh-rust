//! Diagnostics are independent of the project and never submit a model turn.
use super::*;
use vangogh_ai::controls::RuntimeStatus;

/// A runtime's status as the server shows it: what the runtime reports, with the server's
/// configuration and the runtime's presentation metadata.
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AiStatus {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[ts(optional, type = "Record<string, AiStatus>")]
    pub runtimes: BTreeMap<String, AiStatus>,
    #[serde(flatten)]
    #[ts(flatten)]
    pub report: RuntimeStatus,
    /// Presentation metadata comes from the selected adapter, including for a single runtime.
    #[ts(optional)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runtime: Option<RuntimeInfo>,
    pub provider: Option<&'static str>,
    /// Operator-configured model for requests without an override.
    pub default_model: String,
    /// "Pause AI" is on: new runs are refused until it is resumed.
    #[serde(default)]
    pub paused: bool,
}

#[derive(Clone, Debug, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RuntimeInfo {
    pub label: String,
    pub steering: bool,
    pub replay: String,
    pub pin_resolved: bool,
    pub native_default: bool,
    pub explicit_selection: bool,
}
