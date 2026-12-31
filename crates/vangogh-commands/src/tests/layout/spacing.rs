use super::*;
use crate::layout_markup::outline_attrs;

const CELLS: &str = "<Rect w=40 h=20/><Rect w=40 h=20/><Rect w=40 h=20/><Rect w=40 h=20/>";

#[test]
fn fractional_tracks_and_gaps_round_trip_without_moving_children() {
    let mut t = T::new();
    for settings in [
        r#"layout="grid" columns="1.123fr 63.375px" columnGap=7.125 rowGap=9.625"#,
        r#"layout="horizontal" wrap gap=7.125 crossGap=9.625"#,
    ] {
        let id = t.markup(&format!(r#"<Frame w=201 h=117 {settings}>{CELLS}</Frame>"#))[0];
        let attrs = outline_attrs(&t.doc, t.node(id));
        assert!(t.markup_err(&format!(r#"<Frame id="{id}"{attrs}/>"#)).contains("nothing to change"), "{attrs}");
    }
}

#[test]
fn incompatible_requests_are_atomic_and_name_the_setting() {
    let mut t = T::new();
    let stack = t.markup(r#"<Frame layout="horizontal" w=100 h=110/>"#)[0];
    let vertical = t.markup(r#"<Frame layout="vertical" w=100 h=110/>"#)[0];
    let grid = t.markup(r#"<Frame layout="grid" w=100 h=110/>"#)[0];
    for (id, name, value) in [
        (grid, "wrap", json!(true)),
        (grid, "wrap", json!(false)),
        (grid, "wrapAlign", json!("spaceBetween")),
        (grid, "crossGap", json!(8)),
        (grid, "mainAlign", json!("spaceBetween")),
        (grid, "crossAlign", json!("baseline")),
        (vertical, "crossAlign", json!("baseline")),
        (stack, "crossGap", json!(12)),
        (stack, "wrapAlign", json!("center")),
        (stack, "columnGap", json!(4)),
        (stack, "rowGap", json!(9)),
        (stack, "columns", json!(2)),
        (stack, "rows", json!(2)),
        (grid, "columns", json!(0)),
        (grid, "rows", json!(257)),
    ] {
        let failure = t.error("autoLayout.set", json!({"ids":[id],name:value,"padding":5}));
        assert_eq!(failure.code, "invalid_args");
        assert!(failure.message.contains(name), "{name}: {}", failure.message);
        let issue = t.markup_err(&format!(r#"<Frame id="{id}" {name}={value} padding=5/>"#));
        assert!(issue.contains(name) && issue.contains("column"), "{name}: {issue}");
    }
    assert_eq!(t.err("autoLayout.set", json!({"ids":[stack],"grid":{"rowGap":4}})), "invalid_args");
    assert_eq!(t.err("autoLayout.set", json!({"ids":[stack,grid],"wrap":true})), "invalid_args");
    let free = t.markup("<Frame w=120 h=100/>")[0];
    assert_eq!(t.err("autoLayout.add", json!({"ids":[free],"mode":"grid","wrap":true})), "invalid_args");
    assert!(t.markup_err(r#"<Frame layout="grid" crossGap=9/>"#).contains("crossGap"));
}

#[test]
fn grid_preserves_the_stack_and_only_exposes_active_settings() {
    for direct in [false, true] {
        let mut t = T::new();
        let token = t.run("variable.create", json!({"name":"lines","type":"float","value":7}))[0];
        let f = t.markup(&format!(r#"<Frame w=100 h=120 layout="horizontal" wrap gap=9 crossGap="{{lines}}" mainAlign="spaceBetween" wrapAlign="spaceBetween" crossAlign="baseline">{CELLS}</Frame>"#))[0];
        let stack = t.al(f).clone();
        let row = t.doc.children(f)[2];
        let initial = t.rel(row);
        if direct {
            t.run("autoLayout.set", json!({"ids":[f],"mode":"grid","gap":10}));
        } else {
            t.markup(&format!(r#"<Frame id="{f}" layout="grid" gap=10/>"#));
        }
        assert_eq!(t.rel(row).1, 30.);
        let attrs = outline_attrs(&t.doc, t.node(f));
        assert!(attrs.contains("columnGap=10 rowGap=10"), "{attrs}");
        for dormant in ["wrap", "crossGap", "spaceBetween", "baseline"] {
            assert!(!attrs.contains(dormant), "{attrs}");
        }
        assert!(t.markup_err(&format!(r#"<Frame id="{f}"{attrs}/>"#)).contains("nothing to change"));
        t.run("variable.setValue", json!({"id":token,"value":11}));
        assert_eq!(t.rel(row).1, 30.);
        assert_eq!(t.al(f).cross_gap, 11.);
        t.run("autoLayout.set", json!({"ids":[f],"mode":"horizontal"}));
        let restored = t.al(f);
        assert_eq!(restored, &AutoLayout { cross_gap: 11., grid: restored.grid.clone(), ..stack });
        assert_eq!(t.rel(row), initial);
        t.assert_laid_out();
    }
}

#[test]
fn numeric_line_gap_uses_fixed_spacing_and_explicit_distribution_retains_a_minimum() {
    for direct in [false, true] {
        let mut t = T::new();
        let f = t.markup(&format!(
            r#"<Frame w=100 h=120 layout="horizontal" wrap gap=10 crossGap=7 wrapAlign="spaceBetween">{CELLS}</Frame>"#
        ))[0];
        let row = t.doc.children(f)[2];
        assert_eq!(t.rel(row).1, 100.);
        if direct {
            t.run("autoLayout.set", json!({"ids":[f],"crossGap":8}));
        } else {
            t.markup(&format!(r#"<Frame id="{f}" crossGap=8/>"#));
        }
        assert_eq!(t.al(f).wrap_align, MainAlign::Start);
        assert_eq!(t.rel(row).1, 28.);
        t.run("autoLayout.set", json!({"ids":[f],"wrapAlign":"spaceBetween","crossGap":12}));
        assert_eq!(t.rel(row).1, 100.);
        t.run("node.resize", json!({"ids":[f],"h":50}));
        assert_eq!(t.rel(row).1, 32.);
        t.assert_laid_out();
    }
}

#[test]
fn line_gap_binding_and_literal_edits_match_markup() {
    for direct in [false, true] {
        let mut t = T::new();
        let token = t.run("variable.create", json!({"name":"space","type":"float","value":13,"scopes":["gap"]}))[0];
        let f = t.markup(&format!(
            r#"<Frame w=100 h=120 layout="horizontal" wrap gap=10 wrapAlign="spaceBetween">{CELLS}</Frame>"#
        ))[0];
        let row = t.doc.children(f)[2];
        if direct {
            t.run("variable.bind", json!({"ids":[f],"variable":token,"path":"autoLayout.crossGap"}));
        } else {
            t.markup(&format!(r#"<Frame id="{f}" crossGap="{{space}}"/>"#));
        }
        assert_eq!(t.rel(row).1, 33.);
        t.run("variable.setValue", json!({"id":token,"value":16}));
        assert_eq!(t.rel(row).1, 36.);
        t.run("autoLayout.set", json!({"ids":[f],"crossGap":9}));
        t.run("variable.setValue", json!({"id":token,"value":24}));
        assert_eq!(t.rel(row).1, 29.);
        t.run("autoLayout.set", json!({"ids":[f],"mode":"grid"}));
        t.run("autoLayout.set", json!({"ids":[f],"mode":"horizontal","wrap":false}));
        for path in ["autoLayout.crossGap", "autoLayout.grid.rowGap", "autoLayout.grid.columnGap"] {
            assert_eq!(t.err("variable.bind", json!({"ids":[f],"variable":token,"path":path})), "invalid_args");
        }
        t.assert_laid_out();
    }
}

#[test]
fn cell_placement_uses_final_parent_mode_and_keeps_dormant_fields() {
    let mut t = T::new();
    let stack = t.markup(r#"<Frame w=240 h=100 layout="horizontal"><Rect w=40 h=20 alignSelf="baseline"/></Frame>"#)[0];
    let item = t.doc.children(stack)[0];
    assert!(outline_attrs(&t.doc, t.node(item)).contains("baseline"));
    for (k, value) in
        [("gridColumn", json!({"start":0})), ("gridRow", json!({"span":2})), ("justifySelf", json!("end"))]
    {
        assert!(t.error("node.setLayout", json!({"ids":[item], k:value})).message.contains(k));
    }
    t.markup(&format!(r#"<Rect id="{item}" gridColumn="2" gridRow="1" justifySelf="end"/><Frame id="{stack}" layout="grid" columns=2 rows="1fr" gap=8/>"#));
    let cell = outline_attrs(&t.doc, t.node(item));
    assert!(
        cell.contains("gridColumn")
            && cell.contains("gridRow")
            && cell.contains("justifySelf")
            && !cell.contains("baseline"),
        "{cell}"
    );
    assert_eq!(t.rel(item), (200., 0., 40., 20.));
    for field in ["alignSelf", "justifySelf"] {
        let failure = t.error("node.setLayout", json!({"ids":[item],field:"baseline"}));
        assert!(failure.message.contains(field), "{}", failure.message);
        assert!(t.markup_err(&format!(r#"<Rect id="{item}" {field}="baseline"/>"#)).contains(field));
    }
    t.run("node.setLayout", json!({"ids":[item],"alignSelf":"center","justifySelf":"start"}));
    assert_eq!(t.rel(item), (124., 40., 40., 20.));
    let retained = t.node(item).layout;
    t.run("autoLayout.set", json!({"ids":[stack],"mode":"horizontal"}));
    assert_eq!(t.node(item).layout, retained);
    assert_eq!(outline_attrs(&t.doc, t.node(item)), r#" alignSelf="center""#);
    t.run("autoLayout.set", json!({"ids":[stack],"mode":"grid"}));
    assert_eq!(t.rel(item), (124., 40., 40., 20.));
    t.assert_laid_out();
}

#[test]
fn gap_bindings_exit_distribution_but_explicit_minima_round_trip() {
    for direct in [false, true] {
        let mut t = T::new();
        let token = t.run("variable.create", json!({"name":"space","type":"float","value":13,"scopes":["gap"]}))[0];
        let f = t.markup(&format!(
            r#"<Frame w=100 h=120 layout="horizontal" gap="auto" wrap wrapAlign="spaceBetween">{CELLS}</Frame>"#
        ))[0];
        let child = t.doc.children(f)[1];
        let row = t.doc.children(f)[2];
        assert_eq!((t.rel(child).0, t.rel(row).1), (60., 100.));
        if direct {
            for path in ["autoLayout.gap", "autoLayout.crossGap"] {
                t.run("variable.bind", json!({"ids":[f],"path":path,"variable":token}));
            }
        } else {
            t.markup(&format!(r#"<Frame id="{f}" gap="{{space}}" crossGap="{{space}}"/>"#));
        }
        assert_eq!((t.rel(child).0, t.rel(row).1), (53., 33.));
        t.markup(&format!(r#"<Frame id="{f}" gap="{{space}}" crossGap="{{space}}" mainAlign="spaceBetween" wrapAlign="spaceBetween"/>"#));
        assert_eq!((t.rel(child).0, t.rel(row).1), (60., 100.));
        t.run("variable.setValue", json!({"id":token,"value":21}));
        assert_eq!(t.rel(child).0, 0., "changing the bound minimum reflows the wrapped stack");
        t.assert_laid_out();
    }
}

#[test]
fn binding_a_wrapped_minimum_requires_the_distributed_axis_on_every_layer() {
    let mut t = T::new();
    let token = t.run("variable.create", json!({"name":"space","type":"float","value":11,"scopes":["gap"]}))[0];
    let both = t.markup(&format!(
        r#"<Frame w=100 h=120 layout="horizontal" wrap gap=11 crossGap=11 mainAlign="spaceBetween" wrapAlign="spaceBetween">{CELLS}</Frame>"#
    ))[0];
    let main = t.markup(r#"<Frame w=100 h=120 layout="vertical" wrap gap="auto"/>"#)[0];
    let cross = t.markup(r#"<Frame w=100 h=120 layout="vertical" wrap wrapAlign="spaceBetween"/>"#)[0];
    let single = t.markup(r#"<Frame w=100 h=120 layout="horizontal" gap="auto"/>"#)[0];
    let grid = t.markup(r#"<Frame w=100 h=120 layout="grid"/>"#)[0];
    let plain = t.markup("<Rect w=10 h=10/>")[0];
    let bind = |ids: Vec<NodeId>, path: &str| json!({"ids":ids,"path":path,"variable":token,"asMinimum":true});
    for (id, path) in [
        (main, "autoLayout.crossGap"),
        (cross, "autoLayout.gap"),
        (single, "autoLayout.gap"),
        (grid, "autoLayout.gap"),
        (plain, "autoLayout.gap"),
        (both, "autoLayout.padding.left"),
    ] {
        let err = t.error("variable.bind", bind(vec![both, id], path));
        assert!(err.message.contains("asMinimum"), "{err:?}");
        assert!(t.node(both).bound_variables.is_none());
    }
    let (second, third) = (t.doc.children(both)[1], t.doc.children(both)[2]);
    t.run("variable.bind", bind(vec![both, main], "autoLayout.gap"));
    t.run("variable.bind", bind(vec![both, cross], "autoLayout.crossGap"));
    assert_eq!((t.rel(second).0, t.rel(third).1), (60., 100.));
    t.run("variable.setValue", json!({"id":token,"value":21}));
    assert_eq!(t.rel(second).0, 0.);
    t.run("variable.unbind", json!({"ids":[both],"paths":["autoLayout.gap"]}));
    t.run("variable.setValue", json!({"id":token,"value":8}));
    assert_eq!((t.al(both).gap, t.al(both).cross_gap), (21., 8.));
    assert_eq!((t.al(both).main_align, t.al(both).wrap_align), (MainAlign::SpaceBetween, MainAlign::SpaceBetween));
    t.run("variable.bind", json!({"ids":[both],"path":"autoLayout.gap","variable":token,"asMinimum":false}));
    assert_eq!(t.al(both).main_align, MainAlign::Start);
    t.run("autoLayout.set", json!({"ids":[both],"wrap":false}));
    assert_eq!(t.err("variable.bind", bind(vec![both], "autoLayout.crossGap")), "invalid_args");
}

#[test]
fn matching_minimum_bindings_read_the_active_alias_and_preserve_their_review_inputs() {
    use vangogh_doc::Draft;

    let mut t = T::new();
    let col = t.run("variable.createCollection", json!({"name":"Density","modes":["Normal","Loose"]}))[0];
    let modes = &t.node(col).variable_collection.as_ref().unwrap().modes;
    let (normal, loose) = (modes[0].mode_id, modes[1].mode_id);
    let source = t.run(
        "variable.create",
        json!({"collection":col,"name":"source","type":"float",
        "values":{normal.to_string():11.,loose.to_string():18.}}),
    )[0];
    let token = t.run(
        "variable.create",
        json!({"collection":col,"name":"token","type":"float","scopes":["gap"],
        "value":{"type":"variableAlias","id":source}}),
    )[0];
    let id = t.markup(r#"<Frame w=100 h=120 layout="horizontal" wrap gap=11 mainAlign="spaceBetween"/>"#)[0];
    let args = json!({"ids":[id],"variable":token,"path":"autoLayout.gap",
        "expectedMinimum":{"mode":"horizontal","gap":11.,"token":11.}});
    let mut contradict = args.clone();
    contradict["asMinimum"] = json!(false);
    assert_eq!(t.err("variable.bind", contradict), "invalid_args");
    let mut draft = Draft::tracked(&t.doc);
    let mut ctx = crate::CommandCtx::new(draft.view(), &mut t.ids, Actor::System);
    let plan = t.reg.plan(&mut ctx, "variable.bind", args.clone()).unwrap();
    draft.apply(plan.tx).unwrap();
    draft.finish_staging();
    let base = t.doc.clone();
    for (command, change) in [
        ("node.setMode", json!({"ids":[id],"collection":col,"mode":loose})),
        ("node.setMode", json!({"ids":[t.page()],"collection":col,"mode":loose})),
        ("variable.setValue", json!({"id":source,"mode":normal,"value":17})),
        ("autoLayout.set", json!({"ids":[id],"wrap":false})),
        ("autoLayout.set", json!({"ids":[id],"mode":"grid"})),
        ("autoLayout.set", json!({"ids":[id],"mode":"vertical"})),
        ("autoLayout.set", json!({"ids":[id],"mainAlign":"start"})),
        ("autoLayout.set", json!({"ids":[id],"mainAlign":"spaceBetween","gap":30})),
        ("variable.bind", json!({"ids":[id],"variable":source,"path":"autoLayout.gap","asMinimum":true})),
        ("node.setLocked", json!({"ids":[id],"value":true})),
    ] {
        t.doc = base.clone();
        t.run(command, change);
        let live = t.doc.document().clone();
        t.error("variable.bind", args.clone());
        assert_eq!(draft.accept(&mut t.doc, Actor::System, "bind").unwrap_err().code, "conflict", "{command}");
        assert_eq!(t.doc.document(), &live);
    }
    t.doc = base;
    t.run("autoLayout.set", json!({"ids":[id],"crossGap":17}));
    draft.accept(&mut t.doc, Actor::System, "bind gap").unwrap();
    assert_eq!(t.al(id).cross_gap, 17.);
    assert_eq!(t.al(id).main_align, MainAlign::SpaceBetween);
    assert_eq!(t.node(id).bound_variables.as_ref().unwrap()["autoLayout.gap"], token);
}

#[test]
fn grid_patch_keeps_omitted_tracks_and_bindings_and_resets_explicit_axes() {
    let mut t = T::new();
    let var = t.run("variable.create", json!({"name":"gutter","type":"float","value":12,"scopes":["gap"]}))[0];
    let id = t.markup(&format!(
        r#"<Frame w=200 h=120 layout="grid" columns="1fr 1fr" rows="1fr 1fr" gap="{{gutter}}">{CELLS}</Frame>"#
    ))[0];
    let last = t.doc.children(id)[3];
    let tracks = |t: &T| t.al(id).grid.clone().unwrap();
    let same = t.err("autoLayout.set", json!({"ids":[id],"grid":{}}));
    assert_eq!(same, "no_op");
    for name in ["crossGap", "cols", "wrap"] {
        let e = t.error("autoLayout.set", json!({"ids":[id],"grid":{name:2}}));
        assert!(e.message.contains(name), "{}", e.message);
    }
    assert_eq!(t.rel(last), (106., 66., 40., 20.));
    t.run("autoLayout.set", json!({"ids":[id],"grid":{"rowGap":7}}));
    assert_eq!(t.rel(last), (106., 63.5, 40., 20.));
    let bindings = t.node(id).bound_variables.as_ref().unwrap();
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings["autoLayout.grid.columnGap"], var);
    t.run("variable.setValue", json!({"id":var,"value":18}));
    assert_eq!(t.rel(last), (109., 63.5, 40., 20.));
    t.run("autoLayout.set", json!({"ids":[id],"grid":{"columns":[{"kind":"fixed","size":60},{"kind":"fr","fr":1}]}}));
    assert_eq!(t.rel(last), (78., 63.5, 40., 20.));
    assert_eq!(tracks(&t).rows.len(), 2);
    t.markup(&format!(r#"<Frame id="{id}" rows="none"/>"#));
    assert_eq!(t.rel(last), (78., 27., 40., 20.));
    assert!(tracks(&t).rows.is_empty());
    t.run("autoLayout.set", json!({"ids":[id],"grid":{"columns":[]}}));
    let empty = outline_attrs(&t.doc, t.node(id));
    assert!(empty.contains(r#"columns="none" rows="none""#), "{empty}");
    assert_eq!(t.rel(last), (0., 81., 40., 20.));
    assert!(t.markup_err(&format!(r#"<Frame id="{id}"{empty}/>"#)).contains("nothing to change"));
    let clone = t.markup(&format!(r#"<Frame w=200 h=120{empty}>{CELLS}</Frame>"#))[0];
    assert_eq!(t.rel(t.doc.children(clone)[3]), t.rel(last));
    let full = json!({"columns":[{"kind":"fr","fr":1}],"rows":[{"kind":"hug"}],"columnGap":0,"rowGap":0});
    t.run("autoLayout.set", json!({"ids":[id],"grid":full}));
    assert_eq!(t.rel(last), (0., 60., 40., 20.));
    assert!(t.node(id).bound_variables.is_none());
    assert_eq!((tracks(&t).columns.len(), tracks(&t).rows.len()), (1, 1));
    t.run("autoLayout.set", json!({"ids":[id],"grid":{"columnGap":3,"rowGap":4},"gap":8,"rowGap":9}));
    assert_eq!((tracks(&t).column_gap, tracks(&t).row_gap), (3., 9.));
    t.assert_laid_out();
}

#[test]
fn historical_grid_without_explicit_tracks_stays_implicit() {
    for direct in [false, true] {
        let mut t = T::new();
        let f = t.markup(&format!(r#"<Frame w=200 h=120 layout="grid">{CELLS}</Frame>"#))[0];
        let child = t.doc.children(f)[3];
        let mut stored = t.al(f).clone();
        stored.grid = None;
        stored.wrap = true;
        stored.main_align = MainAlign::SpaceBetween;
        t.doc.apply(Transaction::new(vec![Op::set(f, "autoLayout", stored)], Actor::System, "legacy")).unwrap();
        assert_eq!(t.rel(child), (0., 60., 40., 20.));
        let emitted = outline_attrs(&t.doc, t.node(f));
        assert_eq!(emitted, r#" layout="grid""#);
        assert_eq!(t.err("autoLayout.set", json!({"ids":[f],"grid":{}})), "no_op");
        assert!(t.markup_err(&format!(r#"<Frame id="{f}"{emitted}/>"#)).contains("nothing to change"));
        if direct {
            t.run("autoLayout.set", json!({"ids":[f],"mode":"horizontal"}));
            t.markup(&format!(r#"<Frame id="{f}" layout="grid"/>"#));
            assert_eq!(t.rel(child), (0., 60., 40., 20.));
            t.run("autoLayout.set", json!({"ids":[f],"rowGap":7}));
        } else {
            t.markup(&format!(r#"<Frame id="{f}" rowGap=7/>"#));
        }
        assert_eq!(t.rel(child), (0., 81., 40., 20.));
        assert!(t.al(f).wrap);
        t.assert_laid_out();
    }
}
