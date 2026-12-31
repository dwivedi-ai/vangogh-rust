//! One test (or a few) per auto-layout semantic in docs/07.

mod common;

use common::*;
use vangogh_layout::*;

// ------------------------------------------------------------------ hug

#[test]
fn hug_sizes_to_children_plus_padding_and_gaps() {
    let root = node(
        1,
        al(row(HUG, (0.0, 0.0)), |a| {
            a.padding = Sides { top: 10.0, right: 20.0, bottom: 10.0, left: 20.0 };
            a.gap = Gap::Fixed(8.0);
        }),
        vec![rect(2, 30.0, 20.0), rect(3, 40.0, 10.0)],
    );
    let t = tree(root);
    assert_eq!(r(&t, 1), (0.0, 0.0, 118.0, 40.0));
    assert_eq!(r(&t, 2), (20.0, 10.0, 30.0, 20.0));
    assert_eq!(r(&t, 3), (58.0, 10.0, 40.0, 10.0));
}

#[test]
fn empty_hug_container_is_its_padding() {
    let t = tree(node(1, al(col(HUG, (99.0, 99.0)), |a| a.padding = Sides::all(7.0)), vec![]));
    assert_eq!(r(&t, 1), (0.0, 0.0, 14.0, 14.0));
}

#[test]
fn hug_text_uses_its_measure() {
    let t = tree(node(1, row(HUG, (0.0, 0.0)), vec![text(2, 57.5, 18.0, 14.0)]));
    assert_eq!(r(&t, 1), (0.0, 0.0, 57.5, 18.0));
}

#[test]
fn hug_container_respects_min_and_max() {
    let s = with(row(HUG, (0.0, 0.0)), |s| {
        s.min.x = Some(100.0);
        s.max.y = Some(15.0);
    });
    let t = tree(node(1, al(s, |a| a.main_align = MainAlign::Center), vec![rect(2, 40.0, 30.0)]));
    assert_eq!(r(&t, 1), (0.0, 0.0, 100.0, 15.0));
    // Free main space of 60 is distributed by main_align.
    assert_eq!(r(&t, 2), (30.0, 0.0, 40.0, 30.0));
}

#[test]
fn root_position_is_its_stored_position() {
    let t = tree(node(1, with(row(HUG, (0.0, 0.0)), |s| s.position = Point::new(12.5, -3.0)), vec![rect(2, 5.0, 5.0)]));
    assert_eq!(r(&t, 1), (12.5, -3.0, 5.0, 5.0));
}

// ------------------------------------------------------------------ fill

#[test]
fn fill_children_share_free_space_equally() {
    let root = node(
        1,
        al(row(FIXED, (300.0, 50.0)), |a| a.gap = Gap::Fixed(10.0)),
        vec![
            rect(2, 50.0, 10.0),
            boxed(3, sz(Sizing::Fill, Sizing::Fixed), 1.0, 10.0),
            boxed(4, sz(Sizing::Fill, Sizing::Fixed), 999.0, 10.0),
        ],
    );
    let t = tree(root);
    assert_eq!(r(&t, 3), (60.0, 0.0, 115.0, 10.0));
    assert_eq!(r(&t, 4), (185.0, 0.0, 115.0, 10.0));
}

#[test]
fn fill_max_violation_redistributes_to_others() {
    let fill = |id, max: Option<f64>, min: Option<f64>| {
        LayoutNode::new(
            id,
            LayoutStyle {
                sizing: sz(Sizing::Fill, Sizing::Fixed),
                min: Axes::new(min, None),
                max: Axes::new(max, None),
                ..LayoutStyle::fixed(0.0, 10.0)
            },
        )
    };
    // max 50 on the first: the others split the remaining 250.
    let t = tree(node(
        1,
        row(FIXED, (300.0, 10.0)),
        vec![fill(2, Some(50.0), None), fill(3, None, None), fill(4, None, None)],
    ));
    assert_eq!(r(&t, 2).2, 50.0);
    assert_eq!(r(&t, 3).2, 125.0);
    assert_eq!(r(&t, 4), (175.0, 0.0, 125.0, 10.0));
    // min 200 on the first: the others split the remaining 100.
    let t = tree(node(
        1,
        row(FIXED, (300.0, 10.0)),
        vec![fill(2, None, Some(200.0)), fill(3, None, None), fill(4, None, None)],
    ));
    assert_eq!((r(&t, 2).2, r(&t, 3).2, r(&t, 4).2), (200.0, 50.0, 50.0));
    // Both kinds: 300 / 3 = 100 → #2 max 60 (violation −40), #3 min 130 (+30). Total −10 → freeze
    // max violators; then 240 / 2 = 120 → #3 min 130, #4 → 110.
    let t = tree(node(
        1,
        row(FIXED, (300.0, 10.0)),
        vec![fill(2, Some(60.0), None), fill(3, None, Some(130.0)), fill(4, None, None)],
    ));
    assert_eq!((r(&t, 2).2, r(&t, 3).2, r(&t, 4).2), (60.0, 130.0, 110.0));
}

#[test]
fn fill_never_shrinks_below_min_when_overflowing() {
    let fill = LayoutNode::new(
        3,
        LayoutStyle {
            sizing: sz(Sizing::Fill, Sizing::Fixed),
            min: Axes::new(Some(40.0), None),
            ..LayoutStyle::fixed(0.0, 10.0)
        },
    );
    let t = tree(node(1, row(FIXED, (100.0, 10.0)), vec![rect(2, 90.0, 10.0), fill]));
    assert_eq!(r(&t, 3), (90.0, 0.0, 40.0, 10.0)); // overflows; Fixed siblings never shrink either
    assert_eq!(r(&t, 2).2, 90.0);
}

