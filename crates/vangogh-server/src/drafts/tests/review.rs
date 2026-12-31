use super::*;
use crate::ai::{DecisionKind, Reviewer};
use vangogh_doc::Pick;

fn proposed(doc: &Doc, ops: Vec<Op>) -> RunEntry {
    let mut run = entry(doc);
    run.accepted_some = false;
    run.reverse.clear();
    let mut draft = Draft::tracked(doc);
    draft.apply(Transaction::new(ops, Actor::System, "suggest")).unwrap();
    draft.finish_staging();
    run.draft = Some(draft);
    run
}

fn pick(id: NodeId, path: &str) -> Vec<Pick> {
    vec![Pick { id, paths: Some(vec![path.into()]) }]
}

fn stack_proposal(next: &str) -> (Doc, RunEntry, [NodeId; 3]) {
    use serde_json::json;
    use vangogh_commands::{CommandCtx, Registry};
    use vangogh_doc::{IdGen, layout::FreeStack};

    let mut doc = Doc::new_with_page("Checkout");
    let mut ids = IdGen::for_session(6, &doc);
    let registry = Registry::standard();
    let mut plan = |doc: &Doc, command, args| {
        registry.plan(&mut CommandCtx::new(doc, &mut ids, Actor::System), command, args).unwrap().tx
    };
    let markup = "<Frame w=200 h=200><Rect w=20 h=20/><Rect w=20 h=20 y=31/><Rect w=20 h=20 y=62/></Frame>";
    doc.apply(plan(&doc, "markup.apply", json!({"markup":markup}))).unwrap();
    let frame = doc.children(doc.pages()[0])[0];
    let [a, b, c] = *doc.children(frame) else { panic!() };
    let order = FreeStack::current(&doc, frame).unwrap().order(0);
    let mut draft = Draft::tracked(&doc);
    for (before, after) in [(b, c), (a, b)] {
        let args = json!({"start":a,"order":order,"gaps":[{"before":before,"after":after,"from":11,"to":12}]});
        let tx = plan(draft.view(), "node.setStackGaps", args);
        assert!(serde_json::to_value(&tx).unwrap().get("spacing").is_none());
        assert!(draft.apply(tx).unwrap().tx.spacing.is_none());
    }
    let args = match next {
        "node.setProperties" => json!({"ids":[b],"properties":{"name":"Renamed"}}),
        "autoLayout.add" => json!({"ids":[a,b,c]}),
        _ => unreachable!(),
    };
    draft.apply(plan(draft.view(), next, args)).unwrap();
    draft.finish_staging();
    let mut run = entry(&doc);
    run.draft = Some(draft);
    run.accepted_some = false;
    run.reverse.clear();
    (doc, run, [a, b, c])
}

#[test]
fn a_wrapper_cannot_pick_half_a_correction_through_its_local_coordinates() {
    let (mut doc, run, [a, b, c]) = stack_proposal("autoLayout.add");
    let expected = run.draft.as_ref().unwrap().view();
    let wrapper = Pick { id: expected.get(a).unwrap().parent.unwrap(), paths: None };
    let links = run.review_conflicts(&doc).order_links;
    assert_eq!(links.len(), 7);
    assert_eq!(links.iter().map(|&(i, _)| i).collect::<std::collections::BTreeSet<_>>().len(), links.len());
    for id in [b, c] {
        let mut picks = pick(id, "transform");
        picks.push(wrapper.clone());
        let (part, _) = run.split_inputs(&picks);
        assert_eq!(run.check_split(&doc, &part).unwrap_err().code, "conflict");
    }
    let (base, evidence) = run.evidence();
    let (wrapper_only, _) = run.split_inputs(&[wrapper]);
    run.check_split(&doc, &wrapper_only).unwrap();
    let mut picks = pick(b, "transform");
    picks.extend(pick(c, "transform"));
    let (stack, rest) = run.split_inputs(&picks);
    run.check_split(&doc, &stack).unwrap();
    let before = doc.clone();
    let (part, _) = Draft::restage(&doc, stack, base, evidence, None);
    part.accept(&mut doc, Actor::System, "spacing").unwrap();
    let (remaining, _) = Draft::restage(&doc, rest, base, evidence, Some(&before));
    remaining.accept(&mut doc, Actor::System, "wrapper").unwrap();
    assert_eq!(doc.document(), expected.document());
}

