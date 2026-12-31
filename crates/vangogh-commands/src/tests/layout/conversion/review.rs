use super::*;
use vangogh_doc::{Draft, History, Pick};

fn stage(t: &mut T, d: &mut Draft, command: &str, args: Value) {
    let mut ctx = crate::CommandCtx::new(d.view(), &mut t.ids, Actor::System);
    let tx = t.reg.plan(&mut ctx, command, args).unwrap().tx;
    let wire = serde_json::to_value(&tx).unwrap();
    assert!(wire.get("preserveGeometry").is_none());
    let applied = d.apply(tx).unwrap();
    assert!(applied.tx.preserve_geometry.is_none());
}

fn restage(t: &T, draft: &Draft, rest: &[Vec<Op>], before: Option<&Doc>) -> Draft {
    let bytes = serde_json::to_vec(&(rest, draft.base_values(), draft.dependencies())).unwrap();
    let (batches, base, evidence) = serde_json::from_slice(&bytes).unwrap();
    let (d, dropped) = Draft::restage(&t.doc, batches, &base, &evidence, before);
    assert_eq!(dropped, 0);
    d
}

#[test]
fn a_mask_group_checks_unchanged_roles_and_respects_an_earlier_mask_assignment() {
    let (mut t, _, [a, b, sibling]) = row();
    t.run("node.setMask", json!({"ids":[a],"mask":"alpha"}));
    let mut draft = Draft::tracked(&t.doc);
    stage(&mut t, &mut draft, "node.useAsMask", json!({"ids":[a,b]}));
    draft.finish_staging();
    assert!(!draft.input_ops().iter().any(|op| matches!(op, Op::Set { path, .. } if path == "mask")));
    let saved = restage(&t, &draft, &[draft.input_ops().to_vec()], None);
    for (id, value) in [(a, Value::Null), (b, json!("vector")), (sibling, json!("vector"))] {
        let mut current = t.doc.clone();
        current.apply(Transaction::new(vec![Op::set(id, "mask", value)], Actor::System, "manual")).unwrap();
        let before = current.document().clone();
        let result = saved.accept(&mut current, Actor::System, "mask group");
        if id == sibling {
            result.unwrap();
            assert_eq!(current.get(id).unwrap().mask, Some(vangogh_schema::MaskType::Vector));
        } else {
            assert_eq!(result.unwrap_err().code, "conflict");
            assert_eq!(current.document(), &before);
        }
    }

    t.run("node.setMask", json!({"ids":[a],"mask":"none"}));
    let mut planned = Draft::tracked(&t.doc);
    stage(&mut t, &mut planned, "node.setMask", json!({"ids":[a],"mask":"alpha"}));
    stage(&mut t, &mut planned, "node.useAsMask", json!({"ids":[a,b]}));
    planned.finish_staging();
    let wrapper = planned.view().get(a).unwrap().parent.unwrap();
    let (group, prerequisite) = planned.split(&[Pick { id: wrapper, paths: None }]);
    let alone = restage(&t, &planned, &group, None);
    assert_eq!(alone.accept(&mut t.doc, Actor::System, "group alone").unwrap_err().code, "conflict");
    let mut both = t.doc.clone();
    planned.accept(&mut both, Actor::System, "both").unwrap();
    let before = t.doc.clone();
    restage(&t, &planned, &prerequisite, None).accept(&mut t.doc, Actor::System, "mask first").unwrap();
    restage(&t, &planned, &group, Some(&before)).accept(&mut t.doc, Actor::System, "group").unwrap();
    assert_eq!(t.doc.document(), both.document());
}