#[test]
fn fill_stretches_on_the_cross_axis() {
    let root = node(
        1,
        al(row(FIXED, (200.0, 80.0)), |a| a.padding = Sides::symmetric(5.0, 0.0)),
        vec![boxed(2, sz(Sizing::Fixed, Sizing::Fill), 20.0, 1.0), rect(3, 20.0, 10.0)],
    );
    let t = tree(root);
    assert_eq!(r(&t, 2), (0.0, 5.0, 20.0, 70.0));
}

#[test]
fn fill_cross_in_hug_parent_stretches_to_tallest_sibling() {
    let root =
        node(1, row(HUG, (0.0, 0.0)), vec![boxed(2, sz(Sizing::Fixed, Sizing::Fill), 20.0, 1.0), rect(3, 20.0, 33.0)]);
    let t = tree(root);
    assert_eq!(r(&t, 1), (0.0, 0.0, 40.0, 33.0));
    assert_eq!(r(&t, 2), (0.0, 0.0, 20.0, 33.0));
}

#[test]
fn fill_main_in_hug_parent_behaves_like_hug() {
    let inner = node(2, with(row(sz(Sizing::Fill, Sizing::Hug), (500.0, 0.0)), |_| {}), vec![rect(3, 30.0, 30.0)]);
    let t = tree(node(1, row(HUG, (0.0, 0.0)), vec![inner, rect(4, 10.0, 10.0)]));
    assert_eq!(r(&t, 2), (0.0, 0.0, 30.0, 30.0));
    assert_eq!(r(&t, 1), (0.0, 0.0, 40.0, 30.0));
}

#[test]
fn fill_text_wraps_at_its_share() {
    // 20 glyphs × 10 px; the Fill share is 75 px → 7 glyphs per line → 3 lines of 16 px.
    let root = node(
        1,
        al(row(sz(Sizing::Fixed, Sizing::Hug), (150.0, 0.0)), |a| a.gap = Gap::Fixed(0.0)),
        vec![
            wrapping_text(2, sz(Sizing::Fill, Sizing::Hug), 20, 10.0, 16.0),
            wrapping_text(3, sz(Sizing::Fill, Sizing::Hug), 5, 10.0, 16.0),
        ],
    );
    let t = tree(root);
    assert_eq!(r(&t, 2), (0.0, 0.0, 75.0, 48.0));
    assert_eq!(r(&t, 3), (75.0, 0.0, 75.0, 16.0));
    assert_eq!(r(&t, 1).3, 48.0);
    let l = t.layout(NodeId(2)).unwrap();
    assert_eq!((l.first_baseline, l.last_baseline), (Some(12.8), Some(44.8)));
}

#[test]
fn vertical_hug_width_is_resolved_before_items() {
    // A Fill-width wrapping text in a hug-width column takes the column's width, which comes from
    // the widest sibling: it then wraps at that width.
    let root = node(
        1,
        col(HUG, (0.0, 0.0)),
        vec![rect(2, 60.0, 10.0), wrapping_text(3, sz(Sizing::Fill, Sizing::Hug), 4, 10.0, 16.0)],
    );
    let t = tree(root);
    assert_eq!(r(&t, 1), (0.0, 0.0, 60.0, 26.0));
    assert_eq!(r(&t, 3), (0.0, 10.0, 60.0, 16.0));
}

// ------------------------------------------------------------------ alignment and gaps

fn three(main_align: MainAlign, gap: Gap) -> LayoutTree {
    tree(node(
        1,
        al(row(FIXED, (200.0, 40.0)), |a| {
            a.main_align = main_align;
            a.gap = gap;
            a.padding = Sides::symmetric(0.0, 10.0);
        }),
        vec![rect(2, 20.0, 10.0), rect(3, 30.0, 10.0), rect(4, 40.0, 10.0)],
    ))
}

#[test]
fn main_align_start_center_end() {
    let xs = |t: &LayoutTree| (r(t, 2).0, r(t, 3).0, r(t, 4).0);
    assert_eq!(xs(&three(MainAlign::Start, Gap::Fixed(5.0))), (10.0, 35.0, 70.0));
    // used 100 of 180 → offset 40.
    assert_eq!(xs(&three(MainAlign::Center, Gap::Fixed(5.0))), (50.0, 75.0, 110.0));
    assert_eq!(xs(&three(MainAlign::End, Gap::Fixed(5.0))), (90.0, 115.0, 150.0));
}

#[test]
fn gap_auto_is_space_between() {
    let t = three(MainAlign::Start, Gap::Auto);
    // free 180 - 90 = 90 → 45 between.
    assert_eq!((r(&t, 2).0, r(&t, 3).0, r(&t, 4).0), (10.0, 75.0, 150.0));
    // main_align SpaceBetween with a fixed gap: the gap is a minimum.
    let t = three(MainAlign::SpaceBetween, Gap::Fixed(5.0));
    assert_eq!((r(&t, 2).0, r(&t, 3).0, r(&t, 4).0), (10.0, 75.0, 150.0));
}

