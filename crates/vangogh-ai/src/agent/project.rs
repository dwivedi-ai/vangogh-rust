//! Host reads can involve project storage. Both the model loop and external
//! batches await them in call order, without holding a live document lock.
use super::{CallOutcome, Doc, RunConfig, Value, can_save_note, short};
use futures::future::BoxFuture;
use std::sync::Arc;

/// The host owns originals and immutable revisions. No filesystem access or
/// workspace paths are needed in the provider protocol for this lookup.
pub trait ProjectAssets: std::fmt::Debug + Send + Sync {
    fn lookup(&self, query: String) -> BoxFuture<'_, Result<String, String>>;
    fn verify(&self, pins: Vec<crate::research::AssetReference>) -> BoxFuture<'_, Result<(), String>>;
    fn save_reference(&self, reference: crate::research::TextReference) -> BoxFuture<'_, Result<String, String>>;
    /// Save a picture the runtime made with the project's assets.
    fn save_picture(&self, file: std::path::PathBuf) -> BoxFuture<'_, Result<(), String>>;
    fn record_source(&self, credit: crate::research::AssetSource) -> BoxFuture<'_, Result<String, String>>;
}

/// The host binds this reader to the current file, session and permissions.
/// A tool call cannot select a different project or request personal preferences.
pub trait ProjectContext: std::fmt::Debug + Send + Sync {
    /// Revalidate the original location before using any saved path.
    fn authorize(&self) -> Result<(), String>;
    /// Did this run retrieve a different revision from the starting context?
    fn changed(&self) -> bool;
    fn read(self: Arc<Self>, doc: Doc, input: Value) -> BoxFuture<'static, Result<String, String>>;
}

impl RunConfig {
    /// Disk checks can block on a linked project. The synchronous command
    /// path already runs on a blocking worker in external runs.
    pub async fn authorize_project(&self) -> Result<(), String> {
        let Some(project) = self.project_context.clone() else { return Ok(()) };
        tokio::task::spawn_blocking(move || project.authorize())
            .await
            .map_err(|_| "policy: cannot confirm project access")?
    }
}

pub fn is_project_read(name: &str) -> bool {
    matches!(name, "get_guidance" | "find_project_assets")
}

pub async fn read_project(cfg: &RunConfig, doc: &Doc, name: &str, input: &Value) -> CallOutcome {
    let (summary, result) = match name {
        "get_guidance" => {
            let Some(reader) = &cfg.project_context else {
                return CallOutcome::refused(name, input, "Project guidance is unavailable in this run".into());
            };
            let result = reader
                .clone()
                .read(doc.clone(), input.clone())
                .await
                .and_then(|raw| crate::outline::text_page(raw, input, "guidance", name, "guidancePart"));
            ("Read project guidance", result)
        }
        "find_project_assets" => {
            let query = input.as_object().and_then(|args| match args.get("query") {
                None if args.is_empty() => Some(""),
                Some(Value::String(q)) if args.len() == 1 => Some(q.as_str()),
                _ => None,
            });
            if let Err(reason) = cfg.authorize_project().await {
                return CallOutcome::refused(name, input, reason);
            }
            let result = match (&cfg.assets, query) {
                (_, None) => Err("invalid_args: pass only an optional query string".into()),
                (Some(assets), Some(q))
                    if cfg.read_roots.is_none() && (can_save_note(cfg) || cfg.research.is_some()) =>
                {
                    assets.lookup(q.to_owned()).await.map_err(|_| "Could not read project assets".to_owned())
                }
                _ => Err("policy: project assets are unavailable in this run".to_owned()),
            };
            ("Checked project asset revisions", result)
        }
        _ => return CallOutcome::refused(name, input, "Unknown project tool".into()),
    };
    CallOutcome {
        tool: name.into(),
        input: input.clone(),
        ok: result.is_ok(),
        summary: result.as_ref().map_or_else(|e| short(e), |_| summary.to_owned()),
        result: result.unwrap_or_else(|e| e),
        changed: vec![],
        ops: vec![],
        image: None,
        new_errors: vec![],
        effect: Default::default(),
    }
}
