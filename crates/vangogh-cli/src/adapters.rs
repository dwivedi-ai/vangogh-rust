//! CLI composition only. Design and evaluation must resolve the same transport.
use anyhow::{Context, Result, bail};
use vangogh_adapters::demo::DemoProvider;
use vangogh_ai::Provider;
/// One set of installed runtime options for both design and evaluation.
#[derive(clap::Args)]
pub struct Options {
    /// Installed runtime ID: claude-adapter, anthropic, codex or demo.
    #[arg(long, default_value = "claude-adapter")]
    pub provider: String,
    /// Local bridge endpoint.
    #[arg(long, env = "VANGOGH_ADAPTER_URL", hide_env_values = true, default_value = "http://127.0.0.1:8787")]
    adapter: String,
    #[arg(long, env = "VANGOGH_ADAPTER_KEY", hide_env_values = true)]
    adapter_key: Option<String>,
    #[arg(long)]
    model: Option<String>,
}
impl Options {
    pub fn open(self) -> Result<(Provider, String)> {
        let p = open(&self.provider, self.adapter, self.adapter_key)?;
        let model = self.model.unwrap_or_else(|| p.default_model().to_owned());
        Ok((p, model))
    }
}

fn open(name: &str, endpoint: String, key: Option<String>) -> Result<Provider> {
    Ok(match name {
        "claude-adapter" => vangogh_adapters::claude::claude_adapter(endpoint, key),
        "demo" => Provider::new(DemoProvider::default()),
        "codex" => Provider::new(vangogh_adapters::codex::Codex::default()),
        "anthropic" => vangogh_adapters::claude::anthropic(
            std::env::var("ANTHROPIC_API_KEY").context("--provider anthropic needs ANTHROPIC_API_KEY")?,
        ),
        _ => bail!("No installed runtime named {name}"),
    })
}