#[test]
fn space_between_with_one_item_or_overflow_packs_at_start() {
    let t = tree(node(1, al(row(FIXED, (100.0, 10.0)), |a| a.gap = Gap::Auto), vec![rect(2, 20.0, 10.0)]));
    assert_eq!(r(&t, 2).0, 0.0);
    let t = tree(node(
        1,
        al(row(FIXED, (30.0, 10.0)), |a| a.gap = Gap::Auto),
        vec![rect(2, 20.0, 10.0), rect(3, 20.0, 10.0)],
    ));
    assert_eq!((r(&t, 2).0, r(&t, 3).0), (0.0, 20.0));
}

#[test]
fn negative_gap_overlaps_items() {
    let t = tree(node(
        1,
        al(row(HUG, (0.0, 0.0)), |a| a.gap = Gap::Fixed(-5.0)),
        vec![rect(2, 20.0, 10.0), rect(3, 20.0, 10.0)],
    ));
    assert_eq!(r(&t, 3).0, 15.0);
    assert_eq!(r(&t, 1).2, 35.0);
}

#[test]
fn cross_align_and_align_self() {
    let root = node(
        1,
        al(row(FIXED, (100.0, 50.0)), |a| a.cross_align = Align::Center),
        vec![
            rect(2, 10.0, 10.0),
            LayoutNode::new(3, with(LayoutStyle::fixed(10.0, 10.0), |s| s.align_self = Some(Align::End))),
            LayoutNode::new(4, with(LayoutStyle::fixed(10.0, 10.0), |s| s.align_self = Some(Align::Start))),
        ],
    );
    let t = tree(root);
    assert_eq!((r(&t, 2).1, r(&t, 3).1, r(&t, 4).1), (20.0, 40.0, 0.0));
}

#[test]
fn center_overflow_is_symmetric() {
    let t =
        tree(node(1, al(row(FIXED, (40.0, 10.0)), |a| a.main_align = MainAlign::Center), vec![rect(2, 60.0, 10.0)]));
    assert_eq!(r(&t, 2).0, -10.0);
}

// ------------------------------------------------------------------ wrap

#[test]
fn wrap_flows_into_lines_with_cross_gap() {
    let root = node(
        1,
        al(row(sz(Sizing::Fixed, Sizing::Hug), (100.0, 0.0)), |a| {
            a.wrap = true;
            a.gap = Gap::Fixed(10.0);
            a.cross_gap = 5.0;
        }),
        vec![rect(2, 40.0, 10.0), rect(3, 40.0, 20.0), rect(4, 40.0, 10.0), rect(5, 90.0, 10.0), rect(6, 120.0, 10.0)],
    );
    let t = tree(root);
    assert_eq!(r(&t, 2), (0.0, 0.0, 40.0, 10.0));
    assert_eq!(r(&t, 3), (50.0, 0.0, 40.0, 20.0));
    assert_eq!(r(&t, 4), (0.0, 25.0, 40.0, 10.0)); // 40+10+40+10+40 = 140 > 100
    assert_eq!(r(&t, 5), (0.0, 40.0, 90.0, 10.0)); // 40+10+90 > 100
    assert_eq!(r(&t, 6), (0.0, 55.0, 120.0, 10.0)); // alone on its line, overflowing
    assert_eq!(r(&t, 1).3, 65.0);
}

#[test]
fn wrap_fill_fills_its_line_and_lines_align() {
    let fill = |id| {
        LayoutNode::new(
            id,
            LayoutStyle {
                sizing: sz(Sizing::Fill, Sizing::Fixed),
                min: Axes::new(Some(60.0), None),
                ..LayoutStyle::fixed(0.0, 10.0)
            },
        )
    };
    let root = node(
        1,
        al(row(FIXED, (200.0, 100.0)), |a| {
            a.wrap = true;
            a.gap = Gap::Fixed(10.0);
            a.cross_gap = 10.0;
            a.wrap_content_align = MainAlign::End;
        }),
        vec![fill(2), fill(3), fill(4), rect(5, 50.0, 20.0)],
    );
    let t = tree(root);
    // Line 1: three fills (60+10+60+10+60 = 200 ≤ 200) share 200 - 20 = 180 → 60 each.
    // Line 2: the rect. Lines: 10 + 10 + 20 = 40 of 100 → offset 60.
    assert_eq!(r(&t, 2), (0.0, 60.0, 60.0, 10.0));
    assert_eq!(r(&t, 4), (140.0, 60.0, 60.0, 10.0));
    assert_eq!(r(&t, 5), (0.0, 80.0, 50.0, 20.0));
}

#[test]
fn wrap_cross_fill_stretches_to_its_line() {
    let root = node(
        1,
        al(row(FIXED, (100.0, 200.0)), |a| a.wrap = true),
        vec![rect(2, 60.0, 30.0), boxed(3, sz(Sizing::Fixed, Sizing::Fill), 30.0, 5.0), rect(4, 60.0, 12.0)],
    );
    let t = tree(root);
    assert_eq!(r(&t, 3), (60.0, 0.0, 30.0, 30.0));
    assert_eq!(r(&t, 4), (0.0, 30.0, 60.0, 12.0));
}

