use super::*;
use vangogh_schema::{Color, Paint};
fn seed() -> (Doc, NodeId, NodeId) {
    let mut live = Doc::new_with_page("Page");
    let p = live.pages()[0];
    let (frame, child) = (NodeId::new(2, 1), NodeId::new(2, 2));
    let f = Node::new(frame, NodeKind::Frame, Some(p), live.index_for_append(p), "Payment");
    let r = Node::new(child, NodeKind::Rectangle, Some(frame), FractionalIndex::first(), "Total");
    live.apply(tx(vec![Op::create(f), Op::create(r)])).unwrap();
    (live, frame, child)
}

fn tx(ops: Vec<Op>) -> Transaction {
    Transaction::new(ops, Actor::System, "change")
}

fn stage(doc: &Doc, ops: Vec<Op>) -> Draft {
    let mut d = Draft::tracked(doc);
    d.apply(tx(ops)).unwrap();
    d.finish_staging();
    d
}

fn replay(doc: &Doc, d: &Draft) -> Draft {
    let mut r = Draft::new(doc);
    r.apply(tx(d.input_ops().to_vec())).unwrap();
    let bytes = serde_json::to_vec(&(d.base_values(), d.dependencies())).unwrap();
    let (base, dependencies) = serde_json::from_slice(&bytes).unwrap();
    r.restore_evidence(&base, dependencies);
    r
}

#[test]
fn replay_keeps_newer_fill_and_allows_an_independent_edit() {
    let (mut doc, _, id) = seed();
    let paint = |hex| Op::set(id, "fills", vec![Paint::solid(Color::from_hex(hex).unwrap())]);
    let d = stage(&doc, vec![paint("#0000FF"), Op::set(id, "opacity", 0.5)]);
    doc.apply(tx(vec![paint("#00FF00")])).unwrap();
    let r = replay(&doc, &d);
    assert_eq!(r.accept(&mut doc, Actor::System, "all").unwrap_err().code, "conflict");
    r.check_inputs(&doc, &r.input_ops()[1..]).unwrap();
    doc.apply(tx(r.input_ops()[1..].to_vec())).unwrap();
    assert_eq!(doc.get(id).unwrap().fills, vec![Paint::solid(Color::from_hex("#00FF00").unwrap())]);
}

#[test]
fn a_move_or_edit_inside_a_proposed_deletion_must_be_reviewed() {
    let (mut doc, frame, id) = seed();
    let delete = stage(&doc, vec![Op::Delete { id: frame }]);
    let rename = stage(&doc, vec![Op::set(id, "name", "Summary")]);
    doc.apply(tx(vec![Op::set(id, "opacity", 0.75)])).unwrap();
    rename.check_inputs(&doc, rename.input_ops()).unwrap();
    assert!(replay(&doc, &delete).accept(&mut doc, Actor::System, "delete").is_err());
    let page = doc.pages()[0];
    doc.apply(tx(vec![Op::Move { id, parent: page, index: doc.index_for_append(page) }])).unwrap();
    assert!(replay(&doc, &rename).accept(&mut doc, Actor::System, "rename").is_err());
    assert_eq!(doc.get(id).unwrap().name, "Total");
}

#[test]
fn replay_checks_ancestor_placement_but_not_unrelated_properties() {
    let (mut doc, frame, child) = seed();
    let page = doc.pages()[0];
    let outer = NodeId::new(2, 3);
    let wrapper = Node::new(outer, NodeKind::Frame, Some(page), doc.index_for_append(page), "Checkout");
    doc.apply(tx(vec![Op::create(wrapper), Op::Move { id: frame, parent: outer, index: FractionalIndex::first() }]))
        .unwrap();
    let draft = stage(&doc, vec![Op::set(child, "name", "Amount due"), Op::set(page, "name", "Summary")]);
    doc.apply(tx(vec![Op::set(outer, "name", "Renamed")])).unwrap();
    let replayed = replay(&doc, &draft);
    replayed.check_inputs(&doc, replayed.input_ops()).unwrap();
    doc.apply(tx(vec![Op::Move { id: outer, parent: page, index: doc.index_for_append(page) }])).unwrap();
    let replayed = replay(&doc, &draft);
    assert_eq!(replayed.accept(&mut doc, Actor::System, "all").unwrap_err().code, "conflict");
    replayed.check_inputs(&doc, &replayed.input_ops()[1..]).unwrap();
}