#[test]
fn mask_and_variant_roles_follow_the_group_without_picking_independent_edits() {
    for variants in [false, true] {
        let (mut t, source, [mut a, mut b, other]) = row();
        t.run("node.setMask", json!({"ids":[other],"mask":"luminance"}));
        let (command, field) = if variants {
            a = t.run("component.create", json!({"ids":[a],"name":"Button/Rest"}))[0];
            b = t.run("component.create", json!({"ids":[b],"name":"Button/Down"}))[0];
            t.run("component.addProperty", json!({"id":a,"name":"Title","type":"text","defaultValue":"Buy"}));
            ("componentSet.combineAsVariants", "name")
        } else {
            t.run("node.setMask", json!({"ids":[b],"mask":"vector"}));
            ("node.useAsMask", "mask")
        };
        let mut draft = Draft::tracked(&t.doc);
        stage(&mut t, &mut draft, command, json!({"ids":[a,b]}));
        let wrapper = draft.view().get(a).unwrap().parent.unwrap();
        if variants {
            stage(&mut t, &mut draft, "node.rename", json!({"id":a,"name":"Variant=Ready"}));
        } else {
            stage(&mut t, &mut draft, "node.setMask", json!({"ids":[a],"mask":"luminance"}));
            stage(&mut t, &mut draft, "node.rename", json!({"id":a,"name":"Silhouette"}));
        }
        stage(&mut t, &mut draft, "node.setProperties", json!({"ids":[a],"properties":{"opacity":0.5}}));
        draft.finish_staging();
        let pick = |id, path: &str| Pick { id, paths: Some(vec![path.into()]) };
        assert!(draft.split(&[pick(a, field)]).0.is_empty());
        assert!(draft.split(&[pick(b, field)]).0.is_empty());
        assert!(draft.split(&[pick(a, "component")]).0.is_empty());
        let (group, independent) = draft.split(&[Pick { id: wrapper, paths: None }]);
        assert_eq!(draft.split(&[Pick { id: a, paths: None }]).0, independent);
        assert_eq!(independent.len(), if variants { 1 } else { 2 });
        let untouched = t.node(other).clone();
        let mut changed = t.doc.clone();
        let edit = if variants { Op::set(a, "name", "New") } else { Op::set(a, "mask", "vector") };
        changed.apply(Transaction::new(vec![edit], Actor::System, "manual")).unwrap();
        let pending = restage(&t, &draft, &group, None);
        assert_eq!(pending.accept(&mut changed, Actor::System, "stale").unwrap_err().code, "conflict");
        assert_eq!(changed.get(a).unwrap().parent, Some(source));
        let before = t.doc.clone();
        let applied = pending.accept(&mut t.doc, Actor::System, "wrapper").unwrap();
        assert_eq!(t.node(other), &untouched);
        assert_eq!(t.node(a).opacity, 1.);
        if variants {
            assert_eq!(t.node(a).name, "Variant=Ready");
            assert!(t.node(b).name.contains("=Down"));
            assert!(t.node(a).component.as_ref().unwrap().component_property_definitions.is_empty());
            assert!(t.node(wrapper).component.as_ref().unwrap().component_property_definitions.len() >= 2);
        } else {
            assert_eq!(t.node(a).mask, Some(vangogh_schema::MaskType::Luminance));
            assert_eq!(t.node(b).mask, None);
            assert_ne!(t.node(a).name, "Silhouette");
        }
        let mut history = History::new(2);
        history.record(&applied);
        history.undo(&mut t.doc, Actor::System).unwrap().unwrap();
        assert_eq!(t.doc.document(), before.document());
        history.redo(&mut t.doc, Actor::System).unwrap().unwrap();
        restage(&t, &draft, &independent, Some(&before)).accept(&mut t.doc, Actor::System, "other").unwrap();
        assert_eq!(t.doc.document(), draft.view().document());
    }
}

#[test]
fn local_coordinates_and_their_move_are_a_single_decision() {
    for dx in [0., 100.] {
        let (mut t, parent, [child, _, _]) = row();
        let target = t.frame(t.page(), 100. + dx, 100., 300., 100.);
        t.run("autoLayout.add", json!({"ids":[target],"mode":"vertical"}));
        let mut draft = Draft::tracked(&t.doc);
        stage(&mut t, &mut draft, "node.translate", json!({"ids":[child],"parent":target,"absolute":true}));
        stage(&mut t, &mut draft, "node.setProperties", json!({"ids":[child],"properties":{"name":"Price"}}));
        draft.finish_staging();
        let pick = |paths| Pick { id: child, paths: Some(paths) };
        assert!(draft.split(&[pick(vec![])]).0.is_empty());
        let (rename, rest) = draft.split(&[pick(vec!["name".into()])]);
        assert_eq!(rename.concat(), [Op::set(child, "name", "Price")]);
        let field = if dx == 0. { "layout" } else { "transform" };
        assert_eq!(draft.split(&[pick(vec![field.into()])]).0, rest);
        let before = t.doc.clone();
        restage(&t, &draft, &rename, None).accept(&mut t.doc, Actor::System, "rename").unwrap();
        assert_eq!(t.node(child).parent, Some(parent));
        let bounds = t.bounds(child);
        let pending = restage(&t, &draft, &rest, Some(&before));
        let original = t.doc.document().clone();
        let applied = pending.accept(&mut t.doc, Actor::System, "move").unwrap();
        assert_eq!(t.bounds(child), bounds);
        assert!(t.node(child).layout.unwrap().absolute);
        assert_eq!(t.doc.document(), draft.view().document());
        let mut history = History::new(2);
        history.record(&applied);
        history.undo(&mut t.doc, Actor::System).unwrap().unwrap();
        assert_eq!(t.doc.document(), &original);
        history.redo(&mut t.doc, Actor::System).unwrap().unwrap();
        assert_eq!(t.doc.document(), draft.view().document());
    }
}

