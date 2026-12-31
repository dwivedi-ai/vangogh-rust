use super::*;
use crate::runs::{RunMode, RunUsage};
use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};

mod identity;
mod review;

fn encode_review(dir: &Path, tx: &Transaction, review: &journal::Review) -> Vec<u8> {
    journal::encode(tx, Some(("P", dir.file_name().unwrap().to_str().unwrap(), review)))
}

fn recover_review(
    dir: &Path,
    runs: &Path,
    doc: &Doc,
    change: vangogh_doc::Applied,
    data: &[u8],
) -> std::io::Result<()> {
    let review = journal::marker(data, "P", dir.file_name().unwrap().to_str().unwrap())?.unwrap();
    journal::recover(dir, runs, "P", doc, change, review)
}

fn restore(dir: &Path, doc: &Doc) -> (Vec<RunEntry>, Vec<RunEntry>) {
    // These cases inspect the full data of each restored proposal. Use the
    // same checked disk read as an explicit legacy preview request.
    let (pending, lost) = restore_with_history(dir, doc, &dir.join("runs.jsonl"), "P", true);
    (pending.iter().map(|r| r.read_inactive(dir, doc).unwrap().unwrap()).collect(), lost)
}

#[cfg(unix)]
#[test]
fn redirected_drafts_cannot_be_loaded_replaced_or_removed() {
    use std::{fs, os::unix::fs::symlink};
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("project");
    fs::create_dir(&project).unwrap();
    let meta = project.join(".vangogh");
    let dir = meta.join("drafts").join("checkout");
    let doc = Doc::new_with_page("Page");
    let mut run = entry(&doc);
    let id = run.info.run_id.clone();
    save(&dir, &mut run);
    run.release_proposal();
    let file = path(&dir, &id);
    let original = fs::read(&file).unwrap();
    let checked = crate::jsonl::stamp(&crate::jsonl::open_log(&file).unwrap()).unwrap();
    let other = tmp.path().join("other");
    fs::create_dir(&other).unwrap();
    symlink(&other, dir.join("recovery")).unwrap();
    assert!(preserve_original(&dir, &id).is_err());
    assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
    fs::remove_file(dir.join("recovery")).unwrap();

    for parent in [&dir, dir.parent().unwrap(), &meta] {
        let moved = tmp.path().join("moved");
        fs::rename(parent, &moved).unwrap();
        symlink(&moved, parent).unwrap();
        assert!(!exists(&dir, &id));
        assert!(run.read_inactive(&dir, &doc).is_err());
        assert!(restore_with_history(&dir, &doc, &tmp.path().join("runs"), "P", false).0.is_empty());
        let mut fresh = entry(&doc);
        fresh.info.run_id.clone_from(&id);
        fresh.text = "New".into();
        save(&dir, &mut fresh);
        assert!(fresh.draft.is_some());
        remove(&dir, &id, &checked);
        assert_eq!(fs::read(&file).unwrap(), original);
        fs::remove_file(parent).unwrap();
        fs::rename(&moved, parent).unwrap();
    }
    let backup = tmp.path().join("separate.json");
    fs::hard_link(&file, &backup).unwrap();
    assert!(run.read_inactive(&dir, &doc).is_err());
    assert!(preserve_original(&dir, &id).is_err());
    assert_eq!(fs::read(&backup).unwrap(), original);

    fs::rename(&project, tmp.path().join("gone")).unwrap();
    let mut fresh = entry(&doc);
    save(&dir, &mut fresh);
    assert!(fresh.draft.is_some());
    assert!(!project.exists());
}

