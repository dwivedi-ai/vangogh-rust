//! A project can move intact. A stray proposal or receipt cannot authorize
//! another file's review or publish that file's history under its own.
use super::*;
use std::fs;

#[test]
fn copied_or_mislabelled_proposals_stay_intact_and_never_enter_review() {
    let temp = tempfile::tempdir().unwrap();
    let doc = Doc::new_with_page("Checkout");
    let mut run = entry(&doc);
    let dir = temp.path().join("file-one");
    let other = temp.path().join("file-two");
    fs::create_dir(&dir).unwrap();
    fs::create_dir(&other).unwrap();
    save(&dir, &mut run);
    run.release_proposal();
    let id = &run.info.run_id;
    let bytes = fs::read(path(&dir, id)).unwrap();
    fs::write(path(&other, id), &bytes).unwrap();
    assert!(restore(&other, &doc).0.is_empty());
    assert!(run.read_inactive(&other, &doc).is_err());
    assert_eq!(fs::read(path(&other, id)).unwrap(), bytes);
    let mut saved: SavedDraft = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(saved.file_id.as_deref(), Some("file-one"));
    for (project, nested, file) in [
        ("other", None, None),
        ("other", Some("P"), None),
        ("P", Some("other"), None),
        ("P", Some("P"), Some("file-two")),
    ] {
        saved.project_id = project.into();
        saved.run.project_id = nested.map(str::to_string);
        saved.file_id = file.map(str::to_string);
        let original = serde_json::to_vec(&saved).unwrap();
        fs::write(path(&dir, id), &original).unwrap();
        let (pending, lost) = restore(&dir, &doc);
        assert!(pending.is_empty() && lost.is_empty());
        assert_eq!(fs::read(path(&dir, id)).unwrap(), original);
    }
    // The original v1 format carried only the envelope's project ID.
    saved.file_id = None;
    saved.run.project_id = None;
    fs::write(path(&dir, id), serde_json::to_vec(&saved).unwrap()).unwrap();
    assert_eq!(restore(&dir, &doc).0.len(), 1);
    let moved = temp.path().join("linked/file-one");
    fs::create_dir(moved.parent().unwrap()).unwrap();
    fs::rename(&dir, &moved).unwrap();
    fs::write(path(&moved, id), &bytes).unwrap();
    assert_eq!(restore(&moved, &doc).0.len(), 1);
}

#[test]
fn review_marker_is_portable_only_with_its_project_and_document() {
    let tx = Transaction::new(vec![], Actor::System, "review");
    let marker = journal::Review::Revert(crate::model::new_id());
    let bytes = journal::encode(&tx, Some(("P", "file", &marker)));
    assert!(journal::marker(&bytes, "P", "file").unwrap().is_some());
    assert!(journal::marker(&bytes, "Q", "file").is_err());
    assert!(journal::marker(&bytes, "P", "other").is_err());
    let legacy = serde_json::json!({"review": marker});
    assert!(journal::marker(&serde_json::to_vec(&legacy).unwrap(), "P", "file").unwrap().is_some());
}

#[tokio::test]
async fn neither_preview_nor_recovery_replays_a_foreign_review_operation() {
    let root = tempfile::tempdir().unwrap();
    let app = crate::AppState::open(root.path()).await.unwrap();
    let project = app.ws.create_project("Checkout", "").await.unwrap();
    let file = app.ws.create_file(&project.id, None).await.unwrap();
    let page = app.hub.inspect_saved(&file.id, |d, _| d.pages()[0]).await.unwrap();
    let tx = Transaction::new(vec![Op::set(page, "name", "Foreign")], Actor::System, "Undo");
    let marker = journal::Review::Revert(crate::model::new_id());
    let bytes = journal::encode(&tx, Some((&project.id, "another-file", &marker)));
    app.storage.docs.append(&file.id, vec![vangogh_store::Record::new(1, bytes)]).await.unwrap();
    let (snapshot, log) = app.ws.file_paths(&file.id).await.unwrap();
    let original = fs::read(&snapshot).unwrap();
    let journal = fs::read(&log).unwrap();
    let error = app.hub.inspect_saved(&file.id, |_, _| ()).await.unwrap_err();
    assert!(error.message.contains("different project or file"));
    assert!(app.hub.open(&file.id).await.is_err());
    assert_eq!(fs::read(&snapshot).unwrap(), original);
    assert_eq!(fs::read(&log).unwrap(), journal);
}