#[test]
fn checked_stack_moves_remain_one_decision_after_interrupted_review() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let (mut doc, mut run, [a, b, c]) = stack_proposal("node.setProperties");
    let frame = doc.get(a).unwrap().parent.unwrap();
    let expected = run.draft.as_ref().unwrap().view().document().clone();
    save(dir, &mut run);
    let mut restored = restore(dir, &doc).0.pop().unwrap();
    let report = restored.review_conflicts(&doc);
    assert!(report.blocked.is_empty() && report.stale.is_empty());
    assert_eq!(report.order_links, [(1, 0)]);
    for id in [b, c] {
        let (one, _) = restored.split_inputs(&pick(id, "transform"));
        assert_eq!(restored.check_split(&doc, &one).unwrap_err().code, "conflict");
    }
    // Let the rename commit, interrupt the decision and recover the two
    // checked commands from the journal. Both wrote c's transform.
    let picks = pick(b, "name");
    let marker = journal::prepare(dir, &mut restored, None, Some(picks.clone()), true).unwrap();
    let (ops, _) = restored.split_inputs(&picks);
    restored.check_split(&doc, &ops).unwrap();
    let (base, evidence) = restored.evidence();
    let (part, dropped) = Draft::restage(&doc, ops, base, evidence, None);
    assert_eq!(dropped, 0);
    let actor = Actor::Agent { run_id: restored.info.run_id.clone() };
    let applied = part.accept(&mut doc, actor, "rename").unwrap();
    let data = encode_review(dir, &applied.tx, &marker);
    recover_review(dir, &dir.join("runs.jsonl"), &doc, applied, &data).unwrap();
    let remaining = restore(dir, &doc).0.pop().unwrap();
    assert_eq!(remaining.review_conflicts(&doc).order_links, [(1, 0)]);
    assert_eq!(remaining.inputs().len(), 3);
    let mut scale = doc.get(frame).unwrap().transform;
    scale.d = 2.;
    let mut first = doc.get(a).unwrap().transform;
    first.f += 6.;
    for edit in [
        Op::set(a, "transform", first),
        Op::set(frame, "transform", scale),
        Op::set(frame, "locked", true),
        Op::set(b, "locked", true),
    ] {
        let mut changed = doc.clone();
        changed.apply(Transaction::new(vec![edit], Actor::System, "manual")).unwrap();
        let before = changed.document().clone();
        let report = remaining.review_conflicts(&changed);
        assert_eq!(report.stale[&c], ["transform"]);
        let pending = remaining.review_draft(&changed).unwrap();
        assert_eq!(pending.accept(&mut changed, Actor::System, "spacing").unwrap_err().code, "conflict");
        assert_eq!(changed.document(), &before);
    }
    // Locking the unmoved reference cannot prevent moving its siblings.
    let mut locked = doc.clone();
    locked.apply(Transaction::new(vec![Op::set(a, "locked", true)], Actor::System, "lock reference")).unwrap();
    remaining.review_draft(&locked).unwrap().accept(&mut locked, Actor::System, "spacing").unwrap();
    assert!(locked.get(a).unwrap().locked);
    assert_eq!(locked.get(c).unwrap().transform.f, 64.);
    remaining.review_draft(&doc).unwrap().accept(&mut doc, Actor::System, "spacing").unwrap();
    assert_eq!(doc.document(), &expected);
}

#[tokio::test]
async fn selected_text_preview_remeasures_without_changing_inputs_picks_or_undo() {
    let dir = tempfile::tempdir().unwrap();
    let app = crate::AppState::open(dir.path()).await.unwrap();
    let project = app.ws.create_project("Review", "").await.unwrap();
    let file = app.ws.create_file(&project.id, Some("Type")).await.unwrap();
    let doc = app.hub.open(&file.id).await.unwrap();
    let joined = app.hub.join(&doc).await;
    let id = NodeId::new(9, 1);
    let (run_id, file, original, stored, measured) = {
        let mut st = doc.state.lock().await;
        let page = st.doc.pages()[0];
        let mut text = Node::new(id, NodeKind::Text, Some(page), FractionalIndex::first(), "Title");
        text.text = Some(vangogh_schema::TextData { characters: "Illiwi 0123".into(), ..Default::default() });
        let mut run = proposed(&st.doc, vec![Op::create(text), Op::set(page, "name", "Other edit")]);
        run.project_id = project.id;
        let measured = run.draft.as_ref().unwrap().view().get(id).unwrap().size;
        save(&st.drafts_dir, &mut run);
        // Simulate a saved layout from a machine with different metrics.
        let mut stored = run.preview().unwrap().0.to_vec();
        stored.push(Op::set(id, "size", vangogh_schema::Size::new(999.0, 60.0)));
        run.pending.as_mut().unwrap().data.as_mut().unwrap().preview = stored.clone();
        save(&st.drafts_dir, &mut run);
        run.release_proposal();
        let run_id = run.info.run_id.clone();
        st.runs.insert(run_id.clone(), run);
        (run_id.clone(), path(&st.drafts_dir, &run_id), st.doc.document().clone(), stored, measured)
    };
    let bytes = std::fs::read(&file).unwrap();
    let preview = doc.selected_preview(&run_id).await.unwrap().unwrap();
    assert_eq!(preview.layout.unwrap(), [Op::set(id, "size", measured)]);
    assert_eq!(preview.ops, stored);
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
    assert!(doc.state.lock().await.runs[&run_id].loaded().is_none());
    let pick = Pick { id, paths: None };
    app.ai.accept_some(&doc, joined.session, &run_id, Some(vec![pick]), Reviewer::Person).await.unwrap();
    {
        let st = doc.state.lock().await;
        assert_eq!(st.doc.get(id).unwrap().size, measured);
        assert_eq!(st.runs[&run_id].info.status, RunStatus::AwaitingReview);
    }
    app.hub.undo_redo_with(&doc, joined.session, false, None).await.unwrap();
    assert_eq!(doc.state.lock().await.doc.document(), &original);
}