#[test]
fn reparenting_checks_each_coordinate_space_and_allows_common_translation() {
    let (mut t, outer, [a, b, _]) = row();
    let from = t.frame(outer, 10., 20., 200., 120.);
    let to = t.frame(outer, 110., 40., 200., 120.);
    let same = t.frame(outer, 10., 20., 200., 120.);
    t.run("node.move", json!({"ids":[a,b],"parent":from}));
    let mut draft = Draft::tracked(&t.doc);
    stage(
        &mut t,
        &mut draft,
        "node.organize",
        json!({"groups":[
            {"ids":[a],"from":from,"parent":to}, {"ids":[b],"from":from,"parent":same}
        ]}),
    );
    draft.finish_staging();
    for id in [from, to, same, outer] {
        let mut changed = t.doc.clone();
        let mut transform = t.node(id).transform;
        transform.f += 14.;
        changed.apply(Transaction::new(vec![Op::set(id, "transform", transform)], Actor::System, "manual")).unwrap();
        let before = changed.document().clone();
        let result = draft.accept(&mut changed, Actor::System, "move both");
        if id == outer {
            result.unwrap();
            assert_eq!(changed.get(a).unwrap().parent, Some(to));
            assert_eq!(changed.get(b).unwrap().parent, Some(same));
        } else {
            assert_eq!(result.unwrap_err().code, "conflict");
            assert_eq!(changed.document(), &before);
            if id == same {
                let (first, _) = draft.split(&[Pick { id: a, paths: None }]);
                restage(&t, &draft, &first, None).accept(&mut changed, Actor::System, "move one").unwrap();
                assert_eq!(changed.get(a).unwrap().parent, Some(to));
                assert_eq!(changed.get(b).unwrap().parent, Some(from));
            }
        }
    }
}

#[test]
fn wrapping_and_a_separate_position_must_use_their_original_coordinate_spaces() {
    for wrap in ["node.group", "node.frame", "component.create"] {
        for wrapper_first in [true, false] {
            let (mut t, _, ids) = row();
            let id = ids[1];
            let mut draft = Draft::tracked(&t.doc);
            for wrapping in [wrapper_first, !wrapper_first] {
                if wrapping {
                    stage(&mut t, &mut draft, wrap, json!({"ids":ids}));
                } else {
                    stage(&mut t, &mut draft, "node.translate", json!({"ids":[id],"dx":3,"dy":5}));
                }
            }
            draft.finish_staging();
            let frame = draft.view().get(id).unwrap().parent.unwrap();
            let outer = Pick { id: frame, paths: None };
            let position = Pick { id, paths: Some(vec!["transform".into()]) };
            let (first, second) = if wrapper_first { (outer, position) } else { (position, outer) };
            let (picked, rest) = draft.split(&[first]);
            assert_eq!(draft.split(&[second]), (rest.clone(), picked.clone()));
            let before = t.doc.clone();
            let alone = restage(&t, &draft, &rest, None);
            assert_eq!(alone.accept(&mut t.doc, Actor::System, "out of order").unwrap_err().code, "conflict");
            assert_eq!(t.doc.document(), before.document());
            restage(&t, &draft, &picked, None).accept(&mut t.doc, Actor::System, "first").unwrap();
            restage(&t, &draft, &rest, Some(&before)).accept(&mut t.doc, Actor::System, "second").unwrap();
            assert_eq!(t.doc.document(), draft.view().document());
        }
    }
}

#[test]
fn planned_conversion_checks_the_document_it_actually_solves() {
    let (mut t, f, ids) = stack(&[(20., 10.), (20., 38.), (20., 66.)]);
    let mut ctx = crate::CommandCtx::new(&t.doc, &mut t.ids, Actor::System);
    let plan = t.reg.plan(&mut ctx, "autoLayout.add", json!({"ids":[f]})).unwrap();
    t.run("node.translate", json!({"ids":[ids[1]],"dx":0,"dy":4}));
    let before = t.doc.document().clone();
    let version = t.doc.version();
    let err = t.doc.apply(plan.tx).unwrap_err();
    assert!(err.message.contains("Δy -4"), "{}", err.message);
    assert_eq!(t.doc.document(), &before);
    assert_eq!(t.doc.version(), version);
    t.assert_laid_out();
}