#[test]
fn terminal_cleanup_only_unlinks_the_verified_proposal() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let log = dir.join("runs.jsonl");
    let doc = Doc::new_with_page("Review");
    let mut run = entry(&doc);
    let id = run.info.run_id.clone();
    journal::prepare(dir, &mut run, None, None, true).unwrap();
    let file = path(dir, &id);
    let mut replacement: SavedDraft = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    replacement.project_id = "another-project".into();
    let other = serde_json::to_vec(&replacement).unwrap();
    fs::write(&file, &other).unwrap();
    run.info.status = RunStatus::Applied;
    let mut unsaved = std::collections::BTreeSet::new();
    journal::finish(dir, &log, &mut unsaved, &mut run);
    assert!(unsaved.is_empty());
    assert_eq!(fs::read(&file).unwrap(), other);
    run.pending = None;
    run.info.status = RunStatus::Reverted;
    journal::finish(dir, &log, &mut unsaved, &mut run);
    assert!(unsaved.is_empty());
    assert_eq!(fs::read(&file).unwrap(), other);
    assert!(restore(dir, &doc).0.is_empty());
    assert_eq!(fs::read(&file).unwrap(), other);
    let mut fresh = entry(&doc);
    save(dir, &mut fresh);
    assert!(fresh.draft.is_some());
    assert_eq!(fs::read(&file).unwrap(), other);
}

#[test]
fn an_unsaved_remainder_keeps_its_original_revision_guard_across_retries() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let doc = Doc::new_with_page("Review");
    let mut run = entry(&doc);
    journal::prepare(dir, &mut run, None, None, true).unwrap();
    let file = path(dir, &run.info.run_id);
    let original = fs::read(&file).unwrap();
    let mut newer = original.clone();
    newer.push(b' ');
    fs::write(&file, &newer).unwrap();
    let mut remainder = Draft::new(&doc);
    let change = Op::set(doc.pages()[0], "name", "Remainder");
    remainder.apply(Transaction::new(vec![change.clone()], Actor::System, "Review")).unwrap();
    run.draft = Some(remainder);
    for _ in 0..2 {
        save(dir, &mut run);
        assert!(run.draft.is_some() && run.pending.is_some());
        assert_eq!(run.inputs(), std::slice::from_ref(&change));
        assert_eq!(fs::read(&file).unwrap(), newer);
    }
    fs::write(&file, &original).unwrap();
    save(dir, &mut run);
    assert!(run.draft.is_none());
    assert_eq!(restore(dir, &doc).0[0].inputs(), &[change]);
}

#[test]
fn conflicting_terminal_session_preserves_the_proposal_without_reopening_review() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let doc = Doc::new_with_page("Review");
    let mut run = entry(&doc);
    run.info.session_id = Some(crate::model::new_id());
    save(dir, &mut run);
    let file = path(dir, &run.info.run_id);
    let before = fs::read(&file).unwrap();
    let log = dir.join("runs.jsonl");
    run.info.status = RunStatus::Applied;
    for owner in [Some(crate::model::new_id()), None] {
        run.info.session_id = owner;
        let receipt = format!("{}\n", serde_json::json!({"run":run.info}));
        fs::write(&log, &receipt).unwrap();
        let (pending, lost) = restore_with_history(dir, &doc, &log, "P", false);
        assert_eq!(pending.is_empty(), run.info.session_id.is_some());
        assert!(lost.is_empty());
        assert_eq!(fs::read(&file).unwrap(), before);
        assert_eq!(fs::read_to_string(&log).unwrap(), receipt);
    }
}

