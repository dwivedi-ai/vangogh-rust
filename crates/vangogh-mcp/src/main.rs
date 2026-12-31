//! `vangogh-mcp`: vanGogh's MCP server on stdio. See the crate README for setup.

use anyhow::Context;
use clap::{Parser, ValueEnum};
use vangogh_mcp::{Exports, HttpBackend, McpServer, RunMode, SessionConfig};
use vangogh_schema::NodeId;

#[derive(Clone, Copy, ValueEnum)]
enum Mode {
    /// Every change is staged for a person to review in vanGogh.
    Suggest,
    /// Runs may also apply their changes (if the project's AI policy allows it).
    Apply,
}

/// Lets an MCP client design in vanGogh with vanGogh's tools, scopes, drafts and run tracking.
#[derive(Parser)]
#[command(name = "vangogh-mcp", version)]
struct Args {
    /// The running vangogh-server.
    #[arg(long, env = "VANGOGH_SERVER_URL", default_value = vangogh_mcp::DEFAULT_SERVER)]
    server: String,
    /// Only this file (its id, from vanGogh or list_files). It opens automatically.
    #[arg(long, env = "VANGOGH_MCP_FILE")]
    file: Option<String>,
    /// Only this project's files.
    #[arg(long, env = "VANGOGH_MCP_PROJECT")]
    project: Option<String>,
    /// Only these layers (and what's inside them) may be changed. Repeatable; needs --file.
    #[arg(long = "node", value_name = "ID")]
    nodes: Vec<NodeId>,
    /// The most the agent may do.
    #[arg(long, value_enum, default_value = "suggest")]
    mode: Mode,
    /// Let the agent save pictures of its work (PNG, JPG, PDF) in this folder, and nowhere else.
    #[arg(long, env = "VANGOGH_MCP_EXPORTS", value_name = "FOLDER")]
    exports: Option<std::path::PathBuf>,
    /// Name shown in vanGogh for the agent (default: the MCP client's name).
    #[arg(long)]
    agent_name: Option<String>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // stdout carries the protocol; logs go to stderr.
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("VANGOGH_MCP_LOG")
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .init();
    let args = Args::parse();
    if !args.nodes.is_empty() && args.file.is_none() {
        anyhow::bail!("--node needs --file (node ids are per file)");
    }
    let config = SessionConfig {
        file: args.file,
        project: args.project,
        nodes: args.nodes,
        mode: match args.mode {
            Mode::Suggest => RunMode::Suggest,
            Mode::Apply => RunMode::Apply,
        },
        agent_name: args.agent_name,
    };
    let mut server = McpServer::new(HttpBackend::new(args.server), config);
    if let Some(folder) = args.exports {
        let exports = Exports::open(&folder).with_context(|| format!("can't export to {}", folder.display()))?;
        server = server.exporting_to(exports);
    }
    let stdin = tokio::io::BufReader::new(tokio::io::stdin());
    server.serve(stdin, tokio::io::stdout()).await?;
    Ok(())
}
