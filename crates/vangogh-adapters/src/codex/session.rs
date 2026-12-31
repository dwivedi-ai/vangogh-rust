//! A vanGogh conversation may span native threads. Only resume a rollout
//! when the workspace, web policy and dynamic tools it restores still match.
use super::*;
use crate::messages::ToolDef;
use sha2::{Digest, Sha256};

/// The native rollout restores its original dynamic tools. A schema change
/// must start a fresh native thread using vanGogh's local history instead.
pub fn compatible_session(session: &str, cwd: &Path, web: bool, tools: &[ToolDef]) -> bool {
    cwd.canonicalize().is_ok_and(|path| {
        let prefix = scope(&path, web, tools);
        session.strip_prefix(&prefix).is_some_and(valid_id)
    })
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn scope(cwd: &Path, web: bool, tools: &[ToolDef]) -> String {
    let mut hash = Sha256::new();
    hash.update(cwd.as_os_str().as_encoded_bytes());
    hash.update([0, u8::from(web)]);
    serde_json::to_writer(&mut hash, tools).expect("serializable JSON tool definitions");
    format!("codex-v1:{:x}:", hash.finalize())
}

#[derive(Clone, Debug)]
pub(super) struct NativeConfig {
    model: Option<String>,
    provider: String,
}

impl Rpc {
    pub(super) async fn native_config(&mut self, cwd: &Path) -> Result<NativeConfig, ProviderError> {
        let unavailable = || error("Codex could not resolve the default model or provider. Check its configuration.");
        let settings =
            self.call("config/read", json!({"includeLayers":false,"cwd":cwd})).await.map_err(|_| unavailable())?;
        let config = settings["config"].as_object().ok_or_else(unavailable)?;
        let read = |name: &str| match config.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(v) => v
                .as_str()
                .filter(|s| !s.trim().is_empty() && s.len() <= 256 && !s.contains(char::is_control))
                .map(|s| Some(s.to_owned()))
                .ok_or_else(unavailable),
        };
        Ok(NativeConfig { model: read("model")?, provider: read("model_provider")?.unwrap_or_else(|| "openai".into()) })
    }
}

impl Catalog {
    pub(super) fn provider(&self) -> &str {
        self.native.as_ref().map_or("openai", |c| &c.provider)
    }

    /// Without an override, thread/resume retains the previous turn's
    /// model and reasoning override. Reapplying the project model resets both.
    async fn resume_default(&self, rpc: &mut Rpc, cwd: &Path) -> Result<String, ProviderError> {
        let model = match &self.native {
            Some(config) => config.model.clone(),
            None => rpc.native_config(cwd).await.map_err(|e| error(format!("{e} Retry with local history.")))?.model,
        };
        model.or_else(|| self.default_model.clone()).ok_or_else(|| {
            error("Codex could not resolve this project's default model. Choose a listed model or retry with local history.")
        })
    }
}

