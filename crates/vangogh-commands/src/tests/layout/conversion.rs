//! Shift+A converts a stack without changing the design. Each successful
//! command is also undone and replayed by T::run.
use super::*;
mod review;

fn stack(positions: &[(f64, f64)]) -> (T, NodeId, Vec<NodeId>) {
    let mut t = T::new();
    let f = t.run("frame.create", json!({"screen":false,"x":100,"y":50,"w":200,"h":300}))[0];
    let rows = positions.iter().map(|&(x, y)| t.rect(f, x, y, 120.0, 20.0)).collect();
    (t, f, rows)
}

fn convert_in_place(t: &mut T, f: NodeId, ids: &[NodeId]) {
    let before: Vec<_> = ids.iter().map(|&id| t.bounds(id)).collect();
    let frame = t.bounds(f);
    assert_eq!(t.run("autoLayout.add", json!({"ids":[f]})), vec![f]);
    assert_eq!(t.bounds(f), frame);
    assert_eq!(ids.iter().map(|&id| t.bounds(id)).collect::<Vec<_>>(), before);
    t.assert_laid_out();
}

#[test]
fn signed_gap_and_subpixel_padding_survive_on_a_frame_and_on_a_selection() {
    for gap in [8.0, 8.5, -4.0] {
        for wrap in [false, true] {
            let (mut t, f, rows) = stack(&[(20.25, 10.25), (20.25, 30.25 + gap), (20.25, 50.25 + 2.0 * gap)]);
            let frame = if wrap {
                let before: Vec<_> = rows.iter().map(|&id| t.bounds(id)).collect();
                let w = t.run("autoLayout.add", json!({"ids":rows}))[0];
                assert_eq!(rows.iter().map(|&id| t.bounds(id)).collect::<Vec<_>>(), before);
                t.assert_laid_out();
                w
            } else {
                convert_in_place(&mut t, f, &rows);
                assert_eq!(t.al(f).padding.values(), [10.25, 59.75, 229.75 - 2.0 * gap, 20.25]);
                f
            };
            assert_eq!(t.al(frame).gap, gap);
        }
    }
}

#[test]
fn mixed_gaps_need_a_choice_before_any_layers_move() {
    for wrap in [false, true] {
        let (mut t, f, rows) = stack(&[(20., 10.), (20., 38.), (20., 82.)]);
        let ids = if wrap { rows.clone() } else { vec![f] };
        let error = t.error("autoLayout.add", json!({"ids":ids}));
        assert_eq!(error.code, "invalid_args");
        for detail in ["8", "24", "gap", &rows[1].to_string()] {
            assert!(error.message.contains(detail), "{}", error.message);
        }
        let frame = t.run("autoLayout.add", json!({"ids":ids,"gap":12}))[0];
        assert_eq!(t.al(frame).gap, 12.0);
        for pair in rows.windows(2) {
            assert_eq!(t.bounds(pair[1]).y - t.bounds(pair[0]).bottom(), 12.0);
        }
        t.assert_laid_out();
    }
}

#[test]
fn explicit_direction_drives_order_and_gap() {
    for (mode, order, gap) in [("vertical", [1, 0], 20.), ("horizontal", [0, 1], 40.)] {
        let mut t = T::new();
        let f = t.frame(t.page(), 0., 0., 400., 300.);
        let ids = [t.rect(f, 20., 60., 40., 20.), t.rect(f, 100., 20., 40., 20.)];
        t.run("autoLayout.add", json!({"ids":[f],"mode":mode}));
        assert_eq!(t.doc.children(f), &order.map(|i| ids[i]));
        assert_eq!(t.al(f).gap, gap);
        t.assert_laid_out();
    }
}

#[test]
fn width_variation_does_not_turn_left_aligned_rows_into_a_horizontal_stack() {
    let mut t = T::new();
    let f = t.frame(t.page(), 0., 0., 400., 300.);
    let ids = [t.rect(f, 16., 10., 20., 20.), t.rect(f, 16., 38., 350., 20.)];
    convert_in_place(&mut t, f, &ids);
    assert_eq!(t.al(f).mode, LayoutMode::Vertical);
    assert_eq!(t.al(f).gap, 8.);
}