#[test]
fn a_manual_move_stays_in_conflict_even_after_accepting_a_separate_edit() {
    for wrap in [false, true] {
        let (mut t, f, ids) = stack(&[(20., 10.), (20., 38.), (20., 66.)]);
        let mut draft = Draft::tracked(&t.doc);
        stage(&mut t, &mut draft, "node.setProperties", json!({"ids":[f],"properties":{"name":"Rows"}}));
        let targets = if wrap { ids.clone() } else { vec![f] };
        stage(&mut t, &mut draft, "autoLayout.add", json!({"ids":targets}));
        draft.finish_staging();
        t.run("node.translate", json!({"ids":[ids[1]],"dx":0,"dy":4}));
        let (picked, rest) = draft.split(&[Pick { id: f, paths: Some(vec!["name".into()]) }]);
        let before = t.doc.clone();
        restage(&t, &draft, &picked, None).accept(&mut t.doc, Actor::System, "rename").unwrap();
        assert_eq!(t.node(f).name, "Rows");
        let r = restage(&t, &draft, &rest, Some(&before));
        assert_eq!(r.check_inputs(&t.doc, r.input_ops()).unwrap_err().code, "conflict");
        let live = t.doc.document().clone();
        assert_eq!(r.accept(&mut t.doc, Actor::System, "accept").unwrap_err().code, "conflict");
        assert_eq!(t.doc.document(), &live);
        t.assert_laid_out();
    }
}

#[test]
fn confirmed_geometry_can_advance_the_baseline_but_a_later_reflow_is_independent() {
    let (mut t, f, ids) = stack(&[(20., 10.), (20., 42.), (20., 66.)]);
    let mut draft = Draft::tracked(&t.doc);
    stage(&mut t, &mut draft, "node.translate", json!({"ids":[ids[1]],"dx":0,"dy":-4}));
    stage(&mut t, &mut draft, "autoLayout.add", json!({"ids":[f]}));
    stage(&mut t, &mut draft, "autoLayout.set", json!({"ids":[f],"gap":12}));
    draft.finish_staging();
    let (picked, rest) = draft.split(&[Pick { id: ids[1], paths: None }]);
    let before = t.doc.clone();
    restage(&t, &draft, &picked, None).accept(&mut t.doc, Actor::System, "adjust").unwrap();
    assert_eq!(t.rel(ids[1]).1, 38.);
    let r = restage(&t, &draft, &rest, Some(&before));
    let adjusted = t.doc.document().clone();
    let applied = r.accept(&mut t.doc, Actor::System, "layout").unwrap();
    assert_eq!(t.al(f).gap, 12.);
    assert_eq!(t.rel(ids[1]).1, 42.);
    let mut history = History::new(10);
    history.record(&applied);
    history.undo(&mut t.doc, Actor::System).unwrap().unwrap();
    assert_eq!(t.doc.document(), &adjusted);
    history.redo(&mut t.doc, Actor::System).unwrap().unwrap();
    assert_eq!(t.doc.document(), draft.view().document());
    t.assert_laid_out();
}

#[test]
fn typography_is_a_dependency_when_it_changes_a_measured_box() {
    for fixed in [false, true] {
        let mut t = T::new();
        let f = t.frame(t.page(), 0., 0., 300., 160.);
        let label = t.text(f, "Name");
        if fixed {
            t.run("node.resize", json!({"ids":[label],"w":100,"h":50}));
        }
        let mut draft = Draft::tracked(&t.doc);
        stage(&mut t, &mut draft, "autoLayout.add", json!({"ids":[f]}));
        draft.finish_staging();
        let bounds = t.bounds(label);
        t.run(
            "node.setProperties",
            json!({"ids":[label],"properties":{"name":"Price","text.fontSize":24,"opacity":0.5}}),
        );
        let result = draft.accept(&mut t.doc, Actor::System, "layout");
        if fixed {
            result.unwrap();
            assert_eq!(t.bounds(label), bounds);
        } else {
            assert_ne!(t.bounds(label), bounds);
            assert_eq!(result.unwrap_err().code, "conflict");
        }
        assert_eq!(t.node(label).name, "Price");
        assert_eq!(t.node(label).opacity, 0.5);
    }
}

#[test]
fn restoring_an_older_suggestion_needs_no_layout_evidence() {
    let (mut t, f, _) = stack(&[(20., 10.), (20., 38.), (20., 66.)]);
    let mut draft = Draft::tracked(&t.doc);
    stage(&mut t, &mut draft, "autoLayout.add", json!({"ids":[f],"gap":12}));
    draft.finish_staging();
    assert!(serde_json::to_value(draft.dependencies()).unwrap().get("layouts").is_none());
    let batches = vec![draft.input_ops().to_vec()];
    restage(&t, &draft, &batches, None).accept(&mut t.doc, Actor::System, "accept").unwrap();
    assert_eq!(t.al(f).gap, 12.);
}

