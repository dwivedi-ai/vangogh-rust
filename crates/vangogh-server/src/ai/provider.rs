//! Runtime scheduling, lookup, probe coalescing and live request routing.
use super::*;
use crate::error::{ApiError, ApiResult};
use std::time::Instant;
use tokio::sync::watch;
use vangogh_ai::controls::{ControlError, Installation, RuntimeControls, RuntimeStatus};

fn callback_error(error: vangogh_ai::ProviderError) -> ApiError {
    let status = match error {
        vangogh_ai::ProviderError::Adapter { status: Some(400 | 422), .. } => axum::http::StatusCode::BAD_REQUEST,
        _ => axum::http::StatusCode::BAD_GATEWAY,
    };
    ApiError::new(status, "native_callback_failed", error.to_string())
}

pub(super) fn control_error(error: ControlError) -> ApiError {
    match error {
        ControlError::Refused(message) => ApiError::bad_request(message),
        ControlError::Failed(message) => ApiError::internal(message),
    }
}

/// An installed runtime: its provider, unless it can't run, and its controls, if it has any.
pub(super) struct Connection {
    /// None when AI is off.
    pub(super) id: Option<&'static str>,
    pub(super) provider: Option<Arc<Provider>>,
    /// The status of a runtime without controls, which doesn't change.
    initial: RuntimeStatus,
    controls: Option<Arc<dyn RuntimeControls>>,
}

impl Connection {
    pub(super) fn new(installation: Installation) -> Self {
        match installation {
            Installation::Managed(provider, controls) => Self {
                id: Some(provider.id()),
                provider: Some(provider),
                initial: RuntimeStatus::default(),
                controls: Some(controls),
            },
            Installation::Embedded(provider, initial) => {
                Self { id: Some(provider.id()), provider: Some(provider), initial, controls: None }
            }
            Installation::Unavailable { id, status, .. } => Self::unavailable(id, status),
        }
    }
    pub(super) fn off(status: RuntimeStatus) -> Self {
        Self { id: None, provider: None, initial: status, controls: None }
    }
    fn unavailable(id: &'static str, status: RuntimeStatus) -> Self {
        Self { id: Some(id), ..Self::off(status) }
    }
    pub(super) fn controls(&self) -> ApiResult<(&dyn RuntimeControls, &Provider)> {
        self.controls
            .as_deref()
            .zip(self.provider.as_deref())
            .ok_or_else(|| ApiError::bad_request("This runtime has no managed account."))
    }
    pub(super) async fn supervise_adapter(&self) -> Result<(), String> {
        if let Some(c) = &self.controls {
            c.supervise().await?;
        }
        Ok(())
    }
    async fn health(&self, refresh: bool, progress: impl FnOnce(RuntimeStatus) + Send + 'static) -> RuntimeStatus {
        if let Ok((c, p)) = self.controls() {
            c.health(p, refresh, Box::new(progress)).await
        } else {
            self.initial.clone()
        }
    }
}

pub(super) struct Runtime {
    pub connection: Arc<Connection>,
    pub(super) discovery: std::sync::Mutex<Option<Discovery>>,
    pub(super) workers: Arc<tokio::sync::Semaphore>,
    pub(super) capacity: u32,
    pub name: &'static str,
    pub model: String,
    pub usage: SharedUsage,
}

type Discovery = watch::Receiver<Option<(Instant, RuntimeStatus)>>;

impl Runtime {
    fn new(connection: Connection, name: &'static str, model: String) -> Self {
        let capacity = connection
            .provider
            .as_ref()
            .and_then(|p| p.capabilities().concurrency)
            .map_or(2, |n| n.get())
            .min(u32::MAX as usize);
        Self {
            capacity: capacity as u32,
            connection: Arc::new(connection),
            discovery: Default::default(),
            workers: Arc::new(tokio::sync::Semaphore::new(capacity)),
            name,
            model,
            usage: SharedUsage::default(),
        }
    }