#[test]
fn authored_indents_are_never_flattened_by_inference() {
    let (mut t, f, ids) = stack(&[(20., 10.), (28., 38.), (20., 66.)]);
    convert_in_place(&mut t, f, &ids);
    let (mut t, f, ids) = stack(&[(20., 10.), (23., 38.), (28., 66.)]);
    let err = t.error("autoLayout.add", json!({"ids":[f]}));
    assert!(err.message.contains("crossAlign") && err.message.contains(&ids[1].to_string()), "{}", err.message);
    t.run("autoLayout.add", json!({"ids":[f],"crossAlign":"start"}));
    assert_eq!(t.rel(ids[1]).0, 20.);
}

#[test]
fn negative_flow_reorders_without_flipping_the_visible_stack() {
    let (mut t, f, ids) = stack(&[(20., 42.), (20., 26.), (20., 10.)]);
    convert_in_place(&mut t, f, &ids);
    assert_eq!(t.al(f).gap, -4.);
    assert!(t.al(f).reverse_z);
    assert_eq!(t.doc.children(f), &[ids[2], ids[1], ids[0]]);
}

#[test]
fn no_visible_children_keeps_the_frame_and_layout_order() {
    let (mut t, f, ids) = stack(&[(20., 38.), (20., 10.)]);
    t.run("node.setProperties", json!({"ids":ids,"properties":{"visible":false}}));
    convert_in_place(&mut t, f, &ids);
    assert_eq!(t.doc.children(f), ids);
}

#[test]
fn wrapping_nonadjacent_children_of_an_existing_flow_cannot_move_a_bystander() {
    let (mut t, f, ids) = stack(&[(20., 10.), (20., 38.), (20., 66.)]);
    convert_in_place(&mut t, f, &ids);
    let err = t.error("autoLayout.add", json!({"ids":[ids[0],ids[2]]}));
    assert!(err.message.contains("move") || err.message.contains("flow"), "{}", err.message);
    t.assert_laid_out();
}