#[test]
fn accepted_ancestor_move_does_not_invalidate_remaining_properties() {
    let (mut doc, frame, child) = seed();
    let page = doc.pages()[0];
    let wrapper = NodeId::new(3, 1);
    let checkout = Node::new(wrapper, NodeKind::Frame, Some(page), doc.index_for_append(page), "Cart");
    doc.apply(tx(vec![Op::create(checkout)])).unwrap();
    let moved = Op::Move { id: frame, parent: wrapper, index: FractionalIndex::first() };
    let rename = Op::set(child, "name", "Amount due");
    let draft = stage(&doc, vec![moved.clone(), rename.clone()]);
    let previous = doc.clone();
    doc.apply(tx(vec![moved])).unwrap();
    let (rest, failed) =
        Draft::restage(&doc, vec![vec![rename]], draft.base_values(), draft.dependencies(), Some(&previous));
    assert_eq!(failed, 0);
    rest.check_inputs(&doc, rest.input_ops()).unwrap();
    doc.apply(tx(vec![Op::Move { id: frame, parent: page, index: doc.index_for_append(page) }])).unwrap();
    assert_eq!(rest.check_inputs(&doc, rest.input_ops()).unwrap_err().code, "conflict");
}

#[test]
fn partial_accept_cannot_reset_a_prior_manual_change_inside_a_proposed_deletion() {
    let (mut doc, frame, child) = seed();
    let page = doc.pages()[0];
    let rename = Op::set(page, "name", "Payment");
    let delete = Op::Delete { id: frame };
    let draft = stage(&doc, vec![rename.clone(), delete.clone()]);
    doc.apply(tx(vec![Op::set(child, "name", "Manual")])).unwrap();
    let previous = doc.clone();
    doc.apply(tx(vec![rename])).unwrap();
    let mut dependencies = draft.dependencies().clone();
    dependencies.after_commit(&previous, &doc);
    assert!(dependencies.conflict(&doc, &doc, &delete).is_some());
}

#[test]
fn replay_checks_library_revision_on_a_main_and_its_descendants() {
    use vangogh_schema::ROOT_ID;
    let mut doc = Doc::new_with_page("Page");
    let defs = NodeId::new(2, 1);
    let main = NodeId::new(2, 2);
    let icon = NodeId::new(2, 3);
    let root = Node::new(defs, NodeKind::Definitions, Some(ROOT_ID), doc.index_for_append(ROOT_ID), "Definitions");
    let mut component = Node::new(main, NodeKind::Component, Some(defs), FractionalIndex::first(), "Button");
    let revision =
        |version: &str| LibraryRef { file_key: "brand".into(), key: "button".into(), version: version.into() };
    component.library = Some(Box::new(revision("1")));
    let child = Node::new(icon, NodeKind::Rectangle, Some(main), FractionalIndex::first(), "Icon");
    doc.apply(tx(vec![Op::create(root), Op::create(component), Op::create(child)])).unwrap();
    let draft = stage(&doc, vec![Op::set(main, "name", "Action"), Op::set(icon, "opacity", 0.5)]);
    let unchanged = replay(&doc, &draft);
    unchanged.check_inputs(&doc, unchanged.input_ops()).unwrap();
    doc.apply(tx(vec![Op::set(main, "library", revision("2"))])).unwrap();
    let restored = replay(&doc, &draft);
    for op in restored.input_ops() {
        assert_eq!(restored.check_inputs(&doc, [op]).unwrap_err().code, "conflict");
    }
    assert_eq!(restored.accept(&mut doc, Actor::System, "all").unwrap_err().code, "conflict");
    assert_eq!(doc.get(main).unwrap().library.as_deref(), Some(&revision("2")));
}

