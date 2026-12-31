use super::*;
use crate::jsonl::sidecar;
use serde_json::json;
use std::fs::OpenOptions;
use std::io::Write;
use vangogh_ai::history::for_replay;

fn run(id: impl Into<String>) -> Run {
    Run { id: id.into(), owner: None, expected: true }
}

fn line(id: &str, message: Message) -> ConversationLine {
    ConversationLine { run_id: id.into(), message, count: None, images: vec![], results: vec![] }
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "100 MB history, process counters need --ignored --test-threads=1"]
fn history_profile_follow_up_replays_the_same_recent_turns() {
    use crate::jsonl::process_read_bytes;
    let mut expected = None;
    for count in [1, 100] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.messages.jsonl");
        let mut log = File::create(&path).unwrap();
        let mut runs = vec![];
        for n in 0..count + 3 {
            let (id, size) =
                if n < count { (format!("past{n}"), 1_000_000) } else { (format!("recent{}", n - count), 110_000) };
            let message = Message::user_text(format!("{id} {}", "x".repeat(size)));
            serde_json::to_writer(&mut log, &line(&id, message)).unwrap();
            log.write_all(b"\n").unwrap();
            runs.push(run(id));
        }
        log.write_all(b"{\"runId\":").unwrap();
        drop(log);
        let source = path.metadata().unwrap().len();
        std::fs::write(sidecar(&path), b"damaged").unwrap();
        let before = process_read_bytes();
        let cold = recent(&path, &runs).unwrap();
        let rebuild = process_read_bytes() - before;
        let before = process_read_bytes();
        let warm = recent(&path, &runs).unwrap();
        let read = process_read_bytes() - before;
        assert_eq!(cold, warm);
        let (messages, decoded, trimmed) = warm;
        eprintln!("Transcript {source} bytes, index rebuild read {rebuild}, follow-up read {read}, decoded {decoded}");
        assert!(rebuild >= source && read >= decoded && read < 400_000);
        assert!(trimmed && messages.len() == 3);
        assert_eq!(&messages, expected.get_or_insert_with(|| messages.clone()));
    }
}

#[test]
fn image_payloads_are_shared_and_forks_replay_without_reading_snapshots() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("first.messages.jsonl");
    let other = dir.path().join("other.messages.jsonl");
    let payloads = dir.path().join("payloads");
    let data = vec![5u8; 96 * 1024];
    let encoded = STANDARD.encode(&data);
    let image = json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":encoded}});
    let user =
        Message { role: Role::User, content: vec![image.clone(), json!({"type":"text","text":"Use this image"})] };
    let call = Message {
        role: Role::Assistant,
        content: vec![json!({"type":"tool_use","id":"t","name":"get_snapshot","input":{}})],
    };
    let result =
        Message { role: Role::User, content: vec![json!({"type":"tool_result","tool_use_id":"t","content":[image]})] };
    let expected = for_replay(&[user.clone(), call.clone(), result.clone()]);
    append(&path, &mut [line("a", user.clone()), line("a", call), line("a", result)]).unwrap();
    append(&other, &mut [line("b", user.clone())]).unwrap();
    assert_eq!(fs::read_dir(&payloads).unwrap().count(), 1);
    let payload = payloads.join(vangogh_store::sha256_hex(&data));
    assert_eq!(fs::read(&payload).unwrap(), data);
    let logs = path.metadata().unwrap().len() + other.metadata().unwrap().len();
    assert!(logs < 4096);
    eprintln!(
        "Three inline images would require {} base64 bytes. Shared binary {} bytes, JSONL logs {logs} bytes.",
        3 * encoded.len(),
        data.len()
    );
    fs::remove_file(sidecar(&path)).unwrap();
    let (history, read, _) = recent(&other, &[Run { owner: Some(path.clone()), ..run("a") }]).unwrap();
    assert_eq!(read, path.metadata().unwrap().len() + data.len() as u64);
    assert_eq!(for_replay(&history), expected);
    assert_eq!(recent(&other, &[run("b")]).unwrap().0, std::slice::from_ref(&user));

    // Corruption must not inject data, invalidate the call/result pair,
    // overwrite a recovery candidate, or prevent a future inline append.
    fs::write(&payload, b"changed").unwrap();
    let (history, _, _) = recent(&path, &[run("a")]).unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(history[0].content[0]["type"], "text");
    assert_eq!(history[2].content[0]["tool_use_id"], "t");
    append(&other, &mut [line("c", user.clone())]).unwrap();
    assert_eq!(fs::read(&payload).unwrap(), b"changed");
    assert!(fs::read_to_string(&other).unwrap().contains(&encoded));
    assert_eq!(recent(&other, &[run("c")]).unwrap().0, [user]);
}