#[test]
fn a_convertible_child_keeps_existing_fill_sizing() {
    let mut t = T::new();
    let outer=t.markup(r#"<Frame w=200 h=300 layout="vertical" padding=10><Frame w=fill h=100><Rect x=10 y=10 w=20 h=20/></Frame></Frame>"#)[0];
    let f = t.doc.children(outer)[0];
    let child = t.doc.children(f)[0];
    convert_in_place(&mut t, f, &[child]);
    assert_eq!(t.node(f).layout.unwrap().sizing_h, Sizing::Fill);
    t.run("node.resize", json!({"ids":[outer],"w":300}));
    assert_eq!(t.rel(f).2, 280.);
}

#[test]
fn rtl_inherits_direction_without_swapping_physical_padding() {
    let mut t = T::new();
    let outer = t.frame(t.page(), 0., 0., 300., 200.);
    t.doc.apply(Transaction::new(vec![Op::set(outer, "layoutDirection", "rtl")], Actor::System, "RTL")).unwrap();
    let f = t.frame(outer, 0., 0., 200., 100.);
    let ids = [t.rect(f, 10., 30., 40., 20.), t.rect(f, 58., 30., 40., 20.)];
    convert_in_place(&mut t, f, &ids);
    assert_eq!(t.doc.children(f), &[ids[1], ids[0]]);
    assert_eq!(t.al(f).padding.values(), [30., 102., 50., 10.]);
    let f = t.frame(outer, 0., 100., 200., 100.);
    let ids = [t.rect(f, 10., 10., 60., 20.), t.rect(f, 30., 38., 40., 20.)];
    convert_in_place(&mut t, f, &ids);
    assert_eq!(t.al(f).cross_align, CrossAlign::Start);
}

#[test]
fn variable_bound_width_and_hidden_slots_survive_conversion() {
    let (mut t, f, ids) = stack(&[(20., 38.), (600., 600.), (20., 10.)]);
    let w = t.run("variable.create", json!({"name":"width","type":"float","value":200}))[0];
    t.run("variable.bind", json!({"ids":[f],"path":"size.w","variable":w}));
    t.run("node.setProperties", json!({"ids":[ids[1]],"properties":{"visible":false}}));
    convert_in_place(&mut t, f, &ids);
    assert_eq!(t.doc.children(f), &[ids[2], ids[1], ids[0]]);
    assert_eq!(t.node(f).bound_variables.as_ref().unwrap()["size.w"], w);
    assert_eq!(t.node(f).layout.unwrap().sizing_h, Sizing::Fixed);
}

#[test]
fn non_geometric_options_cannot_silently_move_a_layer() {
    let (mut t, f, _) = stack(&[(-5., 10.), (-5., 38.)]);
    for args in [json!({"ids":[f]}), json!({"ids":[f],"reverseZ":true}), json!({"ids":[f],"wrap":false})] {
        let error = t.error("autoLayout.add", args);
        assert!(error.message.contains("move"), "{}", error.message);
    }
}

#[test]
fn wrapping_cannot_paint_over_a_layer_between_the_selected_layers() {
    let (mut t, _, ids) = stack(&[(20., 10.), (20., 20.), (20., 38.)]);
    let err = t.error("autoLayout.add", json!({"ids":[ids[0],ids[2]]}));
    assert!(err.message.contains("paint"), "{}", err.message);
}

#[test]
fn overlapping_layers_need_representable_paint_order_or_an_explicit_choice() {
    let (mut t, f, ids) = stack(&[(20., 10.), (20., 42.), (20., 26.)]);
    let error = t.error("autoLayout.add", json!({"ids":[f]}));
    assert!(error.message.contains("reverseZ"));
    t.run("autoLayout.add", json!({"ids":[f],"reverseZ":true}));
    assert!(t.al(f).reverse_z);
    assert_eq!(t.doc.children(f), &[ids[0], ids[2], ids[1]]);
    t.assert_laid_out();
}

#[test]
fn explicit_mode_preserves_representable_cross_offsets_and_uses_requested_gap() {
    let (mut t, f, ids) = stack(&[(20., 10.), (28., 38.), (20., 66.)]);
    t.run("autoLayout.add", json!({"ids":[f],"mode":"vertical","gap":16}));
    assert_eq!(t.rel(ids[1]).0, 28.);
    assert_eq!(t.rel(ids[1]).1, 46.);
    t.assert_laid_out();
}

#[test]
fn wrapping_hidden_layers_does_not_add_invisible_padding() {
    let (mut t, _, ids) = stack(&[(20., 38.), (-600., 600.), (20., 10.)]);
    t.run("node.setProperties", json!({"ids":[ids[1]],"properties":{"visible":false}}));
    let before = ids.iter().map(|&id| t.bounds(id)).collect::<Vec<_>>();
    let w = t.run("autoLayout.add", json!({"ids":ids}))[0];
    assert_eq!(t.rel(w), (20., 10., 120., 48.));
    assert_eq!(t.doc.children(w), &[ids[2], ids[1], ids[0]]);
    assert_eq!(ids.iter().map(|&id| t.bounds(id)).collect::<Vec<_>>(), before);
}

#[test]
fn min_width_that_would_move_the_stack_needs_an_explicit_reflow() {
    let (mut t, f, ids) = stack(&[(20., 10.), (20., 38.)]);
    t.run("node.setLayout", json!({"ids":[ids[1]],"minW":140}));
    assert_eq!(t.rel(ids[1]).2, 120.);
    let e = t.error("autoLayout.add", json!({"ids":[f]}));
    assert!(e.message.contains("Δw 20"), "{}", e.message);
    t.run("autoLayout.add", json!({"ids":[f],"mode":"vertical"}));
    assert_eq!(t.rel(ids[1]).2, 140.);
    t.assert_laid_out();
}

#[test]
fn reversed_siblings_keep_the_same_render_including_overlays() {
    use vangogh_render::{ImageFormat, render};
    let mut t = T::new();
    let f = t.markup(
        r##"<Frame w=200 h=140 fill="#fff">
      <Rect x=20 y=70 w=120 h=40 fill="#e24"/>
      <Rect x=20 y=40 w=120 h=40 fill="#2d5"/>
      <Rect x=20 y=10 w=120 h=40 fill="#25c"/>
      <Rect x=25 y=15 w=10 h=10 fill="#fff"/>
    </Frame>"##,
    )[0];
    let ids = t.doc.children(f).to_vec();
    let before = render(&t.doc, &[f], 1., ImageFormat::Png).unwrap();
    convert_in_place(&mut t, f, &ids);
    assert!(t.al(f).reverse_z);
    assert!(t.node(ids[3]).layout.unwrap().absolute);
    assert!(render(&t.doc, &[f], 1., ImageFormat::Png).unwrap() == before);
    t.run("autoLayout.set", json!({"ids":[f],"reverseZ":false}));
    assert!(render(&t.doc, &[f], 1., ImageFormat::Png).unwrap() != before);
    t.run("autoLayout.set", json!({"ids":[f],"reverseZ":true}));
    t.run("autoLayout.remove", json!({"ids":[f]}));
    assert_eq!(t.doc.children(f), ids);
    assert!(render(&t.doc, &[f], 1., ImageFormat::Png).unwrap() == before);
    t.assert_laid_out();
}

#[test]
fn explicit_space_between_uses_the_available_span() {
    for wrap in [false, true] {
        let (mut t, f, rows) = stack(&[(20., 10.), (20., 38.), (20., 82.)]);
        let ids = if wrap { rows.clone() } else { vec![f] };
        let first = t.bounds(rows[0]);
        let last = t.bounds(rows[2]);
        let w = t.run("autoLayout.add", json!({"ids":ids,"mainAlign":"spaceBetween"}))[0];
        assert_eq!(t.bounds(rows[0]), first);
        assert_eq!(t.bounds(rows[2]), last);
        assert_eq!(t.bounds(rows[1]).y - first.bottom(), 16.);
        assert_eq!(t.node(w).layout.unwrap().sizing_v, Sizing::Fixed);
        t.assert_laid_out();
    }
}

#[test]
fn changing_axis_uses_visual_order_for_a_tie_on_the_requested_axis() {
    let (mut t, f, ids) = row(); // Layer tree a, c, b. Read order a, b, c.
    t.run("autoLayout.add", json!({"ids":[f],"mode":"vertical","gap":8}));
    assert_eq!(t.doc.children(f), ids);
    assert_eq!(t.rel(ids[1]).1, 58.);
    t.assert_laid_out();
}

#[test]
fn grid_follows_rows_and_then_columns_instead_of_the_largest_spread() {
    let mut t = T::new();
    let f = t.frame(t.page(), 0., 0., 400., 200.);
    let d = t.rect(f, 200., 58., 40., 20.);
    let a = t.rect(f, 20., 30., 40., 20.);
    let c = t.rect(f, 20., 58., 40., 20.);
    let b = t.rect(f, 200., 30., 40., 20.);
    t.run("autoLayout.add", json!({"ids":[f],"mode":"grid","columns":2}));
    assert_eq!(t.doc.children(f), &[a, b, c, d]);
    t.assert_laid_out();
}

#[test]
fn wrapping_a_mask_cannot_disconnect_the_layers_it_clips() {
    let mut t = T::new();
    let f = t.markup(r#"<Frame w=200 h=200><Ellipse w=80 h=80 mask="vector"/><Rect w=120 h=120/></Frame>"#)[0];
    let ids = t.doc.children(f).to_vec();
    let err = t.error("autoLayout.add", json!({"ids":[ids[0]]}));
    assert!(err.message.contains("mask"), "{}", err.message);
    // A wrapper around the entire mask scope can keep the clipping intact.
    let w = t.run("autoLayout.add", json!({"ids":ids}))[0];
    assert_eq!(t.doc.children(w), ids);
    t.assert_laid_out();
}

#[test]
fn outside_strokes_can_overlap_across_a_positive_gap() {
    use vangogh_render::{ImageFormat, render};
    fn bands(order: [usize; 3], widths: [u8; 3]) -> (T, NodeId) {
        let mut t = T::new();
        let mut markup = String::from("<Frame w=200 h=140>");
        for i in order {
            let color = ["#e24", "#2d5", "#25c"][i];
            markup.push_str(&format!(
                r#"<Rect x=20 y={} w=120 h=20 fill="{color}" stroke="{color}" strokeAlign="outside" strokeWeight={}/>"#,
                20 + i * 28,
                widths[i]
            ));
        }
        let f = t.markup(&format!("{markup}</Frame>"))[0];
        (t, f)
    }
    // A true reversal and a permutation where only the last pair touches.
    for (order, widths) in [([2, 1, 0], [7, 7, 7]), ([0, 2, 1], [1, 7, 7])] {
        let (mut t, f) = bands(order, widths);
        let ids = t.doc.children(f).to_vec();
        let before = render(&t.doc, &[f], 1., ImageFormat::Png).unwrap();
        convert_in_place(&mut t, f, &ids);
        assert_eq!(t.al(f).gap, 8.);
        assert!(t.al(f).reverse_z);
        assert!(render(&t.doc, &[f], 1., ImageFormat::Png).unwrap() == before);
    }
    let (mut t, f) = bands([0, 2, 1], [7, 7, 7]);
    assert!(t.error("autoLayout.add", json!({"ids":[f]})).message.contains("reverseZ"));
    let (mut t, f) = bands([0, 1, 2], [7, 7, 7]);
    let ids = t.doc.children(f);
    assert!(t.error("autoLayout.add", json!({"ids":[ids[0],ids[2]]})).message.contains("paint"));
}

#[test]
fn wrapping_across_a_mask_requires_separate_stacks_even_with_an_explicit_gap() {
    for options in [json!({}), json!({"gap":8})] {
        let mut t = T::new();
        let f = t.markup(r#"<Frame w=240 h=160><Rect x=20 y=10 w=120 h=20/><Ellipse x=90 y=10 w=40 h=80 mask="vector"/><Rect x=20 y=38 w=120 h=20/></Frame>"#)[0];
        let ids = t.doc.children(f);
        let mut args = options;
        args["ids"] = json!([ids[0], ids[2]]);
        let err = t.error("autoLayout.add", args);
        assert!(err.message.contains("mask"), "{}", err.message);
        t.assert_laid_out();
    }
}

#[test]
fn mixed_cross_alignments_use_the_space_between_boxes_to_infer_direction() {
    let mut t = T::new();
    let f = t.frame(t.page(), 0., 0., 400., 160.);
    let ids = [t.rect(f, 20., 10., 350., 20.), t.rect(f, 350., 38., 20., 20.), t.rect(f, 185., 66., 20., 20.)];
    convert_in_place(&mut t, f, &ids);
    assert_eq!(t.al(f).mode, LayoutMode::Vertical);
    assert_eq!(t.al(f).gap, 8.);
    assert_eq!(t.node(ids[1]).layout.unwrap().align_self, Some(CrossAlign::End));
    assert_eq!(t.node(ids[2]).layout.unwrap().align_self, Some(CrossAlign::Center));
}

#[test]
fn paint_order_includes_drawn_text_outside_a_fixed_box() {
    use vangogh_render::{ImageFormat, render};
    for (wrap, overflow, angle) in [
        ("direct", true, 0),
        ("open", true, 0),
        ("clip", false, 0),
        ("truncate", false, 0),
        ("open", true, 25),
        ("clip", false, 25),
    ] {
        let mut t = T::new();
        let fixed = |x, y| {
            format!(
                r#"<Text x={x} y={y} w=144 h=20 size=16 resize="fixed" truncate={}>Review assigned tasks before publishing to the team.</Text>"#,
                wrap == "truncate"
            )
        };
        let details = match wrap {
            "direct" | "truncate" => fixed(20, 48),
            _ => format!(r#"<Frame x=20 y=48 w=144 h=20 clip={}>{}</Frame>"#, wrap == "clip", fixed(0, 0)),
        };
        let f = t.markup(&format!(
            r##"<Frame w=200 h=160 rotation={angle} fill="#fff">
            <Rect x=20 y=20 w=144 h=20 fill="#34e"/>
            <Rect x=20 y=76 w=144 h=20 fill="#FA255E"/>
            {details}
            </Frame>"##
        ))[0];
        let before = render(&t.doc, &[f], 1., ImageFormat::Png).unwrap();
        let ids = t.doc.children(f).to_vec();
        convert_in_place(&mut t, f, &ids);
        assert_eq!(t.al(f).reverse_z, overflow, "{wrap}");
        assert!(before == render(&t.doc, &[f], 1., ImageFormat::Png).unwrap(), "{wrap}");
    }
}

#[test]
fn layer_filters_act_on_the_stroke_and_follow_the_shadow_offset() {
    use vangogh_render::{ImageFormat, render};
    for (style, reverse) in [
        (r##"stroke="#127" strokeAlign="outside" strokeWeight=5 shadow="0 5 0 0 #034""##, Some(true)),
        (r##"shadow="0 5 1 0 #034" blur=4"##, Some(true)),
        (r##"shadow="12 0 0 0 #034""##, Some(false)),
        (r##"shadow="0 -12 0 0 #034""##, Some(false)),
        // A stroked blur touches both other rows. Neither stacking
        // direction can represent the original paint order.
        (r##"stroke="#127" strokeAlign="outside" strokeWeight=6 blur=3"##, None),
    ] {
        let mut t = T::new();
        let f = t.markup(&format!(
            r##"<Frame w=200 h=160 fill="#fff">
            <Rect x=20 y=20 w=144 h=20 fill="#34e"/>
            <Rect x=20 y=76 w=144 h=20 fill="#fa255e"/>
            <Rect x=20 y=48 w=144 h=20 fill="#093" {style}/>
            </Frame>"##
        ))[0];
        let before = render(&t.doc, &[f], 1., ImageFormat::Png).unwrap();
        if let Some(flip) = reverse {
            let ids = t.doc.children(f).to_vec();
            convert_in_place(&mut t, f, &ids);
            assert_eq!(t.al(f).reverse_z, flip, "{style}");
        } else {
            assert!(t.error("autoLayout.add", json!({"ids":[f]})).message.contains("reverseZ"));
        }
        assert!(before == render(&t.doc, &[f], 1., ImageFormat::Png).unwrap(), "{style}");
    }
}

#[test]
fn transformed_stroke_and_shadow_reach_are_directional_inside_an_open_frame() {
    use vangogh_render::{ImageFormat, render};
    for (w, h, transform, flip) in [
        (36, 20, json!({"a":4,"b":0,"c":0,"d":1,"e":0,"f":0}), false),
        (20, 36, json!({"a":0,"b":1,"c":-4,"d":0,"e":144,"f":0}), true),
    ] {
        let mut t = T::new();
        let f = t.markup(&format!(
            r##"<Frame w=200 h=160 fill="#fff">
            <Rect x=20 y=20 w=144 h=20 fill="#34e"/>
            <Rect x=20 y=76 w=144 h=20 fill="#fa255e"/>
            <Frame x=20 y=48 w=144 h=20 clip=false>
              <Rect w={w} h={h} fill="#093" stroke="#127" strokeAlign="outside" strokeWeight=3 shadow="6 0 0 0 #034"/>
            </Frame>
            </Frame>"##
        ))[0];
        let rows = t.doc.children(f).to_vec();
        let child = t.doc.children(rows[2])[0];
        t.run("node.setProperties", json!({"ids":[child],"properties":{"transform":transform}}));
        let before = render(&t.doc, &[f], 1., ImageFormat::Png).unwrap();
        convert_in_place(&mut t, f, &rows);
        assert_eq!(t.al(f).reverse_z, flip);
        assert!(before == render(&t.doc, &[f], 1., ImageFormat::Png).unwrap());
    }
}