    /// Starting a probe takes no project lock. Share it across tabs and let it
    /// finish even when a browser disconnects or wants a partial answer.
    fn probe(&self, refresh: bool) -> Discovery {
        let mut slot = self.discovery.lock().unwrap();
        if let Some(rx) = slot.as_ref() {
            let fresh = match rx.borrow().as_ref() {
                Some((_, s)) if s.checking => rx.has_changed().is_ok(),
                Some((at, _)) => !refresh && at.elapsed() < Duration::from_secs(2),
                None => rx.has_changed().is_ok(),
            };
            if fresh {
                return rx.clone();
            }
        }
        let (tx, rx) = watch::channel(None);
        let connection = self.connection.clone();
        tokio::spawn(async move {
            let updates = tx.clone();
            let status = connection
                .health(refresh, move |partial| {
                    let _ = updates.send(Some((Instant::now(), partial)));
                })
                .await;
            let _ = tx.send(Some((Instant::now(), status)));
        });
        *slot = Some(rx.clone());
        rx
    }

    async fn status(&self, paused: bool, incremental: bool) -> AiStatus {
        let mut rx = self.probe(false);
        let probe = async {
            rx.wait_for(|v| v.as_ref().is_some_and(|(_, status)| incremental || !status.checking))
                .await
                .ok()
                .and_then(|value| value.as_ref().map(|(_, s)| s.clone()))
                .unwrap_or_else(|| RuntimeStatus {
                    message: "Runtime discovery stopped. Retry in Settings.".into(),
                    ..Default::default()
                })
        };
        let mut status = if incremental {
            tokio::time::timeout(Duration::from_millis(500), probe).await.unwrap_or_else(|_| RuntimeStatus {
                checking: true,
                message: "Checking the installed runtime…".into(),
                ..Default::default()
            })
        } else {
            probe.await
        };
        let mut usage = self.usage.lock().unwrap();
        if !status.usage.is_empty()
            || (self.connection.provider.as_ref().is_some_and(|p| p.capabilities().usage_probe) && !status.checking)
        {
            *usage = status.usage.clone();
        }
        status.resolved_default_model = status
            .model_resolutions
            .as_ref()
            .and_then(|models| models.get(&self.model))
            .cloned()
            .or(status.resolved_default_model);
        status.usage = usage.clone();
        AiStatus {
            provider: self.connection.id,
            runtime: self.connection.provider.as_ref().map(|p| {
                let caps = p.capabilities();
                RuntimeInfo {
                    label: p.label().to_string(),
                    steering: caps.steer,
                    replay: match caps.replay {
                        vangogh_ai::provider::Replay::Transcript => "transcript",
                        vangogh_ai::provider::Replay::Outcomes => "outcomes",
                        vangogh_ai::provider::Replay::None => "none",
                    }
                    .into(),
                    pin_resolved: caps.pin_resolved,
                    native_default: caps.native_default,
                    explicit_selection: caps.explicit_selection,
                }
            }),
            default_model: self.model.clone(),
            paused,
            report: status,
            runtimes: BTreeMap::new(),
        }
    }
}

pub(super) struct Runtimes {
    primary: &'static str,
    installed: BTreeMap<&'static str, Runtime>,
}

