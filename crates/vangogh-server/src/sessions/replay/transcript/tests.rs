use super::*;
use crate::jsonl::{cache, sidecar};
use crate::sessions::ConversationLine;
use crate::sessions::replay::{append, cached};
use crate::sessions::storage_checks::{project, transcript};
use serde_json::json;
use std::fs;
use vangogh_ai::messages::Message;

fn assistant_log(id: &str, prefix: &str, suffix: &str) -> Vec<ConversationLine> {
    let messages = [
        Message::user_text("private project context"),
        Message {
            role: Role::Assistant,
            content: vec![
                json!({"type":"thinking","thinking":"private reasoning"}),
                json!({"type":"text","text":format!("  {prefix}")}),
                json!({"type":"text","text":"!  "}),
                json!({"type":"tool_use","id":"call","name":"inspect","input":{"secret":"argument"}}),
            ],
        },
        Message {
            role: Role::User,
            content: vec![json!({"type":"tool_result","tool_use_id":"call","content":"private result".repeat(2048)})],
        },
        Message { role: Role::Assistant, content: vec![json!({"type":"text","text":suffix})] },
    ];
    messages
        .into_iter()
        .map(|message| ConversationLine {
            run_id: id.to_string(),
            message,
            count: None,
            images: vec![],
            results: vec![],
        })
        .collect()
}

#[tokio::test]
async fn paged_replies_follow_verified_forks_without_exposing_private_blocks() {
    let (_root, sessions, pid) = project().await;
    let mut source = transcript(&sessions, &pid, 2).await;
    let sid = source.id.clone();
    let first = &source.runs[0];
    let anchor = first.info.run_id.clone();
    let prefix = first.text.clone();
    let mut lines = assistant_log(&anchor, &prefix, "Original");
    let second = &mut source.runs[1];
    second.info.provider = Some("codex".into());
    let cursor = second.info.run_id.clone();
    lines.extend(assistant_log(&cursor, &prefix, "Later"));
    sessions.save(&pid, source).await.unwrap();
    let log = sessions.conversation_path(&pid, &sid).await.unwrap();
    append(&log, &mut lines).unwrap();
    let fork = sessions.fork(&pid, &sid, &anchor).await.unwrap();
    // The transcript never has to read or reconstitute a tool payload.
    let results = log.with_file_name("tool-results");
    fs::rename(&results, results.with_file_name("detached")).unwrap();
    fs::remove_file(sidecar(&log)).unwrap();
    let latest = sessions.transcript_page(&pid, &sid, None, Some(1)).await.unwrap();
    assert_eq!(latest.runs[0].text, format!("{prefix}!\n\nLater"));
    let earlier = sessions.transcript_page(&pid, &sid, latest.older.as_deref(), Some(1)).await.unwrap();
    let branch = sessions.transcript_page(&pid, &fork.id, None, None).await.unwrap();
    assert_eq!(branch.runs.len(), 1);
    assert_eq!(branch.runs[0].text, format!("{prefix}!\n\nOriginal"));
    assert_eq!(branch.runs[0].text, earlier.runs[0].text);
    assert!(!sidecar(&log).exists());
    assert_eq!(sessions.detail(&pid, &sid).await.unwrap().runs[0].text, prefix);
}

#[tokio::test]
async fn ambiguous_shifted_unowned_and_oversized_replies_stay_previews() {
    let (_root, sessions, pid) = project().await;
    let mut source = transcript(&sessions, &pid, 4).await;
    let sid = source.id.clone();
    let prefix = source.runs[0].text.clone();
    let ids: Vec<_> = source.runs.iter().map(|r| r.info.run_id.clone()).collect();
    let mut lines = assistant_log(&ids[0], &prefix, "different run");
    lines.extend(assistant_log(&ids[1], "unrelated", "mismatch"));
    lines.extend(assistant_log(&ids[2], &prefix, "unrelated session"));
    lines.extend(assistant_log(&ids[3], &prefix, &"x".repeat(REPLAY_BUDGET)));
    source.runs[2].info.session_id = Some(crate::model::new_id());
    sessions.save(&pid, source).await.unwrap();
    let log = sessions.conversation_path(&pid, &sid).await.unwrap();
    append(&log, &mut lines).unwrap();
    let source = stamp(&fs::File::open(&log).unwrap()).unwrap();
    let mut offsets = cached(&log, &source).unwrap();
    offsets[0].start += 1;
    cache(&log, &source, &offsets);
    let checked = sessions.transcript_page(&pid, &sid, None, None).await.unwrap();
    assert!(checked.runs.iter().all(|r| r.text == prefix));
    assert!(checked.runs[0].info.warnings.iter().any(|w| w.contains("preview")));
    append(&log, &mut assistant_log(&ids[0], &prefix, "ambiguous")).unwrap();
    let duplicate = sessions.transcript_page(&pid, &sid, None, None).await.unwrap();
    assert!(duplicate.runs.iter().all(|r| r.text == prefix));
}