#[test]
fn recovery_never_clobbers_an_older_copy_or_loses_the_only_active_copy() {
    let dir = tempfile::tempdir().unwrap();
    let doc = Doc::new_with_page("Checkout");
    let mut run = entry(&doc);
    save(dir.path(), &mut run);
    let file = path(dir.path(), &run.info.run_id);
    let recovery = dir.path().join("recovery");
    let mut saved: SavedDraft = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();

    saved.version = DRAFT_FILE_VERSION + 1;
    let future = serde_json::to_vec(&saved).unwrap();
    std::fs::write(&file, &future).unwrap();
    let (ok, lost) = restore(dir.path(), &doc);
    assert!(ok.is_empty() && lost.is_empty());
    assert_eq!(std::fs::read(&file).unwrap(), future);

    saved.version = DRAFT_FILE_VERSION;
    saved.preview = Some(vec![Op::Delete { id: doc.pages()[0] }]);
    let original = serde_json::to_vec(&saved).unwrap();
    std::fs::write(&file, &original).unwrap();
    std::fs::write(&recovery, "unavailable").unwrap();
    let (ok, lost) = restore(dir.path(), &doc);
    assert!(ok.is_empty() && lost.is_empty(), "no terminal receipt while recovery is unavailable");
    assert_eq!(std::fs::read(&file).unwrap(), original);
    std::fs::remove_file(&recovery).unwrap();
    std::fs::create_dir(&recovery).unwrap();
    let prior = path(&recovery, &run.info.run_id);
    std::fs::write(&prior, "older revision").unwrap();
    let (ok, lost) = restore(dir.path(), &doc);
    assert!(ok.is_empty());
    assert_eq!(lost.len(), 1);
    assert!(lost[0].info.error.as_ref().unwrap().contains("recovery/"));
    assert!(!file.exists());
    assert_eq!(std::fs::read(&prior).unwrap(), b"older revision");
    let copy = format!("{}-{}.json", run.info.run_id, sha256_hex(&original));
    assert_eq!(std::fs::read(recovery.join(copy)).unwrap(), original);
}

#[test]
fn a_replacement_reclaims_only_the_checked_subtree_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let mut doc = Doc::new_with_page("Checkout");
    let frame = NodeId::new(7, 1);
    let child = NodeId::new(7, 2);
    let mut parent = Node::new(frame, NodeKind::Frame, Some(doc.pages()[0]), FractionalIndex::first(), "Original");
    let mut item = Node::new(child, NodeKind::Rectangle, Some(frame), FractionalIndex::first(), "Original label");
    let seed = vec![Op::create(parent.clone()), Op::create(item.clone())];
    doc.apply(Transaction::new(seed, Actor::System, "seed")).unwrap();
    parent.name = "Replaced".into();
    item.name = "Replacement label".into();
    let mut run = proposed(&doc, vec![Op::Delete { id: frame }, Op::create(parent), Op::create(item)]);
    assert!(run.review_conflicts(&doc).blocked.is_empty());
    save(dir.path(), &mut run);
    let (mut recovered, lost) = restore(dir.path(), &doc);
    assert!(lost.is_empty());
    let pending = recovered.pop().unwrap();
    assert!(pending.review_conflicts(&doc).blocked.is_empty());
    let draft = pending.review_draft(&doc).unwrap();
    let before = doc.document().clone();
    let applied = draft.accept(&mut doc, Actor::System, "replace").unwrap();
    assert_eq!(doc.get(child).unwrap().name, "Replacement label");
    doc.apply(Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
    assert_eq!(doc.document(), &before);

    doc.apply(Transaction::new(vec![Op::set(child, "name", "Manual")], Actor::System, "manual")).unwrap();
    let report = pending.review_conflicts(&doc);
    assert!(report.blocked.contains_key(&frame) && report.blocked.contains_key(&child));
    assert_eq!(draft.accept(&mut doc, Actor::System, "stale").unwrap_err().code, "conflict");
    assert_eq!(doc.get(child).unwrap().name, "Manual");
}

#[test]
fn a_new_collision_after_indexing_remains_reviewable() {
    let dir = tempfile::tempdir().unwrap();
    let doc = Doc::new_with_page("Checkout");
    let mut run = entry(&doc);
    save(dir.path(), &mut run);
    let changed = run.review_draft(&doc).unwrap();
    run.release_proposal();
    let current = run.read_inactive(dir.path(), changed.view()).unwrap().unwrap();
    assert!(current.review_conflicts(changed.view()).blocked.contains_key(&NodeId::new(9, 1)));
    assert!(current.review_draft(changed.view()).is_err());
    assert!(!current.inputs().is_empty());
}