#[test]
fn partial_review_keeps_only_unresolved_evidence_without_replacing_a_stale_base() {
    let (mut doc, frame, _) = seed();
    let page = doc.pages()[0];
    let rename = Op::set(page, "name", "AI");
    let draft = stage(&doc, vec![Op::Delete { id: frame }, rename.clone()]);
    let before = serde_json::to_vec(draft.dependencies()).unwrap();
    doc.apply(tx(vec![Op::set(page, "name", "Manual")])).unwrap();
    let (rest, failed) = Draft::restage(&doc, vec![vec![rename]], draft.base_values(), draft.dependencies(), None);
    assert_eq!(failed, 0);
    assert!(rest.dependencies.deletions.is_empty());
    assert!(!rest.dependencies.positions.contains_key(&frame));
    assert!(serde_json::to_vec(rest.dependencies()).unwrap().len() < before.len());
    assert_eq!(rest.check_inputs(&doc, rest.input_ops()).unwrap_err().code, "conflict");
    assert_eq!(serde_json::to_vec(draft.dependencies()).unwrap(), before);
}

#[test]
fn accepting_a_child_deletion_leaves_the_parent_reviewable() {
    let (mut doc, frame, child) = seed();
    let child_delete = Op::Delete { id: child };
    let parent_delete = Op::Delete { id: frame };
    let draft = stage(&doc, vec![child_delete.clone(), parent_delete.clone()]);
    let before = doc.clone();
    doc.apply(tx(vec![child_delete])).unwrap();
    let (rest, failed) =
        Draft::restage(&doc, vec![vec![parent_delete]], draft.base_values(), draft.dependencies(), Some(&before));
    assert_eq!(failed, 0);
    rest.check_inputs(&doc, rest.input_ops()).unwrap();
    doc.apply(tx(vec![Op::set(frame, "name", "Manual")])).unwrap();
    assert_eq!(rest.check_inputs(&doc, rest.input_ops()).unwrap_err().code, "conflict");
}

#[test]
fn replay_protects_new_instances_and_materialized_children_after_main_edits() {
    let mut doc = Doc::new_with_page("Page");
    let page = doc.pages()[0];
    let (main, source, copy) = (NodeId::new(4, 1), NodeId::new(4, 2), NodeId::new(4, 3));
    let component = Node::new(main, NodeKind::Component, Some(page), doc.index_for_append(page), "Badge");
    let icon = Node::new(source, NodeKind::Rectangle, Some(main), FractionalIndex::first(), "Status");
    let before = doc.clone();
    let definitions = vec![Op::create(component), Op::create(icon)];
    doc.apply(tx(definitions.clone())).unwrap();
    let mut instance = Node::new(copy, NodeKind::Instance, Some(page), doc.index_for_append(page), "Badge");
    instance.instance = Some(Box::new(serde_json::from_value(serde_json::json!({"componentId": main})).unwrap()));
    let new_copy = Op::create(instance);
    // A newly created definition can be accepted separately. The
    // remaining instance then depends on the accepted main.
    let proposed = stage(&before, [definitions, vec![new_copy.clone()]].concat());
    let mut no_main = before.clone();
    let missing = proposed.check_inputs(&no_main, [&new_copy]).unwrap_err();
    assert_eq!(missing.code, "conflict");
    assert!(missing.message.contains("component"), "{}", missing.message);
    let (orphan, _) =
        Draft::restage(&no_main, vec![vec![new_copy.clone()]], proposed.base_values(), proposed.dependencies(), None);
    let restored = replay(&no_main, &orphan);
    assert_eq!(restored.accept(&mut no_main, Actor::System, "copy alone").unwrap_err().code, "conflict");
    assert_eq!(no_main.document(), before.document());
    let mut together = before.clone();
    replay(&before, &proposed).accept(&mut together, Actor::System, "both").unwrap();
    assert_eq!(together.main_component(copy), Some(main));
    assert_eq!(together.children(copy).len(), 1);
    let (pending, failed) = Draft::restage(
        &doc,
        vec![vec![new_copy.clone()]],
        proposed.base_values(),
        proposed.dependencies(),
        Some(&before),
    );
    assert_eq!(failed, 0);
    pending.check_inputs(&doc, pending.input_ops()).unwrap();
    let draft = stage(&doc, vec![new_copy.clone(), Op::set(page, "name", "Checkout")]);
    let mut expanded = doc.clone();
    let extra = Node::new(NodeId::new(4, 4), NodeKind::Rectangle, Some(main), doc.index_for_append(main), "Extra");
    expanded.apply(tx(vec![Op::create(extra)])).unwrap();
    assert_eq!(draft.check_inputs(&expanded, draft.input_ops()).unwrap_err().code, "conflict");
    doc.apply(tx(vec![Op::set(source, "name", "Approved")])).unwrap();
    assert_eq!(pending.check_inputs(&doc, pending.input_ops()).unwrap_err().code, "conflict");
    let restored = replay(&doc, &draft);
    assert_eq!(restored.accept(&mut doc, Actor::System, "all").unwrap_err().code, "conflict");
    restored.check_inputs(&doc, &restored.input_ops()[1..]).unwrap();
    doc.apply(tx(vec![new_copy])).unwrap();
    let child = doc.children(copy)[0];
    let draft = stage(&doc, vec![Op::set(child, "opacity", 0.5)]);
    doc.apply(tx(vec![Op::set(source, "name", "Revised")])).unwrap();
    let restored = replay(&doc, &draft);
    assert_eq!(restored.accept(&mut doc, Actor::System, "override").unwrap_err().code, "conflict");
}