impl Codex {
    pub(super) async fn begin(
        &self,
        req: &Request,
        ctx: SendCtx<'_>,
        tag: &str,
        notify: &mut (dyn FnMut(StreamEvent) + Send),
    ) -> Result<Rpc, ProviderError> {
        let private_dir = ctx.cwd.is_none().then(tempfile::tempdir).transpose().map_err(error)?;
        let cwd = ctx.cwd.unwrap_or_else(|| private_dir.as_ref().unwrap().path()).canonicalize().map_err(error)?;
        let prefix = scope(&cwd, ctx.web, &req.tools);
        let resume = ctx
            .session
            .map(|s| {
                s.strip_prefix(&prefix).filter(|id| valid_id(id)).ok_or_else(|| {
                    error("The Codex project, web policy or design tools changed. Start a new conversation.")
                })
            })
            .transpose()?;
        let selected = self.probe(Some(&cwd)).await?.0;
        self.check_catalog(&selected.catalog)?;
        // Trusted projects can select a different provider. Recheck using
        // the actual process and working directory before sending the prompt.
        let mut rpc = Rpc::open(&selected.binary, &cwd, Some(Callbacks::new(self.inbox.clone(), tag))).await?;
        rpc.private_dir = private_dir;
        let catalog = rpc.catalog(&cwd).await?;
        if selected.catalog.auth != catalog.auth || selected.catalog.provider() != catalog.provider() {
            return Err(error(
                "The project's Codex authentication differs from the selected runtime. Check its Codex provider settings.",
            ));
        }
        self.check_catalog(&catalog)?;
        if req.model != "codex-default" && !catalog.models.contains_key(&req.model) {
            return Err(error(format!(
                "model '{}' is unavailable for this Codex account; choose Server default or a listed model",
                req.model
            )));
        }
        let (input, extra) = input::prompt(req, resume.is_some(), catalog.version.as_deref())?;
        let mut params = json!({"cwd":cwd,"approvalsReviewer":"user"});
        let method = if let Some(id) = resume {
            params["threadId"] = json!(id);
            params["excludeTurns"] = json!(true);
            "thread/resume"
        } else {
            let tools: Vec<_> = req.tools.iter()
                .map(|t| json!({"type":"function","name":t.name,"description":t.description,"inputSchema":t.input_schema}))
                .collect();
            params["dynamicTools"] = Value::Array(tools);
            "thread/start"
        };
        if !ctx.web {
            params["config"] = json!({"web_search":"disabled"});
        }
        let requested = match (req.model.as_str(), resume) {
            ("codex-default", None) => None,
            ("codex-default", Some(_)) => Some(catalog.resume_default(&mut rpc, &cwd).await?),
            (model, _) => Some(model.to_owned()),
        };
        if let Some(model) = &requested {
            params["model"] = json!(model);
        }
        // A failed resume must not become an automatic second execution.
        // Signal the driver to retire this handle for the user's next run.
        let thread = rpc.call(method, params).await.map_err(|cause| {
            if resume.is_some() {
                error(format!("Cannot resume this Codex thread. Retry with local history. {cause}"))
            } else {
                cause
            }
        })?;
        let id = thread["thread"]["id"]
            .as_str()
            .filter(|id| valid_id(id))
            .ok_or_else(|| error("missing or invalid thread id"))?;
        if resume.is_some_and(|previous| previous != id)
            || thread["cwd"].as_str().is_some_and(|path| Path::new(path) != cwd)
            || thread["thread"]["ephemeral"] == true
        {
            return Err(error("Codex did not open the requested persistent project thread."));
        }
        // Older peers omit this response field. Never send user input if
        // the effective reviewer would silently decide in the user's place.
        if thread.get("approvalsReviewer").is_some_and(|reviewer| reviewer != "user") {
            return Err(error(
                "Codex could not enable manual approval. Check its native approval settings and managed policies. No prompt was sent.",
            ));
        }
        if thread["modelProvider"].as_str().is_some_and(|provider| provider != catalog.provider()) {
            return Err(error("Codex switched providers. Check the project configuration. No prompt was sent."));
        }
        let model = thread["model"].as_str().or(requested.as_deref()).unwrap_or(&req.model);
        if requested.as_deref().is_some_and(|selected| catalog.models.contains_key(selected) && model != selected) {
            return Err(error("Codex selected a different model. Check the project configuration and retry."));
        }
        if catalog.images.get(model) == Some(&false) && input.iter().any(|b| b["type"] == "image") {
            return Err(error(format!(
                "Codex model '{model}' does not accept images. Choose a model with image support."
            )));
        }
        let mut turn = json!({"threadId":id});
        turn["input"] = Value::Array(input);
        if !extra.is_null() {
            turn["additionalContext"] = extra;
        }
        if let Some(effort) = req.output_config.as_ref().and_then(|o| o["effort"].as_str()) {
            let choices = catalog.efforts.get(model);
            if choices.is_some_and(|choices| !choices.iter().any(|e| e == effort)) {
                return Err(error(format!("Codex model '{model}' does not support '{effort}' reasoning effort.")));
            }
            turn["effort"] = json!(effort);
        }
        notify(StreamEvent::ReportedModel(model.into()));
        rpc.model = Some(model.into());
        rpc.session = Some(format!("{prefix}{id}"));
        let started = rpc.call("turn/start", turn).await?;
        let turn_id = started["turn"]["id"].as_str().ok_or_else(|| error("missing Codex turn id"))?;
        rpc.active = Some(json!({"threadId":id,"turnId":turn_id}));
        Ok(rpc)
    }
}
