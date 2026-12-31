//! Discovery never submits a prompt. Only retain the non-identifying account
//! type, CLI version, models, capabilities and rolling usage windows.
use super::*;
use std::collections::BTreeSet;

/// Keep authentication owned by Codex. A non-ChatGPT or unidentifiable
/// backend may charge separately, even if a local CLI can already use it.
pub fn check_auth(auth: Option<&str>) -> Result<(), ProviderError> {
    match auth {
        Some("chatgpt") => Ok(()),
        Some(_) if std::env::var_os("VANGOGH_CODEX_ALLOW_METERED").as_deref() == Some("1".as_ref()) => Ok(()),
        Some(_) => Err(error(
            "Codex uses a configured provider that may charge separately. Review metered access in Settings → AI.",
        )),
        None => Err(error("Sign in to Codex in Settings → AI.")),
    }
}

/// Interactive opt-in lives only for this server process and only for
/// the type of account presented to the user.
#[derive(Default)]
pub(super) enum Metered {
    #[default]
    LaunchSetting,
    Accepted {
        method: String,
        provider: String,
    },
    Declined,
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub models: BTreeMap<String, String>,
    pub efforts: BTreeMap<String, Vec<String>>,
    pub images: BTreeMap<String, bool>,
    pub version: Option<String>,
    pub default_model: Option<String>,
    pub auth: Option<String>,
    pub(super) native: Option<session::NativeConfig>,
    pub usage_message: Option<&'static str>,
    /// Per-window utilization as a fraction and reset times in Unix seconds.
    pub usage: BTreeMap<String, f64>,
    pub resets: BTreeMap<String, i64>,
}

#[derive(Clone)]
pub(super) struct Cached {
    at: Instant,
    pub(super) binary: Executable,
    pub(super) catalog: Catalog,
}

impl Codex {
    pub fn check_catalog(&self, catalog: &Catalog) -> Result<(), ProviderError> {
        let auth = catalog.auth.as_deref();
        if matches!(auth, None | Some("chatgpt")) {
            return check_auth(auth);
        }
        match &*self.metered.lock().unwrap() {
            Metered::LaunchSetting => check_auth(auth),
            Metered::Accepted { method, provider }
                if Some(method.as_str()) == auth && provider == catalog.provider() =>
            {
                Ok(())
            }
            _ => Err(error("Check the metered Codex configuration in Settings → AI.")),
        }
    }

    pub async fn set_metered(&self, method: Option<&str>) -> Result<(), ProviderError> {
        let next = match method {
            None => Metered::Declined,
            Some(method) => {
                self.refresh_catalog().await;
                let current = self.catalog().await?;
                if method == "chatgpt" || current.auth.as_deref() != Some(method) {
                    return Err(error("Codex authentication changed. Check its account in Settings → AI."));
                }
                Metered::Accepted { method: method.to_owned(), provider: current.provider().to_owned() }
            }
        };
        *self.metered.lock().unwrap() = next;
        Ok(())
    }

    pub async fn refresh_catalog(&self) {
        *self.catalog.lock().await = None;
    }

    pub async fn models(&self) -> Result<BTreeMap<String, String>, ProviderError> {
        let catalog = self.probe(None).await?.0.catalog;
        self.check_catalog(&catalog)?;
        Ok(catalog.models)
    }

    pub async fn catalog(&self) -> Result<Catalog, ProviderError> {
        self.discover(|_| {}).await
    }

    /// Publish models even if the optional limits request is slow. The same
    /// short-lived app-server owns both requests. No process is left waiting
    /// in the cache and a turn never waits for limits.
    pub async fn discover(&self, ready: impl FnOnce(&Catalog)) -> Result<Catalog, ProviderError> {
        let (Cached { at: when, mut catalog, .. }, probe) = self.probe(None).await?;
        let Some(mut rpc) = probe else { return Ok(catalog) };
        let limits = rpc.limits();
        tokio::pin!(limits);
        let observed = tokio::select! {
            result = &mut limits => result,
            _ = tokio::time::sleep(Duration::from_millis(100)) => {
                ready(&catalog);
                limits.await
            }
        };
        if let Some(data) = observed {
            catalog.observe_account(&data);
            let mut cache = self.catalog.lock().await;
            if let Some(entry) = cache.as_mut()
                && entry.at == when
            {
                let current = &mut entry.catalog;
                current.usage_message = current.usage_message.or(catalog.usage_message);
                // A simultaneous turn may already have delivered newer values.
                for (key, usage) in catalog.usage {
                    if !current.usage.contains_key(&key) {
                        if let Some(&reset) = catalog.resets.get(&key) {
                            current.resets.insert(key.clone(), reset);
                        }
                        current.usage.insert(key, usage);
                    }
                }
                return Ok(current.clone());
            }
        }
        Ok(catalog)
    }

    pub(super) async fn probe(&self, project: Option<&Path>) -> Result<(Cached, Option<Rpc>), ProviderError> {
        self.check_login().await?;
        let mut cached = self.catalog.lock().await;
        let binary = Executable::find(&self.binary, project)?;
        if let Some(entry) = cached.as_deref() {
            if entry.binary != binary {
                if project.is_some() {
                    return Err(error(executable::CHANGED));
                }
            } else if entry.at.elapsed() < Duration::from_secs(if entry.catalog.auth.is_some() { 30 } else { 10 }) {
                return Ok((entry.clone(), None));
            }
        }
        let (catalog, rpc) = tokio::time::timeout(Duration::from_secs(15), async {
            let mut rpc = Rpc::probe(&binary).await?;
            let cwd = rpc.private_dir.as_ref().expect("private probe").path().to_owned();
            let catalog = rpc.catalog(&cwd).await?;
            Ok::<_, ProviderError>((catalog, rpc))
        })
        .await
        .map_err(|_| error("login or model check timed out"))??;
        let when = Instant::now();
        if catalog.auth.is_some() {
            *self.login_error.lock().unwrap() = None;
        }
        // Keep signed-out discovery quiet while the other runtime is still
        // being polled. Login and explicit refresh invalidate this entry.
        let usage = (catalog.auth.as_deref() == Some("chatgpt")).then_some(rpc);
        let entry = Cached { at: when, binary, catalog };
        *cached = Some(Box::new(entry.clone()));
        Ok((entry, usage))
    }