#[test]
fn only_the_swap_requires_its_new_main_and_existing_orphans_remain_editable() {
    let mut doc = Doc::new_with_page("Page");
    let page = doc.pages()[0];
    let (gone, copy, main) = (NodeId::new(5, 1), NodeId::new(5, 2), NodeId::new(5, 3));
    let mut orphan = Node::new(copy, NodeKind::Instance, Some(page), doc.index_for_append(page), "Legacy");
    orphan.instance = Some(Box::new(serde_json::from_value(serde_json::json!({"componentId": gone})).unwrap()));
    let legacy = stage(&doc, vec![Op::create(orphan)]);
    replay(&doc, &legacy).accept(&mut doc, Actor::System, "legacy").unwrap();
    assert_eq!(doc.main_component(copy), None);
    let definition = Node::new(main, NodeKind::Component, Some(page), doc.index_for_append(page), "Tag");
    let swap = Op::set(copy, "instance", serde_json::json!({"componentId": main}));
    let move_copy = Op::set(copy, "transform.e", 60.);
    let proposal = stage(&doc, vec![Op::create(definition), swap.clone(), move_copy.clone()]);
    proposal.check_inputs(&doc, [&move_copy]).unwrap();
    assert_eq!(proposal.check_inputs(&doc, [&swap]).unwrap_err().code, "conflict");
    let (pending, _) =
        Draft::restage(&doc, vec![vec![move_copy]], proposal.base_values(), proposal.dependencies(), None);
    pending.accept(&mut doc, Actor::System, "position").unwrap();
    assert_eq!(doc.get(copy).unwrap().transform.e, 60.);
    assert_eq!(doc.main_component(copy), None);
}