#[test]
fn missing_layers_and_independent_inputs_survive_restart_and_interrupted_partial_review() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut doc = Doc::new_with_page("Checkout");
    let page = doc.pages()[0];
    let id = NodeId::new(4, 1);
    let node = Node::new(id, NodeKind::Rectangle, Some(page), FractionalIndex::first(), "Total");
    doc.apply(Transaction::new(vec![Op::create(node)], Actor::System, "seed")).unwrap();
    let rename = Op::set(page, "name", "Payment");
    let missing = Op::set(id, "name", "Pay now");
    let mut run = proposed(&doc, vec![rename.clone(), missing.clone()]);
    save(dir, &mut run);
    doc.apply(Transaction::new(vec![Op::Delete { id }], Actor::System, "manual")).unwrap();
    REPLAYS.set(0);
    let (mut restored, lost) = restore(dir, &doc);
    assert!(lost.is_empty());
    let mut run = restored.pop().unwrap();
    let problems = run.review_conflicts(&doc);
    assert!(problems.recovered && problems.pending);
    assert_eq!(problems.blocked.keys().copied().collect::<Vec<_>>(), vec![id]);
    assert_eq!(REPLAYS.get(), 0);
    let marker = journal::prepare(dir, &mut run, None, Some(pick(page, "name")), true).unwrap();
    let actor = Actor::Agent { run_id: run.info.run_id.clone() };
    let accepted = doc.apply(Transaction::new(vec![rename], actor, "accept")).unwrap();
    let data = encode_review(dir, &accepted.tx, &marker);
    for _ in 0..2 {
        recover_review(dir, &dir.join("runs.jsonl"), &doc, accepted.clone(), &data).unwrap();
    }
    let (mut restored, lost) = restore(dir, &doc);
    assert!(lost.is_empty());
    let rest = restored.pop().unwrap();
    assert!(rest.accepted_some && rest.undo_intact(&doc));
    assert_eq!(rest.reverse, accepted.inverse);
    assert_eq!(rest.inputs(), [missing]);
    assert!(rest.review_conflicts(&doc).blocked.contains_key(&id));
    assert!(doc.get(id).is_none());
}

#[test]
fn deleting_a_manually_changed_subtree_is_blocked_while_independent_edits_stay_reviewable() {
    let mut doc = Doc::new_with_page("Checkout");
    let page = doc.pages()[0];
    let frame = NodeId::new(5, 1);
    let id = NodeId::new(5, 2);
    let parent = Node::new(frame, NodeKind::Frame, Some(page), FractionalIndex::first(), "Footer");
    let child = Node::new(id, NodeKind::Rectangle, Some(frame), FractionalIndex::first(), "CTA");
    doc.apply(Transaction::new(vec![Op::create(parent), Op::create(child)], Actor::System, "seed")).unwrap();
    let mut run = proposed(&doc, vec![Op::Delete { id: frame }, Op::set(page, "name", "Payment")]);
    let dir = tempfile::tempdir().unwrap();
    save(dir.path(), &mut run);
    assert!(run.review_conflicts(&doc).blocked.is_empty());
    doc.apply(Transaction::new(vec![Op::set(id, "name", "Manual")], Actor::System, "manual")).unwrap();
    let check = run.review_conflicts(&doc);
    assert_eq!(check.version, doc.version());
    assert_eq!(check.blocked.keys().copied().collect::<Vec<_>>(), vec![frame]);
    let draft = run.review_draft(&doc).unwrap();
    assert_eq!(draft.accept(&mut doc, Actor::System, "accept").unwrap_err().code, "conflict");
    draft.check_inputs(&doc, &draft.input_ops()[1..]).unwrap();
}