#[test]
fn wrap_content_space_between_and_center() {
    let mk = |how| {
        tree(node(
            1,
            al(row(FIXED, (50.0, 100.0)), |a| {
                a.wrap = true;
                a.wrap_content_align = how;
            }),
            vec![rect(2, 40.0, 10.0), rect(3, 40.0, 20.0), rect(4, 40.0, 10.0)],
        ))
    };
    let t = mk(MainAlign::SpaceBetween);
    assert_eq!((r(&t, 2).1, r(&t, 3).1, r(&t, 4).1), (0.0, 40.0, 90.0));
    let t = mk(MainAlign::Center);
    assert_eq!((r(&t, 2).1, r(&t, 3).1, r(&t, 4).1), (30.0, 40.0, 60.0));
}

// ------------------------------------------------------------------ baseline

#[test]
fn baseline_alignment_lines_up_first_baselines() {
    let root = node(
        1,
        al(row(HUG, (0.0, 0.0)), |a| a.cross_align = Align::Baseline),
        vec![text(2, 50.0, 20.0, 15.0), text(3, 80.0, 40.0, 30.0), rect(4, 10.0, 10.0)],
    );
    let t = tree(root);
    // max ascent 30 (text 3); the rect has no baseline → its bottom edge (10) is its baseline.
    assert_eq!(r(&t, 2).1, 15.0);
    assert_eq!(r(&t, 3).1, 0.0);
    assert_eq!(r(&t, 4).1, 20.0);
    assert_eq!(r(&t, 1).3, 40.0);
    assert_eq!(t.layout(NodeId(1)).unwrap().first_baseline, Some(30.0));
}

#[test]
fn baseline_descends_into_containers() {
    // Container 3's first baseline is its first text's (padding 6 + 12 = 18).
    let inner = node(
        3,
        al(col(HUG, (0.0, 0.0)), |a| a.padding = Sides::all(6.0)),
        vec![rect(4, 10.0, 0.0), text(5, 40.0, 16.0, 12.0)],
    );
    let root =
        node(1, al(row(HUG, (0.0, 0.0)), |a| a.cross_align = Align::Baseline), vec![text(2, 30.0, 10.0, 8.0), inner]);
    let t = tree(root);
    assert_eq!(t.layout(NodeId(3)).unwrap().first_baseline, Some(18.0));
    assert_eq!(r(&t, 2).1, 10.0);
    assert_eq!(r(&t, 3).1, 0.0);
}

#[test]
fn baseline_in_vertical_stack_is_start() {
    let t = tree(node(
        1,
        al(col(FIXED, (100.0, 100.0)), |a| a.cross_align = Align::Baseline),
        vec![text(2, 30.0, 10.0, 8.0)],
    ));
    assert_eq!(r(&t, 2).0, 0.0);
    assert_eq!(t.layout(NodeId(1)).unwrap().first_baseline, Some(8.0));
}

#[test]
fn last_baseline_comes_from_the_last_item() {
    let t = tree(node(
        1,
        col(HUG, (0.0, 0.0)),
        vec![text(2, 30.0, 10.0, 8.0), rect(3, 5.0, 5.0), text(4, 30.0, 20.0, 15.0), rect(5, 5.0, 5.0)],
    ));
    let l = t.layout(NodeId(1)).unwrap();
    assert_eq!((l.first_baseline, l.last_baseline), (Some(8.0), Some(30.0)));
}

// ------------------------------------------------------------------ absolute, hidden, constraints

#[test]
fn absolute_children_skip_the_flow_and_follow_constraints() {
    // Stored frame 100 × 50; the hugging frame ends up 160 × 50.
    let abs = |id, c: Constraint| {
        LayoutNode::new(
            id,
            LayoutStyle {
                absolute: true,
                position: Point::new(70.0, 5.0),
                constraints: Axes::new(c, Constraint::Min),
                ..LayoutStyle::fixed(20.0, 10.0)
            },
        )
    };
    let root = node(
        1,
        with(row(sz(Sizing::Hug, Sizing::Fixed), (100.0, 50.0)), |_| {}),
        vec![
            rect(2, 80.0, 50.0),
            abs(3, Constraint::Max),
            abs(4, Constraint::Min),
            abs(5, Constraint::MinMax),
            abs(6, Constraint::Center),
            abs(7, Constraint::Scale),
            rect(8, 80.0, 50.0),
        ],
    );
    let t = tree(root);
    assert_eq!(r(&t, 1).2, 160.0);
    assert_eq!(r(&t, 8).0, 80.0); // absolute children take no space
    assert_eq!(r(&t, 3), (130.0, 5.0, 20.0, 10.0));
    assert_eq!(r(&t, 4), (70.0, 5.0, 20.0, 10.0));
    assert_eq!(r(&t, 5), (70.0, 5.0, 80.0, 10.0));
    assert_eq!(r(&t, 6), (100.0, 5.0, 20.0, 10.0));
    assert_eq!(r(&t, 7), (112.0, 5.0, 32.0, 10.0));
}

#[test]
fn hidden_children_take_no_space() {
    let hidden = LayoutNode::new(
        3,
        with(LayoutStyle::fixed(50.0, 50.0), |s| {
            s.visible = false;
            s.position = Point::new(7.0, 8.0);
        }),
    );
    let root = node(
        1,
        al(row(HUG, (0.0, 0.0)), |a| a.gap = Gap::Fixed(10.0)),
        vec![rect(2, 20.0, 20.0), hidden, rect(4, 20.0, 20.0)],
    );
    let t = tree(root);
    assert_eq!(r(&t, 4).0, 30.0); // one gap, not two
    assert_eq!(r(&t, 1), (0.0, 0.0, 50.0, 20.0));
    assert_eq!(r(&t, 3), (7.0, 8.0, 50.0, 50.0)); // keeps its stored rect
}

