use super::*;
use crate::{AppState, error::Json, workspace::backup};
use axum::extract::{Path as Param, State};
use serde_json::{Value, json};
use std::fs;
use vangogh_ai::history::replay_size;
use vangogh_doc::{Actor, Doc, Op, Transaction};
use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};

fn outline() -> String {
    let mut doc = Doc::new_with_page("Checkout");
    let page = doc.pages()[0];
    let ops = (1..=200)
        .map(|n| {
            Op::create(Node::new(
                NodeId::new(1, n),
                NodeKind::Rectangle,
                Some(page),
                FractionalIndex::first(),
                format!("Payment choice {n} • €"),
            ))
        })
        .collect();
    doc.apply(Transaction::new(ops, Actor::System, "Payment options")).unwrap();
    vangogh_ai::outline::read(&doc, page, &json!({})).unwrap()
}

fn conversation(id: &str, content: Value) -> Vec<ConversationLine> {
    vec![
        line(id, Message::user_text("Review checkout")),
        line(
            id,
            Message {
                role: Role::Assistant,
                content: vec![json!({"type":"tool_use","id":"t","name":"get_outline","input":{}})],
            },
        ),
        line(
            id,
            Message {
                role: Role::User,
                content: vec![json!({"type":"tool_result","tool_use_id":"t","content":content})],
            },
        ),
    ]
}

#[tokio::test]
async fn repeated_design_reads_share_payloads_and_survive_a_full_backup() {
    let source = tempfile::tempdir().unwrap();
    let backups = tempfile::tempdir().unwrap();
    let destination = tempfile::tempdir().unwrap();
    let app = AppState::open(source.path()).await.unwrap();
    let p = app.ws.create_project("Checkout", "").await.unwrap();
    app.ws.create_file(&p.id, Some("Payment")).await.unwrap();
    let root = app.ws.project_meta_dir(&p.id).await.unwrap().join("sessions");
    let file = format!("{}.messages.jsonl", crate::model::new_id());
    let path = root.join(&file);

    let blob = "ab".repeat(32);
    let page = format!("{}\nReference {blob}", outline());
    let mut lines = conversation("a", json!([{"type":"text","text":page}]));
    lines.extend(conversation("b", json!(page)));
    let expected: Vec<_> = lines.iter().map(|line| line.message.clone()).collect();
    let cost: usize = expected.iter().map(replay_size).sum();
    append(&path, &mut lines).unwrap();
    let directory = root.join("tool-results");
    let size = path.metadata().unwrap().len();
    let text = serde_json::to_vec(&page).unwrap();
    let payload = directory.join(vangogh_store::sha256_hex(&text));
    eprintln!("Repeated outline {} JSON bytes × 2, stored once + {size} bytes in session log", text.len());
    assert!(size < 4096);
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
    assert_eq!(fs::read(&payload).unwrap(), text);
    let index = open(&path, false).unwrap();
    assert_eq!(index.spans.values().map(|s| s.cost).sum::<usize>(), cost);
    let runs = [run("a"), run("b")];
    assert_eq!(recent(&path, &runs).unwrap().0, expected);
    let mut referenced = false;
    crate::assets::history::records(&root, |path, hash| {
        referenced |= path == payload && hash == blob.as_bytes();
    })
    .unwrap();
    assert!(referenced, "asset retention sees hashes inside packed tool results");

    let location = |directory: &Path| Json(serde_json::from_value(json!({"directory":directory})).unwrap());
    let report = backup::create(State(app), Param(p.id.clone()), location(backups.path())).await.unwrap();
    let report = serde_json::to_value(report.0).unwrap();
    let app = AppState::open(destination.path()).await.unwrap();
    let restored = backup::restore(State(app), location(Path::new(report["path"].as_str().unwrap()))).await.unwrap().0;
    assert_eq!(restored.id, p.id);
    let restored = Path::new(&restored.path).join(".vangogh/sessions").join(file);
    assert_eq!(recent(&restored, &runs).unwrap().0, expected);
}