#[tokio::test]
async fn shutdown_cannot_report_success_while_a_proposal_only_exists_in_memory() {
    let root = tempfile::tempdir().unwrap();
    let app = crate::AppState::open(root.path()).await.unwrap();
    let project = app.ws.create_project("P", "").await.unwrap();
    let file = app.ws.create_file(&project.id, None).await.unwrap();
    let doc = app.hub.open(&file.id).await.unwrap();
    let mut st = doc.state.lock().await;
    let mut proposal = entry(&st.doc);
    proposal.project_id = project.id;
    proposal.accepted_some = false;
    proposal.reverse.clear();
    let id = proposal.info.run_id.clone();
    let dir = st.drafts_dir.clone();
    st.runs.insert(id.clone(), proposal);
    drop(st);
    std::fs::create_dir_all(&dir).unwrap();
    let path = path(&dir, &id);
    std::fs::create_dir(&path).unwrap();
    assert!(app.hub.flush_all().await.is_err());
    assert!(doc.state.lock().await.runs[&id].draft.is_some());
    std::fs::remove_dir(&path).unwrap();
    app.hub.flush_all().await.unwrap();
    assert!(path.is_file());
    assert!(doc.state.lock().await.runs[&id].draft.is_none());
}

#[test]
fn resolved_draft_is_not_resurrected_if_cleanup_was_interrupted() {
    let dir = tempfile::tempdir().unwrap();
    let doc = Doc::new_with_page("Page");
    let mut run = entry(&doc);
    save(dir.path(), &mut run);
    assert!(exists(dir.path(), &run.info.run_id));
    run.info.status = RunStatus::Rejected;
    crate::runs::append_record(&dir.path().join("runs.jsonl"), &mut run);
    let (pending, lost) = restore(dir.path(), &doc);
    assert!(pending.is_empty() && lost.is_empty());
    assert!(!exists(dir.path(), &run.info.run_id));
}

fn entry(doc: &Doc) -> RunEntry {
    let mut draft = Draft::new(doc);
    let page = doc.pages()[0];
    let n = Node::new(NodeId::new(9, 1), NodeKind::Rectangle, Some(page), FractionalIndex::first(), "R");
    draft.apply(Transaction::new(vec![Op::create(n)], Actor::System, "t")).unwrap();
    RunEntry {
        info: RunInfo {
            provider: None,
            project_id: None,
            input_revision: None,
            access_revision: None,
            grant: None,
            context_revision: None,
            images: vec![],
            run_id: "01M4DJMYVJMKDV670M6H7K2AHX".into(),
            prompt: "p".into(),
            steering: vec![],
            skill: None,
            mode: RunMode::Suggest,
            gate: None,
            scope: vec![],
            requested_by: 1,
            status: RunStatus::AwaitingReview,
            summary: None,
            error: None,
            stopped_early: None,
            work: None,
            session_id: None,
            session: None,
            model: "m".into(),
            repeat_model: None,
            requested_model: None,
            effort: None,
            warnings: vec![],
            verification: None,
            usage: RunUsage::default(),
            step_count: 1,
            created_at: "2026-10-08T00:00:00Z".into(),
            finished_at: None,
        },
        draft: Some(draft),
        pending: None,
        carried: None,
        streamed: Default::default(),
        steps: vec![],
        text: String::new(),
        project_id: "P".into(),
        thread_id: None,
        abort: None,
        accepted_some: true,
        decisions: vec![],
        context: String::new(),
        undo_guard: None,
        reverse: vec![Op::Delete { id: NodeId::new(9, 7) }],
        requests: vec![],
    }
}

/// A suggestion whose last save failed is only in memory. Its agent may go on with it all the same.
#[test]
fn an_unsaved_suggestion_reopens_from_memory() {
    let doc = Doc::new_with_page("Page");
    let run = entry(&doc);
    let next = run.reopened(&doc).unwrap();
    assert_eq!(next.input_ops(), run.draft.as_ref().unwrap().input_ops());
}

