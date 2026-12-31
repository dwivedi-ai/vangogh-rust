//! The runtimes a server starts with. Each adapter sets up its own runtime (vangogh-adapters);
//! the server only registers what was installed.
use super::provider::Connection;
use super::*;
use vangogh_ai::controls::{Installation, RuntimeStatus};

/// How the server reaches its AI runtimes.
pub enum AdapterConfig {
    /// Install an ordered set. The first entry is the server default.
    Registry(Vec<AdapterConfig>),
    /// A runtime as its adapter set it up (boxed: its status is large, and registries hold many).
    Installed(Box<Installation>),
    /// A ready-made provider with nothing to manage (tests use a scripted provider).
    Provider(Arc<Provider>),
    /// AI disabled.
    None,
}

impl From<Installation> for AdapterConfig {
    fn from(installation: Installation) -> Self {
        Self::Installed(Box::new(installation))
    }
}

impl AdapterConfig {
    pub fn default_model(&self) -> &'static str {
        match self {
            Self::Registry(entries) => entries.first().map_or("default", Self::default_model),
            Self::Installed(installation) => installation.default_model(),
            Self::Provider(p) => p.default_model(),
            Self::None => "default",
        }
    }

    pub(super) fn install(self, out: &mut Vec<(Connection, String)>) {
        let model = self.default_model().to_owned();
        let connection = match self {
            Self::Registry(entries) => {
                for entry in entries {
                    entry.install(out);
                }
                return;
            }
            Self::Installed(installation) => Connection::new(*installation),
            Self::Provider(p) => Connection::new(Installation::embedded(p, "Using an embedded provider.")),
            Self::None => Connection::off(RuntimeStatus {
                message: "AI is disabled for this server.".into(),
                ..Default::default()
            }),
        };
        out.push((connection, model));
    }
}