#[test]
fn plain_frame_resized_by_auto_layout_applies_constraints_to_its_children() {
    // A non-auto-layout frame stored at 100 wide is Fill in a 300-wide stack.
    let plain = node(
        2,
        LayoutStyle { sizing: sz(Sizing::Fill, Sizing::Fixed), ..LayoutStyle::fixed(100.0, 40.0) },
        vec![
            LayoutNode::new(
                3,
                LayoutStyle {
                    position: Point::new(10.0, 5.0),
                    constraints: Axes::new(Constraint::MinMax, Constraint::Min),
                    ..LayoutStyle::fixed(80.0, 10.0)
                },
            ),
            LayoutNode::new(
                4,
                LayoutStyle {
                    position: Point::new(70.0, 5.0),
                    constraints: Axes::new(Constraint::Max, Constraint::Max),
                    ..LayoutStyle::fixed(20.0, 10.0)
                },
            ),
        ],
    );
    let t = tree(node(1, row(FIXED, (300.0, 40.0)), vec![plain]));
    assert_eq!(r(&t, 2), (0.0, 0.0, 300.0, 40.0));
    assert_eq!(r(&t, 3), (10.0, 5.0, 280.0, 10.0));
    assert_eq!(r(&t, 4), (270.0, 5.0, 20.0, 10.0)); // height unchanged → same bottom gap
}

#[test]
fn constrained_child_size_is_clamped_and_anchored() {
    let child = LayoutNode::new(
        3,
        LayoutStyle {
            position: Point::new(10.0, 0.0),
            constraints: Axes::new(Constraint::MinMax, Constraint::Min),
            max: Axes::new(Some(100.0), None),
            ..LayoutStyle::fixed(80.0, 10.0)
        },
    );
    let plain = node(
        2,
        LayoutStyle { sizing: sz(Sizing::Fill, Sizing::Fixed), ..LayoutStyle::fixed(100.0, 40.0) },
        vec![child],
    );
    let t = tree(node(1, row(FIXED, (300.0, 40.0)), vec![plain]));
    assert_eq!(r(&t, 3), (10.0, 0.0, 100.0, 10.0));
}

#[test]
fn hugging_constrained_child_keeps_its_anchor() {
    // An auto-layout child hugging its content inside a plain frame, right-constrained.
    let hugging = node(
        3,
        with(row(HUG, (30.0, 10.0)), |s| {
            s.position = Point::new(60.0, 0.0);
            s.constraints = Axes::new(Constraint::Max, Constraint::Min);
        }),
        vec![rect(4, 50.0, 10.0)],
    );
    let plain = node(2, LayoutStyle::fixed(100.0, 40.0), vec![hugging]);
    let t = tree(node(1, row(HUG, (0.0, 0.0)), vec![plain]));
    // Stored right gap: 100 - 60 - 30 = 10 → x = 100 - 10 - 50.
    assert_eq!(r(&t, 3), (40.0, 0.0, 50.0, 10.0));
}

// ------------------------------------------------------------------ nesting

#[test]
fn nested_hug_and_fill() {
    // A fixed 400-wide column; a Fill-width row inside it with two Fill cards hugging their text
    // vertically; the column hugs its height.
    let card = |id, t_id, chars| {
        node(
            id,
            al(col(sz(Sizing::Fill, Sizing::Hug), (0.0, 0.0)), |a| a.padding = Sides::all(10.0)),
            vec![wrapping_text(t_id, sz(Sizing::Fill, Sizing::Hug), chars, 10.0, 20.0)],
        )
    };
    let rowk = node(
        2,
        al(row(sz(Sizing::Fill, Sizing::Hug), (0.0, 0.0)), |a| a.gap = Gap::Fixed(20.0)),
        vec![card(3, 4, 30), card(5, 6, 5)],
    );
    let root =
        node(1, al(col(sz(Sizing::Fixed, Sizing::Hug), (400.0, 0.0)), |a| a.padding = Sides::all(10.0)), vec![rowk]);
    let t = tree(root);
    assert_eq!(r(&t, 2), (10.0, 10.0, 380.0, 60.0));
    // Each card: (380 - 20) / 2 = 180 wide; text 160 wide → 16 glyphs/line → 2 lines (40) + 20 padding.
    assert_eq!(r(&t, 3), (0.0, 0.0, 180.0, 60.0));
    assert_eq!(r(&t, 4), (10.0, 10.0, 160.0, 40.0));
    // Second card: one line; cards hug their height and align to the start.
    assert_eq!(r(&t, 5), (200.0, 0.0, 180.0, 40.0));
    assert_eq!(r(&t, 1).3, 80.0);
}

// ------------------------------------------------------------------ strokes