#[test]
fn warm_replay_skips_old_bytes_and_rebuilds_corrupt_offsets() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.messages.jsonl");
    let mut lines = vec![];
    let mut runs = vec![];
    for n in 0..12 {
        let id = n.to_string();
        lines.push(line(&id, Message::user_text(format!("run{n} {}", "x".repeat(110_000)))));
        runs.push(run(id));
    }
    append(&path, &mut lines).unwrap();
    let len = path.metadata().unwrap().len();
    let expected = for_replay(&lines.into_iter().map(|l| l.message).collect::<Vec<_>>());
    let (messages, bytes, trimmed) = recent(&path, &runs).unwrap();
    assert!(trimmed && bytes < len / 3);
    assert_eq!(for_replay(&messages), expected);
    eprintln!(
        "Warm replay decoded {bytes} of {len} conversation bytes, offsets {} bytes",
        sidecar(&path).metadata().unwrap().len()
    );
    std::fs::write(sidecar(&path), b"corrupt").unwrap();
    assert_eq!(recent(&path, &runs).unwrap().0, messages);
    let stamp = stamp(&File::open(&path).unwrap()).unwrap();
    let mut offsets = cached(&path, &stamp).unwrap();
    offsets.last_mut().unwrap().start += 1;
    cache(&path, &stamp, &offsets);
    assert_eq!(recent(&path, &runs).unwrap().0, messages);
    let replacement = dir.path().join("new");
    std::fs::write(&replacement, std::fs::read_to_string(&path).unwrap().replace("run11", "new11")).unwrap();
    std::fs::rename(replacement, &path).unwrap();
    assert!(recent(&path, &runs).unwrap().0.last().unwrap().content[0]["text"].as_str().unwrap().starts_with("new11"));
}

#[test]
fn complete_tool_pairs_survive_torn_tail_and_oversize_newest_run() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.messages.jsonl");
    let prompt = Message::user_text("x".repeat(REPLAY_BUDGET + 1));
    let call = Message {
        role: Role::Assistant,
        content: vec![json!({"type":"tool_use","id":"t","name":"get_snapshot","input":{}})],
    };
    let answer =
        Message { role: Role::User, content: vec![json!({"type":"tool_result","tool_use_id":"t","content":"done"})] };
    // A failed request with incomplete tool results is not expected to replay.
    let mut runs = vec![run("a"), run("b"), Run { expected: false, ..run("c") }];
    append(
        &path,
        &mut [
            line("a", Message::user_text("older")),
            line("b", prompt.clone()),
            line("b", call.clone()),
            line("b", answer.clone()),
            line("c", Message::user_text("incomplete")),
            line("c", call.clone()),
        ],
    )
    .unwrap();
    OpenOptions::new().append(true).open(&path).unwrap().write_all(b"{\"torn\":").unwrap();
    assert!(recent(&path, &[run("a"), run("b"), run("c")]).is_err());
    let expected = for_replay(&[Message::user_text("older"), prompt, call, answer]);
    assert_eq!(for_replay(&recent(&path, &runs).unwrap().0), expected);
    runs.push(run("d"));
    append(&path, &mut [line("d", Message::user_text("next"))]).unwrap();
    let (messages, _, trimmed) = recent(&path, &runs).unwrap();
    assert!(trimmed);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].content[1]["text"], "next");
}

#[test]
fn missing_expected_messages_never_join_unrelated_history_or_replay_a_stale_request() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.messages.jsonl");
    let owner = dir.path().join("parent.messages.jsonl");
    let earlier = || Run { owner: Some(owner.clone()), ..run("a") };
    append(&owner, &mut [line("a", Message::user_text("older private data"))]).unwrap();
    let err = recent(&path, &[earlier(), run("b")]).unwrap_err();
    assert!(err.to_string().contains("latest conversation"));
    let stopped = Run { expected: false, ..run("stopped") };
    assert_eq!(recent(&path, &[earlier(), stopped]).unwrap().0, [Message::user_text("older private data")]);

    append(&path, &mut [line("c", Message::user_text("newest"))]).unwrap();
    let (messages, bytes, trimmed) = recent(&path, &[earlier(), run("b"), run("c")]).unwrap();
    assert!(trimmed);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].content[0]["text"], GAP_NOTE);
    assert_eq!(messages[0].content[1]["text"], "newest");
    assert_eq!(bytes, path.metadata().unwrap().len());
}

