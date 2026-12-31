//! Automatic placement is based on the bounds *after* sizing, in one coordinate system.
//! T::run checks exact undo and redo of each operation.

use super::{NodeId, Rect, T, json};

fn duplicate(t: &mut T, id: NodeId, device: &str) -> NodeId {
    let copy = t.run("screen.duplicateAsDevice", json!({"id":id,"device":device}))[0];
    assert_eq!(t.doc.get(copy).unwrap().screen.as_ref().unwrap().variant_of, Some(id));
    copy
}

#[test]
fn device_copies_follow_the_existing_row_past_occupied_space() {
    let mut t = T::new();
    let ids = t.markup(r#"<Screen x=-730.25 y=-23.5 w=400 h=300/><Screen x=-298 y=-23.5 w=400 h=300 locked/>"#);
    let before = ids.iter().map(|&id| t.bounds(id)).collect::<Vec<_>>();
    let phone = duplicate(&mut t, ids[0], "phone");
    let tablet = duplicate(&mut t, ids[0], "tablet");
    assert_eq!(t.bounds(phone), Rect::new(134.25, -23.5, 393.0, 852.0));
    assert_eq!(t.bounds(tablet), Rect::new(559.5, -23.5, 834.0, 1194.0));
    assert_eq!(before, ids.iter().map(|&id| t.bounds(id)).collect::<Vec<_>>());
}

#[test]
fn a_variant_fits_in_the_first_hole_with_room_for_its_actual_height() {
    let mut t = T::new();
    let ids = t.markup(
        r#"<Screen w=400 h=300/>
        <Screen x=1600 y=0 w=400 h=300/><Frame x=700 y=410 w=140 h=60/>
        <Rect x=500 y=700 w=260 h=200/><Rect x=850 y=0 w=500 h=200 hidden/>
        <Slice x=850 y=0 w=500 h=200/><Rect x=850 y=852 w=500 h=200/>"#,
    );
    let phone = duplicate(&mut t, ids[0], "phone");
    let b = t.bounds(phone);
    assert!(b.x > 840.0 && b.right() < 1600.0 && b.y == 0.0, "{b:?}");
    let tablet = duplicate(&mut t, ids[0], "tablet");
    assert!(t.bounds(tablet).x > 2000.0);
}

#[test]
fn rotated_variants_keep_orientation_and_align_their_bounding_tops() {
    let mut t = T::new();
    let source = t.markup("<Frame w=400 h=300/>")[0];
    t.run("node.rotate", json!({"ids":[source], "degrees":90}));
    let a = duplicate(&mut t, source, "phone");
    let b = duplicate(&mut t, source, "tablet");
    for (prev, next) in [(source, a), (a, b)] {
        let (p, q) = (t.bounds(prev), t.bounds(next));
        assert!(p.right() < q.x && (p.y - q.y).abs() < 1e-7, "{p:?}, {q:?}");
    }
    assert!((t.bounds(b).w - 1194.0).abs() < 1e-7);
}

#[test]
fn section_placement_uses_the_section_coordinates_and_a_left_neighbor() {
    let mut t = T::new();
    let group = t.markup(
        r#"<Section x=-500 y=16 w=2000 h=1200>
        <Frame x=10 y=10 w=180 h=200/><Frame x=206 y=10 w=180 h=200/>
        </Section>"#,
    )[0];
    let src = t.doc.children(group)[1];
    let first = duplicate(&mut t, src, "phone");
    assert_eq!(t.doc.get(first).unwrap().parent, Some(group));
    assert_eq!(t.bounds(first), Rect::new(-98.0, 26.0, 393.0, 852.0));
}

#[test]
fn automatic_instances_keep_clear_while_explicit_positions_win() {
    let mut t = T::new();
    let (main, ..) = t.button();
    let first = t.run("instance.create", json!({"component":main}))[0];
    let second = t.run("instance.create", json!({"component":main}))[0];
    assert_eq!(t.bounds(first).x, 160.0);
    assert_eq!(t.bounds(second).x, 320.0);
    let over = t.run("instance.create", json!({"component":main,"x":160,"y":0}))[0];
    let copy = t.run("node.duplicate", json!({"ids":[over]}))[0];
    assert_eq!(t.bounds(over), t.bounds(first));
    assert_eq!(t.bounds(copy), t.bounds(first));
}

#[test]
fn restore_places_a_main_outside_the_instances_frame_and_its_neighbor() {
    let mut t = T::new();
    let (main, ..) = t.button();
    let ids = t.markup(r#"<Screen x=300 y=110 w=420 h=115/><Screen x=740 y=110 w=240 h=120/>"#);
    let instance = t.run("instance.create", json!({"component":main,"parent":ids[0],"x":10,"y":16}))[0];
    t.run("node.delete", json!({"ids":[main]}));
    t.run("component.restore", json!({"id":instance}));
    assert_eq!(t.bounds(main).x, 1000.0);
    assert_eq!(t.doc.main_component(instance), Some(main));
}

#[test]
fn add_variant_measures_the_rotated_component_and_fits_the_set() {
    let mut t = T::new();
    let (main, ..) = t.button();
    t.run("node.rotate", json!({"ids":[main],"degrees":90}));
    let before = t.bounds(main);
    let second = t.run("variant.add", json!({"id":main}))[0];
    let set = t.doc.get(main).unwrap().parent.unwrap();
    let third = t.run("variant.add", json!({"id":set}))[0];
    assert_eq!(t.bounds(main), before);
    for (a, b) in [(main, second), (second, third)] {
        let (prev, next) = (t.bounds(a), t.bounds(b));
        assert!(prev.bottom() < next.y && (prev.x - next.x).abs() < 1e-7);
        assert!(t.bounds(set).contains_rect(&next));
    }
}

#[test]
fn variants_leave_room_for_visible_overflow() {
    for (clip, height) in [(false, 104.0), (true, 48.0)] {
        let mut t = T::new();
        let main = t.markup(&format!(
            r#"<Component name="Tag" x=50 y=50 w=160 h=48 clip={clip}>
            <Rect x=40 y=28 w=70 h=76/></Component>"#
        ))[0];
        let before = t.bounds(main);
        let next = t.run("variant.add", json!({"id":main}))[0];
        let set = t.doc.get(main).unwrap().parent.unwrap();
        let last = t.run("variant.add", json!({"id":set}))[0];
        assert_eq!(t.bounds(main), before);
        for (a, b) in [(main, next), (next, last)] {
            assert_eq!(t.bounds(b).y - t.bounds(a).y, height + 20.0);
        }
        assert_eq!(t.bounds(set).bottom(), t.bounds(last).y + height + 20.0);
    }
}

#[test]
fn variants_extend_the_existing_column_spacing() {
    let mut t = T::new();
    let ids = t.markup(
        r#"<Component name="Tag/A" x=48 y=12 w=100 h=20/>
        <Component name="Tag/B" x=48 y=43.5 w=100 h=30/>"#,
    );
    let set = t.run("componentSet.combineAsVariants", json!({"ids":ids}))[0];
    let next = t.run("variant.add", json!({"id":set}))[0];
    assert_eq!(t.bounds(next).y, 85.0);
    assert!(t.bounds(set).contains_rect(&t.bounds(next)));
}

#[test]
fn markup_instances_use_their_solved_width_and_respect_explicit_layers() {
    let mut t = T::new();
    let main = t.markup(
        r#"<Component name="Button" x=20 y=20 w=hug h=hug layout="horizontal" padding="4 8">
        <Text>Go</Text></Component>"#,
    )[0];
    let child = t.doc.children(main)[0];
    t.run("component.addProperty", json!({"id":main,"name":"Label","type":"text","defaultValue":"Go"}));
    t.run("component.bindProperty", json!({"layer":child,"field":"characters","key":"Label"}));
    let instances = t.markup(
        r#"<Instance component="Button" Label="Checkout the complete order"/>
        <Instance component="Button" Label="Go"/><Instance component="Button" x=20 y=20/>"#,
    );
    let b = t.bounds(main);
    let wide = t.bounds(instances[0]);
    let small = t.bounds(instances[1]);
    assert!(wide.w > b.w * 3.0);
    assert!(wide.x > b.right() && wide.right() < small.x);
    assert_eq!((wide.y, small.y), (b.y, b.y));
    assert_eq!(t.bounds(instances[2]), b);
}

#[test]
fn a_section_copy_skips_nearby_page_boards() {
    let mut t = T::new();
    let ids = t.markup(
        r#"<Section x=200 y=-90 w=1000 h=1200>
        <Frame x=20 y=20 w=400 h=300/><Frame x=452 y=20 w=400 h=300/></Section>
        <Screen x=1232 y=-70 w=350 h=600/>"#,
    );
    let src = t.doc.children(ids[0])[0];
    let copy = duplicate(&mut t, src, "phone");
    assert_eq!(t.bounds(copy), Rect::new(1614.0, -70.0, 393.0, 852.0));
}

#[test]
fn unanchored_copies_start_at_the_local_origin_or_skip_a_blocker() {
    let mut t = T::new();
    let (main, ..) = t.button();
    let section = t.markup(r#"<Section x=800 y=0 w=900 h=200><Frame x=90 y=0 w=80 h=40/></Section>"#)[0];
    let copy = t.run("instance.create", json!({"component":main,"parent":section}))[0];
    assert!(t.bounds(copy).x > 970.0);
}

mod review {
    use super::*;
    use serde_json::Value;
    use vangogh_doc::{Actor, Doc, Draft, Op, Pick};

    fn load_font(family: &str) {
        let mono = include_bytes!("../../../../fixtures/ds/fonts/JetBrainsMono.ttf");
        vangogh_render::fonts::register(family, mono, 0, None).unwrap();
    }

    fn stage(t: &mut T, draft: &mut Draft, name: &str, args: Value) -> NodeId {
        let mut ctx = crate::CommandCtx::new(draft.view(), &mut t.ids, Actor::System);
        let plan = t.reg.plan(&mut ctx, name, args).unwrap();
        let id = plan.tx.ops[0].target();
        let applied = draft.apply(plan.tx).unwrap();
        assert!(applied.tx.placements.is_empty());
        if let Op::Create { node } = &applied.tx.ops[0] {
            assert_eq!(draft.view().get(id).unwrap().transform, node.transform);
        }
        id
    }

    fn restore(t: &T, d: &Draft, remaining: &[Vec<Op>], before: Option<&Doc>) -> Draft {
        let saved = serde_json::to_vec(&(remaining, d.base_values(), d.dependencies())).unwrap();
        let (ops, base, dependencies) = serde_json::from_slice(&saved).unwrap();
        let (rebuilt, dropped) = Draft::restage(&t.doc, ops, &base, &dependencies, before);
        assert_eq!(dropped, 0);
        rebuilt
    }

    #[test]
    fn refreshed_text_updates_the_reserved_box_before_later_authored_edits() {
        let mut t = T::new();
        let mut d = Draft::tracked(&t.doc);
        let main = stage(
            &mut t,
            &mut d,
            "markup.apply",
            json!({"markup": r#"<Component name="Tag" w=hug h=hug layout="horizontal" padding="8 12">
                <Text font="Placement narrow test" size=24>WWWWWWWWWWWWWWWWWWWW</Text></Component>"#}),
        );
        let copy = stage(&mut t, &mut d, "instance.create", json!({"component":main}));
        let original = d.view().world_bounds(copy).unwrap();
        let edited = original.w - 20.;
        stage(&mut t, &mut d, "node.resize", json!({"ids":[copy],"w":edited}));
        let inputs = d.input_ops().to_vec();
        load_font("Placement narrow test");
        assert!(!d.remeasure_text().unwrap().is_empty());
        assert_eq!(d.input_ops(), inputs);
        let fresh = d.view().world_bounds(main).unwrap();
        assert!(fresh.w < edited);
        assert_eq!(d.view().world_bounds(copy).unwrap(), Rect::new(original.x, 0., edited, original.h));
        d.finish_staging();
        let before = t.doc.clone();
        let (picked, rest) = d.split(&[Pick { id: main, paths: None }]);
        restore(&t, &d, &picked, None).accept(&mut t.doc, Actor::System, "main").unwrap();
        let pending = restore(&t, &d, &rest, Some(&before));
        let saved = t.doc.document().clone();
        let applied = pending.accept(&mut t.doc, Actor::System, "copy").unwrap();
        assert_eq!(t.doc.document(), d.view().document());
        t.doc.apply(vangogh_doc::Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
        assert_eq!(t.doc.document(), &saved);
        // A blocker in the part vacated by the new font does not take the slot.
        t.rect(t.page(), original.x + edited + 1., 0., 10., 10.);
        pending.accept(&mut t.doc, Actor::System, "copy").unwrap();
    }

    #[test]
    fn independent_markup_instances_cannot_expand_into_each_other_after_a_font_refresh() {
        let mut t = T::new();
        let obstacle = t.rect(t.page(), 200., 0., 10., 10.);
        let mut d = Draft::tracked(&t.doc);
        stage(&mut t, &mut d, "node.translate", json!({"ids":[obstacle],"dx":700,"dy":0}));
        let main = stage(
            &mut t,
            &mut d,
            "markup.apply",
            json!({"markup": r#"<Component name="Tag" w=hug h=hug layout="horizontal" padding="8 12">
                <Text font="Placement wide test" size=24>i</Text></Component>"#}),
        );
        let label = d.view().children(main)[0];
        stage(
            &mut t,
            &mut d,
            "component.addProperty",
            json!({"id":main,"name":"Label","type":"text","defaultValue":"i"}),
        );
        stage(&mut t, &mut d, "component.bindProperty", json!({"layer":label,"field":"characters","key":"Label"}));
        let first = stage(
            &mut t,
            &mut d,
            "markup.apply",
            json!({"markup": r#"<Instance component="Tag" Label="iiiiiiiiiiiiiiiiiiii"/><Instance component="Tag"/>"#}),
        );
        let second = *d.view().children(t.page()).last().unwrap();
        let x = d.view().world_bounds(second).unwrap().x;
        assert!(d.view().world_bounds(first).unwrap().right() < x);
        load_font("Placement wide test");
        assert!(!d.remeasure_text().unwrap().is_empty());
        let expanded = d.view().world_bounds(first).unwrap();
        assert!(expanded.x > d.view().world_bounds(main).unwrap().right() && expanded.right() > x);
        let mut corrected = d.clone();
        stage(&mut t, &mut corrected, "node.translate", json!({"ids":[second],"dx":0,"dy":200}));
        corrected.finish_staging();
        let mut live = t.doc.clone();
        corrected.accept(&mut live, Actor::System, "corrected").unwrap();
        assert_eq!(live.document(), corrected.view().document());
        d.finish_staging();
        let previous = t.doc.document().clone();
        assert_eq!(d.accept(&mut t.doc, Actor::System, "both").unwrap_err().code, "conflict");
        assert_eq!(t.doc.document(), &previous);
        let (picked, _) = d.split(&[Pick { id: main, paths: None }, Pick { id: first, paths: None }]);
        let blocked = restore(&t, &d, &picked, None);
        assert_eq!(blocked.accept(&mut t.doc, Actor::System, "omitted move").unwrap_err().code, "conflict");
        let (picked, _) = d.split(&[main, first, obstacle].map(|id| Pick { id, paths: None }));
        restore(&t, &d, &picked, None).accept(&mut t.doc, Actor::System, "first").unwrap();
        assert_eq!(t.bounds(first), expanded);
    }

    #[test]
    fn fresh_ink_can_extend_beyond_a_fixed_label_without_a_layout_edit() {
        let mut t = T::new();
        let mut d = Draft::tracked(&t.doc);
        let main = stage(
            &mut t,
            &mut d,
            "markup.apply",
            json!({"markup": r#"<Component name="Tag" w=180 h=45 clip=false>
                <Text font="Placement ink test" size=24 w=120 h=40 resize="fixed">iiiiiiiiiiiiiiiiiiii</Text>
            </Component>"#}),
        );
        let copy = stage(&mut t, &mut d, "instance.create", json!({"component":main}));
        let paint = |doc: &Doc| vangogh_render::paint_bounds(doc, doc.get(copy).unwrap());
        let old = paint(d.view());
        load_font("Placement ink test");
        assert!(d.remeasure_text().unwrap().is_empty());
        assert!(paint(d.view()).h > old.h);
        d.finish_staging();
        d.accept(&mut t.doc, Actor::System, "copy").unwrap();
        assert_eq!(paint(&t.doc), paint(d.view()));
    }

    #[test]
    fn a_font_change_cannot_make_separate_members_of_a_copy_overlap() {
        for (name, x) in [("spaced", 600), ("collision", 190)] {
            let mut t = T::new();
            let mut d = Draft::tracked(&t.doc);
            let family = format!("Placement selection {name}");
            let markup = format!(
                r#"<Frame w=hug h=hug layout="horizontal" padding="8 12">
              <Text font="{family}" size=24>iiiiiiiiiiiiiiiiiiii</Text></Frame><Frame x={x} w=80 h=40/>"#
            );
            let frame = stage(&mut t, &mut d, "markup.apply", json!({"markup":markup}));
            let neighbor = d.view().children(t.page())[1];
            let first = stage(&mut t, &mut d, "node.duplicate", json!({"ids":[frame,neighbor],"beside":true}));
            let old = d.view().world_bounds(first).unwrap();
            load_font(&family);
            d.remeasure_text().unwrap();
            let fresh = d.view().world_bounds(first).unwrap();
            assert!(fresh.w > old.w && fresh.x == old.x);
            d.finish_staging();
            let result = d.accept(&mut t.doc, Actor::System, "selection");
            if name == "collision" {
                assert_eq!(result.unwrap_err().code, "conflict");
            } else {
                result.unwrap();
                assert_eq!(t.doc.document(), d.view().document());
            }
        }
    }

    #[test]
    fn restoring_a_main_checks_the_last_use_of_its_id_after_replay() {
        let mut t = T::new();
        let mut d = Draft::tracked(&t.doc);
        let main = stage(
            &mut t,
            &mut d,
            "markup.apply",
            json!({"markup":r#"<Component name="Tag" w=120 h=40><Rect w=30 h=10/></Component>"#}),
        );
        let label = d.view().children(main)[0];
        let copy = stage(&mut t, &mut d, "instance.create", json!({"component":main}));
        for _ in 0..2 {
            stage(&mut t, &mut d, "node.delete", json!({"ids":[main]}));
            assert_eq!(stage(&mut t, &mut d, "component.restore", json!({"id":copy})), main);
            assert_eq!(d.view().children(main), &[label]);
        }
        let slot = d.view().world_bounds(main).unwrap();
        assert!(slot.x > d.view().world_bounds(copy).unwrap().right());
        d.finish_staging();
        let original = t.doc.document().clone();
        let (picked, rest) = d.split(&[Pick { id: main, paths: None }, Pick { id: copy, paths: None }]);
        assert!(rest.is_empty());
        let pending = restore(&t, &d, &picked, None);
        let accepted = pending.accept(&mut t.doc, Actor::System, "restore").unwrap();
        assert_eq!(t.doc.document(), d.view().document());
        t.doc.apply(vangogh_doc::Transaction::new(accepted.inverse, Actor::System, "undo")).unwrap();
        assert_eq!(t.doc.document(), &original);
        t.rect(t.page(), slot.x, slot.y, 10., 10.);
        assert_eq!(pending.accept(&mut t.doc, Actor::System, "occupied").unwrap_err().code, "conflict");
    }

    #[test]
    fn an_authored_relocation_releases_only_that_slot_when_accepted_with_its_create() {
        for change in ["move", "reparent", "return", "reorder"] {
            let mut t = T::new();
            let ids = t.markup(r#"<Component name="Tag" w=120 h=40/><Section x=1400 w=800 h=200/>"#);
            let mut d = Draft::tracked(&t.doc);
            let copy = stage(
                &mut t,
                &mut d,
                "markup.apply",
                json!({"markup":r#"<Instance component="Tag"/><Instance component="Tag"/>"#}),
            );
            let peer =
                d.view().children(t.page()).iter().find(|&&id| id != copy && !ids.contains(&id)).copied().unwrap();
            let first = d.view().world_bounds(copy).unwrap();
            let second = d.view().world_bounds(peer).unwrap();
            match change {
                "move" | "return" => {
                    stage(&mut t, &mut d, "node.translate", json!({"ids":[copy],"dx":0,"dy":200}));
                    if change == "return" {
                        stage(&mut t, &mut d, "node.translate", json!({"ids":[copy],"dx":0,"dy":-200}));
                    }
                }
                "reparent" => {
                    stage(&mut t, &mut d, "node.translate", json!({"ids":[copy],"dx":1400,"dy":0,"parent":ids[1]}));
                }
                _ => {
                    stage(&mut t, &mut d, "node.reorder", json!({"ids":[copy],"direction":"front"}));
                }
            }
            d.finish_staging();
            t.rect(t.page(), first.x, first.y, 10., 10.);
            let (picked, rest) = d.split(&[Pick { id: copy, paths: None }]);
            let selected = restore(&t, &d, &picked, None);
            if matches!(change, "return" | "reorder") {
                assert_eq!(selected.accept(&mut t.doc, Actor::System, "blocked").unwrap_err().code, "conflict");
                continue;
            }
            let bare = restore(&t, &d, &picked[..1], None);
            assert_eq!(bare.accept(&mut t.doc, Actor::System, "missing move").unwrap_err().code, "conflict");
            let before = t.doc.clone();
            selected.accept(&mut t.doc, Actor::System, "moved").unwrap();
            assert_eq!(t.bounds(copy), d.view().world_bounds(copy).unwrap());
            t.rect(t.page(), second.x, second.y, 10., 10.);
            let pending = restore(&t, &d, &rest, Some(&before));
            assert_eq!(pending.accept(&mut t.doc, Actor::System, "peer").unwrap_err().code, "conflict");
        }
    }

    #[test]
    fn omitting_an_earlier_main_resize_cannot_silently_change_the_reviewed_copy() {
        let mut t = T::new();
        let main = t.markup(r#"<Component name="Tag" w=120 h=40/><Screen x=180 w=400 h=160/>"#)[0];
        let mut d = Draft::tracked(&t.doc);
        stage(&mut t, &mut d, "node.resize", json!({"ids":[main],"w":150}));
        let copy = stage(&mut t, &mut d, "instance.create", json!({"component":main}));
        d.finish_staging();
        let (picked, _) = d.split(&[Pick { id: copy, paths: None }]);
        let single = restore(&t, &d, &picked, None);
        assert_ne!(single.view().get(copy).unwrap().size, d.view().get(copy).unwrap().size);
        assert_eq!(single.accept(&mut t.doc, Actor::System, "copy").unwrap_err().code, "conflict");
        d.accept(&mut t.doc, Actor::System, "both").unwrap();
        assert_eq!(t.doc.document(), d.view().document());
    }

    #[test]
    fn a_deliberately_overlapping_selection_keeps_its_relationships_on_review() {
        let mut t = T::new();
        let ids = t.markup("<Screen w=400 h=300/><Screen x=300 y=20 w=400 h=300/>");
        let mut draft = Draft::tracked(&t.doc);
        let first = stage(&mut t, &mut draft, "node.duplicate", json!({"ids":ids,"beside":true}));
        let copies = draft.view().children(t.page()).iter().filter(|id| !ids.contains(id)).copied().collect::<Vec<_>>();
        assert_eq!(copies.len(), 2);
        assert_eq!(copies[0], first);
        draft.finish_staging();
        let before = t.doc.clone();
        draft.accept(&mut t.doc, Actor::System, "together").unwrap();
        assert_eq!(t.doc.document(), draft.view().document());
        assert!(t.bounds(first).x > t.bounds(ids[1]).right());
        assert_eq!(t.bounds(copies[1]).x - t.bounds(first).x, 300.0);
        t.doc = before.clone();
        let (picked, rest) = draft.split(&[Pick { id: first, paths: None }]);
        restore(&t, &draft, &picked, None).accept(&mut t.doc, Actor::System, "one").unwrap();
        let restored = restore(&t, &draft, &rest, Some(&before));
        let mut edited = t.doc.clone();
        edited
            .apply(vangogh_doc::Transaction::new(
                vec![Op::set(first, "size.w", 430.0)],
                Actor::System,
                "changed the accepted member",
            ))
            .unwrap();
        assert_eq!(restored.accept(&mut edited, Actor::System, "changed").unwrap_err().code, "conflict");
        restored.accept(&mut t.doc, Actor::System, "next").unwrap();
        assert_eq!(t.doc.document(), draft.view().document());
    }

    #[test]
    fn a_reparented_copy_no_longer_has_its_reviewed_overlap() {
        let mut t = T::new();
        let section =
            t.markup("<Section x=-50 w=1500 h=400><Frame w=400 h=300/><Frame x=300 w=400 h=300/></Section>")[0];
        let mut draft = Draft::tracked(&t.doc);
        let ids = t.doc.children(section).to_vec();
        let first = stage(&mut t, &mut draft, "node.duplicate", json!({"ids":ids,"beside":true}));
        draft.finish_staging();
        let (picked, rest) = draft.split(&[Pick { id: first, paths: None }]);
        let before = t.doc.clone();
        restore(&t, &draft, &picked, None).accept(&mut t.doc, Actor::System, "one").unwrap();
        let pending = restore(&t, &draft, &rest, Some(&before));
        let moved = Op::Move { id: first, parent: t.page(), index: t.doc.index_for_append(t.page()) };
        t.doc.apply(vangogh_doc::Transaction::new(vec![moved], Actor::System, "move to page")).unwrap();
        assert_eq!(pending.accept(&mut t.doc, Actor::System, "next").unwrap_err().code, "conflict");
    }

    #[test]
    fn a_section_only_grant_ignores_unreadable_page_boards_even_after_recovery() {
        let mut t = T::new();
        let section = t.markup(
            r#"<Section x=200 y=-90 w=1000 h=1200>
        <Frame x=20 y=20 w=400 h=300/><Frame x=452 y=20 w=400 h=300/></Section>
        <Screen x=1232 y=-70 w=350 h=600/>"#,
        )[0];
        let src = t.doc.children(section)[0];
        let mut draft = Draft::tracked(&t.doc);
        let mut ctx = crate::CommandCtx::new(draft.view(), &mut t.ids, Actor::System);
        let mut tx = t.reg.plan(&mut ctx, "screen.duplicateAsDevice", json!({"id":src,"device":"phone"})).unwrap().tx;
        assert!(!tx.restrict_placements(draft.view(), |id| id == src));
        assert!(tx.restrict_placements(draft.view(), |id| id == section || t.doc.is_ancestor(section, id)));
        let copy = tx.ops[0].target();
        draft.apply(tx).unwrap();
        draft.finish_staging();
        let restored = restore(&t, &draft, &[draft.input_ops().to_vec()], None);
        restored.accept(&mut t.doc, Actor::System, "section").unwrap();
        assert_eq!(t.bounds(copy).x, 1084.0);
    }

    #[test]
    fn a_new_obstacle_blocks_automatic_placement_after_partial_review_and_restart() {
        for explicit in [false, true] {
            let mut t = T::new();
            let ids = t.markup(r#"<Screen w=400 h=300/><Screen x=2000 y=0 w=400 h=300/>"#);
            let mut draft = Draft::tracked(&t.doc);
            stage(&mut t, &mut draft, "node.rename", json!({"id":ids[0],"name":"Renamed"}));
            let copy = if explicit {
                stage(&mut t, &mut draft, "node.duplicate", json!({"ids":[ids[0]],"dx":500,"dy":0}))
            } else {
                stage(&mut t, &mut draft, "screen.duplicateAsDevice", json!({"id":ids[0],"device":"phone"}))
            };
            draft.finish_staging();
            t.run("node.translate", json!({"ids":[ids[1]],"dx":180,"dy":0}));
            draft.check_inputs(&t.doc, draft.input_ops()).unwrap();
            let (picked, rest) = draft.split(&[Pick { id: ids[0], paths: Some(vec!["name".into()]) }]);
            let before = t.doc.clone();
            restore(&t, &draft, &picked, None).accept(&mut t.doc, Actor::System, "rename").unwrap();
            t.run("node.translate", json!({"ids":[ids[1]],"dx":-1680,"dy":0}));
            let r = restore(&t, &draft, &rest, Some(&before));
            let live = t.doc.document().clone();
            if explicit {
                r.accept(&mut t.doc, Actor::System, "overlap").unwrap();
                assert_eq!(t.bounds(copy), t.bounds(ids[1]));
            } else {
                assert_eq!(r.check_inputs(&t.doc, r.input_ops()).unwrap_err().code, "conflict");
                assert_eq!(r.accept(&mut t.doc, Actor::System, "accept").unwrap_err().code, "conflict");
                assert_eq!(t.doc.document(), &live);
            }
        }
    }

    /// An agent goes on with its saved suggestion. What it placed and laid out before still counts: a
    /// person who then fills that place, or moves a child, gets a conflict.
    #[test]
    fn going_on_with_a_suggestion_keeps_what_its_commands_measured() {
        for name in ["screen.duplicateAsDevice", "autoLayout.add"] {
            let mut t = T::new();
            let ids = t.markup(
                r#"<Screen w=400 h=300><Rect x=10 y=10 w=50 h=50/><Rect x=10 y=80 w=50 h=50/></Screen>
                <Screen x=2000 y=0 w=400 h=300/>"#,
            );
            let (args, moved, by) = if name == "autoLayout.add" {
                (json!({"ids":[ids[0]]}), t.doc.children(ids[0])[1], json!([0, 40]))
            } else {
                (json!({"id":ids[0],"device":"phone"}), ids[1], json!([-1500, 0]))
            };
            let mut draft = Draft::tracked(&t.doc);
            stage(&mut t, &mut draft, name, args);
            draft.finish_staging();

            let mut next = Draft::resumed(&t.doc, draft.dependencies());
            let mut ops = draft.input_ops().iter().cloned();
            for &len in draft.batch_lengths() {
                let batch = ops.by_ref().take(len).collect();
                next.apply(vangogh_doc::Transaction::new(batch, Actor::System, "restore")).unwrap();
            }
            stage(&mut t, &mut next, "node.rename", json!({"id":ids[1],"name":"Renamed"}));
            next.finish_staging();
            next.check_inputs(&t.doc, next.input_ops()).unwrap();

            t.run("node.translate", json!({"ids":[moved],"dx":by[0],"dy":by[1]}));
            for (which, draft) in [("as it was", &draft), ("gone on with", &next)] {
                let accepted = draft.accept(&mut t.doc.clone(), Actor::System, "accept");
                assert_eq!(accepted.map(|_| ()).map_err(|e| e.code), Err("conflict".into()), "{name} {which}");
            }
        }
    }

    #[test]
    fn undoing_an_accepted_move_restores_the_conflict_in_review() {
        let mut t = T::new();
        let ids = t.markup("<Screen w=400 h=300/><Screen x=500 w=400 h=300/>");
        let mut draft = Draft::tracked(&t.doc);
        stage(&mut t, &mut draft, "node.translate", json!({"ids":[ids[1]],"dx":1500,"dy":0}));
        stage(&mut t, &mut draft, "screen.duplicateAsDevice", json!({"id":ids[0],"device":"phone"}));
        draft.finish_staging();
        let (picked, rest) = draft.split(&[Pick { id: ids[1], paths: None }]);
        let before = t.doc.clone();
        restore(&t, &draft, &picked, None).accept(&mut t.doc, Actor::System, "move").unwrap();
        let remaining = restore(&t, &draft, &rest, Some(&before));
        remaining.check_inputs(&t.doc, remaining.input_ops()).unwrap();
        t.run("node.translate", json!({"ids":[ids[1]],"dx":-1500,"dy":0}));
        assert_eq!(remaining.check_inputs(&t.doc, remaining.input_ops()).unwrap_err().code, "conflict");
    }

    #[test]
    fn accepting_the_copy_alone_cannot_assume_the_proposed_move_already_happened() {
        let mut t = T::new();
        let ids = t.markup(r#"<Screen w=400 h=300/><Screen x=500 y=0 w=400 h=300/>"#);
        let mut draft = Draft::tracked(&t.doc);
        stage(&mut t, &mut draft, "node.translate", json!({"ids":[ids[1]],"dx":1500,"dy":0}));
        let copy = stage(&mut t, &mut draft, "screen.duplicateAsDevice", json!({"id":ids[0],"device":"phone"}));
        draft.finish_staging();
        let (picked, _) = draft.split(&[Pick { id: copy, paths: None }]);
        let live = t.doc.document().clone();
        assert_eq!(
            restore(&t, &draft, &picked, None).accept(&mut t.doc, Actor::System, "partial").unwrap_err().code,
            "conflict"
        );
        assert_eq!(t.doc.document(), &live);
        draft.accept(&mut t.doc, Actor::System, "together").unwrap();
        assert_eq!(t.doc.document(), draft.view().document());
    }
}

#[test]
fn editor_duplicates_choose_room_after_the_screen_or_whole_selection() {
    let mut t = T::new();
    let source = t.markup("<Screen w=393 h=852/>")[0];
    let lone = t.run("node.duplicate", json!({"ids":[source],"beside":true}))[0];
    assert_eq!(t.bounds(lone).x, 393.0 + 80.0);
    let ids = t.markup(r#"<Screen x=920 y=0 w=330 h=600/><Screen x=1280 y=0 w=270 h=200/>"#);
    let copies = t.run("node.duplicate", json!({"ids":[lone,source],"beside":true}));
    let a = t.bounds(copies[0]);
    let b = t.bounds(copies[1]);
    assert!(a.x > t.bounds(ids[1]).right());
    assert_eq!(b.x - a.x, 473.0);
    let manual = t.run("node.duplicate", json!({"ids":[source],"dx":473}))[0];
    assert_eq!(t.bounds(manual), t.bounds(lone));
    assert_eq!(t.err("node.duplicate", json!({"ids":[source],"beside":true,"dx":0})), "invalid_args");
}

#[test]
fn a_neighbor_uses_the_solved_destination_and_skips_visible_obstacles() {
    let mut t = T::new();
    let ids = t.markup(r#"<Frame w=100 h=200/><Frame x=180 y=0 w=100 h=200 hidden/>"#);
    let args = json!({"beside":ids[0],"w":100,"h":200,"screen":false});
    let first = t.run("frame.create", args.clone())[0];
    assert_eq!(t.bounds(first), Rect::new(180.0, 0.0, 100.0, 200.0));
    t.run("node.delete", json!({"ids":[first]}));
    t.markup("<Frame x=200 y=50 w=100 h=100/><Frame x=900 y=0 w=50 h=50/>");
    let second = t.run("frame.create", args)[0];
    assert_eq!(t.bounds(second), Rect::new(380.0, 0.0, 100.0, 200.0));
    assert_eq!(t.err("frame.create", json!({"beside":ids[0],"x":0})), "invalid_args");
    assert_eq!(t.err("frame.create", json!({"beside":ids[0],"wrap":[second]})), "invalid_args");
    let child = t.run("frame.create", json!({"parent":second}))[0];
    assert_eq!(t.err("frame.create", json!({"beside":child})), "invalid_args");
    assert_eq!(t.err("node.duplicate", json!({"ids":[child],"beside":true})), "invalid_args");
}

#[test]
fn placement_accounts_for_visible_spill_strokes_and_clipping() {
    for (other, skip) in [
        (r#"<Frame x=900 w=200 h=300 clip=false><Rect x=-350 y=60 w=380 h=80/></Frame>"#, true),
        (r#"<Frame x=900 w=200 h=300 clip=true><Rect x=-350 y=60 w=380 h=80/></Frame>"#, false),
        (r##"<Rect x=900 y=40 w=240 h=220 stroke="#123" strokeWeight=120 strokeAlign="outside"/>"##, true),
    ] {
        let mut t = T::new();
        let ids = t.markup(&format!("<Screen w=400 h=300/>{other}"));
        let copy = duplicate(&mut t, ids[0], "phone");
        let painted = vangogh_render::paint_bounds(&t.doc, t.doc.get(ids[1]).unwrap());
        let b = t.bounds(copy);
        assert_eq!(b.x > painted.right(), skip, "{b:?} beside {painted:?}");
        assert!(!b.intersects(&painted));
    }
}

#[test]
fn placement_measures_copied_content_beyond_the_frame() {
    let mut t = T::new();
    let source = t.markup("<Frame w=400 h=300 clip=false><Rect x=390 y=40 w=250 h=80/></Frame>")[0];
    let copy = t.run("node.duplicate", json!({"ids":[source],"beside":true}))[0];
    assert!(t.bounds(copy).x > 640.0);
    let phone = duplicate(&mut t, source, "phone");
    assert!(t.bounds(phone).x > t.bounds(copy).x + 640.0);
}

#[test]
fn explicit_screens_work_in_sections_and_plain_defaults_stay_plain() {
    let mut t = T::new();
    let section = t.markup("<Section w=2400 h=1600/>")[0];
    let plain = t.run("frame.create", json!({"parent":section,"x":15,"y":40}))[0];
    assert!(t.doc.get(plain).unwrap().screen.is_none());
    let src = duplicate(&mut t, plain, "phone");
    let next = t.run("frame.create", json!({"beside":src,"device":"phone","presetId":"iphone-16"}))[0];
    assert_eq!(t.doc.get(next).unwrap().parent, Some(section));
    assert!(t.bounds(next).x > t.bounds(src).right());
    assert_eq!(t.bounds(next).y, 40.0);
    let explicit = t.markup(&format!(r#"<Screen parent="{section}" x=1450 y=40 device="phone"/>"#))[0];
    assert_eq!(t.bounds(explicit), Rect::new(1450.0, 40.0, 393.0, 852.0));
    assert_eq!(t.doc.get(next).unwrap().screen, t.doc.get(explicit).unwrap().screen);
    let custom = t.run("frame.create", json!({"parent":section,"screen":true,"x":1900}))[0];
    assert!(t.doc.get(custom).unwrap().screen.is_some());
    assert_eq!(t.err("frame.create", json!({"parent":section,"screen":false,"device":"phone"})), "invalid_args");
    assert_eq!(t.err("frame.create", json!({"parent":next,"screen":true})), "invalid_args");
}

#[test]
fn mixed_width_instances_keep_the_earliest_usable_hole() {
    let mut t = T::new();
    let (main, ..) = t.button();
    let ids = t.markup(&format!(
        r#"<Instance component="{main}" w=80/><Instance component="{main}" w=120/>
        <Instance component="{main}" w=12/>"#
    ));
    let (a, b, c) = (t.bounds(ids[0]), t.bounds(ids[1]), t.bounds(ids[2]));
    assert!(a.right() < b.x);
    assert!(t.bounds(main).right() < c.x && c.right() < a.x);
}

#[test]
fn a_page_preset_follows_all_visible_content_level_with_the_topmost_layer() {
    let mut t = T::new();
    let args = json!({"beside":t.page(),"presetId":"iphone-16"});
    let first = t.run("frame.create", args.clone())[0];
    assert_eq!(t.bounds(first), Rect::new(0.0, 0.0, 393.0, 852.0));
    t.run("node.delete", json!({"ids":[first]}));
    t.markup("<Rect x=0 y=40 w=100 h=100/><Rect x=300 y=-20 w=50 h=50/><Rect x=2000 y=-500 w=10 h=10 hidden/>");
    let next = t.run("frame.create", args.clone())[0];
    assert_eq!(t.bounds(next), Rect::new(350.0 + 80.0, -20.0, 393.0, 852.0));
    t.markup("<Frame x=900 y=1600 w=400 h=300 clip=false><Rect x=390 y=40 w=250 h=80/></Frame>");
    let last = t.run("frame.create", args)[0];
    assert_eq!(t.bounds(last), Rect::new(1540.0 + 80.0, -20.0, 393.0, 852.0));
}