#[test]
fn strokes_in_layout_inset_content_and_space_children() {
    let child = |id, align| {
        LayoutNode::new(
            id,
            LayoutStyle { stroke: Stroke { widths: Sides::all(4.0), align }, ..LayoutStyle::fixed(20.0, 20.0) },
        )
    };
    let s = with(row(HUG, (0.0, 0.0)), |s| {
        s.stroke = Stroke { widths: Sides::all(6.0), align: StrokeAlign::Center };
    });
    let mk = |in_layout| {
        tree(node(
            1,
            al(s.clone(), |a| {
                a.padding = Sides::all(10.0);
                a.strokes_in_layout = in_layout;
            }),
            vec![child(2, StrokeAlign::Outside), child(3, StrokeAlign::Inside), child(4, StrokeAlign::Center)],
        ))
    };
    let t = mk(true);
    // Own inset: 10 + 3 (center: half inside). Child margins: outside 4, inside 0, center 2.
    assert_eq!(r(&t, 2), (17.0, 17.0, 20.0, 20.0));
    assert_eq!(r(&t, 3), (41.0, 13.0, 20.0, 20.0));
    assert_eq!(r(&t, 4), (63.0, 15.0, 20.0, 20.0));
    // Width: 13 + (4+20+4) + 20 + (2+20+2) + 13; height: 13 + 28 + 13.
    assert_eq!(r(&t, 1), (0.0, 0.0, 98.0, 54.0));
    let t = mk(false);
    assert_eq!(r(&t, 1), (0.0, 0.0, 80.0, 40.0));
    assert_eq!(r(&t, 2), (10.0, 10.0, 20.0, 20.0));
}

// ------------------------------------------------------------------ grid

fn grid(
    columns: Vec<Track>,
    rows: Vec<Track>,
    gaps: (f64, f64),
    sizing: Axes<Sizing>,
    size: (f64, f64),
) -> LayoutStyle {
    al(stack(LayoutMode::Grid, sizing, size), |a| {
        a.grid = GridTracks { columns, rows, column_gap: gaps.0, row_gap: gaps.1 };
    })
}

fn at(mut n: LayoutNode, col: Option<u32>, cs: u32, row: Option<u32>, rs: u32) -> LayoutNode {
    n.style.grid = GridPlacement { column: GridLine { start: col, span: cs }, row: GridLine { start: row, span: rs } };
    n
}

#[test]
fn grid_fixed_fr_and_hug_tracks() {
    let g = grid(
        vec![Track::Fixed(50.0), Track::Hug, Track::Fr(1.0), Track::Fr(2.0)],
        vec![Track::Hug],
        (10.0, 0.0),
        FIXED,
        (400.0, 100.0),
    );
    let t = tree(node(
        1,
        g,
        vec![rect(2, 20.0, 10.0), rect(3, 35.0, 25.0), boxed(4, FILL, 0.0, 0.0), boxed(5, FILL, 0.0, 0.0)],
    ));
    // leftover 400 - 50 - 35 - 30 = 285 → fr 95 → 95, 190.
    assert_eq!(r(&t, 2), (0.0, 0.0, 20.0, 10.0));
    assert_eq!(r(&t, 3), (60.0, 0.0, 35.0, 25.0));
    assert_eq!(r(&t, 4), (105.0, 0.0, 95.0, 25.0));
    assert_eq!(r(&t, 5), (210.0, 0.0, 190.0, 25.0));
}

#[test]
fn grid_spans_and_explicit_placement() {
    let g = grid(vec![Track::Hug, Track::Hug, Track::Hug], vec![], (5.0, 5.0), HUG, (0.0, 0.0));
    let t = tree(node(
        1,
        al(g, |a| a.padding = Sides::all(2.0)),
        vec![
            rect(2, 30.0, 10.0),                             // (0,0)
            at(rect(3, 20.0, 10.0), None, 1, None, 1),       // (0,1)
            at(rect(4, 10.0, 30.0), Some(2), 1, Some(0), 2), // (0,2) rows 0–1
            at(boxed(5, FILL, 0.0, 0.0), None, 2, None, 1),  // (1,0) span 2
            at(rect(6, 100.0, 10.0), Some(0), 3, None, 1),   // (2,0) span 3
        ],
    ));
    // Columns from span-1 items: 30, 20, 10. The span-2 Fill item (content 0) adds nothing. Span 3:
    // 100 - 60 - 2 × 5 = 30 → every column already has a size → +10 each (beyond limits).
    assert_eq!(r(&t, 3), (2.0 + 40.0 + 5.0, 2.0, 20.0, 10.0));
    // Rows from span-1 items: 10, 0 (the Fill item has no content), 10. Span 2 (item 4, 30 high):
    // 30 - 10 - 0 - 5 = 15 → both rows already sized → +7.5 each.
    assert_eq!(r(&t, 5), (2.0, 2.0 + 17.5 + 5.0, 40.0 + 5.0 + 30.0, 7.5));
    assert_eq!(r(&t, 4), (2.0 + 40.0 + 5.0 + 30.0 + 5.0, 2.0, 10.0, 30.0));
    assert_eq!(r(&t, 6), (2.0, 2.0 + 17.5 + 5.0 + 7.5 + 5.0, 100.0, 10.0));
    assert_eq!(
        r(&t, 1),
        (0.0, 0.0, 2.0 + 40.0 + 5.0 + 30.0 + 5.0 + 20.0 + 2.0, 2.0 + 17.5 + 5.0 + 7.5 + 5.0 + 10.0 + 2.0)
    );
}

#[test]
fn grid_span_prefers_tracks_without_items() {
    // CSS § 11.5.3: extra space from a spanning item goes to tracks no item has sized yet.
    let g = grid(vec![Track::Hug, Track::Hug], vec![], (0.0, 0.0), HUG, (0.0, 0.0));
    let t = tree(node(1, g, vec![rect(2, 50.0, 10.0), at(rect(3, 200.0, 10.0), Some(0), 2, Some(1), 1)]));
    assert_eq!(r(&t, 1).2, 200.0);
    assert_eq!(r(&t, 2), (0.0, 0.0, 50.0, 10.0));
}

