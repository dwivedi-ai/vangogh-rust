use super::*;
use vangogh_doc::{Draft, Pick};

fn stage(t: &mut T, d: &mut Draft, command: &str, args: Value) {
    let mut ctx = crate::CommandCtx::new(d.view(), &mut t.ids, Actor::System);
    let tx = t.reg.plan(&mut ctx, command, args).unwrap().tx;
    d.apply(tx).unwrap();
}

#[test]
fn inputs_describe_the_resize_and_history_stores_only_its_result() {
    let (mut t, f, footer, badge) = footer();
    let original = t.doc.clone();
    let mut draft = Draft::tracked(&t.doc);
    stage(&mut t, &mut draft, "node.resize", json!({"ids":[f],"w":500,"h":400}));
    draft.finish_staging();
    assert_eq!(draft.input_ops().len(), 1);
    assert_eq!(draft.input_ops()[0].target(), f);
    assert_eq!(serde_json::to_value(draft.input_ops()).unwrap()[0]["resizeChildren"], true);
    let (picked, rest) = draft.split(&[Pick { id: footer, paths: None }]);
    assert!(picked.is_empty());
    let bytes = serde_json::to_vec(&(rest, draft.base_values(), draft.dependencies())).unwrap();
    let (batches, base, evidence) = serde_json::from_slice(&bytes).unwrap();
    let (restored, dropped) = Draft::restage(&t.doc, batches, &base, &evidence, None);
    assert_eq!(dropped, 0);
    assert_eq!(restored.view().document(), draft.view().document());
    let accepted = restored.accept(&mut t.doc, Actor::System, "resize").unwrap();
    assert_eq!(t.rel(footer), (40., 316., 420., 40.));
    assert_eq!(t.rel(badge).0, 392.);
    assert_eq!(t.doc.document(), draft.view().document());
    let wire = serde_json::to_string(&accepted.tx).unwrap();
    assert!(!wire.contains("resizeChildren"));
    assert!(!serde_json::to_string(&accepted.inverse).unwrap().contains("resizeChildren"));
    let mut replay = original.clone();
    replay.apply(serde_json::from_str(&wire).unwrap()).unwrap();
    assert_eq!(replay.document(), t.doc.document());
    let undo = replay.apply(Transaction::new(accepted.inverse, Actor::System, "undo")).unwrap();
    assert_eq!(replay.document(), original.document());
    replay.apply(Transaction::new(undo.inverse, Actor::System, "redo")).unwrap();
    assert_eq!(replay.document(), t.doc.document());
}

#[test]
fn older_staged_size_sets_are_literal_and_invalid_flags_fail_atomically() {
    let (mut t, f, child, _) = footer();
    let legacy: Op =
        serde_json::from_value(json!({"op":"set","id":f,"path":"size","value":{"w":500,"h":400}})).unwrap();
    let (draft, dropped) = Draft::rebase(&t.doc, &[legacy], &Default::default());
    assert_eq!(dropped, 0);
    draft.accept(&mut t.doc, Actor::System, "old").unwrap();
    assert_eq!(t.rel(child), (40., 216., 320., 40.));
    let before = t.doc.document().clone();
    let bad =
        serde_json::from_value(json!({"op":"set","id":f,"path":"opacity","value":0.5,"resizeChildren":true})).unwrap();
    let err = t.doc.apply(Transaction::new(vec![Op::set(f, "name", "edited"), bad], Actor::System, "bad")).unwrap_err();
    assert_eq!(err.code, "invalid_path");
    assert_eq!(t.doc.document(), &before);
}