#[test]
fn journal_replays_interrupted_accept_once_with_undo_and_decision() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let runs = dir.join("runs.jsonl");
    let mut doc = Doc::new_with_page("Page");
    let mut run = entry(&doc);
    run.reverse.clear();
    run.accepted_some = false;
    let id = run.info.run_id.clone();
    let marker = journal::prepare(dir, &mut run, Some("decision".into()), None, true).unwrap();
    // Before the commit point, including an Apply run, it is still reviewable.
    assert_eq!(restore(dir, &doc).0.len(), 1);
    let actor = Actor::Agent { run_id: id.clone() };
    let committed = run.review_draft(&doc).unwrap().accept(&mut doc, actor, "accept").unwrap();
    let bytes = encode_review(dir, &committed.tx, &marker);
    assert_eq!(journal::encode(&committed.tx, None), serde_json::to_vec(&committed.tx).unwrap());
    assert_eq!(serde_json::from_slice::<Transaction>(&bytes).unwrap(), committed.tx);
    let stale = std::fs::read(path(dir, &id)).unwrap();
    for _ in 0..2 {
        // Simulate another stop immediately after writing the receipt.
        std::fs::write(path(dir, &id), &stale).unwrap();
        recover_review(dir, &runs, &doc, committed.clone(), &bytes).unwrap();
        let (pending, lost) = restore(dir, &doc);
        assert!(pending.is_empty() && lost.is_empty());
    }
    let records = crate::runs::read_records(&runs);
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.run.status, RunStatus::Applied);
    assert_eq!(record.decisions, ["decision"]);
    assert_eq!(record.reverse, committed.inverse);
    assert_eq!(record.undo_guard, Some(crate::runs::undo::fingerprint(&doc, &record.reverse)));
    doc.apply(Transaction::new(record.reverse.clone(), Actor::System, "undo")).unwrap();
    assert!(doc.get(NodeId::new(9, 1)).is_none());
}

#[test]
fn journal_replays_interrupted_partial_accept_without_resurrecting_picks() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let runs = dir.join("runs.jsonl");
    let mut doc = Doc::new_with_page("Page");
    let mut run = entry(&doc);
    let rename = Op::set(doc.pages()[0], "name", "After");
    run.draft.as_mut().unwrap().apply(Transaction::new(vec![rename.clone()], Actor::System, "rename")).unwrap();
    let picks = vec![vangogh_doc::Pick { id: NodeId::new(9, 1), paths: None }];
    let marker = journal::prepare(dir, &mut run, Some("part".into()), Some(picks.clone()), false).unwrap();
    let actor = Actor::Agent { run_id: run.info.run_id.clone() };
    let (picked, _) = run.split_inputs(&picks);
    let committed = doc.apply(Transaction::new(picked.concat(), actor, "part")).unwrap();
    let bytes = encode_review(dir, &committed.tx, &marker);
    for _ in 0..2 {
        recover_review(dir, &runs, &doc, committed.clone(), &bytes).unwrap();
    }
    let (pending, lost) = restore(dir, &doc);
    assert!(lost.is_empty());
    assert_eq!(pending.len(), 1);
    let remaining = &pending[0];
    assert_eq!(remaining.inputs(), [rename]);
    assert_eq!(remaining.decisions, ["part"]);
    assert_eq!(remaining.reverse, [committed.inverse, run.reverse].concat());
    assert!(!remaining.undo_intact(&doc));
    assert!(remaining.review_draft(&doc).is_ok());
    assert!(!runs.exists());
}

