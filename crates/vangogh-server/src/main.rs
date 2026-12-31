#[cfg(feature = "bundled-web")]
mod bundled;

use anyhow::{Context, Result, bail};
use clap::Parser;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use tracing_subscriber::EnvFilter;
#[path = "adapters/startup.rs"]
mod startup;
use vangogh_server::{
    AppState, router,
    workspace::{Workspace, settings},
};

const RUN_SETTINGS: &str = "AI run settings";

#[derive(Parser)]
#[command(name = "vangogh-server", version, about = "vanGogh's local workspace server.")]
struct Args {
    /// Use the development workspace.
    #[arg(long)]
    dev: bool,
    /// Existing workspace folder. Overrides saved settings and the development sandbox.
    #[arg(long, env = "VANGOGH_WORKSPACE")]
    workspace: Option<PathBuf>,
    /// User-level folder (user skills in <dir>/skills). Default: ~/.vangogh
    #[arg(long, env = "VANGOGH_USER_DIR")]
    user_dir: Option<PathBuf>,
    #[arg(long, env = "VANGOGH_PORT", default_value_t = 7410)]
    port: u16,
    /// Loopback address to listen on.
    #[arg(long, env = "VANGOGH_HOST", default_value = "127.0.0.1")]
    host: IpAddr,
    #[command(flatten)]
    installed: startup::Installed,
    /// Override the primary agent's default model (alias or full ID).
    #[arg(help_heading = RUN_SETTINGS, long, env = "VANGOGH_AI_MODEL")]
    ai_model: Option<String>,
    /// Reasoning effort supported by the selected runtime and model. Defaults to the provider configuration.
    #[arg(help_heading = RUN_SETTINGS, long, env = "VANGOGH_AI_EFFORT", value_parser = effort_name)]
    ai_effort: Option<String>,
    /// Optional output token setting for adapters that support it.
    #[arg(help_heading = RUN_SETTINGS, long, env = "VANGOGH_AI_MAX_TOKENS", value_parser = clap::value_parser!(u32).range(256..=128_000))]
    ai_max_tokens: Option<u32>,
    /// Stop when standard input closes, which it does however the program that started this one ends.
    #[arg(long, hide = true)]
    until_stdin_closes: bool,
}

fn effort_name(value: &str) -> Result<String, String> {
    if (1..=64).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        Ok(value.to_owned())
    } else {
        Err("expected a reasoning effort identifier".into())
    }
}

fn main() -> Result<()> {
    // Before any thread exists: the allocator's heap limit only applies to heaps made after it.
    vangogh_server::memory::limit_heaps();
    tokio::runtime::Builder::new_multi_thread().enable_all().build()?.block_on(run())
}

async fn run() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,vangogh_server=info")),
        )
        .init();
    let args = Args::parse();
    if !args.host.is_loopback() {
        bail!("refusing to listen on {}: choose a loopback address", args.host);
    }
    let home = std::env::home_dir();
    let user_dir = args.user_dir.clone().or_else(|| home.as_ref().map(|h| h.join(".vangogh")));
    let root = settings::launch_root(args.workspace.as_deref(), args.dev, home.as_deref(), user_dir.as_deref())?;
    let adapter = args.installed.adapter(user_dir.as_deref())?;
    let model = args.ai_model.clone().unwrap_or_else(|| adapter.default_model().into());
    // Reserve the port before starting a runtime or opening any project data.
    let addr = SocketAddr::new(args.host, args.port);
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .with_context(|| format!("could not listen on {addr} (is another vangogh-server running?)"))?;
    let addr = listener.local_addr()?;
    let faces = vangogh_server::fonts::warm();
    let workspace = Workspace::launch(root.clone(), args.dev || args.workspace.is_some(), user_dir.as_deref()).await?;
    let state = AppState::from_workspace(workspace, adapter, model.clone(), user_dir)
        .await
        .with_context(|| format!("opening workspace {}", root.display()))?;
    state
        .ai
        .set_tuning(vangogh_server::ai::RunTuning { effort: args.ai_effort.clone(), max_tokens: args.ai_max_tokens });
    if args.ai_effort.is_some() || args.ai_max_tokens.is_some() {
        tracing::info!(
            model,
            effort = args.ai_effort.as_deref().unwrap_or("default"),
            max_tokens = args.ai_max_tokens,
            "AI run settings"
        );
    }
    tracing::info!("workspace {}", state.ws.root().display());
    let _ = faces.await;
    vangogh_server::fonts::watch(state.hub.clone());
    tracing::info!("listening on http://{addr}");
    // Discovery runs independently of socket readiness and manual work.
    let discovery = state.ai.clone();
    tokio::spawn(async move { discovery.status().await });
    // Send small frames immediately instead of waiting for a delayed TCP acknowledgement.
    use axum::serve::ListenerExt;
    let listener = listener.tap_io(|tcp| {
        if let Err(e) = tcp.set_nodelay(true) {
            tracing::warn!("couldn't set TCP_NODELAY: {e}");
        }
    });
    let app = router(state.clone());
    #[cfg(feature = "bundled-web")]
    let app = bundled::attach(app);
    let ai = state.ai.clone();
    let stopping = async move {
        tokio::select! {
            _ = shutdown_signal() => {}
            _ = stdin_closed(), if args.until_stdin_closes => {}
        }
        ai.release_agents().await;
    };
    let result = axum::serve(listener, app).with_graceful_shutdown(stopping).await;
    tracing::info!("shutting down; saving open documents");
    state.wait_for_writes().await;
    let drained = state.ai.stop_runs(&state.hub).await;
    let saved = state.hub.flush_all().await;
    state.ai.shutdown().await;
    // Dev servers and capture browsers a Lens run started stop with the server.
    state.lens.shutdown();
    state.live.shutdown();
    result?;
    drained?;
    saved?;
    Ok(())
}

/// Read on a thread of its own: a blocking read on the runtime would hold up its shutdown.
async fn stdin_closed() {
    let (closed, wait) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
        let _ = closed.send(());
    });
    let _ = wait.await;
}

/// Ctrl-C or SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = term => {},
    }
}
