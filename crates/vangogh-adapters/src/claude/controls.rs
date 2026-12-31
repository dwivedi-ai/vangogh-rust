//! How a host installs Claude: the local bridge, the bridge it supervises, or the metered API.
use super::sidecar::{Billing, ManagedAdapter};
use super::status::{failed, probe};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use vangogh_runtime::controls::{
    BillingRequest, ControlError, Installation, MeteredStatus, Plan, Progress, RuntimeControls, RuntimeStatus,
};
use vangogh_runtime::provider::Provider;

/// A claude-adapter already running at `url`.
pub fn install_bridge(url: String, key: Option<String>) -> Installation {
    let provider = Arc::new(super::claude_adapter(url.clone(), key.clone()));
    connect(provider, url, key, None)
}

/// Start claude-adapter from its checkout and supervise it, logging to `log`.
pub fn install_managed(dir: PathBuf, log: PathBuf) -> Installation {
    match ManagedAdapter::new(dir, log) {
        Ok(child) => {
            let (url, key) = child.endpoint();
            let provider = Arc::new(super::managed_claude(url.clone(), key.clone()));
            connect(provider, url, Some(key), Some(child))
        }
        Err(message) => unavailable(super::CLAUDE_DEFAULT, failed(message)),
    }
}

/// The Anthropic API, billed to the Console account of `key`.
pub fn install_api(key: String) -> Installation {
    if let Err(error) = super::validate_console_key(&key) {
        let status = failed(error.to_string());
        return Installation::Unavailable { id: "anthropic", default_model: super::API_DEFAULT, status };
    }
    Installation::Embedded(
        Arc::new(super::anthropic(key)),
        RuntimeStatus {
            available: true,
            plan: Some(Plan::Metered),
            message: "Metered Anthropic API key configured. Use a workspace-scoped key. Access is checked when you send a prompt."
                .into(),
            ..Default::default()
        },
    )
}

fn unavailable(default_model: &'static str, status: RuntimeStatus) -> Installation {
    Installation::Unavailable { id: "claude-adapter", default_model, status }
}

fn connect(provider: Arc<Provider>, url: String, key: Option<String>, child: Option<ManagedAdapter>) -> Installation {
    if let Err(e) = super::check_project_endpoint(&url) {
        return unavailable(provider.default_model(), failed(e.to_string()));
    }
    let url = url.trim_end_matches('/').to_owned();
    Installation::Managed(provider, Arc::new(Controls { url, key, child }))
}

struct Controls {
    url: String,
    key: Option<String>,
    child: Option<ManagedAdapter>,
}

#[async_trait::async_trait]
impl RuntimeControls for Controls {
    async fn supervise(&self) -> Result<(), String> {
        if let Some(c) = &self.child {
            c.ensure_running().await?;
        }
        Ok(())
    }
    async fn health(&self, _: &Provider, refresh: bool, progress: Progress) -> RuntimeStatus {
        let mut status = match self.supervise().await {
            Ok(()) => probe(&self.url, self.key.as_deref(), refresh, self.child.is_some(), progress).await,
            Err(message) => failed(message),
        };
        if let Some(child) = &self.child {
            let source = child.metered_source().await;
            if source.is_some() {
                status.plan = Some(Plan::Metered);
            }
            status.billing = Some(MeteredStatus { source });
        }
        status
    }
    async fn billing(&self, _: &Provider, request: BillingRequest) -> Result<(), ControlError> {
        let child = self
            .child
            .as_ref()
            .ok_or_else(|| ControlError::refused("Configure this external Claude bridge at its source."))?;
        child.configure(billing(request)?).await;
        Ok(())
    }
    async fn shutdown(&self, _: &Provider) {
        if let Some(child) = &self.child {
            child.stop().await;
        }
    }
    async fn login(&self, _: &Provider, cancel: bool) -> Result<Option<String>, ControlError> {
        let bridge = self.child.as_ref().ok_or_else(|| {
            ControlError::refused("Sign in through the Claude Code installation managed on this computer.")
        })?;
        if bridge.metered_source().await.is_some() {
            return Err(ControlError::refused("Select personal Claude Code access before signing in."));
        }
        bridge.ensure_running().await.map_err(ControlError::Refused)?;
        let (url, key) = bridge.endpoint();
        let mut secret = reqwest::header::HeaderValue::from_str(&key)
            .map_err(|_| ControlError::refused("Invalid managed Claude bridge key."))?;
        secret.set_sensitive(true);
        let body = if cancel { serde_json::json!({"cancel":true}) } else { serde_json::json!({}) };
        let response = super::adapter_http_client(&url)
            .map_err(|e| ControlError::Failed(e.to_string()))?
            .post(format!("{url}/v1/adapter/login"))
            .header("x-api-key", secret)
            .timeout(Duration::from_secs(18))
            .json(&body)
            .send()
            .await
            .map_err(|_| ControlError::refused("Could not reach the local Claude bridge. Check again in Settings."))?;
        if !response.status().is_success() {
            return Err(ControlError::refused(
                "Check the Claude Code installation, current sign-in and desktop browser access.",
            ));
        }
        Ok(None)
    }
}

fn billing(request: BillingRequest) -> Result<Billing, ControlError> {
    let source = match request.source.as_deref() {
        None if request.console_key.is_none() => return Ok(Billing::Local),
        Some("anthropic") => "anthropic",
        Some("bedrock") => "bedrock",
        Some("vertex") => "vertex",
        Some("foundry") => "foundry",
        _ => return Err(ControlError::refused("Select a supported Claude Code billing source.")),
    };
    if let Some(ref key) = request.console_key
        && (source != "anthropic"
            || !key.starts_with("sk-ant-api")
            || !(24..=1024).contains(&key.len())
            || !key.bytes().all(|b| b.is_ascii_graphic()))
    {
        return Err(ControlError::refused("Use only an Anthropic Console API key here."));
    }
    Ok(Billing::Approved { source, key: request.console_key })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(installation: &Installation) -> (bool, &RuntimeStatus) {
        match installation {
            Installation::Embedded(_, status) => (true, status),
            Installation::Unavailable { status, .. } => (false, status),
            Installation::Managed(..) => panic!("the API has nothing to manage"),
        }
    }

    #[test]
    fn direct_metered_api_requires_a_console_key() {
        for key in ["", "sk-ant-oat01-subscription", "sk-proj-wrong-provider"] {
            let installed = install_api(key.into());
            let (ready, status) = status(&installed);
            assert!(!ready && !status.available);
            assert!(status.message.contains("Console API key"));
        }
        let installed = install_api("sk-ant-api03-0000000000000000000".into());
        let (ready, status) = status(&installed);
        assert!(ready && status.available && status.plan == Some(Plan::Metered));
        assert!(status.message.contains("Access is checked"));
    }

    #[test]
    fn invalid_project_endpoints_are_never_probed_or_used() {
        let Installation::Unavailable { id, status, .. } =
            install_bridge("http://127.0.0.1/?token=private".into(), Some("private".into()))
        else {
            panic!("an endpoint with a query must not be used");
        };
        assert_eq!(id, "claude-adapter");
        assert!(!status.available);
        assert!(status.message.contains("local Claude bridge"));
        assert!(!status.message.contains("private"));
    }
}