#[test]
fn journal_replays_undo_once_even_with_a_torn_receipt() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let runs = dir.join("runs.jsonl");
    let mut doc = Doc::new_with_page("Page");
    let mut run = entry(&doc);
    run.info.status = RunStatus::Applied;
    run.reverse = vec![Op::set(doc.pages()[0], "name", "Before")];
    let id = run.info.run_id.clone();
    assert!(crate::runs::append_record(&runs, &mut run));
    let mut bytes = std::fs::read(&runs).unwrap();
    bytes.extend_from_slice(br#"{"run":{"runId":"torn"#);
    std::fs::write(&runs, bytes).unwrap();
    let undo =
        doc.apply(Transaction::new(run.reverse.clone(), Actor::User { id: "local:1".into() }, "Undo AI run")).unwrap();
    let data = encode_review(dir, &undo.tx, &journal::Review::Revert(id.clone()));
    for _ in 0..2 {
        recover_review(dir, &runs, &doc, undo.clone(), &data).unwrap();
    }
    let record = crate::runs::last_record(&runs, &id).unwrap();
    assert_eq!(record.run.status, RunStatus::Reverted);
    assert!(record.reverse.is_empty() && record.undo_guard.is_none());
    assert_eq!(crate::runs::read_records(&runs).len(), 2);
}

#[test]
fn journal_retry_keeps_original_until_receipt_is_durable() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let runs = dir.join("runs.jsonl");
    let mut doc = Doc::new_with_page("Page");
    let mut run = entry(&doc);
    let id = run.info.run_id.clone();
    let marker = journal::prepare(dir, &mut run, None, None, true).unwrap();
    let actor = Actor::Agent { run_id: id.clone() };
    let committed = run.review_draft(&doc).unwrap().accept(&mut doc, actor, "accept").unwrap();
    let bytes = encode_review(dir, &committed.tx, &marker);
    std::fs::create_dir(&runs).unwrap();
    std::fs::write(runs.with_extension("pending"), b"blocked").unwrap();
    assert!(recover_review(dir, &runs, &doc, committed.clone(), &bytes).is_err());
    assert!(exists(dir, &id));
    std::fs::remove_dir(&runs).unwrap();
    recover_review(dir, &runs, &doc, committed, &bytes).unwrap();
    assert!(!exists(dir, &id));
    assert_eq!(crate::runs::last_record(&runs, &id).unwrap().run.status, RunStatus::Applied);
}

#[test]
fn malformed_or_mismatched_queued_receipt_does_not_retire_a_draft() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let runs = dir.join("runs.jsonl");
    let doc = Doc::new_with_page("Page");
    let mut run = entry(&doc);
    save(dir, &mut run);
    let queue = runs.with_extension("pending");
    std::fs::create_dir(&queue).unwrap();
    let receipt = path(&queue, &run.info.run_id);
    std::fs::write(&receipt, b"broken").unwrap();
    assert_eq!(restore(dir, &doc).0.len(), 1);
    run.info.run_id = crate::model::new_id();
    run.info.status = RunStatus::Applied;
    std::fs::write(&receipt, serde_json::to_vec(&serde_json::json!({"run":run.info})).unwrap()).unwrap();
    assert_eq!(restore(dir, &doc).0.len(), 1);
}

#[test]
fn unavailable_run_log_preserves_the_inverse_until_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("runs.jsonl");
    let doc = Doc::new_with_page("Page");
    let mut run = entry(&doc);
    run.info.status = RunStatus::Applied;
    std::fs::create_dir(&path).unwrap();
    crate::runs::append_record(&path, &mut run);
    assert!(run.info.error.unwrap().contains("receipt"));
    std::fs::remove_dir(&path).unwrap();
    restore(dir.path(), &doc);
    restore(dir.path(), &doc);
    let records = crate::runs::read_records(&path);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].reverse, run.reverse);
    assert!(records[0].run.error.is_none());
}

#[test]
fn accepting_a_second_part_cannot_authorize_undoing_a_manual_edit() {
    let mut doc = Doc::new_with_page("Page");
    let page = doc.pages()[0];
    let mut run = entry(&doc);
    run.reverse = vec![Op::set(page, "name", "Before")];
    run.update_undo_guard(&doc, true);
    assert!(run.undo_intact(&doc));
    doc.apply(Transaction::new(vec![Op::set(page, "name", "Manual")], Actor::System, "rename")).unwrap();
    let prior_intact = run.undo_intact(&doc);
    assert!(!prior_intact);
    run.reverse.insert(0, Op::set(page, "opacity", 1.0));
    run.update_undo_guard(&doc, prior_intact);
    assert!(!run.undo_intact(&doc));
}

