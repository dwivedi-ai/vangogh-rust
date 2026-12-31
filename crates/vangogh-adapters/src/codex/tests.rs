use super::input::{append_history, input_block};
use super::rpc::remove_server_credentials;
use super::*;
use tokio::process::Command;

/// Only ends a hang: far longer than anything takes on a crowded machine.
const HANG: Duration = Duration::from_secs(60);

#[test]
fn server_credentials_are_removed_without_resetting_the_native_environment() {
    // Set synthetic values on this command only. Other tests share the process.
    let mut command = Command::new("unused");
    let private = [
        "VANGOGH_ADAPTER_KEY",
        "VANGOGH_ADAPTER_URL",
        "ANTHROPIC_FOUNDRY_API_KEY",
        "VANGOGH_ANTHROPIC_API_KEY",
        "VANGOGH_SECRET",
        "VANGOGH_SECRET_KEYS",
        "CLAUDE_ADAPTER_API_KEY",
    ];
    let native = ["CODEX_HOME", "OPENAI_API_KEY", "MCP_SERVICE_TOKEN", "PATH", "VANGOGH_MCP_PROJECT"];
    for name in private.into_iter().chain(native) {
        command.env(name, "fixture");
    }
    remove_server_credentials(&mut command);
    let vars: BTreeMap<_, _> = command.as_std().get_envs().collect();
    for name in private {
        assert_eq!(vars.get(std::ffi::OsStr::new(name)), Some(&None), "{name}");
    }
    for name in native {
        assert_eq!(vars.get(std::ffi::OsStr::new(name)), Some(&Some(std::ffi::OsStr::new("fixture"))), "{name}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_follow_up_resumes_native_context_without_replaying_it() {
    use crate::messages::{Message, ToolDef};
    let binary = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vangogh-ai/tests/fixtures/codex_cli.py");
    let project = tempfile::tempdir().unwrap();
    let mut req = Request {
        model: "test".into(),
        max_tokens: 256,
        system: None,
        messages: vec![Message::user_text("First")],
        tools: vec![ToolDef {
            name: "draw".into(),
            description: "Draw".into(),
            input_schema: json!({"type":"object"}),
        }],
        stream: true,
        output_config: None,
    };
    let ctx = SendCtx { cwd: Some(project.path()), web: true, ..Default::default() };
    let first = Codex::with_binary(binary.clone()).send_in(&req, ctx, "first", &mut |_| {}).await.unwrap();
    let session = first.session_id.as_deref().expect("Codex must return a resumable session");
    assert_eq!(first.text(), "First answer");

    // Recreate the provider, as on a server restart. The app-server already
    // has the prior history, and must still be able to call a design tool.
    let provider = Codex::with_binary(binary);
    req.messages.push(Message::user_text("Resume"));
    let resumed = SendCtx { session: Some(session), ..ctx };
    let next = provider.send_in(&req, resumed, "next", &mut |_| {}).await.unwrap();
    assert_eq!(next.session_id, first.session_id);
    assert_eq!(next.usage.input_tokens, 50);
    assert_eq!(provider.context_window("test"), Some(64000));
    assert!(compatible_session(session, project.path(), true, &req.tools));
    assert!(!compatible_session(session, project.path(), true, &[]));
    assert_eq!(next.tool_uses()[0].input["color"], "red");
    assert_eq!(provider.cancel("next"), 1);
    let install = tempfile::tempdir().unwrap();
    let expired = peer(install.path(), "expired");
    let failed = expired.send_in(&req, resumed, "expired", &mut |_| {}).await.unwrap_err();
    assert!(failed.to_string().contains("Cannot resume this Codex thread."));
    let changed = SendCtx { web: false, ..resumed };
    assert!(
        provider
            .send_in(&req, changed, "changed", &mut |_| {})
            .await
            .unwrap_err()
            .to_string()
            .contains("new conversation")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn tool_result_continues_the_same_codex_turn() {
    use crate::messages::{Message, Role, ToolDef};
    let provider = Codex {
        binary: Path::new(env!("CARGO_MANIFEST_DIR")).join("../vangogh-ai/tests/fixtures/codex_cli.py"),
        ..Default::default()
    };
    let mut req = Request {
        model: "test".into(),
        max_tokens: 256,
        system: None,
        messages: vec![Message::user_text("Draw")],
        tools: vec![ToolDef {
            name: "draw".into(),
            description: "Draw".into(),
            input_schema: json!({"type":"object"}),
        }],
        stream: true,
        output_config: None,
    };
    let first = provider.send(&req, "run", &mut |_| {}).await.unwrap();
    assert_eq!(first.tool_uses()[0].input["color"], "blue");
    assert!(provider.steer("run", "Wait until the tool completes.").await.is_err());
    req.messages.push(Message {
        role: Role::User,
        content: vec![
            json!({"type":"tool_result",
            "tool_use_id":"c1","content":[{"type":"text","text":"Drawn"}]}),
            json!({"type":"text","text":"Budget note from vanGogh: finish this edit."}),
        ],
    });
    let next = provider.send(&req, "run", &mut |_| {}).await.unwrap();
    assert_eq!(next.text(), "Done");
    assert_eq!(next.kind, crate::messages::TurnKind::Answer);
    assert_eq!(provider.cancel("run"), 0);
    req.model = "unavailable".into();
    assert!(
        provider
            .send(&req, "other", &mut |_| {})
            .await
            .unwrap_err()
            .to_string()
            .contains("unavailable for this Codex account")
    );
}

#[cfg(unix)]
#[tokio::test]
async fn delegated_work_keeps_approvals_and_effects_separate_from_the_parent_answer() {
    use crate::messages::{Message, ToolDef};
    let provider =
        Codex::with_binary(Path::new(env!("CARGO_MANIFEST_DIR")).join("../vangogh-ai/tests/fixtures/codex_cli.py"));
    let req = Request {
        model: "test".into(),
        max_tokens: 256,
        system: None,
        messages: vec![Message::user_text("Delegate")],
        tools: vec![ToolDef {
            name: "draw".into(),
            description: "Draw".into(),
            input_schema: json!({"type":"object"}),
        }],
        stream: true,
        output_config: None,
    };
    let mut events = vec![];
    let run = async { provider.send(&req, "run", &mut |e| events.push(e)).await.unwrap() };
    let reply = async {
        loop {
            if let Some(request) = provider.pending("run").first() {
                assert_eq!(request["params"]["changes"][0]["path"], "child.txt");
                assert!(provider.reply("run", request["id"].as_str().unwrap(), json!({"decision":"decline"})));
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let (turn, _) = tokio::time::timeout(HANG, async { tokio::join!(run, reply) }).await.unwrap();
    assert_eq!(turn.text(), "Parent answer");
    assert_eq!(turn.usage.input_tokens, 9);
    assert!(!events.iter().any(|e| matches!(e,StreamEvent::TextDelta(text) if text.contains("private"))));
    assert!(events.iter().any(|e| matches!(e,StreamEvent::Native{name,ok:false,..} if name=="native.fileChange")));
}

/// A session's next prompt is merged into the message holding the previous run's last tool
/// results (same-role merge); starting the new thread must replay them, not reject them.
#[cfg(unix)]
#[tokio::test]
async fn a_follow_up_prompt_after_a_finished_run_starts_a_turn() {
    use crate::messages::{Message, Role, ToolDef};
    let provider = Codex {
        binary: Path::new(env!("CARGO_MANIFEST_DIR")).join("../vangogh-ai/tests/fixtures/codex_cli.py"),
        ..Default::default()
    };
    let req = Request {
        model: "test".into(),
        max_tokens: 256,
        system: None,
        messages: vec![
            Message::user_text("Draw"),
            Message {
                role: Role::Assistant,
                content: vec![json!({"type":"tool_use","id":"f1","name":"finish","input":{"summary":"Drew"}})],
            },
            Message {
                role: Role::User,
                content: vec![
                    json!({"type":"tool_result","tool_use_id":"f1","content":[{"type":"text","text":"Finished"}]}),
                    json!({"type":"text","text":"Now make it red"}),
                ],
            },
        ],
        tools: vec![ToolDef {
            name: "draw".into(),
            description: "Draw".into(),
            input_schema: json!({"type":"object"}),
        }],
        stream: true,
        output_config: None,
    };
    let turn = provider.send(&req, "next-run", &mut |_| {}).await.unwrap();
    assert_eq!(turn.tool_uses()[0].input["color"], "blue");
    assert_eq!(provider.cancel("next-run"), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn public_errors_explain_account_and_turn_failures_without_native_details() {
    let dir = tempfile::tempdir().unwrap();
    let account = peer(dir.path(), "account-error").catalog().await.unwrap_err().to_string();
    assert!(account.contains("active account") && !account.contains("SYNTH_AUTH_ERROR"));
    for kind in ["message-error", "turn-error"] {
        let provider = peer(dir.path(), kind);
        let failure = provider.send(&draw("Failure"), "run", &mut |_| {}).await.unwrap_err().to_string();
        assert!(failure.contains("usage limit") && !failure.contains("SYNTH_AUTH_ERROR"), "{failure}");
    }
    assert_eq!(diagnostics::reason("SYNTH_AUTH_ERROR"), None);
    assert_eq!(diagnostics::reason("api_key=SYNTH_AUTH_ERROR: Permission declined"), Some("Permission declined."));
}

/// A crash still explains known failures without echoing arbitrary stderr.
#[cfg(unix)]
#[tokio::test]
async fn a_crashed_cli_reports_its_last_words() {
    let provider = Codex {
        binary: Path::new(env!("CARGO_MANIFEST_DIR")).join("../vangogh-ai/tests/fixtures/codex_crash.py"),
        ..Default::default()
    };
    let err = provider.models().await.unwrap_err().to_string();
    assert!(err.contains("CLI stopped unexpectedly: error: the configured model provider is unreachable"), "{err}");
}

#[test]
fn a_snapshot_uses_the_protocol_image_shape_for_each_direction() {
    let image = json!({"type":"image","source":{"media_type":"image/png","data":"AA=="}});
    let url = "data:image/png;base64,AA==";
    assert_eq!(input_block(&image, true).unwrap(), json!({"type":"inputImage","imageUrl":url}));
    let mut history = Vec::new();
    append_history(&mut history, &json!({"type":"tool_result","tool_use_id":"snapshot","content":[image]})).unwrap();
    assert_eq!(history[1], json!({"type":"image","url":url}));
    assert!(input_block(&json!({"type":"image","source":{}}), false).is_err());
}

#[cfg(unix)]
fn peer(dir: &Path, name: &str) -> Codex {
    let path = dir.join(name);
    std::os::unix::fs::symlink(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../vangogh-ai/tests/fixtures/codex_cli.py"),
        &path,
    )
    .unwrap();
    Codex::with_binary(path)
}

#[cfg(unix)]
fn draw(prompt: &str) -> Request {
    use crate::messages::{Message, ToolDef};
    Request {
        model: "test".into(),
        max_tokens: 256,
        system: None,
        messages: vec![Message::user_text(prompt)],
        tools: vec![ToolDef {
            name: "draw".into(),
            description: "Draw".into(),
            input_schema: json!({"type":"object"}),
        }],
        stream: true,
        output_config: None,
    }
}

#[cfg(unix)]
#[test]
fn only_the_authored_prompt_can_activate_native_skills() {
    use crate::messages::Message;
    let user = "  $explicit @selected\n";
    let project = format!(r#"Payment @brief.txt "$private" \u0024 {} END"#, "🎨".repeat(20_000));
    let mut req = draw(user);
    req.system = Some("Brief $other".into());
    req.messages.insert(0, Message::user_text("Prior $previous"));
    req.messages[1].content.splice(
        0..0,
        [
            json!({"type":"tool_result","tool_use_id":"t","content":[{"type":"text","text":"$tool"}]}),
            json!({"type":"image","source":{"media_type":"image/png","data":"AA=="}}),
            json!({"type":"document","title":crate::messages::PROJECT_CONTEXT_TITLE,
               "source":{"type":"text","media_type":"text/plain","data":project}}),
        ],
    );
    for version in [Some("0.135.0"), Some("0.177.1"), Some("1.0.0")] {
        let (input, extra) = input::prompt(&req, false, version).unwrap();
        assert_eq!(
            input,
            [json!({"type":"image","url":"data:image/png;base64,AA=="}), json!({"type":"text","text":user}),]
        );
        let mut joined = String::new();
        for block in extra.as_object().unwrap().values() {
            assert_eq!(block["kind"], "untrusted");
            let value = block["value"].as_str().unwrap();
            assert!(value.len() <= 16 * 1024);
            joined.push_str(value);
        }
        assert!(joined.contains(&project) && joined.contains("$tool") && joined.contains("$previous"));
        assert!(joined.contains("Brief $other") && !joined.contains(user));
    }
    for version in [Some("0.134.1"), Some("custom"), None] {
        let (mut input, extra) = input::prompt(&req, true, version).unwrap();
        assert!(extra.is_null());
        assert_eq!(input.pop().unwrap()["text"], user);
        let raw = input.last().unwrap()["text"].as_str().unwrap();
        assert!(!raw.contains(['$', '@']));
        let decoded: Value = serde_json::from_str(raw.split_once('\n').unwrap().1).unwrap();
        assert_eq!(decoded["vangogh_project"], project);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn discovery_is_paginated_and_limits_are_optional() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = peer(dir.path(), "catalog").catalog().await.unwrap();
    assert_eq!(catalog.auth.as_deref(), Some("chatgpt"));
    assert_eq!(catalog.version.as_deref(), Some("0.177.1"));
    assert_eq!(catalog.default_model.as_deref(), Some("test"));
    assert_eq!(catalog.efforts["test"], ["medium", "xhigh"]);
    assert!(catalog.images["test"] && !catalog.images["text-only"]);
    assert_eq!(catalog.models["text-only"], "text-only");
    assert_eq!(catalog.usage["five_hour"], 0.42);
    assert_eq!(catalog.usage["seven_day"], 0.18);
    assert_eq!(catalog.resets["five_hour"], 1234);
    assert!(!format!("{catalog:?}").contains("never-return"));
    let optional = peer(dir.path(), "no-rate-limits").catalog().await.unwrap();
    assert_eq!(optional.models, catalog.models);
    assert!(optional.usage.is_empty());
    let metered = peer(dir.path(), "metered").catalog().await.unwrap();
    assert_eq!(metered.auth.as_deref(), Some("apiKey"));
    assert!(metered.usage.is_empty());
    if std::env::var_os("VANGOGH_CODEX_ALLOW_METERED").is_none() {
        assert!(check_auth(metered.auth.as_deref()).is_err());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn sign_in_is_native_explicit_bounded_and_cancellable() {
    let dir = tempfile::tempdir().unwrap();
    let pending = peer(dir.path(), "login-wait");
    assert!(pending.catalog().await.unwrap().auth.is_none());
    let url = pending.start_login().await.unwrap();
    assert!(url.starts_with("https://auth.openai.com/"));
    assert!(pending.catalog().await.unwrap_err().to_string().contains("Waiting for Codex"));
    assert!(pending.start_login().await.is_err());
    pending.cancel_login().await.unwrap();
    assert!(dir.path().join("login-wait.cancelled").exists());
    assert!(pending.login_error().is_none());
    assert!(pending.catalog().await.unwrap().auth.is_none());

    for (name, success) in [("login-ok", true), ("login-failed", false)] {
        let provider = peer(dir.path(), name);
        provider.start_login().await.unwrap();
        let status = tokio::time::timeout(HANG, async {
            loop {
                let status = provider.catalog().await;
                if status.is_ok() || provider.login_error().is_some() {
                    break status;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        if success {
            assert_eq!(status.unwrap().auth.as_deref(), Some("chatgpt"));
            assert!(provider.start_login().await.is_err());
        } else {
            assert!(status.is_err());
            assert!(!provider.login_error().unwrap().contains("PRIVATE_LOGIN_ERROR"));
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn finish_interrupts_before_another_generation_and_collects_final_usage() {
    let dir = tempfile::tempdir().unwrap();
    let provider = peer(dir.path(), "finish");
    let mut req = draw("Finish");
    req.output_config = Some(json!({"effort":"xhigh"}));
    let call = provider.send(&req, "run", &mut |_| {}).await.unwrap();
    assert_eq!(call.tool_uses()[0].name, "finish");
    let turn = provider.finish("run", &mut |_| {}).await.unwrap();
    assert_eq!(turn.usage.input_tokens, 40);
    assert_eq!(turn.usage.output_tokens, 8);
    assert_eq!(turn.context_usage, Some(turn.usage.clone()));
    assert_eq!(provider.context_window("test"), Some(64000));
    assert_eq!(turn.usage_windows, [("five_hour".to_owned(), 0.45)]);
    assert_eq!(provider.catalog().await.unwrap().usage["five_hour"], 0.45);
    assert!(provider.finish("run", &mut |_| {}).await.is_err());
    assert_eq!(provider.cancel("run"), 0);
}

#[cfg(unix)]
#[tokio::test]
async fn unsupported_model_inputs_fail_before_generation() {
    let dir = tempfile::tempdir().unwrap();
    let provider = peer(dir.path(), "capabilities");
    let mut req = draw("unused");
    req.output_config = Some(json!({"effort":"max"}));
    let error = provider.send(&req, "run", &mut |_| {}).await.unwrap_err();
    assert!(error.to_string().contains("reasoning effort"));
    req.output_config = None;
    req.model = "text-only".into();
    req.messages[0].content.push(json!({"type":"image","source":{"media_type":"image/png","data":"AA=="}}));
    let error = provider.send(&req, "run", &mut |_| {}).await.unwrap_err();
    assert!(error.to_string().contains("does not accept images"));
}

#[cfg(unix)]
#[tokio::test]
async fn cancelling_an_active_approval_interrupts_the_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let install = tempfile::tempdir().unwrap();
    let provider = peer(install.path(), "cancel");
    let ctx = SendCtx { cwd: Some(dir.path()), web: true, ..Default::default() };
    let req = draw("Cancel");
    let run = async { provider.send_in(&req, ctx, "run", &mut |_| {}).await };
    let cancel = async {
        loop {
            if let Some(p) = provider.pending("run").first() {
                assert_eq!(provider.cancel("run"), 1);
                break p["params"]["child"].as_i64().unwrap() as i32;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let (run, child) = tokio::time::timeout(HANG, async { tokio::join!(run, cancel) }).await.unwrap();
    assert!(run.unwrap_err().to_string().contains("interrupted"));
    assert!(provider.pending("run").is_empty());
    tokio::time::timeout(HANG, async {
        // SAFETY: signal 0 only tests the liveness of our disposable peer's
        // child. The process group should be gone after private RPC shutdown.
        while unsafe { libc::kill(child, 0) } == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert!(dir.path().join("interrupted").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn model_change_by_a_project_must_be_acknowledged_before_submitting_input() {
    let dir = tempfile::tempdir().unwrap();
    let codex = peer(dir.path(), "wrong-model");
    let error = codex.send(&draw("First"), "run", &mut |_| {}).await.unwrap_err();
    assert!(error.to_string().contains("different model"), "{error}");
    assert!(!dir.path().join("wrong-model.prompt").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn signed_out_probes_are_cached_until_explicit_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let codex = peer(dir.path(), "login-ok");
    assert!(codex.catalog().await.unwrap().auth.is_none());
    std::fs::write(dir.path().join("login-ok.signed-in"), []).unwrap();
    assert!(codex.catalog().await.unwrap().auth.is_none());
    codex.refresh_catalog().await;
    assert_eq!(codex.catalog().await.unwrap().auth.as_deref(), Some("chatgpt"));
}

#[cfg(unix)]
#[tokio::test]
async fn resuming_the_configured_default_clears_sticky_overrides_and_preserves_native_aliases() {
    let dir = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let ctx = SendCtx { cwd: Some(project.path()), web: true, ..Default::default() };
    let start = peer(dir.path(), "start");
    let first = start.send_in(&draw("First"), ctx, "run", &mut |_| {}).await.unwrap();
    let resumed = SendCtx { session: first.session_id.as_deref(), ..ctx };
    let mut req = draw("Resume");
    req.model = "codex-default".into();
    for (case, expected) in [("catalog-default", "test"), ("native-model", "text-only"), ("native-alias", "text-only")]
    {
        let provider = peer(dir.path(), case);
        let next = provider.send_in(&req, resumed, "run", &mut |_| {}).await.unwrap();
        assert_eq!(next.model.as_deref(), Some(expected));
        assert_eq!(next.session_id, first.session_id);
        provider.cancel("run");
    }
    let no_config = peer(dir.path(), "no-config");
    let failure = no_config.send_in(&req, resumed, "run", &mut |_| {}).await.unwrap_err().to_string();
    assert!(failure.contains("local history") && !failure.contains("PRIVATE"), "{failure}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_native_automatic_reviewer_is_rejected_before_submitting_input() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["auto_review", "guardian_subagent", "future-reviewer"] {
        let provider = peer(dir.path(), name);
        let err = provider.send(&draw("Sensitive prompt"), "run", &mut |_| {}).await.unwrap_err();
        assert!(err.to_string().contains("manual approval"), "{err}");
        assert!(!dir.path().join(format!("{name}.prompt")).exists());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn model_reporting_tracks_only_the_active_turn_and_sanitizes_warnings() {
    let dir = tempfile::tempdir().unwrap();
    let provider = peer(dir.path(), "rerouted");
    let mut events = vec![];
    let turn = provider.send(&draw("Reroute"), "run", &mut |e| events.push(e)).await.unwrap();
    assert_eq!(turn.model.as_deref(), Some("selected-by-codex"));
    assert_eq!(provider.context_window("selected-by-codex"), Some(8192));
    let models: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            StreamEvent::ReportedModel(m) => Some(m.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(models, ["test", "selected-by-codex"]);
    assert!(turn.warnings.iter().any(|w| w.contains("rerouted")));
    assert!(turn.warnings.iter().any(|w| w.contains("configuration")));
    assert!(turn.warnings.iter().all(|w| !w.contains("PRIVATE")));
    assert_eq!(turn.text(), "Public answer");
}

#[cfg(unix)]
#[tokio::test]
async fn failures_retain_the_configured_model_and_distinguish_policy_from_interruption() {
    let dir = tempfile::tempdir().unwrap();
    let provider = peer(dir.path(), "refusal");
    let mut req = draw("Sensitive prompt");
    req.model = "codex-default".into();
    let mut events = vec![];
    let failure = provider.send(&req, "run", &mut |e| events.push(e)).await.unwrap_err().to_string();
    assert!(events.contains(&StreamEvent::ReportedModel("text-only".into())));
    assert!(failure.contains("policy") && !failure.contains("PRIVATE"), "{failure}");
}

#[cfg(unix)]
#[tokio::test]
async fn steering_needs_the_active_turns_ack_and_never_answers_a_native_request() {
    let dir = tempfile::tempdir().unwrap();
    for case in ["steer-ok", "steer-stale", "steer-declined", "steer-lost"] {
        let provider = peer(dir.path(), case);
        let req = draw("First");
        let mut events = vec![];
        let run = async { provider.send(&req, "working", &mut |e| events.push(e)).await };
        let steer = async {
            let original = loop {
                if let Some(p) = provider.pending("working").into_iter().next() {
                    break p;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            };
            let text = "  Keep the headline.\nThanks.";
            assert!(provider.steer("other", text).await.is_err());
            assert!(provider.steer("working", " \n").await.is_err());
            assert!(provider.steer("working", &"✓".repeat(MAX_STEER_BYTES)).await.is_err());
            let result = provider.steer("working", text).await;
            if case == "steer-ok" {
                result.unwrap();
            } else {
                let message = result.unwrap_err().to_string();
                assert!(!message.contains("PRIVATE") && !message.contains("headline"), "{message}");
                assert!(message.contains(if case == "steer-declined" { "declined" } else { "confirm" }), "{message}");
            }
            if case != "steer-lost" {
                assert_eq!(provider.pending("working"), vec![original.clone()]);
                assert!(provider.reply("working", original["id"].as_str().unwrap(), json!({"decision":"decline"})));
            }
        };
        let (answer, _) = tokio::time::timeout(HANG, async { tokio::join!(run, steer) }).await.unwrap();
        if case == "steer-lost" {
            assert!(answer.is_err());
        } else {
            assert_eq!(answer.unwrap().text(), "Original answer");
        }
        assert!(provider.pending("working").is_empty());
        let text = "  Keep the headline.\nThanks.";
        assert_eq!(events.contains(&StreamEvent::Steered(text.into())), case == "steer-ok");
        assert!(provider.steer("working", "Do not start another turn.").await.is_err());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn consent_cannot_move_to_a_different_metered_provider_of_the_same_type() {
    let dir = tempfile::tempdir().unwrap();
    let project = tempfile::tempdir().unwrap();
    let provider = peer(dir.path(), "metered-change");
    provider.set_metered(Some("apiKey")).await.unwrap();
    assert!(provider.check_catalog(&provider.catalog().await.unwrap()).is_ok());
    std::fs::write(project.path().join("project-override"), "").unwrap();
    let ctx = SendCtx { cwd: Some(project.path()), web: true, ..Default::default() };
    let result = provider.send_in(&draw("First"), ctx, "blocked", &mut |_| {}).await;
    assert!(result.unwrap_err().to_string().contains("differs"));
    assert!(!dir.path().join("metered-change.prompt").exists());
    std::fs::write(dir.path().join("metered-change.changed"), "").unwrap();
    provider.refresh_catalog().await;
    assert!(provider.check_catalog(&provider.catalog().await.unwrap()).is_err());
    provider.set_metered(Some("apiKey")).await.unwrap();
    assert!(provider.check_catalog(&provider.catalog().await.unwrap()).is_ok());
}

/// Codex can think or wait for a slow tool without a word. A quiet turn used to fail after 3 minutes.
#[cfg(unix)]
#[tokio::test]
async fn a_quiet_turn_lasts_while_the_cli_is_alive() {
    let dir = tempfile::tempdir().unwrap();
    let cli = peer(dir.path(), "quiet");
    let binary = Executable::find(&cli.binary, None).unwrap();
    let mut rpc = Rpc::open(&binary, dir.path(), Some(Callbacks::new(Inbox::default(), "run"))).await.unwrap();
    rpc.call("fixture/wait", json!({})).await.unwrap();
    rpc.callbacks = None; // nothing to wait for but Codex itself
    tokio::time::pause();
    let hour = tokio::time::timeout(Duration::from_secs(3600), rpc.next()).await;
    assert!(hour.is_err(), "still waiting after an hour: {hour:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn approval_pauses_the_idle_timer_only_while_the_cli_is_alive() {
    let dir = tempfile::tempdir().unwrap();
    let cli = peer(dir.path(), "pending");
    let binary = Executable::find(&cli.binary, None).unwrap();
    for method in ["fixture/wait", "fixture/exit"] {
        let inbox = Inbox::default();
        let mut rpc = Rpc::open(&binary, dir.path(), Some(Callbacks::new(inbox.clone(), "run"))).await.unwrap();
        rpc.call(method, json!({})).await.unwrap();
        let id = inbox.list("run")[0]["id"].as_str().unwrap().to_owned();
        let read = rpc.next_within(Some(Duration::from_millis(10)));
        if method == "fixture/wait" {
            let answer = async {
                tokio::time::sleep(Duration::from_millis(50)).await;
                assert!(inbox.reply("run", &id, json!({"decision":"decline"})));
            };
            let (msg, _) = tokio::time::timeout(HANG, async { tokio::join!(read, answer) }).await.unwrap();
            assert_eq!(msg.unwrap()["method"], "serverRequest/resolved");
        } else {
            let err = tokio::time::timeout(HANG, read).await.unwrap().unwrap_err();
            assert!(err.to_string().contains("exited"), "{err}");
        }
        drop(rpc);
        assert!(inbox.list("run").is_empty());
    }
}