impl Runtimes {
    pub fn connect(config: AdapterConfig, model: String) -> Self {
        let mut entries = vec![];
        config.install(&mut entries);
        if entries.is_empty() {
            AdapterConfig::None.install(&mut entries);
        }
        let primary = entries[0].0.id.unwrap_or("off");
        let mut installed = BTreeMap::new();
        for (index, (connection, default)) in entries.into_iter().enumerate() {
            let name = connection.id.unwrap_or("off");
            let selected = if index == 0 && !model.is_empty() { model.clone() } else { default };
            // Keep the slot unavailable: dropping a bad primary would silently
            // redirect requests. An absent provider is the real disabled entry.
            let problem = if installed.contains_key(name) {
                Some(format!("Duplicate runtime ID {name}."))
            } else if connection.id.is_some() && (name.trim().is_empty() || matches!(name, "off" | "external")) {
                Some(format!("Reserved runtime ID {name:?}."))
            } else {
                None
            };
            let connection = match problem {
                Some(message) => Connection::unavailable(name, RuntimeStatus { message, ..Default::default() }),
                None => connection,
            };
            installed.insert(name, Runtime::new(connection, name, selected));
        }
        Self { primary, installed }
    }
    pub fn get(&self, choice: Option<&str>) -> Result<&Runtime, CommandError> {
        let name = choice.unwrap_or(self.primary);
        self.installed
            .get(name)
            .ok_or_else(|| CommandError::new("ai_unavailable", format!("Runtime {name} is not configured.")))
    }
    pub fn policies(&self) -> std::collections::HashMap<String, vangogh_ai::provider::Capabilities> {
        self.installed
            .iter()
            .filter_map(|(name, r)| Some((name.to_string(), r.connection.provider.as_ref()?.capabilities())))
            .collect()
    }
}
impl AiService {
    // Checking for open callbacks is frequent. Revalidate the grant only
    // at delivery, after any asynchronous workspace checks.
    async fn can_deliver(&self, doc: &OpenDoc, run_id: &str) -> bool {
        let mut state = doc.state.lock().await;
        let crate::docs::DocState { runs, meta_dir, .. } = &mut *state;
        runs.get_mut(run_id).is_some_and(|entry| {
            entry.info.status == RunStatus::Running
                && !entry.streamed.stop.requested()
                && entry.current_policy(meta_dir).is_some()
        })
    }

    async fn running_provider(&self, doc: &OpenDoc, run_id: &str) -> Option<Arc<Provider>> {
        let state = doc.state.lock().await;
        let entry = state.runs.get(run_id)?;
        if entry.info.status != RunStatus::Running || entry.streamed.stop.requested() {
            return None;
        }
        self.runtimes.get(entry.info.provider.as_deref()).ok()?.connection.provider.clone()
    }

    pub(crate) async fn steer(&self, doc: &OpenDoc, run_id: &str, text: &str) -> ApiResult<()> {
        use axum::http::StatusCode;
        let provider = self.running_provider(doc, run_id).await;
        let Some(adapter) = provider.as_deref().filter(|p| p.capabilities().steer) else {
            return Err(ApiError::new(StatusCode::CONFLICT, "not_steerable", "This run cannot accept updates."));
        };
        if self.is_paused() {
            return Err(ApiError::new(StatusCode::CONFLICT, "ai_paused", "AI is paused."));
        }
        self.ws.ensure_file_writable(&doc.file_id).await?;
        if !self.can_deliver(doc, run_id).await {
            return Err(ApiError::new(StatusCode::CONFLICT, "not_steerable", "This run cannot accept updates."));
        }
        adapter.steer(&vangogh_ai::run_tag(run_id), text).await.map_err(|e| match e {
            vangogh_ai::ProviderError::Configuration(reason) => ApiError::bad_request(reason),
            _ => ApiError::new(StatusCode::CONFLICT, "steer_failed", e.to_string()),
        })
    }

    pub(crate) async fn native_requests(&self, doc: &OpenDoc, run_id: &str) -> ApiResult<Vec<serde_json::Value>> {
        let Some(provider) = self.running_provider(doc, run_id).await else { return Ok(vec![]) };
        provider.native_requests(&vangogh_ai::run_tag(run_id)).await.map_err(callback_error)
    }

    pub(crate) async fn native_reply(
        &self,
        doc: &OpenDoc,
        run_id: &str,
        id: &str,
        result: serde_json::Value,
    ) -> ApiResult<bool> {
        let Some(provider) = self.running_provider(doc, run_id).await else { return Ok(false) };
        if !provider.is_refusal(&result) {
            self.ws.ensure_file_writable(&doc.file_id).await?;
            if !self.can_deliver(doc, run_id).await {
                return Ok(false);
            }
        }
        provider.native_reply(&vangogh_ai::run_tag(run_id), id, result).await.map_err(callback_error)
    }