#[test]
fn opening_pending_directions_only_replays_the_selected_one() {
    let dir = tempfile::tempdir().unwrap();
    let doc = Doc::new_with_page("Page");
    for _ in 0..12 {
        let mut run = entry(&doc);
        run.info.run_id = crate::model::new_id();
        run.context = "important evidence".repeat(1024);
        save(dir.path(), &mut run);
    }
    REPLAYS.set(0);
    let (ok, lost) = restore_with_history(dir.path(), &doc, &dir.path().join("runs.jsonl"), "P", true);
    assert!(lost.is_empty());
    assert_eq!(ok.len(), 12);
    for r in &ok {
        assert!(r.draft.is_none() && r.loaded().is_none() && r.preview().is_none());
        assert!(r.context.is_empty() && r.reverse.is_empty());
        assert_eq!(r.highest_session(), 9);
        assert!(r.pending.as_ref().unwrap().summary.count > 0);
    }
    assert_eq!(REPLAYS.get(), 0, "opening and welcoming a client should not replay the drafts");
    let entry = ok[6].read_inactive(dir.path(), &doc).unwrap().unwrap();
    assert_eq!(entry.context, "important evidence".repeat(1024));
    assert_eq!(entry.reverse.len(), 1);
    let selected = entry.review_draft(&doc).unwrap();
    assert!(!entry.preview().unwrap().0.is_empty());
    assert_eq!(selected.staged_ops(), entry.preview().unwrap().0);
    assert!(ok[6].loaded().is_none());
    assert_eq!(REPLAYS.get(), 1);
}

#[test]
fn compact_previews_release_the_view_and_keep_original_values() {
    let dir = tempfile::tempdir().unwrap();
    let mut live = Doc::new_with_page("Page");
    let page = live.pages()[0];
    let mut run = entry(&live);
    let draft = run.draft.as_mut().unwrap();
    draft.apply(Transaction::new(vec![Op::set(page, "name", "Proposed")], Actor::System, "t")).unwrap();
    let expected = draft.staged_ops().to_owned();
    save(dir.path(), &mut run);
    assert!(run.draft.is_none());
    assert_eq!(run.preview().unwrap().0, expected);
    live.apply(Transaction::new(vec![Op::set(page, "name", "Manual")], Actor::System, "edit")).unwrap();
    let (ok, lost) = restore(dir.path(), &live);
    assert!(lost.is_empty());
    assert!(ok[0].draft.is_none());
    assert_eq!(ok[0].preview().unwrap().0, expected);
    assert_eq!(ok[0].inputs(), run.inputs());
    let observed = ok[0].review_draft(&live).unwrap();
    assert_eq!(observed.accept(&mut live, Actor::System, "accept").unwrap_err().code, "conflict");
    assert_eq!(live.get(page).unwrap().name, "Manual");
    assert!(ok[0].draft.is_none(), "review did not cache a private document");
}

