use super::*;
use crate::activity::{ActivityItem, ActivityQuery, Kind, page};
use crate::jsonl::sidecar;
use crate::workspace::Workspace;

fn record(id: &str, status: &str, context: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "context":context,"decisions":["decision-1"],
        "run":{"runId":id,"status":status,"prompt":"Header","model":"test","scope":[],"requestedBy":1,
            "usage":{"inputTokens":1,"outputTokens":2},"stepCount":0,
            "createdAt":"2026-12-12T00:00:00Z"},
        "steps":[{"tool":"finish","input":{},"ok":true,"result":"done","summary":"done"}]
    }))
    .unwrap()
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "100 MB history, process counters need --ignored --test-threads=1"]
async fn history_profile_activity_and_one_detail() {
    use crate::jsonl::process_read_bytes;
    for count in [1, 100] {
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::open(dir.path()).await.unwrap();
        let project = ws.create_project("Store", "").await.unwrap();
        let file = ws.create_file(&project.id, Some("Checkout")).await.unwrap();
        let path = ws.runs_log_path(&file.id).await.unwrap();
        let mut log = crate::jsonl::append_log(&path).unwrap();
        let context = "x".repeat(1_000_000);
        for n in 0..count {
            log.write_all(&record(&format!("past{n}"), "completed", &context)).unwrap();
            log.write_all(b"\n").unwrap();
        }
        log.write_all(&record("A", "completed", "latest")).unwrap();
        log.write_all(b"\n{\"run\":").unwrap();
        drop(log);
        let source = path.metadata().unwrap().len();
        std::fs::write(sidecar(&path), b"damaged").unwrap();
        let query = || ActivityQuery { project_id: Some(&project.id), file_id: Some(&file.id), limit: 1 };
        let before = process_read_bytes();
        let cold = page(&ws, query(), 0, None).await.unwrap();
        let rebuild = process_read_bytes() - before;
        assert!(rebuild >= source);
        let before = process_read_bytes();
        let warm = page(&ws, query(), 0, None).await.unwrap();
        let activity = process_read_bytes() - before;
        for rows in [cold, warm] {
            assert!(matches!(rows.as_slice(), [ActivityItem::Run { run, .. }] if run.run_id == "A"));
        }
        let before = process_read_bytes();
        assert_eq!(detail(&path, "A").unwrap().context, "latest");
        let detail = process_read_bytes() - before;
        eprintln!(
            "Run log {source} bytes, index rebuild read {rebuild}, Activity read {activity}, detail read {detail}"
        );
        assert!(activity < 100_000 && detail < 100_000);
    }
}

#[tokio::test]
async fn pages_select_only_metadata_and_details_load_one_complete_record() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(dir.path()).await.unwrap();
    let project = ws.create_project("Store", "").await.unwrap();
    let file = ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    let path = ws.runs_log_path(&file.id).await.unwrap();
    append(&path, record("B", "completed", &"x".repeat(1_000_000))).unwrap();
    append(&path, record("A", "applied", "old")).unwrap();
    append(&path, record("A", "reverted", "current")).unwrap();
    let query = || ActivityQuery { project_id: Some(&project.id), file_id: Some(&file.id), limit: 1 };
    let rows = page(&ws, query(), 0, None).await.unwrap();
    assert!(
        matches!(rows.as_slice(),[ActivityItem::Run{run,..}] if run.run_id=="A" && run.status==RunStatus::Reverted)
    );
    let rows = page(&ws, query(), 1, Some(Kind::Run)).await.unwrap();
    assert!(matches!(rows.as_slice(),[ActivityItem::Run{run,..}] if run.run_id=="B"));
    assert!(page(&ws, query(), 2, None).await.unwrap().is_empty());
    assert!(page(&ws, query(), 0, Some(Kind::Comment)).await.unwrap().is_empty());
    let index = latest(&path);
    let a = &index["A"];
    eprintln!(
        "Activity metadata {} bytes, requested detail {} bytes, offsets {} bytes, source {} bytes",
        a.info_end - a.info_start,
        a.end - a.start,
        sidecar(&path).metadata().unwrap().len(),
        path.metadata().unwrap().len()
    );
    assert!(index["B"].info_end - index["B"].info_start < 500);
    let info = detail(&path, "A").unwrap();
    assert_eq!(info.context, "current");
    assert_eq!(info.decisions, ["decision-1"]);
    assert_eq!(info.steps[0].tool, "finish");
    std::fs::write(sidecar(&path), b"corrupt").unwrap();
    assert_eq!(detail(&path, "A").unwrap().context, "current");
    std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"{\"run\":").unwrap();
    assert_eq!(detail(&path, "A").unwrap().context, "current");
    append(&path, record("C", "completed", "after crash")).unwrap();
    assert_eq!(detail(&path, "C").unwrap().context, "after crash");
    assert_eq!(latest(&path).len(), 3);
}

