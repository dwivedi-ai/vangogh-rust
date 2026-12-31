//! vanGogh's local server: hosts a workspace of project folders and live-syncs open documents.

pub mod activity;
pub mod ai;
pub mod api;
pub mod assets;
pub mod blobs;
pub mod code;
pub mod code_runs;
pub mod comments;
pub mod design_sense;
pub mod design_system;
pub mod docs;
pub mod drafts;
pub mod error;
pub mod export;
pub mod external;
pub mod fonts;
pub mod fsbrowse;
pub mod guard;
pub mod guidance;
pub mod handoff;
pub mod history;
pub mod jsonl;
pub mod lens;
pub mod libraries;
pub mod lint;
pub mod live;
pub mod memory;
mod metadata;
pub mod model;
pub mod policy;
pub mod research;
pub mod restore_screen;
pub mod runs;
pub mod sessions;
pub mod skills;
pub mod status;
pub mod storage;
pub mod thumbs;
pub mod versions;
pub mod wire;
pub mod workspace;
pub mod ws;

pub use api::router;
use comments::Comments;
use docs::DocHub;
use sessions::Sessions;
use std::sync::Arc;
use vangogh_commands::Registry;
use workspace::Workspace;

#[derive(Clone)]
pub struct AppState {
    pub ws: Arc<Workspace>,
    /// A shared permit per workspace mutation. Exclusive access drains handlers
    /// that outlived their HTTP connection before shutdown snapshots are taken.
    pending_writes: Arc<tokio::sync::RwLock<()>>,
    /// Where documents and images are kept.
    pub storage: storage::Storage,
    pub hub: Arc<DocHub>,
    pub registry: Arc<Registry>,
    pub sessions: Arc<Sessions>,
    pub comments: Arc<Comments>,
    pub skills: Arc<skills::SkillsStore>,
    pub ai: Arc<ai::AiService>,
    /// vanGogh Lens runs (opening codebases).
    pub lens: Arc<lens::Lens>,
    /// Interact mode's live apps.
    pub live: Arc<live::Live>,
}

impl AppState {
    pub async fn wait_for_writes(&self) {
        drop(self.pending_writes.write().await);
    }

    /// A server state with AI turned off.
    pub async fn open(workspace_root: impl Into<std::path::PathBuf>) -> anyhow::Result<AppState> {
        Self::open_with_ai(workspace_root, ai::AdapterConfig::None, String::new()).await
    }

    pub async fn open_with_ai(
        workspace_root: impl Into<std::path::PathBuf>,
        adapter: ai::AdapterConfig,
        model: String,
    ) -> anyhow::Result<AppState> {
        Self::open_with(workspace_root, adapter, model, None).await
    }

    /// `user_dir` is the user-level folder (`~/.vangogh`: user skills); `None` in tests.
    pub async fn open_with(
        workspace_root: impl Into<std::path::PathBuf>,
        adapter: ai::AdapterConfig,
        model: String,
        user_dir: Option<std::path::PathBuf>,
    ) -> anyhow::Result<AppState> {
        Self::from_workspace(Workspace::open(workspace_root).await?, adapter, model, user_dir).await
    }

    pub async fn from_workspace(
        mut workspace: Workspace,
        adapter: ai::AdapterConfig,
        model: String,
        user_dir: Option<std::path::PathBuf>,
    ) -> anyhow::Result<AppState> {
        workspace.user_dir.clone_from(&user_dir);
        let ws = Arc::new(workspace);
        let storage = storage::Storage::local(&ws);
        let registry = Arc::new(Registry::standard());
        let hub = DocHub::new(ws.clone(), &storage, registry.clone());
        let sessions = Arc::new(Sessions::new(ws.clone()));
        let comments = Arc::new(Comments::new(ws.clone()));
        let skills =
            Arc::new(skills::SkillsStore::new(ws.clone(), user_dir, Arc::new(vangogh_ai::Toolset::new(&registry))));
        let ai = Arc::new(
            ai::AiService::start(
                adapter,
                registry.clone(),
                sessions.clone(),
                comments.clone(),
                skills.clone(),
                ws.clone(),
                model,
            )
            .await,
        );
        let lens = Arc::new(lens::Lens::default());
        let live = Arc::new(live::Live::default());
        Ok(AppState {
            ws,
            storage,
            hub,
            registry,
            sessions,
            comments,
            skills,
            ai,
            lens,
            live,
            pending_writes: Default::default(),
        })
    }
}