#[test]
fn a_removed_layer_does_not_prevent_reviewing_an_independent_pick() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Doc::new_with_page("Page");
    let mut run = entry(&doc);
    let id = NodeId::new(11, 1);
    let page = doc.pages()[0];
    let node = Node::new(id, NodeKind::Rectangle, Some(page), FractionalIndex::first(), "Box");
    doc.apply(Transaction::new(vec![Op::create(node)], Actor::System, "seed")).unwrap();
    let mut draft = Draft::new(&doc);
    draft
        .apply(Transaction::new(
            vec![Op::set(page, "name", "Edited"), Op::set(id, "name", "Removed")],
            Actor::System,
            "edit",
        ))
        .unwrap();
    run.draft = Some(draft);
    save(dir.path(), &mut run);
    doc.apply(Transaction::new(vec![Op::Delete { id }], Actor::System, "remove")).unwrap();
    assert!(run.review_draft(&doc).is_err());
    let (picked, rest) = run.split_inputs(&[vangogh_doc::Pick { id: page, paths: None }]);
    assert_eq!(picked, vec![vec![Op::set(page, "name", "Edited")]]);
    assert_eq!(rest, vec![vec![Op::set(id, "name", "Removed")]]);
    let original = std::fs::read(path(dir.path(), &run.info.run_id)).unwrap();
    preserve_conflicts(dir.path(), &mut run);
    std::fs::write(path(dir.path(), &run.info.run_id), "later edit").unwrap();
    preserve_conflicts(dir.path(), &mut run);
    assert_eq!(std::fs::read_dir(dir.path().join("recovery")).unwrap().count(), 1);
    let backup = std::fs::read_dir(dir.path().join("recovery")).unwrap().next().unwrap().unwrap();
    assert_eq!(std::fs::read(backup.path()).unwrap(), original);
}

#[test]
fn failed_draft_save_keeps_the_view_and_retry_releases_it() {
    let dir = tempfile::tempdir().unwrap();
    let doc = Doc::new_with_page("Page");
    let mut run = entry(&doc);
    let output = path(dir.path(), &run.info.run_id);
    std::fs::create_dir(&output).unwrap();
    run.info.error = Some("Earlier failure".to_owned());
    for _ in 0..2 {
        save(dir.path(), &mut run);
        assert!(run.draft.is_some() && run.pending.is_none());
        assert!(run.info.error.as_deref().unwrap().starts_with(UNSAVED));
    }
    std::fs::remove_dir(&output).unwrap();
    save(dir.path(), &mut run);
    assert_eq!(run.info.error.as_deref(), Some("Earlier failure"));
    assert!(run.draft.is_none() && run.pending.is_some() && output.is_file());
    let (ok, lost) = restore(dir.path(), &doc);
    assert!(lost.is_empty());
    assert_eq!(ok[0].preview(), run.preview());
}

#[test]
fn a_later_batch_can_edit_an_instance_child_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let doc = Doc::new_with_page("Page");
    let mut run = entry(&doc);
    let draft = run.draft.as_mut().unwrap();
    let page = doc.pages()[0];
    let component = NodeId::new(9, 2);
    let source = NodeId::new(9, 3);
    let instance = NodeId::new(9, 4);
    let node = |id, kind, parent| Node::new(id, kind, Some(parent), FractionalIndex::first(), "Test");
    let mut copy = node(instance, NodeKind::Instance, page);
    copy.instance = Some(Box::new(serde_json::from_value(serde_json::json!({"componentId": component})).unwrap()));
    draft
        .apply(Transaction::new(
            vec![
                Op::create(node(component, NodeKind::Component, page)),
                Op::create(node(source, NodeKind::Rectangle, component)),
                Op::create(copy),
            ],
            Actor::System,
            "instance",
        ))
        .unwrap();
    let child = draft.view().children(instance)[0];
    draft.apply(Transaction::new(vec![Op::set(child, "opacity", 0.5)], Actor::System, "edit child")).unwrap();
    let expected = draft.view().document().clone();
    // Picking a generated child includes its instance, and a pick of
    // that instance includes later overrides on materialized children.
    for id in [instance, child] {
        let (selected, remaining) = draft.split(&[vangogh_doc::Pick { id, paths: None }]);
        assert_eq!(selected[0][0].target(), instance);
        assert_eq!(selected[1], [Op::set(child, "opacity", 0.5)]);
        assert!(remaining.iter().flatten().all(|op| ![instance, child].contains(&op.target())));
    }
    let (picked, rest) = draft.split(&[vangogh_doc::Pick { id: NodeId::new(9, 1), paths: None }]);
    assert_eq!(picked.len(), 1);
    assert_eq!(rest.len(), 2);
    let (remaining, dropped) = Draft::rebase_batches(&doc, rest, draft.base_values());
    assert_eq!(dropped, 0);
    assert_eq!(remaining.batch_lengths(), &[3, 1]);
    assert_eq!(remaining.view().get(child), draft.view().get(child));
    save(dir.path(), &mut run);
    let report = run.review_conflicts(&doc);
    let (ops, _) = run.preview().unwrap();
    let direct: Vec<_> = report.input_indices.unwrap().iter().map(|&i| ops[i].clone()).collect();
    assert_eq!(direct, run.inputs());
    assert_eq!(run.split_inputs(&[vangogh_doc::Pick { id: instance, paths: None }]).0.len(), 2);
    let file = path(dir.path(), &run.info.run_id);
    for legacy in [false, true] {
        if legacy {
            let mut json: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            json.as_object_mut().unwrap().remove("batchLengths");
            json.as_object_mut().unwrap().remove("preview");
            std::fs::write(&file, json.to_string()).unwrap();
        }
        let (mut ok, lost) = restore(dir.path(), &doc);
        assert!(lost.is_empty());
        let restored = ok.pop().unwrap().review_draft(&doc).unwrap();
        assert_eq!(restored.view().document(), &expected);
        let mut live = doc.clone();
        let accepted = restored.accept(&mut live, Actor::System, "accept").unwrap();
        assert_eq!(accepted.tx.ops, restored.staged_ops());
        assert_eq!(live.version(), doc.version() + 1);
        assert_eq!(live.document(), &expected);
        let mut replay = doc.clone();
        replay.apply(accepted.tx).unwrap();
        assert_eq!(replay.document(), &expected);
        live.apply(Transaction::new(accepted.inverse, Actor::System, "undo")).unwrap();
        assert_eq!(live.document(), doc.document());
    }
}