#[tokio::test]
async fn failed_rejects_never_publish_or_acknowledge_unsaved_decisions() {
    let dir = tempfile::tempdir().unwrap();
    let app = crate::AppState::open(dir.path()).await.unwrap();
    let project = app.ws.create_project("Review", "").await.unwrap();
    let file = app.ws.create_file(&project.id, Some("Draft")).await.unwrap();
    let doc = app.hub.open(&file.id).await.unwrap();
    let mut joined = app.hub.join(&doc).await;
    let (drafts, log, page, run_id) = {
        let mut st = doc.state.lock().await;
        let page = st.doc.pages()[0];
        let mut run = proposed(&st.doc, vec![Op::set(page, "name", "Payment"), Op::set(page, "opacity", 0.5)]);
        run.project_id = project.id;
        save(&st.drafts_dir, &mut run);
        let id = run.info.run_id.clone();
        st.runs.insert(id.clone(), run);
        (st.drafts_dir.clone(), st.runs_log.clone(), page, id)
    };
    let file = path(&drafts, &run_id);
    let bytes = std::fs::read(&file).unwrap();
    let mut external = bytes.clone();
    external.push(b' ');
    std::fs::write(&file, &external).unwrap();
    let reject = |only| app.ai.decide(&doc, joined.session, &run_id, DecisionKind::Reject, only);
    assert_eq!(reject(Some(pick(page, "name"))).await.err().unwrap().code, "conflict");
    assert_eq!(reject(None).await.err().unwrap().code, "conflict");
    assert_eq!(app.ai.cancel(&doc, &run_id).await.err().unwrap().code, "conflict");
    assert_eq!(
        app.ai.accept_some(&doc, joined.session, &run_id, None, Reviewer::Person).await.err().unwrap().code,
        "conflict"
    );
    {
        let mut st = doc.state.lock().await;
        let current = st.doc.clone();
        let run = st.runs.get_mut(&run_id).unwrap();
        // A late verification result cannot overwrite the competing draft.
        save(&drafts, run);
        assert_eq!(std::fs::read(&file).unwrap(), external);
        run.info.error = None;
        run.draft = Some(run.review_draft(&current).unwrap());
        run.pending = None;
    }
    std::fs::write(&file, &bytes).unwrap();
    let original = file.with_extension("quarantined");
    std::fs::rename(&file, &original).unwrap();
    std::fs::create_dir(&file).unwrap();
    assert_eq!(reject(Some(pick(page, "name"))).await.err().unwrap().code, "storage_error");
    std::fs::remove_dir(&file).unwrap();
    std::fs::rename(&original, &file).unwrap();
    std::fs::create_dir_all(&log).unwrap();
    std::fs::write(log.with_extension("pending"), "unavailable").unwrap();
    assert_eq!(reject(None).await.err().unwrap().code, "storage_error");
    assert_eq!(app.ai.cancel(&doc, &run_id).await.err().unwrap().code, "storage_error");
    {
        let st = doc.state.lock().await;
        let run = &st.runs[&run_id];
        assert_eq!(run.inputs().len(), 2);
        assert!(run.decisions.is_empty() && st.unsaved_receipts.is_empty());
        assert_eq!(run.info.status, RunStatus::AwaitingReview);
        assert!(joined.events.try_recv().is_err());
    }
    std::fs::remove_dir(&log).unwrap();
    std::fs::remove_file(log.with_extension("pending")).unwrap();
    reject(Some(pick(page, "name"))).await.unwrap();
    app.ai.accept_some(&doc, joined.session, &run_id, None, Reviewer::Person).await.unwrap();
    assert_eq!(doc.state.lock().await.runs[&run_id].info.status, RunStatus::Applied);
}

#[test]
fn a_mask_role_survives_review_journals_from_before_and_after_linking_it() {
    for legacy in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let mut doc = Doc::new_with_page("Collage");
        let page = doc.pages()[0];
        let (child, group) = (NodeId::new(6, 1), NodeId::new(6, 2));
        let node = |id, kind| Node::new(id, kind, Some(page), FractionalIndex::first(), "Layer");
        doc.apply(Transaction::new(vec![Op::create(node(child, NodeKind::Rectangle))], Actor::System, "seed")).unwrap();
        let mut inputs = vec![
            Op::create(node(group, NodeKind::Group)),
            Op::Move { id: child, parent: group, index: FractionalIndex::first() },
            Op::set(child, "mask", "alpha"),
            Op::set(child, "name", "Window"),
        ];
        let mut run = proposed(&doc, inputs.clone());
        let picks = vec![Pick { id: group, paths: None }];
        let marker = journal::prepare(dir, &mut run, None, Some(picks), true).unwrap();
        let pending = inputs.split_off(if legacy { 2 } else { 3 });
        let actor = Actor::Agent { run_id: run.info.run_id.clone() };
        let applied = doc.apply(Transaction::new(inputs, actor, "decide")).unwrap();
        let data = encode_review(dir, &applied.tx, &marker);
        recover_review(dir, &dir.join("runs.jsonl"), &doc, applied, &data).unwrap();
        let remaining = restore(dir, &doc).0.pop().unwrap();
        assert_eq!(remaining.inputs(), pending);
        remaining.review_draft(&doc).unwrap().accept(&mut doc, Actor::System, "rest").unwrap();
        assert_eq!(doc.get(child).unwrap().mask, Some(vangogh_schema::MaskType::Alpha));
    }
}