#[test]
fn replay_rejects_changed_token_values_and_allows_independent_edits() {
    use vangogh_schema::{
        CollectionData, ROOT_ID, VariableData, VariableMode, VariableScope, VariableType, VariableValue,
    };
    let (mut doc, frame, child) = seed();
    let (defs, theme, token, mode) = (NodeId::new(3, 1), NodeId::new(3, 2), NodeId::new(3, 3), NodeId::new(3, 4));
    let dark = NodeId::new(3, 5);
    let root = Node::new(defs, NodeKind::Definitions, Some(ROOT_ID), doc.index_for_append(ROOT_ID), "Definitions");
    let mut collection = Node::new(theme, NodeKind::VariableCollection, Some(defs), FractionalIndex::first(), "Theme");
    collection.variable_collection = Some(Box::new(CollectionData {
        modes: vec![
            VariableMode { mode_id: mode, name: "Light".into() },
            VariableMode { mode_id: dark, name: "Dark".into() },
        ],
        default_mode_id: mode,
        hidden_from_publishing: false,
    }));
    let value = |color| VariableData {
        resolved_type: VariableType::Color,
        values_by_mode: BTreeMap::from([(mode, VariableValue::Color(color)), (dark, VariableValue::Color(color))]),
        description: String::new(),
        scopes: vec![VariableScope::AllScopes],
        code_syntax: Default::default(),
        hidden_from_publishing: false,
    };
    let mut variable = Node::new(token, NodeKind::Variable, Some(theme), FractionalIndex::first(), "Surface");
    variable.variable = Some(Box::new(value(Color::WHITE)));
    doc.apply(tx(vec![
        Op::create(root),
        Op::create(collection),
        Op::create(variable),
        Op::set(child, "fills", vec![Paint::solid(Color::WHITE)]),
        Op::set(child, "strokes", vec![Paint::solid(Color::WHITE)]),
        Op::set(child, "boundVariables", BTreeMap::from([("fills.0.color", token)])),
    ]))
    .unwrap();
    let draft = stage(&doc, vec![Op::set(child, "opacity", 0.8), Op::set(frame, "name", "Payment details")]);
    let unchanged = replay(&doc, &draft);
    unchanged.check_inputs(&doc, unchanged.input_ops()).unwrap();
    let mut unlinked = doc.clone();
    unlinked.apply(tx(vec![Op::set(child, "boundVariables", serde_json::Value::Null)])).unwrap();
    assert_eq!(draft.check_inputs(&unlinked, draft.input_ops()).unwrap_err().code, "conflict");
    // The token, literal paint and definition IDs all remain the same.
    let mut rebound = doc.clone();
    rebound.apply(tx(vec![Op::set(child, "boundVariables", BTreeMap::from([("strokes.0.color", token)]))])).unwrap();
    assert_eq!(draft.check_inputs(&rebound, &draft.input_ops()[..1]).unwrap_err().code, "conflict");
    let mut remoded = doc.clone();
    remoded.apply(tx(vec![Op::set(frame, "explicitVariableModes", BTreeMap::from([(theme, dark)]))])).unwrap();
    assert_eq!(draft.check_inputs(&remoded, &draft.input_ops()[..1]).unwrap_err().code, "conflict");
    let mut own_commit = draft.clone();
    own_commit.dependencies.after_commit(&doc, &remoded);
    own_commit.check_inputs(&remoded, &own_commit.input_ops()[..1]).unwrap();
    doc.apply(tx(vec![Op::set(token, "variable", value(Color::BLACK))])).unwrap();
    let restored = replay(&doc, &draft);
    assert_eq!(restored.accept(&mut doc, Actor::System, "all").unwrap_err().code, "conflict");
    restored.check_inputs(&doc, &restored.input_ops()[1..]).unwrap();
    assert_eq!(doc.get(child).unwrap().opacity, 1.0);
}

#[test]
fn replacing_a_frame_moves_its_content_before_a_separate_delete_decision() {
    let (mut live, frame, child) = seed();
    let before = live.clone();
    let main = NodeId::new(3, 1);
    let definition = Node::new(main, NodeKind::Component, Some(live.pages()[0]), FractionalIndex::first(), "Tag");
    let conversion = vec![
        Op::create(definition),
        Op::Move { id: child, parent: main, index: FractionalIndex::first() },
        Op::Delete { id: frame },
    ];
    let draft = stage(&live, conversion.clone());
    let (transfer, deletion) = draft.split(&[Pick { id: main, paths: None }]);
    assert_eq!(transfer.concat(), conversion[..2]);
    assert_eq!(deletion.concat(), conversion[2..]);
    let (alone, _) = Draft::restage(&before, deletion.clone(), draft.base_values(), draft.dependencies(), None);
    let error = replay(&before, &alone).accept(&mut live, Actor::System, "premature deletion").unwrap_err();
    assert_eq!(error.code, "conflict");
    assert_eq!(before.document(), live.document());
    let (component, _) = Draft::restage(&before, transfer, draft.base_values(), draft.dependencies(), None);
    let moved = component.accept(&mut live, Actor::System, "component").unwrap();
    assert_eq!(live.children(main), [child]);
    assert!(live.get(frame).is_some());
    let (cleanup, _) = Draft::restage(&live, deletion, draft.base_values(), draft.dependencies(), Some(&before));
    let deleted = cleanup.accept(&mut live, Actor::System, "delete empty frame").unwrap();
    assert!(live.get(frame).is_none());
    assert_eq!(live.document(), draft.view().document());
    live.revert(deleted).unwrap();
    live.revert(moved).unwrap();
    assert_eq!(live.document(), before.document());
}