#[test]
fn a_reviewed_resize_preserves_live_child_edits_and_additions() {
    let (mut t, f, child, _) = footer();
    let mut draft = Draft::tracked(&t.doc);
    stage(&mut t, &mut draft, "node.resize", json!({"ids":[f],"w":500,"h":400}));
    draft.finish_staging();
    t.markup(&format!(r#"<Frame id="{child}" constraints="left top"/>"#));
    let id = t
        .run("markup.apply", json!({"parent":f,"markup":r#"<Rect x=360 y=20 w=20 h=20 constraints="right top"/>"#}))[0];
    let before = t.doc.document().clone();
    let accepted = draft.accept(&mut t.doc, Actor::System, "resize").unwrap();
    assert_eq!(t.rel(child), (40., 216., 320., 40.));
    assert_eq!(t.rel(id), (460., 20., 20., 20.));
    t.doc.apply(Transaction::new(accepted.inverse, Actor::System, "undo")).unwrap();
    assert_eq!(t.doc.document(), &before);
}

#[test]
fn a_literal_resize_in_one_batch_does_not_disable_the_next() {
    let (mut t, f, child, badge) = footer();
    let mut draft = Draft::tracked(&t.doc);
    stage(&mut t, &mut draft, "node.resize", json!({"ids":[f],"w":500,"h":400,"ignoreConstraints":true}));
    stage(&mut t, &mut draft, "node.resize", json!({"ids":[f],"w":530,"h":440}));
    draft.finish_staging();
    let before = t.doc.document().clone();
    let applied = draft.accept(&mut t.doc, Actor::System, "two edits").unwrap();
    assert_eq!(t.doc.document(), draft.view().document());
    assert_eq!(t.rel(child), (40., 256., 350., 40.));
    assert_eq!(t.rel(badge).0, 322.);
    t.doc.apply(Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
    assert_eq!(t.doc.document(), &before);
}

#[test]
fn a_new_device_copy_stages_only_the_final_creates_and_undo_deletes_them() {
    let mut t = T::new();
    let f = t.markup(
        r#"<Screen w=400 h=300>
        <Rect x=20 y=20 w=360 h=24 constraints="leftRight top"/>
        <Rect x=360 y=240 w=20 h=40 constraints="right bottom"/>
    </Screen>"#,
    )[0];
    let before = t.doc.document().clone();
    let mut draft = Draft::tracked(&t.doc);
    stage(&mut t, &mut draft, "screen.duplicateAsDevice", json!({"id":f,"device":"phone"}));
    draft.finish_staging();
    assert_eq!(draft.input_ops().len(), 3);
    assert_eq!(draft.input_ops(), draft.staged_ops());
    assert!(draft.input_ops().iter().all(|op| matches!(op, Op::Create { .. })));
    let copy = draft.input_ops()[0].target();
    let applied = draft.accept(&mut t.doc, Actor::System, "duplicate").unwrap();
    assert_eq!(t.doc.document(), draft.view().document());
    assert_eq!(t.rel(copy), (500., 0., 393., 852.));
    assert_eq!(t.rel(t.doc.children(copy)[0]), (20., 20., 353., 24.));
    assert_eq!(t.rel(t.doc.children(copy)[1]), (353., 792., 20., 40.));
    assert!(applied.changes.updated.is_empty());
    assert_eq!(applied.inverse.len(), 3);
    assert!(applied.inverse.iter().all(|op| matches!(op, Op::Delete { .. })));
    let undone = t.doc.apply(Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
    assert_eq!(t.doc.document(), &before);
    t.doc.apply(Transaction::new(undone.inverse, Actor::System, "redo")).unwrap();
    assert_eq!(t.doc.document(), draft.view().document());
}

#[test]
fn creating_a_child_during_a_live_resize_preserves_the_authored_axes() {
    let (mut t, f, child, _) = footer();
    let mut draft = Draft::tracked(&t.doc);
    stage(
        &mut t,
        &mut draft,
        "markup.apply",
        json!({"markup":format!(r#"<Frame id="{f}" w=500 h=400>
        <Rect x=440 y=340 w=40 h=40 constraints="right bottom"/>
    </Frame>"#)}),
    );
    draft.finish_staging();
    assert_eq!(draft.input_ops().len(), 2);
    assert!(draft.input_ops().iter().any(|op| matches!(op, Op::Set { resize_children: true, .. })));
    let before = t.doc.document().clone();
    let applied = draft.accept(&mut t.doc, Actor::System, "resize").unwrap();
    assert_eq!(t.doc.document(), draft.view().document());
    assert_eq!(t.rel(child), (40., 316., 420., 40.));
    assert_eq!(t.rel(t.doc.children(f)[1]), (440., 340., 40., 40.));
    t.doc.apply(Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
    assert_eq!(t.doc.document(), &before);
}