#[test]
fn interrupted_position_decisions_preserve_the_uncommitted_inputs_across_upgrades() {
    use vangogh_schema::Affine;
    // A previous client could pick the new frame without moving its
    // children, or pick a rename that moved a layer without positioning it.
    for (wrap, legacy) in [(true, false), (false, false), (true, true), (false, true)] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let mut doc = Doc::new_with_page("Checkout");
        let page = doc.pages()[0];
        let (child, frame) = (NodeId::new(8, 1), NodeId::new(8, 2));
        let mut node = Node::new(child, NodeKind::Rectangle, Some(page), FractionalIndex::first(), "Total");
        node.transform = Affine::translate(30., 40.);
        let mut parent = Node::new(frame, NodeKind::Frame, Some(page), FractionalIndex::first(), "Frame");
        parent.transform = node.transform;
        let create = Op::create(parent);
        let mut seed = vec![Op::create(node)];
        let mut proposal = vec![];
        if wrap {
            proposal.push(create.clone());
        } else {
            seed.push(create.clone());
        }
        doc.apply(Transaction::new(seed, Actor::System, "seed")).unwrap();
        let movement = Op::Move { id: child, parent: frame, index: FractionalIndex::first() };
        let local = Op::set(child, "transform", Affine::IDENTITY);
        let rename = Op::set(child, "name", "Grand total");
        proposal.extend([movement.clone(), local.clone(), rename.clone()]);
        let mut run = proposed(&doc, proposal);
        let picks = if wrap { vec![Pick { id: frame, paths: None }] } else { pick(child, "name") };
        let (accepted, pending) = match (wrap, legacy) {
            (true, false) => (vec![create, movement, local], vec![rename]),
            (true, true) => (vec![create], vec![movement, local, rename]),
            (false, false) => (vec![rename], vec![movement, local]),
            (false, true) => (vec![movement, rename], vec![local]),
        };
        if wrap && !legacy {
            // Repeating the wrapper's exact local transform in an earlier
            // approved command cannot consume the pending wrapper's write.
            let local = accepted[2].clone();
            let mut inputs = vec![local.clone()];
            inputs.extend_from_slice(&accepted);
            let (_, rest) = Draft::split_decision(&inputs, &[1, 3], &inputs, &pick(child, "transform"), Some(&[local]));
            assert_eq!(rest.concat(), accepted);
        }
        let marker = journal::prepare(dir, &mut run, None, Some(picks), true).unwrap();
        let actor = Actor::Agent { run_id: run.info.run_id.clone() };
        let applied = doc.apply(Transaction::new(accepted, actor, "decide")).unwrap();
        let data = encode_review(dir, &applied.tx, &marker);
        recover_review(dir, &dir.join("runs.jsonl"), &doc, applied, &data).unwrap();
        let remaining = restore(dir, &doc).0.pop().unwrap();
        assert_eq!(remaining.inputs(), pending, "wrapper {wrap}, legacy {legacy}");
        remaining.review_draft(&doc).unwrap().accept(&mut doc, Actor::System, "rest").unwrap();
        assert_eq!(doc.get(child).unwrap().name, "Grand total");
        assert_eq!(doc.world_transform(child), Affine::translate(30., 40.));
    }
}

#[test]
fn a_wrapper_keeps_its_order_and_local_coordinates_across_restart_and_interrupted_review() {
    use vangogh_schema::Affine;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut doc = Doc::new_with_page("Checkout");
    let page = doc.pages()[0];
    let (row, stack) = (NodeId::new(4, 1), NodeId::new(4, 2));
    let mut child = Node::new(row, NodeKind::Rectangle, Some(page), FractionalIndex::first(), "Total");
    child.transform = Affine::translate(30., 40.);
    let mut wrapper = Node::new(stack, NodeKind::Frame, Some(page), FractionalIndex::first(), "Stack");
    wrapper.auto_layout = Some(Default::default());
    wrapper.transform = child.transform;
    doc.apply(Transaction::new(vec![Op::create(child)], Actor::System, "seed")).unwrap();
    let rename = Op::set(row, "name", "Grand total");
    let layout = vec![
        Op::create(wrapper),
        Op::Move { id: row, parent: stack, index: FractionalIndex::first() },
        Op::set(row, "transform", Affine::IDENTITY),
    ];
    let mut run = proposed(&doc, [layout.clone(), vec![rename.clone()]].concat());
    let picks = vec![Pick { id: stack, paths: None }];
    let check = |run: &RunEntry| {
        let report = run.review_conflicts(&doc);
        assert_eq!(report.order_links, [(1, 0), (2, 0)]);
        assert!(report.blocked.is_empty() && report.stale.is_empty());
        let (picked, rest) = run.split_inputs(&picks);
        assert_eq!(picked.concat(), layout);
        assert_eq!(rest.concat(), std::slice::from_ref(&rename));
        assert_eq!(run.split_inputs(&pick(row, "name")).0, rest);
    };
    check(&run);
    save(dir, &mut run);
    let mut run = restore(dir, &doc).0.pop().unwrap();
    check(&run);

    let mut live = doc.clone();
    live.apply(Transaction::new(vec![Op::set(row, "name", "Tax")], Actor::System, "rename")).unwrap();
    assert!(!run.review_conflicts(&live).blocked.contains_key(&stack));
    live.apply(Transaction::new(vec![Op::set(row, "transform", Affine::IDENTITY)], Actor::System, "move")).unwrap();
    assert!(run.review_conflicts(&live).blocked.contains_key(&stack));

    let marker = journal::prepare(dir, &mut run, None, Some(picks), true).unwrap();
    let actor = Actor::Agent { run_id: run.info.run_id.clone() };
    let applied = doc.apply(Transaction::new(layout, actor, "wrap")).unwrap();
    let data = encode_review(dir, &applied.tx, &marker);
    recover_review(dir, &dir.join("runs.jsonl"), &doc, applied, &data).unwrap();
    let remaining = restore(dir, &doc).0.pop().unwrap();
    assert_eq!(remaining.inputs(), [rename]);
    assert!(remaining.review_conflicts(&doc).order_links.is_empty());
}