fn applied(id: &str) -> Vec<u8> {
    let mut value: serde_json::Value = serde_json::from_slice(&record(id, "applied", "Done")).unwrap();
    // Modern applied receipts include the undo guard. Legacy inverses on
    // their own are deliberately not advertised as safe to undo.
    value["undoGuard"] = serde_json::json!("fixture-guard");
    value["reverse"] = serde_json::json!([vangogh_doc::Op::Delete { id: "1:2".parse().unwrap() }]);
    serde_json::to_vec(&value).unwrap()
}

#[tokio::test]
async fn pending_only_and_queued_undo_are_visible_once_before_and_after_retry() {
    use crate::runs::{retry_receipts, view};
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let app = crate::AppState::open(dir.path()).await.unwrap();
    let project = app.ws.create_project("Shop", "").await.unwrap();
    let file = app.ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    let log = app.ws.runs_log_path(&file.id).await.unwrap();
    let pending = log.with_extension("pending");
    fs::create_dir_all(&pending).unwrap();
    let a = format!("{:026}", 1);
    let b = format!("{:026}", 2);
    let c = format!("{:026}", 3);
    let queued = |id: &str, data| fs::write(pending.join(format!("{id}.json")), data).unwrap();
    let query = || ActivityQuery { project_id: Some(&project.id), file_id: Some(&file.id), limit: 1 };
    queued(&a, applied(&a));
    assert!(!log.exists());
    let rows = page(&app.ws, query(), 0, None).await.unwrap();
    assert!(matches!(rows.as_slice(), [ActivityItem::Run { id, can_revert:true,.. }] if id == &a));
    let live = view(&app, &file.id, &a).await.unwrap();
    assert!(live.can_revert);
    assert_eq!(live.run.requested_by, 1);
    assert!(!log.exists(), "reading must not materialize a pending log");
    append(&log, applied(&a)).unwrap();
    append(&log, record(&c, "reverted", "Undo")).unwrap();
    queued(&a, record(&a, "reverted", "Undo"));
    queued(&b, applied(&b));
    queued(&c, applied(&c));
    let meta = app.ws.project_meta_dir(&project.id).await.unwrap();
    let history = vangogh_store::fs::layout::history(&meta, &file.id);
    let node = "0:1".parse().unwrap();
    for run_id in [&a, &b, &c] {
        let tx = vangogh_doc::Transaction::new(
            vec![vangogh_doc::Op::set(node, "opacity", 0.5)],
            vangogh_doc::Actor::Agent { run_id: run_id.clone() },
            "Choose",
        );
        crate::history::append(&history, &crate::history::HistoryEntry::of(&tx, 1)).unwrap();
    }
    for pass in 0..2 {
        let layers = crate::history::layer_history(&app, &file.id, node, pass == 1, 10).await.unwrap();
        assert_eq!(layers.entries.len(), 3);
        for (offset, expected) in [&a, &b, &c].into_iter().enumerate() {
            let rows = page(&app.ws, query(), offset, Some(Kind::Run)).await.unwrap();
            let [ActivityItem::Run { id, run, can_revert, .. }] = rows.as_slice() else { panic!("missing {expected}") };
            assert_eq!(id, expected);
            assert_eq!(*can_revert, expected == &b);
            assert_eq!(run.status, if *can_revert { RunStatus::Applied } else { RunStatus::Reverted });
            let detail = view(&app, &file.id, expected).await.unwrap();
            assert_eq!((detail.run.status, detail.can_revert), (run.status, *can_revert));
            assert_eq!(detail.run.requested_by, 1);
            let layer = layers.entries[2 - offset].run.as_ref().unwrap();
            assert_eq!(&layer.run_id, expected);
            assert_eq!(layer.status, Some(run.status));
        }
        assert!(app.hub.loaded(&file.id).await.is_none(), "reading history must not open an editor");
        assert!(page(&app.ws, query(), 3, None).await.unwrap().is_empty());
        if pass == 0 {
            retry_receipts(&log, &project.id);
            retry_receipts(&log, &project.id);
        }
    }
    assert_eq!(fs::read_dir(pending).unwrap().count(), 0);
    assert_eq!(crate::runs::read_records(&log).len(), 4);
}

