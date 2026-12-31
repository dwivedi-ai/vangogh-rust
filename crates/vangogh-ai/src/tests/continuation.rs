use serde_json::json;
#[cfg(unix)]
#[tokio::test]
async fn finish_preserves_an_accepted_update_racing_the_native_interrupt() {
    use crate::agent::{RunConfig, RunEvent};
    use crate::driver::Driver;
    use crate::messages::Message;
    use crate::provider::Provider;

    let dir = tempfile::tempdir().unwrap();
    let text = "  Keep the headline.\nThanks.";
    for case in ["steer-finish", "steer-interrupt"] {
        let path = dir.path().join(case);
        std::os::unix::fs::symlink(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex_cli.py"),
            &path,
        )
        .unwrap();
        let provider = Provider::new(vangogh_adapters::codex::Codex::with_binary(path));
        let codex = provider.implementation::<vangogh_adapters::codex::Codex>().unwrap();
        let cfg = RunConfig::new("test");
        use std::time::Duration;
        let mut events = vec![];
        let run = async {
            let mut d = Driver::new(
                &provider,
                &cfg,
                "run".into(),
                true,
                String::new(),
                vec![crate::messages::ToolDef {
                    name: "draw".into(),
                    description: "Draw".into(),
                    input_schema: json!({"type":"object"}),
                }],
                Message::user_text("x".repeat(crate::history::REPLAY_BUDGET + 1)),
                String::new(),
            );
            let mut notify = |e| {
                if let RunEvent::Steered(text) = e {
                    events.push(text)
                }
            };
            let calls = d.next(&mut notify).await.unwrap();
            assert_eq!(calls[0].name, "finish");
            d.answer(vec![json!({"type":"tool_result","tool_use_id":calls[0].id,"content":[]})]);
            d.finish();
            d.end(&mut notify).await
        };
        let steer = async {
            while codex.pending("run").is_empty() {
                tokio::task::yield_now().await;
            }
            codex.steer("run", text).await.unwrap();
        };
        let (out, _) = tokio::time::timeout(Duration::from_secs(5), async { tokio::join!(run, steer) }).await.unwrap();
        assert_eq!(events, [text]);
        assert_eq!(
            crate::completion::decide(&out.stop, &out.steps, None, None, None).state,
            crate::completion::WorkState::Partial
        );
        let replay = crate::history::for_replay(&out.messages);
        assert_eq!(replay.len(), 3);
        assert_eq!(replay[0].content[0]["text"].as_str().unwrap().len(), crate::history::REPLAY_BUDGET + 1);
        assert_eq!(replay[1].content[1]["id"], "c1");
        assert_eq!(replay[2].content[0]["tool_use_id"], "c1");
        assert_eq!(replay[2].content[1]["text"], text);
        assert!(out.warnings.is_empty());
        assert!(codex.pending("run").is_empty());
    }
}