#[test]
fn a_reversed_stack_order_conflict_does_not_block_a_separate_parent_rename() {
    let mut doc = Doc::new_with_page("Checkout");
    let page = doc.pages()[0];
    let frame = NodeId::new(8, 1);
    let row = NodeId::new(8, 2);
    let mut node = Node::new(frame, NodeKind::Frame, Some(page), FractionalIndex::first(), "Panel");
    node.auto_layout = Some(vangogh_schema::AutoLayout { reverse_z: true, ..Default::default() });
    let child = Node::new(row, NodeKind::Rectangle, Some(frame), FractionalIndex::first(), "Total");
    doc.apply(Transaction::new(vec![Op::create(node), Op::create(child)], Actor::System, "seed")).unwrap();
    let rename = Op::set(frame, "name", "Totals");
    let mut run = proposed(&doc, vec![Op::set(frame, "autoLayout", serde_json::Value::Null)]);
    run.draft.as_mut().unwrap().apply(Transaction::new(vec![rename.clone()], Actor::System, "rename")).unwrap();
    let extra = Node::new(NodeId::new(8, 3), NodeKind::Rectangle, Some(frame), doc.index_for_append(frame), "Tax");
    doc.apply(Transaction::new(vec![Op::create(extra)], Actor::System, "add")).unwrap();
    let report = run.review_conflicts(&doc);
    assert_eq!(report.stale[&frame], ["autoLayout"]);
    assert!(!report.blocked.contains_key(&frame));
    assert_eq!(run.split_inputs(&pick(frame, "name")).0.concat(), [rename]);
}

#[test]
fn a_new_main_is_required_even_after_restart_or_rejecting_the_definition() {
    let dir = tempfile::tempdir().unwrap();
    let doc = Doc::new_with_page("Checkout");
    let page = doc.pages()[0];
    let (main, copy) = (NodeId::new(6, 1), NodeId::new(6, 2));
    let definition = Node::new(main, NodeKind::Component, Some(page), FractionalIndex::first(), "Tag");
    let mut instance = Node::new(copy, NodeKind::Instance, Some(page), FractionalIndex::first(), "Status");
    instance.instance = Some(Box::new(serde_json::from_value(serde_json::json!({"componentId":main})).unwrap()));
    let mut run = proposed(&doc, vec![Op::create(definition), Op::create(instance)]);
    assert_eq!(run.review_conflicts(&doc).required_components, [(1, main)]);
    save(dir.path(), &mut run);
    // The original operations also identify the producer in an older proposal.
    let file = path(dir.path(), &run.info.run_id);
    let mut saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    saved["dependencies"].as_object_mut().unwrap().remove("components").unwrap();
    std::fs::write(&file, serde_json::to_vec(&saved).unwrap()).unwrap();
    let mut restored = restore(dir.path(), &doc).0.pop().unwrap();
    let report = restored.review_conflicts(&doc);
    assert_eq!(report.required_components, [(1, main)]);
    assert!(report.blocked.is_empty());
    let (_, rest) = restored.split_inputs(&[Pick { id: main, paths: None }]);
    let (base, evidence) = restored.evidence();
    let (pending, _) = Draft::restage(&doc, rest, base, evidence, None);
    restored.draft = Some(pending);
    let report = restored.review_conflicts(&doc);
    assert!(report.required_components.is_empty());
    assert!(report.blocked[&copy].contains("component"));
    save(dir.path(), &mut restored);
    let cold = restore(dir.path(), &doc).0.pop().unwrap();
    assert!(cold.review_conflicts(&doc).blocked.contains_key(&copy));
    let mut live = doc.clone();
    let error = cold.review_draft(&doc).unwrap().accept(&mut live, Actor::System, "instance alone").unwrap_err();
    assert_eq!(error.code, "conflict");
    assert_eq!(doc.document(), live.document());
}

#[test]
fn an_instance_edit_keeps_only_its_own_overrides_through_interrupted_review() {
    use serde_json::json;
    use vangogh_commands::{CommandCtx, Registry};
    use vangogh_doc::IdGen;

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut doc = Doc::new_with_page("Checkout");
    let mut ids = IdGen::for_session(6, &doc);
    let registry = Registry::standard();
    let (main, copy) = (ids.next_id(), ids.next_id());
    let page = doc.pages()[0];
    let definition = Node::new(main, NodeKind::Component, Some(page), FractionalIndex::first(), "Tag");
    let mut instance = Node::new(copy, NodeKind::Instance, Some(page), FractionalIndex::first(), "Status");
    instance.instance = Some(Box::new(serde_json::from_value(json!({"componentId":main})).unwrap()));
    doc.apply(Transaction::new(vec![Op::create(definition), Op::create(instance)], Actor::System, "seed")).unwrap();

    let mut draft = Draft::tracked(&doc);
    let mut ctx = CommandCtx::new(draft.view(), &mut ids, Actor::System);
    let cmd = registry
        .plan(&mut ctx, "node.setProperties", json!({"ids":[copy],"properties":{"name":"Badge","opacity":0.5}}))
        .unwrap();
    draft.apply(cmd.tx).unwrap();
    draft.finish_staging();
    let expected = draft.view().document().clone();
    let mut run = entry(&doc);
    run.draft = Some(draft);
    run.accepted_some = false;
    run.reverse.clear();
    save(dir, &mut run);
    let mut restored = restore(dir, &doc).0.pop().unwrap();
    assert_eq!(restored.inputs().len(), 2);
    assert_eq!(restored.review_conflicts(&doc).input_indices, Some(vec![0, 1]));
    assert_eq!(restored.review_draft(&doc).unwrap().view().document(), &expected);

    let picks = pick(copy, "opacity");
    let marker = journal::prepare(dir, &mut restored, None, Some(picks.clone()), true).unwrap();
    let (ops, _) = restored.split_inputs(&picks);
    let (base, evidence) = restored.evidence();
    let (part, dropped) = Draft::restage(&doc, ops, base, evidence, None);
    assert_eq!(dropped, 0);
    let actor = Actor::Agent { run_id: restored.info.run_id.clone() };
    let applied = part.accept(&mut doc, actor, "opacity").unwrap();
    assert_eq!(doc.get(copy).unwrap().instance.as_ref().unwrap().overrides[""], ["opacity"]);
    let data = encode_review(dir, &applied.tx, &marker);
    recover_review(dir, &dir.join("runs.jsonl"), &doc, applied, &data).unwrap();
    let remaining = restore(dir, &doc).0.pop().unwrap();
    assert_eq!(remaining.inputs(), [Op::set(copy, "name", "Badge")]);
    assert!(remaining.review_conflicts(&doc).stale.is_empty());
    remaining.review_draft(&doc).unwrap().accept(&mut doc, Actor::System, "name").unwrap();
    assert_eq!(doc.document(), &expected);
}