#[test]
fn tool_results_require_a_valid_payload_or_keep_an_exact_inline_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thread.messages.jsonl");
    let text = "Read: \"€\"\\\n".repeat(1000);
    let mut first = conversation("a", json!(text));
    append(&path, &mut first).unwrap();
    let raw = fs::read_to_string(&path).unwrap();
    let mutate = |field: &str, value: Value| {
        let mut lines: Vec<Value> = raw.lines().map(|s| serde_json::from_str(s).unwrap()).collect();
        lines[2]["results"][0][field] = value;
        let body = lines.into_iter().map(|l| format!("{l}\n")).collect::<String>();
        fs::write(&path, body).unwrap();
        assert!(recent(&path, &[run("a")]).is_err());
    };
    mutate("hash", json!("../other"));
    mutate("bytes", json!(0));
    mutate("bytes", json!(REPLAY_BUDGET + 1));
    mutate("block", json!(2));
    mutate("part", json!(0));
    fs::write(&path, &raw).unwrap();
    let data = serde_json::to_vec(&text).unwrap();
    let stored = dir.path().join("tool-results").join(vangogh_store::sha256_hex(&data));
    let mut bad = data.clone();
    bad[1] = b'X';
    fs::write(&stored, &bad).unwrap();
    assert!(recent(&path, &[run("a")]).is_err());
    let mut next = conversation("b", json!([{"type":"text","text":text}]));
    let expected = next.iter().map(|l| l.message.clone()).collect::<Vec<_>>();
    append(&path, &mut next).unwrap();
    assert_eq!(fs::read(&stored).unwrap(), bad);
    assert_eq!(recent(&path, &[run("b")]).unwrap().0, expected);
    let (messages, _, trimmed) = recent(&path, &[run("a"), run("b")]).unwrap();
    assert!(trimmed);
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[0].content[0]["text"], GAP_NOTE);
}

#[cfg(unix)]
#[test]
fn tool_result_storage_never_traverses_project_links() {
    let dir = tempfile::tempdir().unwrap();
    let sessions = dir.path().join("sessions");
    fs::create_dir(&sessions).unwrap();
    let other = dir.path().join("outside");
    fs::create_dir(&other).unwrap();
    let results = sessions.join("tool-results");
    let path = sessions.join("a.messages.jsonl");
    let text = "t".repeat(12_000);
    append(&path, &mut conversation("a", json!(text))).unwrap();
    let data = serde_json::to_vec(&text).unwrap();
    let hash = vangogh_store::sha256_hex(&data);
    fs::rename(results.join(&hash), other.join(&hash)).unwrap();
    fs::remove_dir(&results).unwrap();
    std::os::unix::fs::symlink(&other, &results).unwrap();
    assert!(recent(&path, &[run("a")]).is_err());
    let mut second = conversation("b", json!("x".repeat(12000)));
    append(&path, &mut second).unwrap();
    assert_eq!(fs::read_dir(other).unwrap().count(), 1);
    assert_eq!(recent(&path, &[run("b")]).unwrap().0[2], second[2].message);
}

#[test]
fn newest_large_tool_answer_replays_in_full_with_its_call() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("thread.messages.jsonl");
    let result = "r".repeat(REPLAY_BUDGET / 2 + 1000);
    let mut lines = vec![line("old", Message::user_text("obsolete"))];
    lines.extend(conversation("new", json!([{"type":"text","text":result},{"type":"text","text":result}])));
    append(&path, &mut lines).unwrap();
    let (messages, _, trimmed) = recent(&path, &[run("old"), run("new")]).unwrap();
    assert!(trimmed);
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1], lines[2].message);
    assert_eq!(messages[2], lines[3].message);
    assert!(path.metadata().unwrap().len() < 4096);
}