#[test]
fn an_unrestorable_draft_keeps_its_saved_input() {
    let dir = tempfile::tempdir().unwrap();
    let doc = Doc::new_with_page("Page");
    let mut run = entry(&doc);
    save(dir.path(), &mut run);
    let file = path(dir.path(), &run.info.run_id);
    let before = std::fs::read(&file).unwrap();
    let divergent = run.review_draft(&doc).unwrap();
    let (ok, lost) = restore(dir.path(), divergent.view());
    assert!(ok.is_empty());
    assert_eq!(lost.len(), 1);
    assert_eq!(std::fs::read(path(&dir.path().join("recovery"), &run.info.run_id)).unwrap(), before);
    assert!(!file.exists());
    assert!(restore(dir.path(), divergent.view()).1.is_empty());
}

#[tokio::test]
async fn a_legacy_inverse_alone_cannot_delete_a_manually_edited_layer() {
    let dir = tempfile::tempdir().unwrap();
    let app = crate::AppState::open(dir.path()).await.unwrap();
    let project = app.ws.create_project("Review", "").await.unwrap();
    let file = app.ws.create_file(&project.id, Some("A")).await.unwrap();
    let doc = app.hub.open(&file.id).await.unwrap();
    let session = app.hub.join(&doc).await.session;
    let layer = NodeId::new(9, 7);
    let page = doc.state.lock().await.doc.pages()[0];
    let node = Node::new(layer, NodeKind::Rectangle, Some(page), FractionalIndex::first(), "Original");
    app.hub.apply_ops(&doc, session, vec![Op::create(node)], "applied").await.unwrap();
    let id = {
        let st = doc.state.lock().await;
        let mut prior = entry(&st.doc);
        prior.project_id = project.id;
        prior.info.status = RunStatus::Applied;
        assert!(prior.undo_guard.is_none());
        crate::runs::append_record(&st.runs_log, &mut prior);
        prior.info.run_id
    };
    app.hub.apply_ops(&doc, session, vec![Op::set(layer, "name", "Manual")], "rename").await.unwrap();
    assert!(!crate::runs::view(&app, &file.id, &id).await.unwrap().can_revert);
    let err = app.ai.revert(&app.hub, &doc, session, &id).await.unwrap_err();
    assert_eq!(err.code, "conflict");
    assert!(err.message.contains("version history"));
    assert_eq!(doc.state.lock().await.doc.get(layer).unwrap().name, "Manual");
    assert!(!crate::runs::view(&app, &file.id, &id).await.unwrap().can_revert);
}