#[test]
fn explicit_instance_ownership_is_one_decision_after_restart() {
    use serde_json::json;
    use vangogh_commands::{CommandCtx, Registry};
    use vangogh_doc::IdGen;

    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let mut doc = Doc::new_with_page("Checkout");
    let mut ids = IdGen::for_session(6, &doc);
    let registry = Registry::standard();
    let (main, label, copy) = (ids.next_id(), ids.next_id(), ids.next_id());
    let page = doc.pages()[0];
    let definition = Node::new(main, NodeKind::Component, Some(page), FractionalIndex::first(), "Tag");
    let mut title = Node::new(label, NodeKind::Text, Some(main), FractionalIndex::first(), "Title");
    title.text = Some(vangogh_schema::TextData { characters: "Account".into(), ..Default::default() });
    let mut instance = Node::new(copy, NodeKind::Instance, Some(page), FractionalIndex::first(), "Status");
    instance.instance = Some(Box::new(serde_json::from_value(json!({"componentId":main})).unwrap()));
    let seed = vec![Op::create(definition), Op::create(title), Op::create(instance)];
    doc.apply(Transaction::new(seed, Actor::System, "seed")).unwrap();
    let child = doc.children(copy)[0];
    let mut plan = |doc: &Doc, command, args| {
        registry.plan(&mut CommandCtx::new(doc, &mut ids, Actor::System), command, args).unwrap().tx
    };
    let tx = plan(&doc, "node.setProperties", json!({"ids":[child],"properties":{"name":"Badge","opacity":0.5}}));
    // A saved legacy batch had the concrete override list among its inputs.
    let mut ops = tx.ops;
    let other = Op::set(copy, "locked", true);
    ops.push(other.clone());
    let mut run = proposed(&doc, ops);
    save(dir, &mut run);
    let mut saved = restore(dir, &doc).0.pop().unwrap();
    assert_eq!(saved.review_conflicts(&doc).order_links.len(), 2);
    let check = |doc: &Doc, run: &RunEntry, picks: &[Pick]| run.check_split(doc, &run.split_inputs(picks).0);
    for partial in [pick(copy, "instance"), pick(child, "opacity"), pick(child, "name")] {
        assert!(check(&doc, &saved, &partial).is_err());
    }
    let mut group = pick(copy, "instance");
    group.push(Pick { id: child, paths: None });
    check(&doc, &saved, &group).unwrap();
    assert_eq!(saved.split_inputs(&group).1.concat(), [other]);
    check(&doc, &saved, &pick(copy, "locked")).unwrap();
    saved.pending.as_mut().unwrap().data.as_mut().unwrap().dependencies = Default::default();
    assert_eq!(saved.review_conflicts(&doc).order_links.len(), 2);
    assert!(check(&doc, &saved, &pick(child, "opacity")).is_err());
    doc.apply(plan(
        &doc,
        "component.addProperty",
        json!({"id":main,"name":"Label","type":"text","defaultValue":"Account"}),
    ))
    .unwrap();
    doc.apply(plan(&doc, "component.bindProperty", json!({"layer":label,"field":"characters","key":"Label"}))).unwrap();
    let tx = plan(&doc, "text.setContent", json!({"id":child,"characters":"Pay"}));
    let wired = proposed(&doc, tx.ops);
    assert_eq!(wired.review_conflicts(&doc).order_links.len(), 1);
    assert!(check(&doc, &wired, &pick(copy, "instance")).is_err());
    assert!(check(&doc, &wired, &[Pick { id: child, paths: None }]).is_err());
    check(&doc, &wired, &group).unwrap();
    doc.apply(Transaction::new(vec![Op::set(label, "opacity", 0.7)], Actor::System, "change source")).unwrap();
    assert!(wired.review_conflicts(&doc).stale[&copy].iter().any(|p| p == "instance"));
}