#[test]
fn a_complete_user_line_is_not_a_complete_run_after_a_short_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.messages.jsonl");
    let reply = Message { role: Role::Assistant, content: vec![json!({"type":"text","text":"completed"})] };
    append(&path, &mut [line("a", Message::user_text("first")), line("a", reply)]).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let split = text.find('\n').unwrap() + 1;
    for end in [split, text.len() - 2] {
        std::fs::write(&path, &text[..end]).unwrap();
        assert!(recent(&path, &[run("a")]).is_err());
        append(&path, &mut [line("b", Message::user_text("second"))]).unwrap();
        let (messages, _, _) = recent(&path, &[run("a"), run("b")]).unwrap();
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].content[0]["text"], GAP_NOTE);
    }
    // Logs from earlier versions carry no declared length.
    let record = line("legacy", Message::user_text("still readable"));
    std::fs::write(&path, format!("{}\n", serde_json::to_string(&record).unwrap())).unwrap();
    assert_eq!(recent(&path, &[run("legacy")]).unwrap().0, [record.message]);
}

#[test]
fn attachment_budget_counts_packed_and_inline_bytes_before_loading_old_payloads() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("session.messages.jsonl");
    let payloads = dir.path().join("payloads");
    let data = vec![9u8; 16 * 1024];
    let payload = payloads.join(vangogh_store::sha256_hex(&data));
    let encoded = STANDARD.encode(&data);
    let image = json!({"type":"image","source":{"type":"base64","media_type":"image/png","data":encoded}});
    let message = Message { role: Role::User, content: vec![image] };
    let runs = (0..=crate::ai::MAX_IMAGES).map(|n| run(n.to_string())).collect::<Vec<_>>();
    let mut lines = runs.iter().map(|r| line(&r.id, message.clone())).collect::<Vec<_>>();
    assert_eq!(lines[0].attachment_chars(), encoded.len());
    append(&path, &mut lines).unwrap();
    let log = open(&path, false).unwrap();
    assert!(log.spans.values().all(|span| span.image_chars == encoded.len()));
    drop(log);
    // Old references use the conservative maximum without opening the payload
    // to rebuild the index. Repeated identical images still cost memory per use.
    let mut legacy = String::new();
    for line in fs::read_to_string(&path).unwrap().lines() {
        let mut v: serde_json::Value = serde_json::from_str(line).unwrap();
        v["images"][0].as_object_mut().unwrap().remove("chars");
        legacy.push_str(&v.to_string());
        legacy.push('\n');
    }
    fs::write(&path, &legacy).unwrap();
    let (messages, bytes, trimmed) = recent(&path, &runs).unwrap();
    assert!(trimmed);
    assert_eq!(messages.len(), crate::ai::MAX_IMAGES);
    assert_eq!(messages[0].content[0]["text"], TRIMMED_NOTE);
    assert!(messages.iter().all(|m| m.content.last().unwrap()["source"]["data"] == encoded));
    assert!(bytes < legacy.len() as u64 + (data.len() * messages.len()) as u64);

    // A corrupt file must not cause an unbounded read, overwrite, or replay.
    let oversized = vangogh_ai::Attachment::MAX_BYTES as u64 + 1;
    OpenOptions::new().write(true).open(&payload).unwrap().set_len(oversized).unwrap();
    let (messages, bytes, _) = recent(&path, &runs).unwrap();
    assert!(messages.iter().all(|m| m.content.last().unwrap()["type"] == "text"));
    assert!(bytes < legacy.len() as u64);
    append(&path, &mut [line("new", message.clone())]).unwrap();
    assert_eq!(fs::metadata(payload).unwrap().len(), oversized);
    assert_eq!(recent(&path, &[run("new")]).unwrap().0, [message]);
}

mod payloads;
