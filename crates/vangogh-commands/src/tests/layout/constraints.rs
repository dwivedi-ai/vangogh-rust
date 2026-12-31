//! Creation and resize paths must agree on resolved boxes. T::run also
//! verifies invariants, undo, and replay after each command.
use super::*;
use crate::layout_markup::outline_attrs;

#[test]
fn plain_frames_and_custom_screen_contents_keep_authored_geometry() {
    for parent in [
        "<Frame w=400 h=300/>",
        "<Screen w=400 h=300/>",
        r#"<Screen device="phone" w=400 h=300/>"#, // the user sees a custom width
    ] {
        let mut t = T::new();
        let f = t.markup(parent)[0];
        let m = t.run("markup.apply", json!({"parent": f, "markup": "<Rect x=40 y=216 w=320 h=40/>"}))[0];
        let r = t.rect(f, 40., 216., 320., 40.);
        t.run("node.resize", json!({"ids":[f], "w":500, "h":400}));
        for id in [m, r] {
            assert_eq!(t.node(id).constraints, None, "{parent}");
            assert_eq!(t.rel(id), (40., 216., 320., 40.), "{parent}");
        }
        t.assert_laid_out();
    }
}

#[test]
fn device_screen_pins_are_shared_visible_and_overridable() {
    let mut t = T::new();
    let f = t.run("frame.create", json!({"presetId":"iphone-16", "h":300}))[0];
    let direct = t.rect(f, 40., 216., 313., 40.);
    let frame = t.frame(f, 40., 216., 313., 40.);
    let text = t.run("text.create", json!({"parent":f, "x":40, "y":216, "w":313, "h":40, "characters":"Go"}))[0];
    let label = t.run("markup.apply", json!({"parent":f, "markup":"<Text x=40 y=216 w=313 h=40>Go</Text>"}))[0];
    assert_eq!(t.node(label).text.as_ref().unwrap().resize, TextResize::Fixed);
    assert_eq!(t.rel(label), t.rel(text));
    let markup = t.run("markup.apply", json!({"parent":f, "markup":"<Rect x=40 y=216 w=313 h=40/>"}))[0];
    let pinned = t.run(
        "markup.apply",
        json!({"parent":f,
        "markup":r#"<Rect x=40 y=216 w=313 h=40 constraints="left top"/>"#}),
    )[0];
    let nested = t.rect(frame, 0., 0., 313., 40.);
    for id in [direct, frame, text, label, markup] {
        assert!(outline_attrs(&t.doc, t.node(id)).contains(r#"constraints="leftRight bottom""#));
    }
    t.run("node.setConstraints", json!({"ids":[direct], "horizontal":"min", "vertical":"min"}));
    t.run("node.resize", json!({"ids":[f], "w":500, "h":400}));
    for id in [frame, text, label, markup] {
        assert_eq!(t.rel(id), (40., 316., 420., 40.));
    }
    for id in [direct, pinned] {
        assert_eq!(t.rel(id), (40., 216., 313., 40.));
    }
    assert_eq!(t.rel(nested), (0., 0., 313., 40.));
    t.assert_laid_out();
}

#[test]
fn new_children_use_the_final_screen_size_even_when_the_parent_patch_follows() {
    for order in ["nested", "before", "after", "separate"] {
        let mut t = T::new();
        let f = t.markup(r#"<Screen device="phone" w=400 h=300/>"#)[0];
        let child = format!(r#"<Rect parent="{f}" x=40 y=316 w=313 h=40/>"#);
        let patch = format!(r#"<Screen id="{f}" w=393 h=400/>"#);
        match order {
            "nested" => t.markup(&format!(r#"<Screen id="{f}" w=393 h=400>{child}</Screen>"#)),
            "before" => t.markup(&format!("{child}{patch}")),
            "after" => t.markup(&format!("{patch}{child}")),
            _ => {
                t.markup(&patch);
                t.markup(&child)
            }
        };
        let id = t.doc.children(f)[0];
        assert_eq!(t.rel(id), (40., 316., 313., 40.));
        t.run("node.resize", json!({"ids":[f], "w":600, "h":500}));
        assert_eq!(t.rel(id), (40., 416., 520., 40.), "{order}");
        t.assert_laid_out();
    }
}

#[test]
fn contradictory_device_and_preset_are_rejected_on_both_routes() {
    let mut t = T::new();
    let why = t.error("frame.create", json!({"device":"desktop","presetId":"iphone-16"}));
    let markup = t.markup_err(r#"<Frame/><Screen device="desktop" preset="iphone-16"/>"#);
    assert!(markup.contains("line 1") && markup.contains(&why.message), "{markup}");
    assert!(t.doc.children(t.page()).is_empty());
}

fn footer() -> (T, NodeId, NodeId, NodeId) {
    let mut t = T::new();
    let f = t.markup(
        r#"<Frame w=400 h=300>
        <Frame x=40 y=216 w=320 h=40 constraints="leftRight bottom">
            <Rect x=292 y=10 w=16 h=20 constraints="right top"/>
        </Frame>
    </Frame>"#,
    )[0];
    let child = t.doc.children(f)[0];
    let badge = t.doc.children(child)[0];
    (t, f, child, badge)
}

#[test]
fn markup_resize_reaches_descendants_and_preserves_unrelated_edits() {
    for operation in ["resize", "geometry", "markup", "style"] {
        let (mut t, f, child, badge) = footer();
        match operation {
            "resize" => t.run("node.resize", json!({"ids":[f],"w":500,"h":400})),
            "geometry" => t.run("node.setGeometry", json!({"items":[{"id":f,"size":{"w":500,"h":400}}]})),
            "markup" => t.markup(&format!(r#"<Frame id="{f}" w=500 h=400/>"#)),
            _ => t.markup(&format!(r##"<Frame id="{f}" w=500 h=400><Frame id="{child}" fill="#49376F"/></Frame>"##)),
        };
        assert_eq!(t.rel(child), (40., 316., 420., 40.), "{operation}");
        assert_eq!(t.rel(badge), (392., 10., 16., 20.), "{operation}");
        if operation == "style" {
            assert_eq!(t.node(child).fills, vec![Paint::solid(Color::from_hex("#49376F").unwrap())]);
        }
        t.assert_laid_out();
    }
}

#[test]
fn explicit_geometry_wins_per_field_and_nested_resizes_use_the_final_parent() {
    for order in ["nested", "before", "after"] {
        let (mut t, f, child, badge) = footer();
        let patch = format!(r#"<Frame id="{f}" w=500 h=400/>"#);
        let inner = format!(r#"<Frame id="{child}" w=360 h=60><Rect id="{badge}" y=16/></Frame>"#);
        match order {
            "nested" => t.markup(&format!(r#"<Frame id="{f}" w=500 h=400>{inner}</Frame>"#)),
            "before" => t.markup(&format!("{inner}{patch}")),
            _ => t.markup(&format!("{patch}{inner}")),
        };
        // The taller button retains its 44 px bottom inset.
        assert_eq!(t.rel(child), (40., 296., 360., 60.), "{order}");
        assert_eq!(t.rel(badge), (332., 16., 16., 20.), "{order}");
        t.assert_laid_out();
    }
}

#[test]
fn multi_selection_resolves_each_descendant_once_in_either_order() {
    for command in ["node.resize", "node.setGeometry", "markup.apply"] {
        for child_first in [false, true] {
            let (mut t, f, child, badge) = footer();
            let ids = if child_first { [child, f] } else { [f, child] };
            let args = match command {
                "node.resize" => json!({"ids":ids,"w":500}),
                "node.setGeometry" => {
                    json!({"items": ids.map(|id| json!({"id":id,"size":{"w":500, "h":if id==f {300} else {40}}}))})
                }
                _ => json!({"markup":ids.map(|id| format!(r#"<Frame id="{id}" w=500/>"#)).join("")}),
            };
            t.run(command, args);
            assert_eq!(t.rel(child), (40., 216., 500., 40.), "{command}");
            assert_eq!(t.rel(badge), (472., 10., 16., 20.), "{command}");
            t.assert_laid_out();
        }
    }
}

#[test]
fn set_geometry_keeps_an_explicit_transform_and_honors_ignore_constraints() {
    for ignore in [false, true] {
        let (mut t, f, child, badge) = footer();
        t.run(
            "node.setGeometry",
            json!({"ignoreConstraints":ignore, "items":[
                {"id":child,"transform":{"a":1,"b":0,"c":0,"d":1,"e":24,"f":180}},
                {"id":f,"size":{"w":500,"h":400}}
            ]}),
        );
        let width = if ignore { 320. } else { 420. };
        assert_eq!(t.rel(child), (24., 180., width, 40.));
        assert_eq!(t.rel(badge).0, width - 28.);
        t.assert_laid_out();
    }
}

#[test]
fn explicit_unchanged_coordinates_and_changed_constraints_both_override_inference() {
    for (attrs, expected) in [
        ("y=216", (40., 216., 420., 40.)),
        ("w=320", (40., 316., 320., 40.)),
        ("x=24 h=60", (24., 296., 420., 60.)),
        (r#"constraints="left top""#, (40., 216., 320., 40.)),
        (r#"constraints="right bottom""#, (140., 316., 320., 40.)),
    ] {
        let (mut t, f, child, badge) = footer();
        t.markup(&format!(r#"<Frame id="{f}" w=500 h=400><Frame id="{child}" {attrs}/></Frame>"#));
        assert_eq!(t.rel(child), expected, "{attrs}");
        assert_eq!(t.rel(badge).0, expected.2 - 28., "{attrs}");
        t.assert_laid_out();
    }
}

#[test]
fn a_resized_child_keeps_its_visible_edge_pins_under_rotation() {
    for degrees in [0, 45, 180] {
        let mut t = T::new();
        let parent = t.markup(&format!(
            r#"<Frame w=300 h=200>
            <Rect x=210 y=120 w=60 h=60 rotation={degrees} constraints="right bottom"/>
        </Frame>"#
        ))[0];
        let child = t.doc.children(parent)[0];
        let before = t.bounds(child);
        t.markup(&format!(r#"<Frame id="{parent}" w=400 h=300/><Rect id="{child}" w=120 h=120/>"#));
        let after = t.bounds(child);
        assert!((after.right() - before.right() - 100.).abs() < 1e-8, "{degrees}");
        assert!((after.bottom() - before.bottom() - 100.).abs() < 1e-8, "{degrees}");
        assert_eq!(t.node(child).size, Size::new(120., 120.));
        t.assert_laid_out();
    }
}

#[test]
fn a_bottom_pinned_caption_stays_pinned_after_wrapping() {
    for layout in ["", r#"layout="vertical""#] {
        let mut t = T::new();
        let f=t.markup(&format!(r#"<Frame w=300 h=200 {layout}>
            <Text absolute x=30 y=120 w=240 size=16 constraints="leftRight bottom">Review assigned tasks before publishing to the team.</Text>
        </Frame>"#))[0];
        let id = t.doc.children(f)[0];
        let before = t.bounds(id);
        t.run("node.resize", json!({"ids":[f],"w":190}));
        let after = t.bounds(id);
        assert!(after.h > before.h);
        assert_eq!((after.w, after.bottom()), (130., before.bottom()));
        t.assert_laid_out();
    }
}

#[test]
fn stretch_respects_minimum_and_maximum_dimensions_in_free_frames() {
    for (width, expected) in [(220, 130.), (460, 260.)] {
        let mut t = T::new();
        let f = t.markup(
            r#"<Frame w=300 h=200>
            <Rect x=60 y=30 w=180 h=24 minW=130 maxW=260 constraints="leftRight top"/>
        </Frame>"#,
        )[0];
        let id = t.doc.children(f)[0];
        t.run("node.resize", json!({"ids":[f],"w":width}));
        assert_eq!(t.rel(id), (60., 30., expected, 24.));
        t.assert_laid_out();
    }
}

#[test]
fn a_filling_parent_cannot_stretch_a_variable_dimension() {
    let mut t = T::new();
    let token = t.run("variable.create", json!({"name":"side","type":"float","value":60}))[0];
    let f = t.markup(
        r#"<Frame layout="vertical" w=300 h=200>
        <Frame w=fill h=fill>
            <Rect x=210 y=120 w="{side}" h="{side}" constraints="leftRight topBottom"/>
        </Frame>
    </Frame>"#,
    )[0];
    let panel = t.doc.children(f)[0];
    let id = t.doc.children(panel)[0];
    t.run("node.resize", json!({"ids":[f],"w":400,"h":300}));
    assert_eq!(t.rel(panel), (0., 0., 400., 300.));
    assert_eq!(t.node(id).size, Size::new(60., 60.));
    t.run("variable.setValue", json!({"id":token,"value":30}));
    assert_eq!(t.node(id).size, Size::new(30., 30.));
    t.assert_laid_out();
}

#[test]
fn indirect_parent_resize_preserves_explicit_axes_for_only_that_edit() {
    for (pins, attrs, expected) in [
        ("leftRight topBottom", "w=120 h=120", (210., 120., 120., 120.)),
        ("leftRight topBottom", "w=60", (210., 120., 60., 160.)),
        ("leftRight topBottom", "w=110", (210., 120., 110., 160.)),
        ("right bottom", "x=210", (210., 220., 60., 60.)),
        ("right bottom", "w=120 h=120", (250., 160., 120., 120.)),
    ] {
        let mut t = T::new();
        let f = t.markup(&format!(
            r#"<Frame layout="vertical" w=300 h=200>
            <Frame w=300 h=200 sizingH="fill" sizingV="fill">
                <Rect x=210 y=120 w=60 h=60 constraints="{pins}"/>
            </Frame>
        </Frame>"#
        ))[0];
        let panel = t.doc.children(f)[0];
        let id = t.doc.children(panel)[0];
        t.markup(&format!(r#"<Rect id="{id}" {attrs}/><Frame id="{f}" w=400 h=300/>"#));
        assert_eq!(t.rel(id), expected, "{pins} {attrs}");
        t.assert_laid_out();
        t.run("node.resize", json!({"ids":[f],"w":415,"h":320}));
        let (x, y, w, h) = expected;
        let next = if pins == "right bottom" { (x + 15., y + 20., w, h) } else { (x, y, w + 15., h + 20.) };
        assert_eq!(t.rel(id), next, "{pins} {attrs}");
        t.assert_laid_out();
    }
}

#[test]
fn only_absolute_children_of_a_flow_are_resized_by_constraints() {
    let mut t = T::new();
    let f = t.markup(
        r#"<Frame layout="vertical" w=200 h=100>
        <Rect w=fill h=20 constraints="right bottom"/>
        <Rect absolute x=172 y=72 w=20 h=20 constraints="right bottom"/>
    </Frame>"#,
    )[0];
    let ids = t.doc.children(f).to_vec();
    t.markup(&format!(r#"<Frame id="{f}" w=300 h=200/>"#));
    assert_eq!(t.rel(ids[0]), (0., 0., 300., 20.));
    assert_eq!(t.rel(ids[1]), (272., 172., 20., 20.));
    t.assert_laid_out();
}

#[test]
fn parent_layout_and_child_sizing_use_one_final_state_in_any_order() {
    for order in ["nested", "before", "after"] {
        let mut t = T::new();
        let f = t.markup("<Frame w=200 h=150><Rect w=50 h=20/><Rect w=40 h=20/></Frame>")[0];
        let ids = t.doc.children(f).to_vec();
        let patch = |outer: &str, inner: &str| {
            let parent = format!(r#"<Frame id="{f}" {outer}"#);
            let child = format!(r#"<Rect id="{}" {inner}/>"#, ids[0]);
            match order {
                "nested" => format!("{parent}>{child}</Frame>"),
                "before" => format!("{child}{parent}/>"),
                _ => format!("{parent}/>{child}"),
            }
        };
        t.markup(&patch(r#"layout="horizontal" w=250"#, "w=fill"));
        assert_eq!(t.node(ids[0]).layout.unwrap().sizing_h, Sizing::Fill);
        assert_eq!(t.rel(ids[0]).2, 210.);
        t.markup(&format!(r#"<Rect id="{}" absolute/>"#, ids[1]));
        let remove = r#"layout="none" w=300"#;
        assert!(t.markup_err(&patch(remove, "w=fill")).contains("isn't inside auto layout"));
        t.markup(&patch(remove, "minW=50"));
        let item = t.node(ids[0]).layout.unwrap();
        assert_eq!((item.sizing_h, item.min_w), (Sizing::Fixed, Some(50.)));
        assert_eq!(t.node(ids[1]).layout, None);
        t.assert_laid_out();
    }
}

#[test]
fn a_new_binding_and_an_explicit_size_on_the_other_axis_compose() {
    let mut t = T::new();
    let width = t.run("variable.create", json!({"name":"width","type":"float","value":50}))[0];
    let high = t.run("variable.create", json!({"name":"high","type":"float","value":35}))[0];
    let r = t.markup(r#"<Rect w="{width}" h=20/>"#)[0];
    t.markup(&format!(r#"<Rect id="{r}" w=150 h="{{high}}"/>"#));
    assert_eq!(t.rel(r), (0., 0., 150., 35.));
    t.run("variable.setValue", json!({"id":width,"value":65}));
    t.run("variable.setValue", json!({"id":high,"value":45}));
    assert_eq!(t.rel(r), (0., 0., 150., 45.));
    t.assert_laid_out();
}

#[test]
fn group_resize_scales_the_contents_and_invalid_patches_are_atomic() {
    let mut t = T::new();
    let g = t.markup(r#"<Group><Rect w=20 h=10/><Rect x=40 y=20 w=10 h=10/></Group>"#)[0];
    let ids = t.doc.children(g).to_vec();
    t.markup_err(&format!(r#"<Group id="{g}" w=100 h=60><Rect id="{}" w=-1/></Group>"#, ids[0]));
    t.markup(&format!(r#"<Group id="{g}" w=100 h=60/>"#));
    assert_eq!(t.rel(g), (0., 0., 100., 60.));
    assert_eq!(t.rel(ids[0]), (0., 0., 40., 20.));
    assert_eq!(t.rel(ids[1]), (80., 40., 20., 20.));
    t.assert_laid_out();
}

#[test]
fn dormant_frame_pins_do_not_drop_the_other_axis_of_a_group_scale() {
    let mut t = T::new();
    let g = t.markup(
        r#"<Group>
            <Rect w=20 h=10 constraints="leftRight bottom"/>
            <Rect x=30 y=15 w=10 h=10 constraints="right bottom"/>
        </Group>"#,
    )[0];
    let ids = t.doc.children(g).to_vec();
    t.markup(&format!(r#"<Group id="{g}" w=80 h=50/><Rect id="{}" w=30/><Rect id="{}" x=50/>"#, ids[0], ids[1]));
    assert_eq!(t.rel(ids[0]), (0., 0., 30., 20.));
    assert_eq!(t.rel(ids[1]), (50., 30., 20., 20.));
    t.assert_laid_out();
}

#[test]
fn parent_resize_preserves_bound_axes_and_later_variable_edits() {
    for markup in [false, true] {
        let mut t = T::new();
        let token = t.run("variable.create", json!({"name":"side","type":"float","value":40}))[0];
        let f = t.markup(
            r#"<Frame w=200 h=200>
            <Rect w="{side}" h=40 constraints="leftRight topBottom"/>
            <Rect w=40 h="{side}" constraints="leftRight topBottom"/>
        </Frame>"#,
        )[0];
        let ids = t.doc.children(f).to_vec();
        if markup {
            t.markup(&format!(r#"<Frame id="{f}" w=300 h=300/>"#));
        } else {
            t.run("node.resize", json!({"ids":[f],"w":300,"h":300}));
        }
        assert_eq!(t.rel(ids[0]), (0., 0., 40., 140.));
        assert_eq!(t.rel(ids[1]), (0., 0., 140., 40.));
        t.run("variable.setValue", json!({"id":token, "value":60}));
        assert_eq!(t.rel(ids[0]), (0., 0., 60., 140.));
        assert_eq!(t.rel(ids[1]), (0., 0., 140., 60.));
        // Deliberate edits to the bound dimension still detach it.
        t.markup(&format!(r#"<Rect id="{}" w=80/>"#, ids[0]));
        assert!(t.node(ids[0]).bound_variables.is_none());
        t.assert_laid_out();
    }
}

#[test]
fn numeric_text_patches_wrap_or_fix_the_box_like_direct_resize() {
    for (attrs, args, mode) in [
        ("w=100", json!({"w":100}), TextResize::AutoHeight),
        ("h=48", json!({"h":48}), TextResize::Fixed),
        ("w=110 h=170", json!({"w":110, "h":170}), TextResize::Fixed),
    ] {
        let mut t = T::new();
        let text = "<Text size=16>Flowers grow in spring and summer.</Text>";
        let direct = t.markup(text)[0];
        let patch = t.markup(text)[0];
        let mut args = args;
        args["ids"] = json!([direct]);
        t.run("node.resize", args);
        t.markup(&format!(r#"<Text id="{patch}" {attrs}/>"#));
        assert_eq!(t.node(patch).text.as_ref().unwrap().resize, mode, "{attrs}");
        assert_eq!(t.node(patch).size, t.node(direct).size, "{attrs}");
        t.markup(&format!(r#"<Text id="{patch}" w=80 resize="autoWidth"/>"#));
        assert_eq!(t.node(patch).text.as_ref().unwrap().resize, TextResize::AutoWidth);
        t.assert_laid_out();
    }
}

mod replay;

#[test]
fn bound_frames_and_explicit_children_use_the_original_pin_distances() {
    let mut t = T::new();
    let token = t.run("variable.create", json!({"name":"width","type":"float","value":150}))[0];
    let f = t.markup(
        r#"<Frame w="{width}" h=100>
        <Rect x=-30 y=10 w="{width}" h=20 constraints="right top"/>
        <Rect x=90 y=40 w=30 h=20 constraints="right top"/>
    </Frame>"#,
    )[0];
    let ids = t.doc.children(f).to_vec();
    t.run("variable.setValue", json!({"id":token,"value":220}));
    assert_eq!(t.rel(ids[0]), (-30., 10., 220., 20.));
    assert_eq!(t.rel(ids[1]), (160., 40., 30., 20.));
    let other = t.markup(r#"<Frame w=300 h=100><Rect x=90 w=100 h=20 constraints="leftRight top"/></Frame>"#)[0];
    let c = t.doc.children(other)[0];
    t.markup(&format!(r#"<Frame id="{other}" w="{{width}}"/><Rect id="{c}" w=100/>"#));
    assert_eq!(t.rel(other).2, 220.);
    assert_eq!(t.rel(c).2, 100.);
    t.run("variable.setValue", json!({"id":token,"value":270}));
    assert_eq!(t.rel(c).2, 150.);
    t.assert_laid_out();
}

#[test]
fn independent_child_resize_keeps_its_size_and_places_its_own_children() {
    let mut t = T::new();
    let f = t.markup(
        r#"<Frame w=300 h=200>
        <Frame w=200 h=150><Rect x=160 y=20 w=20 h=20 constraints="right top"/></Frame>
        <Rect x=240 y=30 w=20 h=20 constraints="right top"/>
    </Frame>"#,
    )[0];
    let inner = t.doc.children(f)[0];
    let rect = t.doc.children(inner)[0];
    t.markup(&format!(r#"<Frame id="{inner}" w=250/><Frame id="{f}" w=400/>"#));
    assert_eq!(t.rel(inner).2, 250.);
    assert_eq!(t.rel(rect).0, 210.);
    assert_eq!(t.rel(t.doc.children(f)[1]).0, 340.);
    t.assert_laid_out();
}

#[test]
fn a_manual_resize_leaves_unaffected_limits_dormant() {
    let mut t = T::new();
    let f = t.markup(
        r#"<Frame w=300 h=200 minW=600>
        <Rect x=130 y=100 w=30 h=25 minW=90 constraints="right bottom"/>
        <Rect w=30 h=25 minW=90/>
        <Frame w=80 h=70><Rect w=40 h=20 minW=70 constraints="leftRight top"/></Frame>
    </Frame>"#,
    )[0];
    let ids = t.doc.children(f).to_vec();
    t.run("node.resize", json!({"ids":[f],"w":400,"h":300}));
    assert_eq!(t.rel(f).2, 400.);
    assert_eq!(t.rel(ids[0]), (230., 200., 30., 25.));
    assert_eq!(t.rel(ids[1]).2, 30.);
    assert_eq!(t.rel(t.doc.children(ids[2])[0]).2, 40.);
    t.assert_laid_out();
}

#[test]
fn resizing_an_ancestor_and_editing_text_keep_the_original_caption_inset() {
    let mut t = T::new();
    let f = t.markup(
        r#"<Frame w=220 h=100><Text x=10 y=65 w=200 size=16 constraints="leftRight bottom">Hi.</Text></Frame>"#,
    )[0];
    let c = t.doc.children(f)[0];
    let (_, y, _, h) = t.rel(c);
    t.markup(&format!(r#"<Frame id="{f}" h=185/><Text id="{c}">Check this content across multiple lines. Now, press continue to set up your account.</Text>"#));
    let (_, new_y, _, new_h) = t.rel(c);
    assert!(new_h > h);
    assert_eq!(185. - new_y - new_h, 100. - y - h);
    t.assert_laid_out();
}

#[test]
fn a_same_value_binding_invalidates_the_cached_child_size() {
    let mut t = T::new();
    let token = t.run("variable.create", json!({"name":"width","type":"float","value":80}))[0];
    let f = t.markup(
        r#"<Frame w=200 h=100 layout="vertical"><Frame w=fill h=80>
        <Rect w=80 h=20 constraints="leftRight top"/>
    </Frame></Frame>"#,
    )[0];
    let c = t.doc.children(t.doc.children(f)[0])[0];
    t.run("variable.bind", json!({"ids":[c],"path":"size.w","variable":token}));
    t.run("node.resize", json!({"ids":[f],"w":300}));
    assert_eq!(t.rel(c).2, 80.);
    t.run("variable.unbind", json!({"ids":[c]}));
    t.run("node.resize", json!({"ids":[f],"w":320}));
    assert_eq!(t.rel(c).2, 100.);
    t.assert_laid_out();
}

#[test]
fn changing_flow_padding_and_one_child_axis_preserves_the_other_pins() {
    for (attrs, expected) in [("w=60", (60., 20.)), ("w=45", (45., 20.)), ("h=60", (20., 60.)), ("h=45", (20., 45.))] {
        let mut t = T::new();
        let f = t.markup(
            r#"<Frame w=300 h=200 layout="vertical">
            <Frame sizingH="fill" sizingV="fill" w=300 h=200>
                <Rect x=170 y=100 w=60 h=60 constraints="leftRight topBottom"/>
            </Frame>
        </Frame>"#,
        )[0];
        let c = t.doc.children(t.doc.children(f)[0])[0];
        t.markup(&format!(r#"<Rect id="{c}" {attrs}/><Frame id="{f}" padding=20/>"#));
        assert_eq!(t.rel(c), (170., 100., expected.0, expected.1));
        t.assert_laid_out();
    }
}

#[test]
fn both_creation_paths_start_with_the_same_look() {
    let p = |t: &T| t.page().to_string();
    let cases = [
        ("<Frame x=0 y=0 w=400 h=300/>", "frame.create", json!({"x":0, "y":0, "w":400, "h":300})),
        ("<Screen x=0 y=0 w=400 h=300/>", "frame.create", json!({"x":0, "y":0, "w":400, "h":300, "screen":true})),
        ("<Rect x=0 y=0 w=10 h=10/>", "shape.createRectangle", json!({"x":0, "y":0, "w":10, "h":10})),
        ("<Ellipse x=0 y=0 w=10 h=10/>", "shape.createEllipse", json!({"x":0, "y":0, "w":10, "h":10})),
        ("<Polygon x=0 y=0 w=10 h=10/>", "shape.createPolygon", json!({"x":0, "y":0, "w":10, "h":10})),
        ("<Star x=0 y=0 w=10 h=10/>", "shape.createStar", json!({"x":0, "y":0, "w":10, "h":10})),
        ("<Text x=0 y=0>Go</Text>", "text.create", json!({"x":0, "y":0, "characters":"Go"})),
        ("<Line x1=0 y1=0 x2=100 y2=0/>", "shape.createLine", json!({"x1":0, "y1":0, "x2":100, "y2":0})),
        ("<Section x=0 y=0 w=400 h=300/>", "section.create", json!({"x":0, "y":0, "w":400, "h":300})),
        (
            r#"<Vector x=0 y=0 d="M0 0 L40 0 L20 30 Z"/>"#,
            "shape.createVector",
            json!({"x":0, "y":0, "path":"M0 0 L40 0 L20 30 Z"}),
        ),
    ];
    for (markup, command, mut args) in cases {
        let (mut a, mut b) = (T::new(), T::new());
        let m = a.run("markup.apply", json!({"parent": p(&a), "markup": markup}))[0];
        args["parent"] = json!(p(&b));
        let c = b.run(command, args)[0];
        let (m, c) = (a.node(m), b.node(c));
        let look = |n: &Node| {
            (n.fills.clone(), n.strokes.clone(), n.stroke_weight, n.screen.is_some(), n.size, n.clips_content)
        };
        assert_eq!(look(m), look(c), "{markup} and {command}");
    }
}

#[test]
fn both_creation_paths_say_which_constraints_they_inferred() {
    let mut t = T::new();
    let f = t.run("frame.create", json!({"presetId":"iphone-16"}))[0];
    let plan = |t: &mut T, name: &str, args| {
        let mut ctx = crate::CommandCtx::new(&t.doc, &mut t.ids, vangogh_doc::Actor::System);
        t.reg.plan(&mut ctx, name, args).unwrap().warnings
    };
    let bar = json!({"parent": f, "x":40, "y":780, "w":313, "h":40});
    let markup = json!({"parent": f, "markup": "<Rect x=40 y=780 w=313 h=40/><Rect x=8 y=8 w=20 h=20/>"});
    for warnings in [plan(&mut t, "shape.createRectangle", bar), plan(&mut t, "markup.apply", markup)] {
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].contains("leftRight bottom") && warnings[0].contains("Set constraints"), "{warnings:?}");
        assert!(!warnings[0].contains("left top"), "only what differs from the default: {warnings:?}");
    }
    // Slices too: an export area pinned like the layers it frames.
    let slice = json!({"parent": f, "x":40, "y":780, "w":313, "h":40});
    let slice_markup = json!({"parent": f, "markup": "<Slice x=40 y=780 w=313 h=40/>"});
    for warnings in [plan(&mut t, "slice.create", slice), plan(&mut t, "markup.apply", slice_markup)] {
        assert!(warnings.len() == 1 && warnings[0].contains("leftRight bottom"), "{warnings:?}");
    }
    // An authored constraint, or a plain frame, infers nothing.
    let pinned = json!({"parent": f, "markup": r#"<Rect x=40 y=780 w=313 h=40 constraints="left top"/>"#});
    assert!(plan(&mut t, "markup.apply", pinned).is_empty());
    let plain = t.frame(t.page(), 1000., 0., 393., 852.);
    assert!(
        plan(&mut t, "shape.createRectangle", json!({"parent": plain, "x":40, "y":780, "w":313, "h":40})).is_empty()
    );
}