#[test]
fn grid_alignment_in_cells() {
    let g = al(
        grid(
            vec![Track::Fixed(100.0)],
            vec![Track::Fixed(50.0), Track::Fixed(50.0)],
            (0.0, 0.0),
            FIXED,
            (100.0, 100.0),
        ),
        |a| {
            a.main_align = MainAlign::Center;
            a.cross_align = Align::End;
        },
    );
    let t = tree(node(
        1,
        g,
        vec![
            rect(2, 20.0, 10.0),
            LayoutNode::new(
                3,
                with(LayoutStyle::fixed(20.0, 10.0), |s| {
                    s.justify_self = Some(Align::End);
                    s.align_self = Some(Align::Center);
                }),
            ),
        ],
    ));
    assert_eq!(r(&t, 2), (40.0, 40.0, 20.0, 10.0));
    assert_eq!(r(&t, 3), (80.0, 70.0, 20.0, 10.0));
}

#[test]
fn grid_hug_container_with_fr_tracks() {
    let g = grid(vec![Track::Fr(1.0), Track::Fr(1.0)], vec![Track::Hug], (10.0, 0.0), HUG, (0.0, 0.0));
    let t = tree(node(1, g, vec![rect(2, 30.0, 10.0), rect(3, 50.0, 10.0)]));
    // fr = max(30, 50) = 50 → container 50 + 10 + 50.
    assert_eq!(r(&t, 1), (0.0, 0.0, 110.0, 10.0));
    assert_eq!(r(&t, 3).0, 60.0);
}

#[test]
fn grid_implicit_rows_hug() {
    let g = grid(
        vec![Track::Fixed(40.0), Track::Fixed(40.0)],
        vec![Track::Fixed(20.0)],
        (0.0, 0.0),
        sz(Sizing::Fixed, Sizing::Hug),
        (80.0, 0.0),
    );
    let t = tree(node(1, g, vec![rect(2, 10.0, 5.0), rect(3, 10.0, 5.0), rect(4, 10.0, 33.0)]));
    assert_eq!(r(&t, 4), (0.0, 20.0, 10.0, 33.0));
    assert_eq!(r(&t, 1).3, 53.0);
}

#[test]
fn grid_ignores_hidden_and_absolute_children() {
    let g = grid(
        vec![Track::Fixed(10.0), Track::Fixed(10.0)],
        vec![],
        (0.0, 0.0),
        sz(Sizing::Fixed, Sizing::Hug),
        (20.0, 0.0),
    );
    let hidden = LayoutNode::new(3, with(LayoutStyle::fixed(5.0, 5.0), |s| s.visible = false));
    let abs = LayoutNode::new(4, with(LayoutStyle::fixed(5.0, 5.0), |s| s.absolute = true));
    let t = tree(node(1, g, vec![rect(2, 5.0, 5.0), hidden, abs, rect(5, 5.0, 5.0)]));
    assert_eq!(r(&t, 5).0, 10.0);
    assert_eq!(r(&t, 1).3, 5.0);
}

#[test]
fn grid_fill_items_stretch_to_their_area_with_margins() {
    let g = al(grid(vec![Track::Fixed(60.0)], vec![Track::Fixed(40.0)], (0.0, 0.0), FIXED, (60.0, 40.0)), |a| {
        a.strokes_in_layout = true
    });
    let item = LayoutNode::new(
        2,
        LayoutStyle {
            sizing: FILL,
            max: Axes::new(None, Some(30.0)),
            stroke: Stroke { widths: Sides::all(2.0), align: StrokeAlign::Outside },
            ..LayoutStyle::default()
        },
    );
    let t = tree(node(1, g, vec![item]));
    assert_eq!(r(&t, 2), (2.0, 2.0, 56.0, 30.0));
}

// ------------------------------------------------------------------ misc

#[test]
fn reverse_z_reverses_paint_order_only() {
    let order = |t: &LayoutTree| {
        let reverse = t.style(NodeId(1)).unwrap().layout.as_ref().is_some_and(|al| al.reverse_z);
        paint_order(&t.children(NodeId(1)), reverse).copied().collect::<Vec<_>>()
    };
    let s = al(row(HUG, (0.0, 0.0)), |a| a.reverse_z = true);
    let t = tree(node(1, s, vec![rect(2, 10.0, 10.0), rect(3, 10.0, 10.0)]));
    assert_eq!(order(&t), vec![NodeId(3), NodeId(2)]);
    assert_eq!(r(&t, 3).0, 10.0);
    let t = tree(node(1, row(HUG, (0.0, 0.0)), vec![rect(2, 10.0, 10.0), rect(3, 10.0, 10.0)]));
    assert_eq!(order(&t), vec![NodeId(2), NodeId(3)]);
}

#[test]
fn root_fill_acts_like_fixed() {
    let t = tree(node(1, row(FILL, (70.0, 30.0)), vec![rect(2, 10.0, 10.0)]));
    assert_eq!(r(&t, 1), (0.0, 0.0, 70.0, 30.0));
}