    pub(crate) async fn login(&self, name: &str, cancel: bool) -> ApiResult<Option<String>> {
        let rt = self.runtimes.get(Some(name))?;
        let (controls, p) = rt.connection.controls()?;
        let _idle = rt
            .workers
            .try_acquire_many(rt.capacity)
            .map_err(|_| ApiError::bad_request("Wait for this runtime to finish its work."))?;
        let result = controls.login(p, cancel).await;
        *rt.discovery.lock().unwrap() = None;
        result.map_err(control_error)
    }
    pub async fn shutdown(&self) {
        for runtime in self.runtimes.installed.values() {
            if let Ok((c, p)) = runtime.connection.controls() {
                c.shutdown(p).await;
            }
        }
    }
    pub async fn status(&self) -> AiStatus {
        self.runtime_status(false).await
    }

    /// Explicit retry bypasses cached diagnostics. A probe that is still
    /// in flight stays shared with all other open editor tabs.
    pub(crate) fn refresh_runtime(&self, name: &str) -> ApiResult<()> {
        self.runtimes.get(Some(name))?.probe(true);
        Ok(())
    }

    pub(crate) async fn discovery(&self) -> AiStatus {
        self.runtime_status(true).await
    }

    async fn runtime_status(&self, incremental: bool) -> AiStatus {
        let paused = self.is_paused();
        let mut all: BTreeMap<_, _> = futures::future::join_all(
            self.runtimes
                .installed
                .values()
                .map(|rt| async move { (rt.name.to_owned(), rt.status(paused, incremental).await) }),
        )
        .await
        .into_iter()
        .collect();
        let mut status = all.remove(self.runtimes.primary).expect("registered default");
        if !all.is_empty() {
            all.insert(self.runtimes.primary.into(), status.clone());
            status.runtimes = all;
        }
        status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_ai::messages::{Request, Turn};
    use vangogh_ai::provider::{Adapter, Capabilities, Events, ProviderError, SendCtx};
    struct Independent;
    #[async_trait::async_trait]
    impl Adapter for Independent {
        fn id(&self) -> &'static str {
            "studio-local"
        }
        fn label(&self) -> &'static str {
            "Studio"
        }
        fn default_model(&self) -> &'static str {
            "design-model"
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities { steer: true, ..Default::default() }
        }
        async fn send(&self, _: &Request, _: SendCtx<'_>, _: &mut Events<'_>) -> Result<Turn, ProviderError> {
            Ok(Turn::answer("Studio answered."))
        }
    }

    #[tokio::test]
    async fn a_third_runtime_needs_only_registration() {
        let entries = AdapterConfig::Registry(vec![
            vangogh_adapters::codex::install(Default::default()).into(),
            vangogh_adapters::claude::install_bridge("http://localhost:1".into(), None).into(),
            AdapterConfig::Provider(Arc::new(Provider::new(Independent))),
        ]);
        let registry = Runtimes::connect(entries, "primary-model".into());
        assert_eq!(registry.installed.len(), 3);
        assert_eq!(registry.get(None).unwrap().model, "primary-model");
        let rt = registry.get(Some("studio-local")).unwrap();
        let status = rt.status(false, false).await;
        assert_eq!(status.default_model, "design-model");
        assert_eq!(status.provider, Some("studio-local"));
        let meta = status.runtime.unwrap();
        assert!(meta.steering);
        assert_eq!(meta.label, "Studio");
        assert!(registry.get(Some("removed")).is_err());
        let provider = rt.connection.provider.as_ref().unwrap();
        let registry = Registry::standard();
        let tools = Toolset::new(&registry);
        let doc = vangogh_doc::Doc::new_with_page("Page");
        let mut draft = Draft::new(&doc);
        let mut ids = IdGen::for_session(42, &doc);
        let cfg = RunConfig::new(&rt.model);
        let out = Agent { provider, registry: &registry, tools: &tools }
            .run(&mut draft, &mut ids, "Review", &cfg, &mut |_| {})
            .await;
        assert_eq!(out.text, "Studio answered.");
        assert!(matches!(out.stop, Stop::EndTurn));
        assert!(draft.is_empty());
    }
}