#[test]
fn picking_an_incomplete_stack_never_reflows_omitted_children() {
    let (mut t, f, _) = stack(&[(20., 66.), (20., 38.), (20., 10.)]);
    let mut draft = Draft::tracked(&t.doc);
    stage(&mut t, &mut draft, "autoLayout.add", json!({"ids":[f]}));
    draft.finish_staging();
    let picks = [Pick { id: f, paths: None }];
    let (picked, rest) = draft.split(&picks);
    assert!(rest.is_empty());
    assert_eq!(picked.concat(), draft.input_ops());
    // Even an incomplete input from an older client or stored revision
    // must fail the geometry check at commit.
    let (picked, rest) = vangogh_doc::pick_ops(draft.input_ops(), &picks);
    assert!(!rest.is_empty());
    let partial = restage(&t, &draft, &[picked], None);
    let before = t.doc.document().clone();
    let err = partial.accept(&mut t.doc, Actor::System, "partial").unwrap_err();
    assert!(err.message.contains("move or resize"), "{}", err.message);
    assert_eq!(t.doc.document(), &before);
}

#[test]
fn later_explicit_edits_can_return_to_the_inferred_values() {
    let (mut t, f, _) = stack(&[(20., 10.), (20., 38.), (20., 66.)]);
    let mut d = Draft::tracked(&t.doc);
    stage(&mut t, &mut d, "autoLayout.add", json!({"ids":[f]}));
    for gap in [12, 8] {
        stage(&mut t, &mut d, "autoLayout.set", json!({"ids":[f],"gap":gap}));
    }
    d.finish_staging();
    d.accept(&mut t.doc, Actor::System, "adjust spacing").unwrap();
    assert_eq!(t.doc.document(), d.view().document());
}

#[test]
fn restaging_does_not_match_a_later_explicit_edit_to_an_earlier_conversion() {
    let (mut t, f, ids) = stack(&[(20., 10.), (20., 42.), (20., 66.)]);
    let mut d = Draft::tracked(&t.doc);
    stage(&mut t, &mut d, "node.translate", json!({"ids":[ids[1]],"dx":0,"dy":-4}));
    stage(&mut t, &mut d, "autoLayout.add", json!({"ids":[f]}));
    for gap in [12, 8] {
        stage(&mut t, &mut d, "autoLayout.set", json!({"ids":[f],"gap":gap}));
    }
    stage(&mut t, &mut d, "node.setProperties", json!({"ids":[f],"properties":{"name":"Rows"}}));
    d.finish_staging();
    let (rename, rest) = d.split(&[Pick { id: f, paths: Some(vec!["name".into()]) }]);
    let before = t.doc.clone();
    restage(&t, &d, &rename, None).accept(&mut t.doc, Actor::System, "rename").unwrap();
    restage(&t, &d, &rest, Some(&before)).accept(&mut t.doc, Actor::System, "layout").unwrap();
    assert_eq!(t.doc.document(), d.view().document());
}

#[test]
fn a_later_outside_stroke_can_invalidate_the_chosen_paint_order() {
    use vangogh_render::{ImageFormat, render};
    let mut t = T::new();
    let f = t.markup(
        r##"<Frame w=200 h=140>
        <Rect x=20 y=20 w=120 h=20 stroke="#f23" strokeAlign="outside" strokeWeight=1/>
        <Rect x=20 y=76 w=120 h=20 stroke="#2d5" strokeAlign="outside" strokeWeight=1/>
        <Rect x=20 y=48 w=120 h=20 stroke="#25c" strokeAlign="outside" strokeWeight=1/>
    </Frame>"##,
    )[0];
    let mut d = Draft::tracked(&t.doc);
    stage(&mut t, &mut d, "autoLayout.add", json!({"ids":[f]}));
    d.finish_staging();
    let ids = t.doc.children(f)[1..].to_vec();
    // Rename, opacity and a new paint color retaining its opacity are safe.
    let strokes = [Paint::solid(Color::from_hex("#f80").unwrap())];
    t.run("node.setProperties", json!({"ids":[ids[0]],"properties":{"name":"Total","opacity":0.6,"strokes":strokes}}));
    d.check_inputs(&t.doc, d.input_ops()).unwrap();
    let mut safe = t.doc.clone();
    d.accept(&mut safe, Actor::System, "accept").unwrap();
    assert!(render(&t.doc, &[f], 1., ImageFormat::Png).unwrap() == render(&safe, &[f], 1., ImageFormat::Png).unwrap());
    t.run("node.setProperties", json!({"ids":ids,"properties":{"strokeWeight":7}}));
    let before = render(&t.doc, &[f], 1., ImageFormat::Png).unwrap();
    let result = d.accept(&mut t.doc, Actor::System, "accept");
    assert!(before == render(&t.doc, &[f], 1., ImageFormat::Png).unwrap(), "approval changed how the strokes overlap");
    assert_eq!(result.unwrap_err().code, "conflict");
}

