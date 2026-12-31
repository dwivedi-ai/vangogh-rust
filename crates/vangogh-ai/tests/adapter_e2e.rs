//! End to end through the real claude-adapter (TODO P0 exit: "AI works end to end through the
//! real adapter and the fake provider in CI"): vanGogh's agent loop → the vendored adapter's HTTP
//! server → its stand-in `claude` CLI (`tools/claude-adapter/tests/fake_claude.py`, scenario
//! `vangogh_design`), which calls vanGogh's own tools back over MCP, like the real CLI. No Claude calls.
//!
//! Needs the adapter's environment: `cd tools/claude-adapter && uv sync`, then
//! `cargo test -p vangogh-ai --test adapter_e2e -- --ignored` (CI job `rust`).

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use vangogh_ai::{Agent, RunConfig, Toolset};
use vangogh_commands::Registry;
use vangogh_doc::{Doc, Draft, IdGen};

/// The adapter process; killed when the test ends, however it ends.
struct Adapter {
    child: Child,
    _home: tempfile::TempDir,
}

impl Drop for Adapter {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[tokio::test]
#[ignore = "needs tools/claude-adapter's environment (uv sync); CI runs it"]
async fn a_run_goes_through_claude_adapter_and_back_over_mcp() {
    let (_adapter, url) = start_adapter("vangogh_design").await;
    let registry = Registry::standard();
    let tools = Toolset::new(&registry);
    let provider = vangogh_adapters::claude::claude_adapter(url, None);
    let live = Doc::new_with_page("Page 1");
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(7, &live);
    let cfg = RunConfig::new("sonnet");
    let out = Agent { provider: &provider, registry: &registry, tools: &tools }
        .run(&mut draft, &mut ids, "Add a login screen", &cfg, &mut |_| {})
        .await;

    // The CLI's tool calls ran in vanGogh's draft, in order, and the run finished with its summary.
    let steps: Vec<(&str, bool)> = out.steps.iter().map(|s| (s.tool.as_str(), s.ok)).collect();
    assert_eq!(steps, [("frame_create", true), ("get_snapshot", true), ("finish", true)], "{:?}", out.steps);
    assert!(out.steps[1].result.starts_with("snapshot of "), "{}", out.steps[1].result);
    assert_eq!(out.snapshots, 1);
    assert_eq!(out.summary.as_deref(), Some("Added a Login screen."));
    let screen = draft.view().document().nodes.values().find(|n| n.name == "Login").expect("the screen is staged");
    assert!(screen.screen.is_some());
    assert!(live.document().nodes.values().all(|n| n.name != "Login"), "the live document is untouched");
    assert!(out.session_id.is_some(), "claude-adapter names the Claude session to continue");

    // Context use as of the last reply (the finish turn: 10 prompt + 5 output tokens in the fake
    // CLI). A fresh adapter learns a model's window from the CLI's final result line, which comes
    // after the closing request: until then vanGogh's table stands in (200k for a model it doesn't
    // know); the adapter keeps what it learns (models.json) for every later run.
    let ctx = out.context_use.expect("the run measured its context use");
    assert_eq!(
        (ctx.tokens, ctx.window, ctx.window_source, ctx.model.as_deref()),
        (15, 200_000, vangogh_ai::WindowSource::Table, Some("claude-test"))
    );
    // The run ended at finish (one request per tool step); the closing request, sent afterwards,
    // lets the CLI answer the finish result and end.
    assert_eq!(out.requests.len(), 3);
    let closing = out.closing.expect("claude-adapter keeps the conversation: it gets closed");
    // The bridge has the snapshot already: it accepts the conversation without it.
    assert!(!serde_json::to_string(&closing.request.messages).unwrap().contains("image/png"));
    let stat = closing.send(&provider).await.expect("the conversation closes");
    assert!(stat.closing);
    // Now the adapter lists the window Claude Code reported in /v1/models.
    assert_eq!(provider.context_window("claude-test").await, Some(1_000_000));
}

/// Plan § 2 follow-up: a reply cut at the output limit mid tool call. claude-adapter drops the
/// cut call with the reply, so the run continues with a plain request (a tool_result for the cut
/// call is refused: 409 "No tool call is waiting"); the resumed session sends it again and finishes.
#[tokio::test]
#[ignore = "needs tools/claude-adapter's environment (uv sync); CI runs it"]
async fn a_reply_cut_at_the_output_limit_continues_through_claude_adapter() {
    let (_adapter, url) = start_adapter("vangogh_cut").await;
    let registry = Registry::standard();
    let tools = Toolset::new(&registry);
    let provider = vangogh_adapters::claude::claude_adapter(url, None);
    let live = Doc::new_with_page("Page 1");
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(7, &live);
    let cfg = RunConfig::new("sonnet");
    let out = Agent { provider: &provider, registry: &registry, tools: &tools }
        .run(&mut draft, &mut ids, "Add a login screen", &cfg, &mut |_| {})
        .await;
    assert_eq!(out.stop, vangogh_ai::Stop::Finished, "{:?}", out.stop);
    let steps: Vec<(&str, bool)> = out.steps.iter().map(|s| (s.tool.as_str(), s.ok)).collect();
    assert_eq!(steps, [("frame_create", true), ("finish", true)], "the cut call never ran: {:?}", out.steps);
    assert!(draft.view().document().nodes.values().any(|n| n.name == "Login"));
    // The live bridge recognizes the exact original prefix. Its continuation and
    // closing request must stay free of results for discarded, incomplete calls.
    let closing = out.closing.expect("the bridge needs its final acknowledgment");
    let wire = &closing.request.messages;
    assert!(wire[1].content.iter().any(|b| b["id"] == "toolu_cut"));
    assert_eq!(wire[2].content.len(), 1);
    let text = wire[2].content[0]["text"].as_str().unwrap();
    assert!(text.starts_with("Continue the unfinished task") && text.contains("(run_command) was cut off"), "{text}");
    assert!(closing.send(&provider).await.unwrap().closing);
    // Saved transcripts must be complete even for a bridge with no pending call.
    let saved = &out.messages[2].content;
    assert_eq!(saved[0]["tool_use_id"], "toolu_cut");
    assert_eq!(saved[0]["is_error"], true);
    assert_eq!(saved[1], wire[2].content[0]);
}

/// claude-adapter on a free port, with a home of its own whose fake CLI plays `scenario`.
async fn start_adapter(scenario: &str) -> (Adapter, String) {
    let adapter_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/claude-adapter");
    let venv = std::env::var_os("UV_PROJECT_ENVIRONMENT").unwrap_or_else(|| ".venv".into());
    let bin = adapter_dir.join(venv).join("bin");
    assert!(bin.join("claude-adapter").exists(), "run `uv sync` in {} first", adapter_dir.display());

    // A home of its own: the fake CLI reads its scenario from $HOME, the adapter keeps its data there.
    let guard = tempfile::Builder::new().prefix("vg-adapter-").tempdir().unwrap();
    let home = guard.path();
    std::fs::write(home.join("scenario.json"), format!(r#"{{"name": "{scenario}"}}"#)).unwrap();
    // The CLI's result line reports the model's context window, as Claude Code 2.1.x does.
    std::fs::write(
        home.join("model_usage.json"),
        r#"{"claude-test": {"inputTokens": 50, "outputTokens": 25, "contextWindow": 1000000, "maxOutputTokens": 128000, "canonicalModel": "claude-test"}}"#,
    )
    .unwrap();
    let claude = home.join("claude");
    let fake = std::fs::read_to_string(adapter_dir.join("tests/fake_claude.py")).unwrap();
    std::fs::write(&claude, format!("#!/usr/bin/env python3\n{fake}")).unwrap();
    std::fs::set_permissions(&claude, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();

    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let bins = std::iter::once(bin.clone()).chain(std::env::split_paths(&path));
    let adapter = Adapter {
        child: Command::new(bin.join("claude-adapter"))
            .args(["serve", "--host", "127.0.0.1", "--port", &port.to_string()])
            .env_clear()
            .env("PATH", std::env::join_paths(bins).unwrap())
            .env("HOME", home)
            .env("CLAUDE_ADAPTER_PROVIDER", "anthropic")
            .env("ANTHROPIC_API_KEY", "fake-test-key")
            .env("CLAUDE_ADAPTER_CLAUDE_BIN", &claude)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start claude-adapter"),
        _home: guard,
    };
    let url = format!("http://127.0.0.1:{port}");
    let started = Instant::now();
    while reqwest::get(format!("{url}/health")).await.map(|r| !r.status().is_success()).unwrap_or(true) {
        assert!(started.elapsed() < Duration::from_secs(30), "claude-adapter didn't start");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    (adapter, url)
}
