//! Codex's account, catalog and sign-in for the host.
use super::{Catalog, Codex};
use std::sync::Arc;
use vangogh_runtime::controls::{
    BillingRequest, ControlError, Installation, MeteredStatus, Plan, Progress, RuntimeControls, RuntimeStatus,
    camel_window, usage_windows,
};
use vangogh_runtime::provider::Provider;

/// Codex with its sign-in, billing and model catalog managed for the host.
pub fn install(codex: Codex) -> Installation {
    Installation::Managed(Arc::new(Provider::new(codex)), Arc::new(Controls))
}

struct Controls;

fn runtime(p: &Provider) -> &Codex {
    p.implementation().expect("installed with Codex")
}

fn refused(error: impl ToString) -> ControlError {
    ControlError::Refused(error.to_string())
}

#[async_trait::async_trait]
impl RuntimeControls for Controls {
    async fn health(&self, p: &Provider, refresh: bool, progress: Progress) -> RuntimeStatus {
        let c = runtime(p);
        if refresh {
            c.refresh_catalog().await;
        }
        status(c, progress).await
    }
    async fn login(&self, p: &Provider, cancel: bool) -> Result<Option<String>, ControlError> {
        let c = runtime(p);
        if cancel {
            c.cancel_login().await.map_err(refused)?;
            Ok(None)
        } else {
            c.start_login().await.map(Some).map_err(refused)
        }
    }
    async fn billing(&self, p: &Provider, request: BillingRequest) -> Result<(), ControlError> {
        if request.console_key.is_some() {
            return Err(ControlError::refused("This account does not accept a console key."));
        }
        runtime(p).set_metered(request.source.as_deref()).await.map_err(refused)
    }
    async fn shutdown(&self, p: &Provider) {
        if let Err(e) = runtime(p).cancel_login().await {
            tracing::warn!("Could not finish Codex login shutdown. {e}");
        }
    }
}

async fn status(c: &Codex, ready: impl FnOnce(RuntimeStatus)) -> RuntimeStatus {
    let catalog = c
        .discover(|models| {
            ready(RuntimeStatus { checking: true, ..info(c, models.clone()) });
        })
        .await;
    let error = match catalog {
        Ok(catalog) => return info(c, catalog),
        Err(error) => error,
    };
    let login_error = c.login_error();
    let login_pending = c.login_pending().await;
    RuntimeStatus {
        message: error.to_string(),
        auth: (login_pending || login_error.is_some()).then(|| "signed_out".into()),
        login_error,
        login_pending,
        ..Default::default()
    }
}

fn info(c: &Codex, catalog: Catalog) -> RuntimeStatus {
    let ready = c.check_catalog(&catalog);
    // A ChatGPT sign-in counts against the person's plan; any other account is billed.
    let billed = catalog.auth.as_deref().filter(|method| *method != "chatgpt");
    let billing = billed.map(|source| MeteredStatus { source: ready.is_ok().then(|| source.to_owned()) });
    let message = match ready.as_ref() {
        Err(e) => e.to_string(),
        Ok(_) if catalog.models.is_empty() => "Codex returned no available models.".into(),
        Ok(_) if catalog.auth.as_deref() == Some("chatgpt") => {
            catalog.usage_message.unwrap_or("Codex is signed in with ChatGPT.").into()
        }
        Ok(_) => "Codex is connected through a separately billed provider.".into(),
    };
    RuntimeStatus {
        available: ready.is_ok() && !catalog.models.is_empty(),
        plan: catalog.auth.as_ref().map(|_| if billed.is_some() { Plan::Metered } else { Plan::Personal }),
        billing,
        message,
        model_choices: Some(catalog.models),
        model_efforts: Some(catalog.efforts),
        model_images: Some(catalog.images),
        catalog_default_model: catalog.default_model,
        version: catalog.version,
        auth: Some(catalog.auth.unwrap_or_else(|| "signed_out".into())),
        usage: usage_windows(catalog.usage.iter().map(|(name, v)| (name.as_str(), *v))),
        usage_resets: Some(catalog.resets.into_iter().map(|(k, v)| (camel_window(&k), v)).collect()),
        ..Default::default()
    }
}
