//! Runtime implementations. The agent driver depends only on provider::Adapter.
use provider::ProviderError;
#[cfg(test)]
use provider::run_tag;
pub use scripted::FakeProvider;
use vangogh_runtime::{messages, provider};

pub mod claude;
pub mod codex;
pub mod demo;
pub mod scripted;

mod environment;

/// Keep the selected CLI's native environment. Remove other runtimes' secrets
/// even when an explicit command environment overrides the inherited one.
pub fn other_credentials(selected: &str) -> impl Iterator<Item = &'static str> + '_ {
    environment::PRIVATE
        .iter()
        .copied()
        .filter(move |(name, _)| *name != selected)
        .flat_map(|(_, keys)| keys.lines().filter(|s| !s.ends_with('*')))
}