#[tokio::test]
async fn rejecting_the_rest_after_restart_preserves_undo() {
    reject_remainder(None).await;
}

#[tokio::test]
async fn rejecting_the_rest_after_restart_by_pick_preserves_undo() {
    reject_remainder(Some(vec![vangogh_doc::Pick { id: NodeId::new(9, 1), paths: None }])).await;
}

async fn reject_remainder(only: Option<Vec<vangogh_doc::Pick>>) {
    let dir = tempfile::tempdir().unwrap();
    let app = crate::AppState::open(dir.path()).await.unwrap();
    let project = app.ws.create_project("Review", "").await.unwrap();
    let file = app.ws.create_file(&project.id, Some("A")).await.unwrap();
    let doc = app.hub.open(&file.id).await.unwrap();
    let session = app.hub.join(&doc).await.session;
    let page = doc.state.lock().await.doc.pages()[0];
    let applied = NodeId::new(9, 7);
    let node = Node::new(applied, NodeKind::Rectangle, Some(page), FractionalIndex::first(), "Accepted");
    app.hub.apply_ops(&doc, session, vec![Op::create(node)], "accepted part").await.unwrap();
    let run_id = {
        let st = doc.state.lock().await;
        let mut run = entry(&st.doc);
        run.project_id = project.id;
        // A rechecked remainder, including legacy runs with no work receipt.
        let draft = run.draft.as_ref().unwrap();
        run.info.verification = Some(vangogh_ai::verify::verify(
            &st.doc,
            draft.view(),
            draft.staged_ops(),
            &Default::default(),
            &Default::default(),
        ));
        run.info.gate = Some("Requires review".into());
        // A current partial acceptance records the applied target before the restart.
        run.update_undo_guard(&st.doc, true);
        save(&st.drafts_dir, &mut run);
        run.info.run_id
    };
    app.hub.leave(&doc, session).await;
    drop(doc);
    drop(app);
    let app = crate::AppState::open(dir.path()).await.unwrap();
    let doc = app.hub.open(&file.id).await.unwrap();
    let session = app.hub.join(&doc).await.session;
    assert!(doc.state.lock().await.runs[&run_id].info.verification.is_some());
    app.ai.decide(&doc, session, &run_id, crate::ai::DecisionKind::Reject, only).await.unwrap();
    {
        let st = doc.state.lock().await;
        let live = &st.runs[&run_id].info;
        let saved = crate::runs::latest_receipt(&st.runs_log, &run_id, &doc.project_id).unwrap();
        for info in [live, &saved.run] {
            assert_eq!(info.status, RunStatus::Applied);
            assert!(info.verification.is_none(), "discarded work must not describe the applied part");
            assert!(info.gate.is_none());
        }
    }
    app.ai.revert(&app.hub, &doc, session, &run_id).await.unwrap();
    assert!(doc.state.lock().await.doc.get(applied).is_none());
}

#[test]
fn partial_accepts_survive_a_restart() {
    // H1 S6: after a partial accept and a restart, rejecting the rest must still end the run
    // as applied, and "Undo run" must still undo the accepted part.
    let dir = tempfile::tempdir().unwrap();
    let doc = Doc::new_with_page("Page 1");
    save(dir.path(), &mut entry(&doc));
    let (ok, lost) = restore(dir.path(), &doc);
    assert!(lost.is_empty());
    assert!(ok[0].accepted_some);
    assert_eq!(ok[0].reverse, vec![Op::Delete { id: NodeId::new(9, 7) }]);
}