    pub fn context_window(&self, model: &str) -> Option<u64> {
        self.windows.lock().unwrap().get(model).copied()
    }

    /// Codex reports cumulative thread usage (including earlier runs) and the
    /// last model request. Only charge this run for the new requests.
    pub(super) fn observe_tokens(&self, rpc: &mut Rpc, turn: &mut Turn, usage: &Value) {
        if let (Some(model), Some(window)) = (&rpc.model, usage["modelContextWindow"].as_u64().filter(|n| *n > 0)) {
            let mut windows = self.windows.lock().unwrap();
            if windows.len() >= 512
                && !windows.contains_key(model)
                && let Some(stale) = windows.keys().next().cloned()
            {
                windows.remove(&stale);
            }
            windows.insert(model.clone(), window);
        }
        let total = tokens(&usage["total"]);
        let last = usage["last"].is_object().then(|| tokens(&usage["last"]));
        let delta = match rpc.tokens.replace(total.clone()) {
            Some(earlier) => Usage {
                input_tokens: total.input_tokens.saturating_sub(earlier.input_tokens),
                cache_creation_input_tokens: total
                    .cache_creation_input_tokens
                    .saturating_sub(earlier.cache_creation_input_tokens),
                cache_read_input_tokens: total.cache_read_input_tokens.saturating_sub(earlier.cache_read_input_tokens),
                output_tokens: total.output_tokens.saturating_sub(earlier.output_tokens),
            },
            None => last.clone().unwrap_or(total),
        };
        turn.usage.add(&delta);
        if let Some(last) = last {
            rpc.context_usage = Some(last.clone());
            turn.context_usage = Some(last);
        }
    }
}

fn tokens(raw: &Value) -> Usage {
    let cached = raw["cachedInputTokens"].as_u64().unwrap_or(0);
    let written = raw["cacheWriteInputTokens"].as_u64().unwrap_or(0);
    Usage {
        input_tokens: raw["inputTokens"].as_u64().unwrap_or(0).saturating_sub(cached).saturating_sub(written),
        output_tokens: raw["outputTokens"].as_u64().unwrap_or(0),
        cache_read_input_tokens: cached,
        cache_creation_input_tokens: written,
    }
}

impl Catalog {
    fn add_model(&mut self, entry: &Value) -> Result<(), ProviderError> {
        let id = entry["model"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| error("missing model id"))?;
        self.models.insert(id.into(), entry["displayName"].as_str().unwrap_or(id).into());
        if entry["isDefault"] == true {
            self.default_model = Some(id.into());
        }
        if let Some(efforts) = entry["supportedReasoningEfforts"].as_array() {
            self.efforts.insert(
                id.into(),
                efforts.iter().filter_map(|v| v["reasoningEffort"].as_str().map(str::to_owned)).collect(),
            );
        }
        if let Some(inputs) = entry["inputModalities"].as_array() {
            self.images.insert(id.into(), inputs.iter().any(|v| v == "image"));
        }
        Ok(())
    }
}

impl Rpc {
    pub(super) async fn account(&mut self) -> Result<Option<String>, ProviderError> {
        let account = self.call("account/read", json!({"refreshToken": false})).await?;
        match account["account"]["type"].as_str() {
            Some(kind) if !kind.is_empty() => Ok(Some(kind.to_owned())),
            _ if account["requiresOpenaiAuth"] == false => Ok(Some("configured".to_owned())),
            _ if account.get("account").is_some_and(Value::is_null) => Ok(None),
            _ => Err(error("invalid Codex account response")),
        }
    }

    pub(super) async fn catalog(&mut self, cwd: &Path) -> Result<Catalog, ProviderError> {
        let mut catalog = Catalog { auth: self.account().await?, version: self.version.clone(), ..Catalog::default() };
        if catalog.auth.is_none() {
            return Ok(catalog);
        }
        if catalog.auth.as_deref() != Some("chatgpt") {
            // Two metered providers can have the same account type. Bind
            // interactive consent to the provider selected by the CLI too.
            catalog.native = Some(self.native_config(cwd).await?);
        }
        let mut cursor = Value::Null;
        let mut seen = BTreeSet::new();
        let mut bytes = 0;
        loop {
            let list = self.call("model/list", json!({"cursor":cursor})).await?;
            bytes += self.event_bytes;
            if bytes > rpc::MAX_EVENT {
                return Err(error("The Codex model catalog exceeded 64 MiB."));
            }
            for model in list["data"].as_array().ok_or_else(|| error("missing model catalog"))? {
                catalog.add_model(model)?;
            }
            cursor = list["nextCursor"].clone();
            if cursor.is_null() {
                break;
            }
            let key = cursor.as_str().ok_or_else(|| error("invalid model catalog cursor"))?;
            if !seen.insert(key.to_owned()) || seen.len() > 256 {
                return Err(error("Codex model catalog pagination did not finish"));
            }
        }
        if catalog.models.is_empty() {
            return Err(error("No models are available for this Codex account."));
        }
        Ok(catalog)
    }
}