#[test]
fn a_foreign_terminal_receipt_cannot_retire_a_local_proposal() {
    let temp = tempfile::tempdir().unwrap();
    let log = temp.path().join("current.jsonl");
    let dir = temp.path().join("current");
    fs::create_dir(&dir).unwrap();
    fs::create_dir(log.with_extension("pending")).unwrap();
    let doc = Doc::new_with_page("Review");
    let mut run = entry(&doc);
    run.info.project_id = Some(run.project_id.clone());
    save(&dir, &mut run);
    let id = &run.info.run_id;
    let draft = fs::read(path(&dir, id)).unwrap();
    let queue = log.with_extension("pending").join(format!("{id}.json"));
    let mut info = run.info.clone();
    info.status = RunStatus::Applied;
    for (file, project) in [("other", "P"), ("current", "other")] {
        info.project_id = Some(project.into());
        let bytes = serde_json::to_vec(&serde_json::json!({"fileId":file, "run":info})).unwrap();
        let line = [&bytes[..], b"\n"].concat();
        fs::write(&log, &line).unwrap();
        fs::write(&queue, &bytes).unwrap();
        let (pending, lost) = restore_with_history(&dir, &doc, &log, "P", true);
        assert_eq!(pending.len(), 1);
        assert!(lost.is_empty());
        assert_eq!(fs::read(&log).unwrap(), line);
        assert_eq!(fs::read(&queue).unwrap(), bytes);
        assert_eq!(fs::read(path(&dir, id)).unwrap(), draft);
    }
}

#[tokio::test]
async fn copied_receipts_cannot_authorize_undo_or_disclose_another_files_history() {
    use crate::{activity, history, runs};
    let temp = tempfile::tempdir().unwrap();
    let app = crate::AppState::open(temp.path()).await.unwrap();
    let owner = app.ws.create_project("Owner", "").await.unwrap();
    let other = app.ws.create_project("Other", "").await.unwrap();
    let source = app.ws.create_file(&owner.id, None).await.unwrap();
    let doc = Doc::new_with_page("Page");
    let page = doc.pages()[0];
    let mut run = entry(&doc);
    run.project_id = owner.id.clone();
    run.info.project_id = Some(owner.id.clone());
    run.info.status = RunStatus::Applied;
    run.info.prompt = "Private request".to_owned();
    run.reverse = vec![Op::set(page, "name", "Foreign change")];
    let id = run.info.run_id.clone();
    let log = app.ws.runs_log_path(&source.id).await.unwrap();
    assert!(runs::append_record(&log, &mut run));
    assert_eq!(runs::view(&app, &source.id, &id).await.unwrap().run.prompt, run.info.prompt);
    let original = fs::read(&log).unwrap();
    for project in [&owner.id, &other.id] {
        let dest = app.ws.create_file(project, None).await.unwrap();
        let copy = app.ws.runs_log_path(&dest.id).await.unwrap();
        let meta = app.ws.project_meta_dir(project).await.unwrap();
        let mut receipt: serde_json::Value = serde_json::from_slice(&original).unwrap();
        // Simulate a same-ID file in another project as well as a renamed log.
        if project != &owner.id {
            receipt["fileId"] = serde_json::json!(dest.id);
        }
        let line = format!("{receipt}\n");
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::write(&copy, &line).unwrap();
        assert!(runs::view(&app, &dest.id, &id).await.is_err());
        let q = activity::ActivityQuery { project_id: Some(project), file_id: Some(&dest.id), limit: 10 };
        assert_eq!(activity::list(&app.ws, q).await.unwrap_err().code, "activity_unavailable");
        let tx = Transaction::new(run.reverse.clone(), Actor::Agent { run_id: id.clone() }, "Change");
        let mut change = history::HistoryEntry::of(&tx, 1);
        change.project_id = Some(owner.id.clone());
        change.file_id = Some(receipt["fileId"].as_str().unwrap().into());
        let history = vangogh_store::fs::layout::history(&meta, &dest.id);
        history::append(&history, &change).unwrap();
        assert!(history::layer_history(&app, &dest.id, page, false, 10).await.unwrap().entries.is_empty());
        change.project_id = Some(project.clone());
        change.file_id = Some(dest.id.clone());
        history::append(&history, &change).unwrap();
        let items = history::layer_history(&app, &dest.id, page, false, 10).await.unwrap().entries;
        assert_eq!(items.len(), 1);
        assert!(items[0].run.as_ref().unwrap().prompt.is_none());
        let opened = app.hub.open(&dest.id).await.unwrap();
        let session = app.hub.join(&opened).await.session;
        let error = app.ai.revert(&app.hub, &opened, session, &id).await.err().unwrap();
        assert_eq!(error.code, "not_found");
        assert_eq!(fs::read_to_string(&copy).unwrap(), line);
    }
    assert_eq!(fs::read(&log).unwrap(), original);
}
