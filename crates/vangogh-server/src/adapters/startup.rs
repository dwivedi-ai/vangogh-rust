//! Bundled runtime registration from the startup options.
#[cfg(all(feature = "bundled-web", not(debug_assertions)))]
use anyhow::Context;
use anyhow::Result;
use std::path::{Path, PathBuf};
use vangogh_adapters::{claude, codex, demo};
use vangogh_server::ai::AdapterConfig;
const PROVIDERS: &str = "Runtime configuration";
#[derive(clap::Args)]
pub(super) struct Installed {
    /// claude-adapter checkout to start as a sidecar for AI (the vendored copy: ./tools/claude-adapter).
    #[arg(help_heading = PROVIDERS, long, env = "VANGOGH_ADAPTER_DIR", group = "provider")]
    adapter_dir: Option<PathBuf>,
    /// Use an existing local Claude bridge. Provide the adapter key separately.
    #[arg(help_heading = PROVIDERS, long, env = "VANGOGH_ADAPTER_URL", hide_env_values = true, group = "provider")]
    adapter_url: Option<String>,
    /// API key of the running claude-adapter (if it requires one).
    #[arg(help_heading = PROVIDERS, long, env = "VANGOGH_ADAPTER_KEY", hide_env_values = true)]
    adapter_key: Option<String>,
    /// Start no AI of vanGogh's own: for outside agents only (scripts/native-agent.mjs), and tests.
    #[arg(long, hide = true)]
    ai_off: bool,
    /// Use scripted replies in isolated tests.
    #[arg(long, hide = true, env = "VANGOGH_AI_DEMO")]
    ai_demo: bool,
    /// Use the Anthropic API with this key instead of claude-adapter.
    #[arg(help_heading = PROVIDERS, long, env = "VANGOGH_ANTHROPIC_API_KEY", hide_env_values = true, group = "provider")]
    anthropic_api_key: Option<String>,
    /// Run with Codex only. Without this flag both installed agents are discovered.
    #[arg(help_heading = PROVIDERS, long, group = "provider")]
    ai_codex: bool,
}
/// Resolve managed code relative to this installation, never a project or the
/// user-selected working directory. An explicit checkout is an operator override.
fn bundled_adapter() -> Result<PathBuf> {
    // Distribution puts the executable in bin/ beside tools/. A source
    // launch also embeds the editor, but target/debug/ has no adapter.
    #[cfg(all(feature = "bundled-web", not(debug_assertions)))]
    {
        let executable = std::env::current_exe()?;
        let root = executable.parent().and_then(Path::parent).context("missing installation directory")?;
        Ok(root.join("tools/claude-adapter"))
    }
    #[cfg(any(not(feature = "bundled-web"), debug_assertions))]
    {
        Ok(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/claude-adapter"))
    }
}

impl Installed {
    pub(super) fn adapter(&self, user_dir: Option<&Path>) -> Result<AdapterConfig> {
        if self.ai_off {
            return Ok(AdapterConfig::None);
        }
        if self.ai_demo {
            return Ok(demo::install().into());
        }
        if self.ai_codex {
            return Ok(codex::install(Default::default()).into());
        }
        if let Some(key) = &self.anthropic_api_key {
            return Ok(claude::install_api(key.clone()).into());
        }
        let claude = match &self.adapter_url {
            Some(url) => claude::install_bridge(url.clone(), self.adapter_key.clone()),
            None => {
                let dir = match &self.adapter_dir {
                    Some(dir) => dir.clone(),
                    None => bundled_adapter()?,
                };
                claude::install_managed(
                    dir,
                    user_dir.unwrap_or_else(|| Path::new(".vangogh")).join("logs/claude-adapter.log"),
                )
            }
        };
        // A configured Claude bridge is the default; Codex stays available.
        let mut installed = vec![codex::install(Default::default()).into(), claude.into()];
        if self.adapter_dir.is_some() || self.adapter_url.is_some() {
            installed.swap(0, 1);
        }
        Ok(AdapterConfig::Registry(installed))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Args;
    use super::*;
    use clap::Parser;

    /// Each installed runtime's ID and default model, in registration order.
    fn installed(config: AdapterConfig) -> Vec<(&'static str, &'static str)> {
        let entries = match config {
            AdapterConfig::Registry(entries) => entries,
            single => vec![single],
        };
        entries
            .iter()
            .map(|entry| match entry {
                AdapterConfig::Installed(installation) => (installation.id(), installation.default_model()),
                AdapterConfig::None => ("off", entry.default_model()),
                _ => panic!("startup installs through the adapters"),
            })
            .collect()
    }

    fn startup(flags: &[&str]) -> Vec<(&'static str, &'static str)> {
        installed(Args::try_parse_from(flags).unwrap().installed.adapter(None).unwrap())
    }

    #[test]
    fn normal_startup_discovers_both_without_reading_stdin() {
        for flags in [&["server"][..], &["server", "--dev"]] {
            assert_eq!(startup(flags), [("codex", "codex-default"), ("claude-adapter", "claude-default")]);
        }
        assert!(bundled_adapter().unwrap().is_absolute());
    }

    #[test]
    #[cfg(debug_assertions)]
    fn source_startup_finds_the_adapter_without_a_project_dependency() {
        let dir = bundled_adapter().unwrap();
        assert!(dir.join("pyproject.toml").is_file());
        assert!(dir.join("src/claude_adapter/cli.py").is_file());
    }

    #[test]
    fn explicit_bridge_still_leaves_codex_available() {
        let runtimes = startup(&["server", "--adapter-url", "http://127.0.0.1:4444"]);
        assert_eq!(runtimes, [("claude-adapter", "sonnet"), ("codex", "codex-default")]);
    }

    #[test]
    fn the_metered_api_runs_alone_with_a_model_id() {
        assert_eq!(startup(&["server", "--anthropic-api-key=fixture"]), [("anthropic", "claude-sonnet-5-5")]);
    }

    #[test]
    fn test_modes_never_start_a_configured_provider() {
        for setting in [
            "--adapter-url=http://127.0.0.1:4444",
            "--adapter-dir=example",
            "--anthropic-api-key=fixture",
            "--ai-codex",
        ] {
            assert_eq!(startup(&["server", "--ai-off", setting]), [("off", "default")]);
            assert_eq!(startup(&["server", setting, "--ai-demo"]), [("demo", "vangogh-demo")]);
        }
        assert!(Args::try_parse_from(["server", "--adapter-dir=example", "--anthropic-api-key=fixture"]).is_err());
    }
}