#[test]
fn fixed_children_are_clamped_by_min_max() {
    let c = LayoutNode::new(
        2,
        with(LayoutStyle::fixed(50.0, 50.0), |s| {
            s.max.x = Some(30.0);
            s.min.y = Some(60.0);
        }),
    );
    let t = tree(node(1, row(HUG, (0.0, 0.0)), vec![c]));
    assert_eq!(r(&t, 2), (0.0, 0.0, 30.0, 60.0));
}

#[test]
fn layout_is_deterministic() {
    let build = || {
        tree(node(
            1,
            al(row(FIXED, (333.3, 77.7)), |a| a.gap = Gap::Fixed(3.3)),
            vec![
                boxed(2, FILL, 0.0, 0.0),
                boxed(3, FILL, 0.0, 0.0),
                boxed(4, FILL, 0.0, 0.0),
                wrapping_text(5, sz(Sizing::Fill, Sizing::Hug), 33, 7.1, 13.3),
            ],
        ))
    };
    assert_eq!(layouts(&build()), layouts(&build()));
}

// ------------------------------------------------------------------ rtl

fn rtl(mut s: LayoutStyle) -> LayoutStyle {
    s.direction = Direction::Rtl;
    s
}

#[test]
fn rtl_row_flows_from_the_right_inset() {
    let s = al(row(FIXED, (200.0, 40.0)), |a| {
        a.padding = Sides { top: 2.0, right: 20.0, bottom: 0.0, left: 10.0 };
        a.gap = Gap::Fixed(5.0);
    });
    let t = tree(node(1, rtl(s.clone()), vec![rect(2, 30.0, 10.0), rect(3, 40.0, 10.0)]));
    assert_eq!(r(&t, 2), (150.0, 2.0, 30.0, 10.0));
    assert_eq!(r(&t, 3), (105.0, 2.0, 40.0, 10.0));
    // `End` packs at the left inset.
    let t =
        tree(node(1, rtl(al(s, |a| a.main_align = MainAlign::End)), vec![rect(2, 30.0, 10.0), rect(3, 40.0, 10.0)]));
    assert_eq!(r(&t, 2), (55.0, 2.0, 30.0, 10.0));
    assert_eq!(r(&t, 3), (10.0, 2.0, 40.0, 10.0));
}

#[test]
fn rtl_column_cross_start_is_the_right_edge() {
    let s = al(col(FIXED, (100.0, 100.0)), |a| a.padding = Sides { top: 0.0, right: 8.0, bottom: 0.0, left: 4.0 });
    let end = LayoutStyle { align_self: Some(Align::End), ..LayoutStyle::fixed(30.0, 10.0) };
    let t = tree(node(1, rtl(s), vec![rect(2, 30.0, 10.0), LayoutNode::new(3, end)]));
    assert_eq!(r(&t, 2), (62.0, 0.0, 30.0, 10.0));
    assert_eq!(r(&t, 3), (4.0, 10.0, 30.0, 10.0));
}

#[test]
fn rtl_grid_columns_start_at_the_right() {
    let s = al(row(FIXED, (200.0, 50.0)), |a| {
        a.mode = LayoutMode::Grid;
        a.grid = GridTracks {
            columns: vec![Track::Fixed(50.0), Track::Fixed(30.0)],
            column_gap: 10.0,
            ..GridTracks::default()
        };
    });
    let t = tree(node(1, rtl(s), vec![rect(2, 20.0, 10.0), rect(3, 20.0, 10.0)]));
    assert_eq!(r(&t, 2), (180.0, 0.0, 20.0, 10.0));
    assert_eq!(r(&t, 3), (120.0, 0.0, 20.0, 10.0));
    let g = t.grid_geometry(NodeId(1)).unwrap();
    assert_eq!(g.columns, vec![(150.0, 50.0), (110.0, 30.0)]);
}

#[test]
fn rtl_keeps_constraints_physical() {
    let abs = LayoutStyle {
        absolute: true,
        position: Point::new(10.0, 5.0),
        constraints: Axes::new(Constraint::Min, Constraint::Min),
        ..LayoutStyle::fixed(20.0, 20.0)
    };
    let t = tree(node(1, rtl(row(FIXED, (200.0, 40.0))), vec![LayoutNode::new(2, abs)]));
    assert_eq!(r(&t, 2), (10.0, 5.0, 20.0, 20.0));
}

#[test]
fn css_states_direction_where_it_changes() {
    let inner = node(2, row(HUG, (0.0, 0.0)), vec![rect(3, 10.0, 10.0)]);
    let t =
        tree(node(1, rtl(row(HUG, (0.0, 0.0))), vec![inner, LayoutNode::new(4, rtl(LayoutStyle::fixed(5.0, 5.0)))]));
    let html = css::to_html(&t, t.root());
    assert_eq!(html.matches("direction:rtl").count(), 1, "{html}");
    assert_eq!(html.matches("direction:ltr").count(), 1, "{html}");
    assert!(html.starts_with("<div data-layout-id=\"1\" style=\"box-sizing:border-box;margin:0;position:absolute;left:0px;top:0px;direction:rtl;"), "{html}");
}

#[test]
fn changing_direction_relayouts_incrementally() {
    let s = row(FIXED, (100.0, 20.0));
    let mut t = tree(node(1, s.clone(), vec![rect(2, 30.0, 10.0)]));
    assert_eq!(r(&t, 2).0, 0.0);
    t.set_style(NodeId(1), rtl(s)).unwrap();
    t.compute();
    assert_eq!(r(&t, 2).0, 70.0);
}