#[tokio::test]
async fn missing_receipt_storage_does_not_hide_the_latest_live_decision() {
    let dir = tempfile::tempdir().unwrap();
    let app = crate::AppState::open(dir.path()).await.unwrap();
    let project = app.ws.create_project("Shop", "").await.unwrap();
    let file = app.ws.create_file(&project.id, Some("Cart")).await.unwrap();
    let doc = app.hub.open(&file.id).await.unwrap();
    let id = crate::model::new_id();
    let bytes = applied(&id);
    let entry = crate::runs::RunEntry::from_record(serde_json::from_slice(&bytes).unwrap(), project.id);
    let log = {
        let mut state = doc.state.lock().await;
        state.unsaved_receipts.insert(id.clone());
        state.runs.insert(id.clone(), entry);
        state.runs_log.clone()
    };
    let detail = crate::runs::view(&app, &file.id, &id).await.unwrap();
    assert!(detail.can_revert);
    assert_eq!(detail.context, "Done");
    append(&log, bytes).unwrap();
    {
        let mut state = doc.state.lock().await;
        let entry = state.runs.get_mut(&id).unwrap();
        entry.info.status = RunStatus::Reverted;
        entry.reverse.clear();
    }
    let detail = crate::runs::view(&app, &file.id, &id).await.unwrap();
    assert!(!detail.can_revert && detail.run.status == RunStatus::Reverted);
    assert_eq!(detail.run.requested_by, 1);
}

#[test]
fn a_read_only_recovery_never_repairs_an_offset_cache() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.jsonl");
    std::fs::write(&path, [record("A", "completed", "One"), b"\n".to_vec()].concat()).unwrap();
    let mut item = load_checked(&path, false).unwrap().remove("A").unwrap();
    assert!(!sidecar(&path).exists());
    item.info_start += 1;
    assert_eq!(item.info(&path, "A").unwrap().prompt, "Header");
    item.start += 1;
    assert_eq!(item.record(&path, "A").unwrap().context, "One");
    assert_eq!(detail(&path, "A").unwrap().context, "One");
    assert!(!sidecar(&path).exists());
}

#[tokio::test]
async fn deep_pages_have_no_gaps_and_oversized_offsets_are_safe() {
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(dir.path()).await.unwrap();
    let project = ws.create_project("Shop", "").await.unwrap();
    let file = ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    let path = ws.runs_log_path(&file.id).await.unwrap();
    let mut log = crate::jsonl::append_log(&path).unwrap();
    let end = crate::activity::WINDOW;
    for n in (0..end + 3).rev() {
        log.write_all(&record(&format!("{n:026}"), "completed", "")).unwrap();
        log.write_all(b"\n").unwrap();
    }
    drop(log);
    let query = || ActivityQuery { project_id: None, file_id: None, limit: 4 };
    let rows = page(&ws, query(), end - 1, None).await.unwrap();
    assert_eq!(rows.len(), 4);
    for (n, row) in rows.iter().enumerate() {
        assert!(matches!(row, ActivityItem::Run { id, .. } if *id==format!("{:026}", n+end-1)));
    }
    assert!(page(&ws, query(), usize::MAX, None).await.unwrap().is_empty());
}