#[test]
fn a_permutation_reads_overflow_but_ignores_typography_inside_a_clipped_box() {
    for clip in [true, false] {
        let mut t = T::new();
        let f = t.markup(&format!(
            r#"<Frame w=240 h=180>
            <Rect x=20 y=20 w=140 h=20/>
            <Rect x=20 y=76 w=140 h=20/>
            <Frame x=20 y=48 w=140 h=20 clip={clip}><Text size=10>Note</Text></Frame>
        </Frame>"#
        ))[0];
        let row = t.doc.children(f)[2];
        let label = t.doc.children(row)[0];
        let mut d = Draft::tracked(&t.doc);
        stage(&mut t, &mut d, "autoLayout.add", json!({"ids":[f]}));
        d.finish_staging();
        let frame = t.bounds(row);
        t.run("node.setProperties", json!({"ids":[label],"properties":{"text.fontSize":40}}));
        assert!(t.bounds(label).bottom() > t.bounds(t.doc.children(f)[1]).y);
        assert_eq!(t.bounds(row), frame);
        let result = d.accept(&mut t.doc, Actor::System, "accept");
        if clip {
            result.unwrap();
        } else {
            assert_eq!(result.unwrap_err().code, "conflict");
        }
        t.assert_laid_out();
    }
}

#[test]
fn approving_a_permutation_rechecks_fixed_text_that_can_overflow() {
    for truncate in [false, true] {
        let mut t = T::new();
        let f = t.markup(&format!(
            r##"<Frame w=200 h=160 fill="#fff">
            <Rect x=20 y=20 w=144 h=20 fill="#34e"/>
            <Rect x=20 y=76 w=144 h=20 fill="#FA255E"/>
            <Text x=20 y=48 w=144 h=20 size=16 resize="fixed" truncate={truncate}>Review</Text>
            </Frame>"##
        ))[0];
        let label = t.doc.children(f)[2];
        let mut d = Draft::tracked(&t.doc);
        stage(&mut t, &mut d, "autoLayout.add", json!({"ids":[f]}));
        d.finish_staging();
        let before = t.bounds(label);
        t.markup(&format!(r#"<Text id="{label}">Review assigned tasks before publishing to the team.</Text>"#));
        assert_eq!(before, t.bounds(label));
        let result = d.accept(&mut t.doc, Actor::System, "approve");
        if truncate {
            result.unwrap();
        } else {
            assert_eq!(result.unwrap_err().code, "conflict");
        }
    }
}

#[test]
fn wrapping_a_mask_keeps_its_scope_across_review() {
    use vangogh_render::{ImageFormat, render};
    for (append, blocked) in [
        (r##"<Rect x=144 y=40 w=110 h=120 fill="#003380"/>"##, true),
        (r##"<Rect x=144 y=40 w=110 h=120 fill="#003380" hidden/>"##, false),
        (r##"<Ellipse x=144 y=40 w=110 h=120 mask="vector"/><Rect x=144 y=40 w=110 h=120 fill="#003380"/>"##, false),
    ] {
        let mut t = T::new();
        let f = t.markup(
            r##"<Frame w=300 h=200 fill="#fff">
            <Ellipse x=40 y=40 w=80 h=80 mask="vector"/>
            <Rect x=40 y=40 w=120 h=120 fill="#FA255E"/>
        </Frame>"##,
        )[0];
        let mut d = Draft::tracked(&t.doc);
        let args = json!({"ids": t.doc.children(f)});
        stage(&mut t, &mut d, "autoLayout.add", args);
        d.finish_staging();
        t.markup(&format!(r#"<Frame id="{f}">{append}</Frame>"#));
        let before = render(&t.doc, &[f], 1., ImageFormat::Png).unwrap();
        let result = d.accept(&mut t.doc, Actor::System, "wrap mask");
        assert!(before == render(&t.doc, &[f], 1., ImageFormat::Png).unwrap(), "{append}");
        if blocked {
            assert_eq!(result.unwrap_err().code, "conflict");
        } else {
            result.unwrap();
        }
    }
}

#[test]
fn a_new_mask_before_a_wrapped_mask_must_not_swallow_the_wrapper() {
    let mut t = T::new();
    let f = t.markup(
        r#"<Frame w=300 h=200>
        <Ellipse x=144 y=40 w=110 h=120/>
        <Ellipse x=40 y=40 w=80 h=80 mask="vector"/>
        <Rect x=40 y=40 w=120 h=120/>
    </Frame>"#,
    )[0];
    let mut d = Draft::tracked(&t.doc);
    let ids = t.doc.children(f).to_vec();
    stage(&mut t, &mut d, "autoLayout.add", json!({"ids":&ids[1..]}));
    d.finish_staging();
    // Ordinary movement outside the scope has no bearing on this stack.
    t.markup(&format!(r#"<Ellipse id="{}" x=160/>"#, ids[0]));
    d.check_inputs(&t.doc, d.input_ops()).unwrap();
    t.markup(&format!(r#"<Ellipse id="{}" mask="vector"/>"#, ids[0]));
    let result = d.accept(&mut t.doc, Actor::System, "wrap mask");
    assert_eq!(result.unwrap_err().code, "conflict");
}

#[test]
fn a_reorder_travels_with_its_layout_but_an_independent_rename_stays_pickable() {
    for wrap in [false, true] {
        let (mut t, f, ids) = stack(&[(20., 40.), (20., 25.), (20., 10.)]);
        let mut d = Draft::tracked(&t.doc);
        let targets = if wrap { ids.clone() } else { vec![f] };
        stage(&mut t, &mut d, "autoLayout.add", json!({"ids":targets}));
        let layout = d.input_ops().to_vec();
        let frame = layout[0].target();
        assert!(layout.iter().any(|op| matches!(op, Op::Move { id, .. } if *id == ids[2])));
        stage(&mut t, &mut d, "node.setProperties", json!({"ids":[ids[2]],"properties":{"name":"First"}}));
        d.finish_staging();
        let rename = vec![vec![Op::set(ids[2], "name", "First")]];
        let stack = vec![layout];

        // Deciding the layout picks its order and local coordinate changes.
        let paths = (!wrap).then(|| vec!["autoLayout".into()]);
        let (picked, rest) = d.split(&[Pick { id: frame, paths }]);
        assert_eq!(picked, stack);
        assert_eq!(rest, rename);
        // Rejecting the layout must leave no stray moves behind.
        let mut rejected = t.doc.clone();
        restage(&t, &d, &rest, None).accept(&mut rejected, Actor::System, "keep name").unwrap();
        assert_eq!(rejected.children(f), ids);
        assert_eq!(rejected.get(ids[2]).unwrap().transform, t.node(ids[2]).transform);

        // Deciding a child alone cannot reorder it under the old paint order.
        assert!(d.split(&[Pick { id: ids[0], paths: None }]).0.is_empty());
        for paths in [None, Some(vec!["name".into()])] {
            let (picked, rest) = d.split(&[Pick { id: ids[2], paths }]);
            assert_eq!(picked, rename);
            assert_eq!(rest, stack);
        }
        let before = t.doc.clone();
        restage(&t, &d, &rename, None).accept(&mut t.doc, Actor::System, "rename").unwrap();
        assert_eq!(t.doc.document(), rejected.document());
        let pending = restage(&t, &d, &stack, Some(&before));
        pending.accept(&mut t.doc, Actor::System, "layout").unwrap();
        assert_eq!(t.doc.document(), d.view().document());
        t.assert_laid_out();
    }
}

#[test]
fn removing_reverse_stacks_can_be_decided_one_frame_at_a_time() {
    let (mut t, first, rows) = stack(&[(20., 40.), (20., 25.), (20., 10.)]);
    let second = t.frame(t.page(), 330., 50., 200., 300.);
    let others = [40., 25., 10.].map(|y| t.rect(second, 20., y, 120., 20.));
    for id in [first, second] {
        t.run("autoLayout.add", json!({"ids":[id]}));
        assert!(t.al(id).reverse_z);
    }
    let mut d = Draft::tracked(&t.doc);
    stage(&mut t, &mut d, "autoLayout.remove", json!({"ids":[first,second]}));
    d.finish_staging();
    assert!(d.split(&[Pick { id: rows[0], paths: None }]).0.is_empty());
    let (picked, rest) = d.split(&[Pick { id: first, paths: Some(vec!["autoLayout".into()]) }]);
    let before = t.doc.clone();
    restage(&t, &d, &picked, None).accept(&mut t.doc, Actor::System, "first").unwrap();
    assert_eq!(t.doc.children(first), rows);
    assert_eq!(t.doc.children(second), before.children(second));
    for &id in rows.iter().chain(&others) {
        assert_eq!(t.node(id).transform, before.get(id).unwrap().transform);
    }
    restage(&t, &d, &rest, Some(&before)).accept(&mut t.doc, Actor::System, "second").unwrap();
    assert_eq!(t.doc.document(), d.view().document());
    t.assert_laid_out();
}

#[test]
fn a_layout_cannot_be_decided_without_the_edit_that_made_its_order_safe() {
    for mask in [false, true] {
        let mut t = T::new();
        let source = if mask {
            r##"<Frame w=300 h=200>
              <Ellipse x=40 y=40 w=80 h=80 mask="vector"/>
              <Rect x=40 y=40 w=120 h=120 fill="#fa255e"/>
              <Rect x=144 y=40 w=110 h=120 fill="#003380"/>
            </Frame>"##
        } else {
            r##"<Frame w=200 h=160>
              <Rect x=20 y=20 w=144 h=20/>
              <Rect x=20 y=76 w=144 h=20 fill="#fa255e"/>
              <Text x=20 y=48 w=144 h=20 size=16 resize="fixed">Review assigned tasks before publishing to the team.</Text>
            </Frame>"##
        };
        let f = t.markup(source)[0];
        let ids = t.doc.children(f).to_vec();
        let mut d = Draft::tracked(&t.doc);
        if mask {
            stage(&mut t, &mut d, "node.delete", json!({"ids":[ids[2]]}));
        } else {
            stage(
                &mut t,
                &mut d,
                "node.setProperties",
                json!({"ids":[ids[2]],"properties":{"text.characters":"Review"}}),
            );
        }
        let targets = if mask { ids[..2].to_vec() } else { vec![f] };
        stage(&mut t, &mut d, "autoLayout.add", json!({"ids":targets}));
        d.finish_staging();
        let mut full = t.doc.clone();
        d.accept(&mut full, Actor::System, "all").unwrap();

        let (first, stack) = d.split(&[Pick { id: ids[2], paths: None }]);
        let before = t.doc.clone();
        let only_layout = restage(&t, &d, &stack, None);
        assert_eq!(only_layout.check_inputs(&t.doc, only_layout.input_ops()).unwrap_err().code, "conflict");
        let result = only_layout.accept(&mut t.doc, Actor::System, "stack alone");
        assert_eq!(t.doc.document(), before.document(), "missing an earlier edit changed paint order");
        assert_eq!(result.unwrap_err().code, "conflict");

        restage(&t, &d, &first, None).accept(&mut t.doc, Actor::System, "first").unwrap();
        restage(&t, &d, &stack, Some(&before)).accept(&mut t.doc, Actor::System, "stack").unwrap();
        assert_eq!(t.doc.document(), full.document());
    }
}

#[test]
fn removing_a_reversed_flow_checks_only_the_visible_order() {
    for (extra, blocked) in [("", true), ("hidden", false)] {
        let (mut t, f, _) = stack(&[(20., 40.), (20., 25.), (20., 10.)]);
        t.run("autoLayout.add", json!({"ids":[f]}));
        let mut d = Draft::tracked(&t.doc);
        stage(&mut t, &mut d, "autoLayout.remove", json!({"ids":[f]}));
        d.finish_staging();
        t.markup(&format!(r#"<Frame id="{f}"><Rect w=120 h=20 {extra}/></Frame>"#));
        let before = t.doc.document().clone();
        let result = d.accept(&mut t.doc, Actor::System, "remove");
        if blocked {
            assert_eq!(result.unwrap_err().code, "conflict");
            assert_eq!(t.doc.document(), &before);
        } else {
            result.unwrap();
        }
    }
}

#[test]
fn readding_the_same_stack_checks_each_conversion_at_its_own_batch() {
    let (mut t, f, ids) = stack(&[(20., 10.), (20., 38.), (20., 66.)]);
    let mut d = Draft::tracked(&t.doc);
    stage(&mut t, &mut d, "autoLayout.add", json!({"ids":[f]}));
    stage(&mut t, &mut d, "autoLayout.remove", json!({"ids":[f]}));
    stage(&mut t, &mut d, "node.resize", json!({"ids":[ids[1]],"w":100}));
    stage(&mut t, &mut d, "autoLayout.add", json!({"ids":[f]}));
    stage(&mut t, &mut d, "node.setProperties", json!({"ids":[f],"properties":{"name":"Rows"}}));
    d.finish_staging();
    let mut full = t.doc.clone();
    d.accept(&mut full, Actor::System, "layout").unwrap();
    assert_eq!(full.document(), d.view().document());
    let (incomplete, _) = d.split(&[Pick { id: f, paths: None }]);
    let mut partial = t.doc.clone();
    let err = restage(&t, &d, &incomplete, None).accept(&mut partial, Actor::System, "partial").unwrap_err();
    assert_eq!(err.code, "conflict");
    assert_eq!(partial.document(), t.doc.document());
    let (rename, rest) = d.split(&[Pick { id: f, paths: Some(vec!["name".into()]) }]);
    let before = t.doc.clone();
    restage(&t, &d, &rename, None).accept(&mut t.doc, Actor::System, "rename").unwrap();
    restage(&t, &d, &rest, Some(&before)).accept(&mut t.doc, Actor::System, "layout").unwrap();
    assert_eq!(t.doc.document(), d.view().document());
}
