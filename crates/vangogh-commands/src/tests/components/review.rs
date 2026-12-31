use super::*;
use vangogh_doc::{Actor, Doc, Draft, Op, Pick, Transaction};

fn edit(t: &mut T, draft: &mut Draft, id: NodeId, properties: serde_json::Value) {
    let mut ctx = crate::CommandCtx::new(draft.view(), &mut t.ids, Actor::System);
    let tx = t.reg.plan(&mut ctx, "node.setProperties", json!({"ids":[id],"properties":properties})).unwrap().tx;
    draft.apply(tx).unwrap();
}

fn restage(t: &T, d: &Draft, batches: Vec<Vec<Op>>, before: Option<&Doc>) -> Draft {
    let bytes = serde_json::to_vec(&(batches, d.base_values(), d.dependencies())).unwrap();
    let (ops, base, evidence) = serde_json::from_slice(&bytes).unwrap();
    let (draft, dropped) = Draft::restage(&t.doc, ops, &base, &evidence, before);
    assert_eq!(dropped, 0);
    draft
}

#[test]
fn each_property_owns_its_override_after_partial_accept_or_reject() {
    let mut t = T::new();
    let (main, _, label) = t.button();
    for nested in [false, true] {
        for accept in [false, true] {
            let instance = t.run("instance.create", json!({"component": main}))[0];
            let id = if nested { t.copy_of(instance, &[label]) } else { instance };
            let key = if nested { s(label) } else { String::new() };
            let old = t.doc.get(id).unwrap().name.clone();
            let mut d = Draft::tracked(&t.doc);
            edit(&mut t, &mut d, id, json!({"opacity":0.5, "name":"Badge"}));
            d.finish_staging();
            let (pick, rest) = d.split(&[Pick { id, paths: Some(vec!["opacity".into()]) }]);
            let before = t.doc.clone();
            if accept {
                let part = restage(&t, &d, pick, None);
                part.accept(&mut t.doc, Actor::System, "opacity").unwrap();
                assert_eq!(t.doc.get(id).unwrap().opacity, 0.5);
                assert_eq!(t.doc.get(id).unwrap().name, old);
                assert_eq!(t.overrides(instance)[&key], ["opacity"]);
            }
            let kept = restage(&t, &d, rest, accept.then_some(&before));
            let previous = t.doc.document().clone();
            let applied = kept.accept(&mut t.doc, Actor::System, "name").unwrap();
            assert_eq!(t.doc.get(id).unwrap().name, "Badge");
            let expected = if accept { vec!["name", "opacity"] } else { vec!["name"] };
            assert_eq!(t.overrides(instance)[&key], expected);
            assert_eq!(t.doc.get(id).unwrap().opacity, if accept { 0.5 } else { 1.0 });
            let undo = t.doc.apply(Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
            assert_eq!(t.doc.document(), &previous);
            t.doc.apply(Transaction::new(undo.inverse, Actor::System, "redo")).unwrap();
            assert_eq!(t.doc.document(), kept.view().document());
        }
    }
}

#[test]
fn unrelated_overrides_survive_replay_and_manual_edits_to_the_same_field_win() {
    let mut t = T::new();
    let (main, _, label) = t.button();
    for nested in [false, true] {
        let instance = t.run("instance.create", json!({"component": main}))[0];
        let id = if nested { t.copy_of(instance, &[label]) } else { instance };
        let key = if nested { s(label) } else { String::new() };
        let mut d = Draft::tracked(&t.doc);
        edit(&mut t, &mut d, id, json!({"opacity":0.5}));
        d.finish_staging();
        t.run("node.setProperties", json!({"ids":[id], "properties":{"name":"Manual"}}));
        let before = t.doc.document().clone();
        let applied = d.accept(&mut t.doc, Actor::System, "opacity").unwrap();
        assert_eq!(t.doc.get(id).unwrap().name, "Manual");
        assert_eq!(t.doc.get(id).unwrap().opacity, 0.5);
        assert_eq!(t.overrides(instance)[&key], ["name", "opacity"]);
        t.doc.apply(Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
        assert_eq!(t.doc.document(), &before);
        t.run("node.setProperties", json!({"ids":[id], "properties":{"opacity":0.75}}));
        let before = t.doc.document().clone();
        let (_, all) = d.split(&[]);
        let stale = restage(&t, &d, all, None);
        assert_eq!(stale.accept(&mut t.doc, Actor::System, "opacity").unwrap_err().code, "conflict");
        assert_eq!(t.doc.document(), &before);
    }
}

#[test]
fn an_old_instance_command_replays_whole_but_an_unowned_property_cannot_be_acknowledged() {
    let mut t = T::new();
    let (main, _, label) = t.button();
    let instance = t.run("instance.create", json!({"component":main}))[0];
    let child = t.copy_of(instance, &[label]);
    let mut ctx = crate::CommandCtx::new(&t.doc, &mut t.ids, Actor::System);
    let command =
        t.reg.plan(&mut ctx, "node.setProperties", json!({"ids":[child],"properties":{"opacity":0.5}})).unwrap();
    // Older proposals retain both writes and have no planner evidence.
    let mut raw = serde_json::to_value(command.tx).unwrap();
    assert!(raw.get("recordedOverrides").is_none());
    raw["recordedOverrides"] = json!({s(child):["opacity"]});
    let legacy: Transaction = serde_json::from_value(raw).unwrap();
    let mut d = Draft::tracked(&t.doc);
    d.apply(legacy).unwrap();
    d.finish_staging();
    assert_eq!(d.input_ops().len(), 2, "raw data cannot claim generated ownership");
    assert_needs_owner(&mut t, &d, child);
    d.accept(&mut t.doc, Actor::System, "legacy").unwrap();
    assert_eq!(t.doc.get(child).unwrap().opacity, 0.5);
    assert_eq!(t.overrides(instance)[&s(label)], ["opacity"]);
}

#[test]
fn a_wired_label_still_needs_the_instance_property_write() {
    let mut t = T::new();
    let (main, _, label) = t.button();
    t.run("component.addProperty", json!({"id":main,"name":"Label","type":"text","defaultValue":"Button"}));
    t.run("component.bindProperty", json!({"layer":label,"field":"characters","key":"Label"}));
    let instance = t.run("instance.create", json!({"component":main}))[0];
    let child = t.copy_of(instance, &[label]);
    let mut ctx = crate::CommandCtx::new(&t.doc, &mut t.ids, Actor::System);
    let cmd = t.reg.plan(&mut ctx, "text.setContent", json!({"id":child,"characters":"Pay"})).unwrap();
    assert!(cmd.scope_ops().iter().any(|op| op.target() == instance));
    let mut d = Draft::tracked(&t.doc);
    d.apply(cmd.tx).unwrap();
    d.finish_staging();
    assert_needs_owner(&mut t, &d, child);
    d.accept(&mut t.doc, Actor::System, "complete").unwrap();
    assert_eq!(t.doc.get(child).unwrap().text.as_ref().unwrap().characters, "Pay");
    assert!(t.overrides(instance).is_empty());
}

fn assert_needs_owner(t: &mut T, d: &Draft, child: NodeId) {
    let (picked, _) = d.split(&[Pick { id: child, paths: None }]);
    let part = restage(t, d, picked, None);
    let before = t.doc.document().clone();
    assert_eq!(part.accept(&mut t.doc, Actor::System, "incomplete").unwrap_err().code, "conflict");
    assert_eq!(t.doc.document(), &before);
}

#[test]
fn choosing_one_sizing_axis_does_not_claim_the_other() {
    let mut t = T::new();
    let main = t.markup(r#"<Component name="Tag" w=hug h=hug layout="horizontal"><Text>Label</Text></Component>"#)[0];
    let copy = t.run("instance.create", json!({"component":main}))[0];
    let width = t.run("variable.create", json!({"name":"width","type":"float","value":160}))[0];
    let height = t.run("variable.create", json!({"name":"height","type":"float","value":55}))[0];
    let mut d = Draft::tracked(&t.doc);
    for (path, token) in [("size.w", width), ("size.h", height)] {
        let mut ctx = crate::CommandCtx::new(d.view(), &mut t.ids, Actor::System);
        let tx = t.reg.plan(&mut ctx, "variable.bind", json!({"ids":[copy],"path":path,"variable":token})).unwrap().tx;
        d.apply(tx).unwrap();
    }
    d.finish_staging();
    let (picked, _) = d.split(&[Pick { id: copy, paths: Some(vec!["layout.sizingH".into()]) }]);
    restage(&t, &d, picked, None).accept(&mut t.doc, Actor::System, "horizontal sizing").unwrap();
    assert_eq!(t.overrides(copy)[""], ["layout.sizingH"]);
    assert!(t.doc.get(copy).unwrap().bound_variables.is_none());
}
