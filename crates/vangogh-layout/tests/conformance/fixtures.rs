//! CSS conformance fixtures: layouts whose semantics CSS can express exactly (see the README's
//! deviations table for what is deliberately left out). Each is laid out by the engine and by
//! headless Chrome from `vangogh_layout::css::to_html`, and every box is compared.
//!
//! Every fixture also runs mirrored (`rtl/<name>`: every node [`Direction::Rtl`]), and
//! [`mixed_direction`] covers directions changing inside a tree, asymmetric sides and constraints.

use crate::common::*;
use vangogh_layout::*;

pub struct Fixture {
    pub name: String,
    pub root: LayoutNode,
}

fn f(name: &str, root: LayoutNode) -> Fixture {
    Fixture { name: name.into(), root }
}

/// The LTR fixtures, each again with the whole tree RTL, and the mixed-direction cases.
pub fn all() -> Vec<Fixture> {
    let base = ltr();
    let mirrored: Vec<Fixture> =
        base.iter().map(|x| Fixture { name: format!("rtl/{}", x.name), root: rtl(x.root.clone()) }).collect();
    base.into_iter().chain(mirrored).chain(mixed_direction()).collect()
}

/// The subtree with every node RTL.
fn rtl(mut n: LayoutNode) -> LayoutNode {
    n.style.direction = Direction::Rtl;
    n.children = n.children.into_iter().map(rtl).collect();
    n
}

/// Mutate a node's style.
fn tweak(mut n: LayoutNode, f: impl FnOnce(&mut LayoutStyle)) -> LayoutNode {
    f(&mut n.style);
    n
}

/// One node RTL (its children keep theirs).
fn rtl1(mut n: LayoutNode) -> LayoutNode {
    n.style.direction = Direction::Rtl;
    n
}

/// A fixed box whose outside stroke differs per side (a per-side margin with strokes in layout).
fn stroked(id: u64, w: f64, h: f64, widths: Sides<f64>) -> LayoutNode {
    LayoutNode::new(
        id,
        LayoutStyle { stroke: Stroke { widths, align: StrokeAlign::Outside }, ..LayoutStyle::fixed(w, h) },
    )
}

fn mixed_direction() -> Vec<Fixture> {
    let lopsided = Sides { top: 3.0, right: 17.0, bottom: 5.0, left: 6.0 };
    vec![
        // Padding, the container's inside stroke and the items' outside strokes are physical: the
        // flow starts at the right inset and each item's right margin comes first.
        f(
            "rtl_row_lopsided_padding_and_strokes",
            rtl1(node(
                1,
                with(
                    al(row(sz(Sizing::Fixed, Sizing::Hug), (260.0, 0.0)), |a| {
                        a.padding = lopsided;
                        a.gap = Gap::Fixed(5.0);
                        a.strokes_in_layout = true;
                        a.cross_align = Align::End;
                    }),
                    |s| {
                        s.stroke = Stroke {
                            widths: Sides { top: 1.0, right: 4.0, bottom: 2.0, left: 2.0 },
                            align: StrokeAlign::Inside,
                        }
                    },
                ),
                vec![
                    stroked(2, 30.0, 20.0, Sides { top: 0.0, right: 6.0, bottom: 0.0, left: 1.0 }),
                    stroked(3, 40.0, 12.0, Sides { top: 2.0, right: 0.0, bottom: 1.0, left: 9.0 }),
                    fill_x(4, 16.0),
                    text(5, 22.0, 14.0, 11.0),
                ],
            )),
        ),
        // `direction` changes inside the tree: an LTR row and an LTR grid in an RTL column, an
        // RTL row in that LTR row.
        f(
            "rtl_column_with_ltr_children",
            rtl1(node(
                1,
                al(col(sz(Sizing::Fixed, Sizing::Hug), (300.0, 0.0)), |a| {
                    a.padding = lopsided;
                    a.gap = Gap::Fixed(6.0);
                }),
                vec![
                    rect(2, 40.0, 10.0),
                    node(
                        3,
                        al(row(sz(Sizing::Fill, Sizing::Hug), (0.0, 0.0)), |a| {
                            a.padding = Sides { top: 2.0, right: 8.0, bottom: 2.0, left: 3.0 };
                            a.gap = Gap::Fixed(4.0);
                        }),
                        vec![
                            rect(4, 20.0, 10.0),
                            rtl1(node(
                                5,
                                al(row(HUG, (0.0, 0.0)), |a| {
                                    a.padding = Sides { top: 0.0, right: 7.0, bottom: 0.0, left: 1.0 };
                                    a.gap = Gap::Fixed(3.0);
                                }),
                                vec![rect(6, 12.0, 8.0), rect(7, 18.0, 8.0)],
                            )),
                            fill_x(8, 10.0),
                        ],
                    ),
                    node(
                        10,
                        al(
                            grid(
                                vec![Track::Fixed(50.0), Track::Fr(1.0)],
                                vec![],
                                (4.0, 4.0),
                                sz(Sizing::Fill, Sizing::Hug),
                                (0.0, 0.0),
                            ),
                            |_| {},
                        ),
                        vec![rect(11, 20.0, 10.0), rect(12, 30.0, 10.0)],
                    ),
                    tweak(rect(13, 60.0, 10.0), |s| s.align_self = Some(Align::End)),
                    tweak(rect(14, 50.0, 10.0), |s| s.align_self = Some(Align::Center)),
                ],
            )),
        ),
        // Grid columns run from the right; `start` in a cell is its right edge; explicit lines
        // count from the right; spans and implicit columns too.
        f(
            "rtl_grid_lines_and_cell_alignment",
            rtl1(node(
                1,
                al(
                    grid(
                        vec![Track::Fixed(60.0), Track::Hug, Track::Fr(1.0), Track::Fr(2.0)],
                        vec![Track::Fixed(30.0)],
                        (5.0, 4.0),
                        sz(Sizing::Fixed, Sizing::Hug),
                        (420.0, 0.0),
                    ),
                    |a| {
                        a.padding = lopsided;
                        a.main_align = MainAlign::End;
                    },
                ),
                vec![
                    rect(2, 20.0, 10.0),
                    tweak(rect(3, 44.0, 12.0), |s| s.justify_self = Some(Align::Start)),
                    tweak(rect(4, 10.0, 10.0), |s| s.justify_self = Some(Align::Center)),
                    placed(boxed(5, sz(Sizing::Fill, Sizing::Fill), 0.0, 0.0), Some(1), 2, Some(1), 1),
                    placed(rect(6, 15.0, 15.0), Some(5), 1, None, 1),
                    placed(rect(7, 25.0, 10.0), None, 3, None, 1),
                ],
            )),
        ),
        // Absolute children and children of a plain frame are positioned by Figma constraints,
        // which are physical (Left / Right), so RTL leaves them where LTR puts them.
        f(
            "rtl_absolute_and_plain_children_keep_physical_constraints",
            rtl(node(
                1,
                al(row(FIXED, (300.0, 120.0)), |a| {
                    a.padding = lopsided;
                    a.gap = Gap::Fixed(8.0);
                }),
                vec![
                    rect(2, 30.0, 20.0),
                    abs(3, 10.0, 10.0, 40.0, 20.0, Constraint::Min, Constraint::Min),
                    abs(4, 200.0, 50.0, 40.0, 20.0, Constraint::Max, Constraint::Max),
                    abs(5, 100.0, 60.0, 50.0, 20.0, Constraint::Center, Constraint::Center),
                    abs(6, 20.0, 90.0, 200.0, 10.0, Constraint::MinMax, Constraint::Min),
                    abs(7, 30.0, 30.0, 60.0, 30.0, Constraint::Scale, Constraint::Scale),
                    node(
                        8,
                        LayoutStyle::fixed(100.0, 60.0),
                        vec![
                            tweak(rect(9, 20.0, 10.0), |s| s.position = Point::new(5.0, 5.0)),
                            tweak(rect(10, 20.0, 10.0), |s| {
                                s.position = Point::new(70.0, 40.0);
                                s.constraints = Axes::new(Constraint::Max, Constraint::Max);
                            }),
                        ],
                    ),
                    rect(11, 20.0, 20.0),
                ],
            )),
        ),
        // A column's cross-start is the right edge: wrapped lines advance leftwards, `start`
        // alignment hugs the right inset, baselines are untouched.
        f(
            "rtl_column_wrap_lines_advance_left",
            rtl1(node(
                1,
                al(col(FIXED, (260.0, 100.0)), |a| {
                    a.padding = lopsided;
                    a.wrap = true;
                    a.gap = Gap::Fixed(4.0);
                    a.cross_gap = 10.0;
                    a.wrap_content_align = MainAlign::Center;
                    a.main_align = MainAlign::End;
                }),
                (2..9).map(|k| rect(k, 20.0 + (k % 3) as f64 * 8.0, 24.0)).collect(),
            )),
        ),
        // Space-between and center in an RTL row, with a hugging height and baseline items.
        f(
            "rtl_row_space_between_baselines",
            rtl1(node(
                1,
                al(row(sz(Sizing::Fixed, Sizing::Hug), (240.0, 0.0)), |a| {
                    a.padding = Sides { top: 4.0, right: 12.0, bottom: 4.0, left: 2.0 };
                    a.gap = Gap::Auto;
                    a.cross_align = Align::Baseline;
                }),
                vec![text(2, 30.0, 20.0, 16.0), rect(3, 16.0, 16.0), text(4, 44.0, 12.0, 9.0)],
            )),
        ),
    ]
}

fn fill_x(id: u64, h: f64) -> LayoutNode {
    boxed(id, sz(Sizing::Fill, Sizing::Fixed), 0.0, h)
}

fn fill_x_minmax(id: u64, min: Option<f64>, max: Option<f64>) -> LayoutNode {
    LayoutNode::new(
        id,
        LayoutStyle {
            sizing: sz(Sizing::Fill, Sizing::Fixed),
            min: Axes::new(min, None),
            max: Axes::new(max, None),
            ..LayoutStyle::fixed(0.0, 12.0)
        },
    )
}

fn abs(id: u64, x: f64, y: f64, w: f64, h: f64, cx: Constraint, cy: Constraint) -> LayoutNode {
    LayoutNode::new(
        id,
        LayoutStyle {
            absolute: true,
            position: Point::new(x, y),
            constraints: Axes::new(cx, cy),
            ..LayoutStyle::fixed(w, h)
        },
    )
}

fn placed(mut n: LayoutNode, col: Option<u32>, cs: u32, row: Option<u32>, rs: u32) -> LayoutNode {
    n.style.grid = GridPlacement { column: GridLine { start: col, span: cs }, row: GridLine { start: row, span: rs } };
    n
}

fn grid(
    columns: Vec<Track>,
    rows: Vec<Track>,
    gaps: (f64, f64),
    sizing: Axes<Sizing>,
    size: (f64, f64),
) -> LayoutStyle {
    al(stack(LayoutMode::Grid, sizing, size), |a| {
        a.grid = GridTracks { columns, rows, column_gap: gaps.0, row_gap: gaps.1 }
    })
}

fn stroke(w: f64, align: StrokeAlign) -> Stroke {
    Stroke { widths: Sides::all(w), align }
}

fn ltr() -> Vec<Fixture> {
    vec![
        // Fill shapes in a container that hugs that axis have no space to fill: they take their
        // content size (0; min still applies), never their stored size (layout is a fixed point).
        f(
            "hug_row_fill_shapes_take_no_space",
            node(
                1,
                al(row(HUG, (0.0, 0.0)), |a| {
                    a.gap = Gap::Fixed(4.0);
                    a.padding = Sides::all(2.0);
                }),
                vec![
                    boxed(2, sz(Sizing::Fill, Sizing::Fixed), 37.0, 10.0),
                    rect(3, 20.0, 10.0),
                    fill_x_minmax(4, Some(6.0), None),
                ],
            ),
        ),
        f(
            "hug_column_stretched_row_with_fill_shape",
            node(
                1,
                al(col(HUG, (0.0, 0.0)), |a| {
                    a.gap = Gap::Fixed(4.0);
                    a.padding = Sides::all(2.0);
                }),
                vec![
                    rect(2, 24.0, 14.0),
                    node(
                        3,
                        al(row(sz(Sizing::Fill, Sizing::Hug), (100.0, 14.0)), |a| {
                            a.gap = Gap::Fixed(4.0);
                            a.padding = Sides::all(2.0);
                        }),
                        vec![boxed(4, sz(Sizing::Fill, Sizing::Fixed), 12.0, 10.0), rect(5, 20.0, 10.0)],
                    ),
                ],
            ),
        ),
        f(
            "hug_row_padding_gap",
            node(
                1,
                al(row(HUG, (0.0, 0.0)), |a| {
                    a.padding = Sides { top: 10.0, right: 20.0, bottom: 6.0, left: 14.0 };
                    a.gap = Gap::Fixed(8.0);
                }),
                vec![rect(2, 30.0, 20.0), rect(3, 40.0, 10.0), text(4, 52.0, 18.0, 14.0)],
            ),
        ),
        f(
            "hug_column_cross_center",
            node(
                1,
                al(col(HUG, (0.0, 0.0)), |a| {
                    a.gap = Gap::Fixed(6.0);
                    a.cross_align = Align::Center;
                    a.padding = Sides::all(4.0);
                }),
                vec![rect(2, 30.0, 20.0), rect(3, 80.0, 10.0), rect(4, 45.0, 12.0)],
            ),
        ),
        f(
            "fixed_row_fill_equal",
            node(
                1,
                al(row(FIXED, (320.0, 60.0)), |a| {
                    a.gap = Gap::Fixed(10.0);
                    a.padding = Sides::symmetric(5.0, 10.0);
                }),
                vec![rect(2, 50.0, 10.0), fill_x(3, 20.0), fill_x(4, 30.0), fill_x(5, 10.0)],
            ),
        ),
        f(
            "fill_column_main",
            node(
                1,
                al(col(FIXED, (100.0, 300.0)), |a| a.gap = Gap::Fixed(12.0)),
                vec![
                    rect(2, 50.0, 40.0),
                    boxed(3, sz(Sizing::Fixed, Sizing::Fill), 60.0, 0.0),
                    boxed(4, sz(Sizing::Fill, Sizing::Fill), 0.0, 0.0),
                ],
            ),
        ),
        f(
            "fill_max_redistribution",
            node(
                1,
                row(FIXED, (300.0, 12.0)),
                vec![fill_x_minmax(2, None, Some(50.0)), fill_x_minmax(3, None, None), fill_x_minmax(4, None, None)],
            ),
        ),
        f(
            "fill_min_redistribution",
            node(
                1,
                row(FIXED, (300.0, 12.0)),
                vec![fill_x_minmax(2, Some(200.0), None), fill_x_minmax(3, None, None), fill_x_minmax(4, None, None)],
            ),
        ),
        f(
            "fill_mixed_min_max",
            node(
                1,
                al(row(FIXED, (300.0, 12.0)), |a| a.gap = Gap::Fixed(4.0)),
                vec![
                    fill_x_minmax(2, None, Some(60.0)),
                    fill_x_minmax(3, Some(130.0), None),
                    fill_x_minmax(4, None, None),
                    fill_x_minmax(5, Some(10.0), Some(40.0)),
                ],
            ),
        ),
        f(
            "fill_cross_stretch",
            node(
                1,
                al(row(FIXED, (200.0, 80.0)), |a| a.padding = Sides::symmetric(5.0, 3.0)),
                vec![
                    boxed(2, sz(Sizing::Fixed, Sizing::Fill), 20.0, 0.0),
                    rect(3, 20.0, 10.0),
                    LayoutNode::new(
                        4,
                        LayoutStyle {
                            sizing: sz(Sizing::Fixed, Sizing::Fill),
                            max: Axes::new(None, Some(40.0)),
                            ..LayoutStyle::fixed(20.0, 0.0)
                        },
                    ),
                ],
            ),
        ),
        f(
            "fill_cross_in_hug_row",
            node(
                1,
                al(row(HUG, (0.0, 0.0)), |a| a.gap = Gap::Fixed(4.0)),
                vec![
                    boxed(2, sz(Sizing::Fixed, Sizing::Fill), 20.0, 0.0),
                    rect(3, 20.0, 33.0),
                    text(4, 25.0, 14.0, 11.0),
                ],
            ),
        ),
        f(
            "main_align_center",
            node(
                1,
                al(row(FIXED, (200.0, 40.0)), |a| {
                    a.main_align = MainAlign::Center;
                    a.gap = Gap::Fixed(5.0);
                    a.cross_align = Align::End;
                }),
                vec![rect(2, 20.0, 10.0), rect(3, 30.0, 20.0), rect(4, 40.0, 10.0)],
            ),
        ),
        f(
            "main_align_end_vertical",
            node(
                1,
                al(col(FIXED, (120.0, 200.0)), |a| {
                    a.main_align = MainAlign::End;
                    a.gap = Gap::Fixed(7.0);
                    a.cross_align = Align::Center;
                    a.padding = Sides::all(9.0);
                }),
                vec![rect(2, 20.0, 10.0), rect(3, 30.0, 20.0)],
            ),
        ),
        f(
            "gap_auto_space_between",
            node(
                1,
                al(row(FIXED, (250.0, 30.0)), |a| {
                    a.gap = Gap::Auto;
                    a.padding = Sides::symmetric(0.0, 10.0);
                }),
                vec![rect(2, 20.0, 10.0), rect(3, 30.0, 10.0), rect(4, 40.0, 10.0), rect(5, 10.0, 30.0)],
            ),
        ),
        f(
            "space_between_single_item",
            node(1, al(row(FIXED, (100.0, 20.0)), |a| a.gap = Gap::Auto), vec![rect(2, 20.0, 10.0)]),
        ),
        f(
            "align_self_overrides",
            node(
                1,
                al(row(FIXED, (100.0, 50.0)), |a| a.cross_align = Align::Center),
                vec![
                    rect(2, 10.0, 10.0),
                    LayoutNode::new(3, with(LayoutStyle::fixed(10.0, 10.0), |s| s.align_self = Some(Align::End))),
                    LayoutNode::new(4, with(LayoutStyle::fixed(10.0, 10.0), |s| s.align_self = Some(Align::Start))),
                ],
            ),
        ),
        f(
            "center_overflow",
            node(1, al(row(FIXED, (40.0, 10.0)), |a| a.main_align = MainAlign::Center), vec![rect(2, 60.0, 10.0)]),
        ),
        f(
            "wrap_lines_cross_gap",
            node(
                1,
                al(row(sz(Sizing::Fixed, Sizing::Hug), (100.0, 0.0)), |a| {
                    a.wrap = true;
                    a.gap = Gap::Fixed(10.0);
                    a.cross_gap = 5.0;
                    a.cross_align = Align::Center;
                }),
                vec![
                    rect(2, 40.0, 10.0),
                    rect(3, 40.0, 20.0),
                    rect(4, 40.0, 10.0),
                    rect(5, 90.0, 10.0),
                    rect(6, 120.0, 10.0),
                ],
            ),
        ),
        f(
            "wrap_fill_and_content_end",
            node(
                1,
                al(row(FIXED, (200.0, 100.0)), |a| {
                    a.wrap = true;
                    a.gap = Gap::Fixed(10.0);
                    a.cross_gap = 10.0;
                    a.wrap_content_align = MainAlign::End;
                }),
                vec![
                    fill_x_minmax(2, Some(60.0), None),
                    fill_x_minmax(3, Some(60.0), None),
                    fill_x_minmax(4, Some(60.0), None),
                    rect(5, 50.0, 20.0),
                    fill_x_minmax(6, Some(30.0), None),
                ],
            ),
        ),
        f(
            "wrap_content_space_between",
            node(
                1,
                al(row(FIXED, (50.0, 100.0)), |a| {
                    a.wrap = true;
                    a.wrap_content_align = MainAlign::SpaceBetween;
                }),
                vec![rect(2, 40.0, 10.0), rect(3, 40.0, 20.0), rect(4, 40.0, 10.0)],
            ),
        ),
        f(
            "wrap_content_center_vertical",
            node(
                1,
                al(col(FIXED, (200.0, 50.0)), |a| {
                    a.wrap = true;
                    a.gap = Gap::Fixed(4.0);
                    a.cross_gap = 6.0;
                    a.wrap_content_align = MainAlign::Center;
                }),
                vec![rect(2, 30.0, 20.0), rect(3, 40.0, 20.0), rect(4, 20.0, 20.0)],
            ),
        ),
        f(
            "wrap_cross_fill_stretches_to_line",
            node(
                1,
                al(row(FIXED, (100.0, 200.0)), |a| a.wrap = true),
                vec![rect(2, 60.0, 30.0), boxed(3, sz(Sizing::Fixed, Sizing::Fill), 30.0, 0.0), rect(4, 60.0, 12.0)],
            ),
        ),
        f(
            "baseline_texts",
            node(
                1,
                al(row(HUG, (0.0, 0.0)), |a| {
                    a.cross_align = Align::Baseline;
                    a.gap = Gap::Fixed(6.0);
                    a.padding = Sides::all(3.0);
                }),
                vec![
                    text(2, 50.0, 20.0, 15.0),
                    text(3, 80.0, 40.0, 30.0),
                    rect(4, 10.0, 10.0),
                    text(5, 20.0, 12.0, 4.0),
                ],
            ),
        ),
        f(
            "baseline_nested_container",
            node(
                1,
                al(row(FIXED, (300.0, 100.0)), |a| a.cross_align = Align::Baseline),
                vec![
                    text(2, 30.0, 10.0, 8.0),
                    node(
                        3,
                        al(col(HUG, (0.0, 0.0)), |a| a.padding = Sides::all(6.0)),
                        vec![text(4, 40.0, 16.0, 12.0), rect(5, 10.0, 30.0)],
                    ),
                    node(
                        6,
                        al(row(HUG, (0.0, 0.0)), |a| {
                            a.padding = Sides { top: 20.0, right: 0.0, bottom: 0.0, left: 0.0 };
                            a.cross_align = Align::Baseline;
                        }),
                        vec![text(7, 10.0, 30.0, 25.0), text(8, 10.0, 10.0, 5.0)],
                    ),
                ],
            ),
        ),
        f(
            "absolute_constraints_in_hug_row",
            node(
                1,
                al(row(sz(Sizing::Hug, Sizing::Hug), (100.0, 50.0)), |a| a.padding = Sides::all(5.0)),
                vec![
                    rect(2, 80.0, 50.0),
                    abs(3, 70.0, 5.0, 20.0, 10.0, Constraint::Max, Constraint::Min),
                    abs(4, 70.0, 5.0, 20.0, 10.0, Constraint::Min, Constraint::Max),
                    abs(5, 10.0, 5.0, 20.0, 10.0, Constraint::MinMax, Constraint::MinMax),
                    abs(6, 40.0, 20.0, 20.0, 10.0, Constraint::Center, Constraint::Center),
                    abs(7, 50.0, 10.0, 20.0, 10.0, Constraint::Scale, Constraint::Scale),
                    rect(8, 70.0, 20.0),
                ],
            ),
        ),
        f(
            "absolute_hugging_child",
            node(
                1,
                row(FIXED, (300.0, 120.0)),
                vec![
                    node(
                        2,
                        with(al(row(HUG, (40.0, 20.0)), |a| a.padding = Sides::all(3.0)), |s| {
                            s.absolute = true;
                            s.position = Point::new(100.0, 40.0);
                            s.constraints = Axes::new(Constraint::Center, Constraint::Max);
                        }),
                        vec![rect(3, 70.0, 12.0)],
                    ),
                    node(
                        4,
                        with(al(col(HUG, (40.0, 20.0)), |_| {}), |s| {
                            s.absolute = true;
                            s.position = Point::new(10.0, 10.0);
                            s.constraints = Axes::new(Constraint::Max, Constraint::Scale);
                        }),
                        vec![rect(5, 25.0, 25.0)],
                    ),
                ],
            ),
        ),
        f(
            "hidden_children_take_no_space",
            node(
                1,
                al(row(HUG, (0.0, 0.0)), |a| a.gap = Gap::Fixed(10.0)),
                vec![
                    rect(2, 20.0, 20.0),
                    LayoutNode::new(3, with(LayoutStyle::fixed(50.0, 50.0), |s| s.visible = false)),
                    rect(4, 20.0, 25.0),
                ],
            ),
        ),
        f(
            "plain_frame_fill_with_constraints",
            node(
                1,
                al(row(FIXED, (360.0, 90.0)), |a| a.gap = Gap::Fixed(10.0)),
                vec![
                    rect(2, 50.0, 90.0),
                    node(
                        3,
                        LayoutStyle { sizing: sz(Sizing::Fill, Sizing::Fill), ..LayoutStyle::fixed(100.0, 40.0) },
                        vec![
                            LayoutNode::new(
                                4,
                                LayoutStyle {
                                    position: Point::new(10.0, 5.0),
                                    constraints: Axes::new(Constraint::MinMax, Constraint::Min),
                                    ..LayoutStyle::fixed(80.0, 10.0)
                                },
                            ),
                            LayoutNode::new(
                                5,
                                LayoutStyle {
                                    position: Point::new(70.0, 25.0),
                                    constraints: Axes::new(Constraint::Max, Constraint::Max),
                                    ..LayoutStyle::fixed(20.0, 10.0)
                                },
                            ),
                            LayoutNode::new(
                                6,
                                LayoutStyle {
                                    position: Point::new(40.0, 10.0),
                                    constraints: Axes::new(Constraint::Center, Constraint::Scale),
                                    ..LayoutStyle::fixed(20.0, 20.0)
                                },
                            ),
                            LayoutNode::new(
                                7,
                                LayoutStyle {
                                    position: Point::new(20.0, 20.0),
                                    constraints: Axes::new(Constraint::Scale, Constraint::MinMax),
                                    ..LayoutStyle::fixed(40.0, 10.0)
                                },
                            ),
                        ],
                    ),
                ],
            ),
        ),
        f(
            "nested_hug_fill_cards",
            node(
                1,
                al(col(sz(Sizing::Fixed, Sizing::Hug), (400.0, 0.0)), |a| {
                    a.padding = Sides::all(10.0);
                    a.gap = Gap::Fixed(8.0);
                }),
                vec![
                    node(
                        2,
                        al(row(sz(Sizing::Fill, Sizing::Hug), (0.0, 0.0)), |a| a.gap = Gap::Fixed(20.0)),
                        vec![
                            node(
                                3,
                                al(col(sz(Sizing::Fill, Sizing::Hug), (0.0, 0.0)), |a| {
                                    a.padding = Sides::all(10.0);
                                    a.gap = Gap::Fixed(4.0);
                                }),
                                vec![boxed(4, sz(Sizing::Fill, Sizing::Fixed), 0.0, 30.0), text(5, 60.0, 16.0, 12.0)],
                            ),
                            node(
                                6,
                                al(col(sz(Sizing::Fill, Sizing::Fill), (0.0, 0.0)), |a| {
                                    a.padding = Sides::all(10.0);
                                    a.main_align = MainAlign::End;
                                }),
                                vec![text(7, 90.0, 16.0, 12.0)],
                            ),
                        ],
                    ),
                    node(
                        8,
                        al(row(sz(Sizing::Hug, Sizing::Hug), (0.0, 0.0)), |a| a.padding = Sides::all(2.0)),
                        vec![text(9, 33.0, 11.0, 9.0)],
                    ),
                ],
            ),
        ),
        f(
            "vertical_hug_with_fill_width_child",
            node(
                1,
                al(col(HUG, (0.0, 0.0)), |a| a.gap = Gap::Fixed(3.0)),
                vec![
                    rect(2, 60.0, 10.0),
                    boxed(3, sz(Sizing::Fill, Sizing::Fixed), 0.0, 14.0),
                    text(4, 40.0, 10.0, 8.0),
                ],
            ),
        ),
        f(
            "strokes_in_layout",
            node(
                1,
                al(with(row(HUG, (0.0, 0.0)), |s| s.stroke = stroke(6.0, StrokeAlign::Center)), |a| {
                    a.padding = Sides::all(10.0);
                    a.strokes_in_layout = true;
                    a.gap = Gap::Fixed(3.0);
                }),
                vec![
                    LayoutNode::new(
                        2,
                        LayoutStyle { stroke: stroke(4.0, StrokeAlign::Outside), ..LayoutStyle::fixed(20.0, 20.0) },
                    ),
                    LayoutNode::new(
                        3,
                        LayoutStyle { stroke: stroke(4.0, StrokeAlign::Inside), ..LayoutStyle::fixed(20.0, 20.0) },
                    ),
                    LayoutNode::new(
                        4,
                        LayoutStyle {
                            stroke: stroke(4.0, StrokeAlign::Center),
                            sizing: sz(Sizing::Fixed, Sizing::Fill),
                            ..LayoutStyle::fixed(20.0, 0.0)
                        },
                    ),
                ],
            ),
        ),
        f(
            "strokes_in_layout_absolute_children",
            node(
                1,
                al(
                    with(row(FIXED, (200.0, 100.0)), |s| {
                        s.stroke = Stroke {
                            widths: Sides { top: 2.0, right: 8.0, bottom: 4.0, left: 6.0 },
                            align: StrokeAlign::Inside,
                        }
                    }),
                    |a| {
                        a.strokes_in_layout = true;
                    },
                ),
                vec![
                    rect(2, 30.0, 30.0),
                    abs(3, 20.0, 20.0, 40.0, 20.0, Constraint::Min, Constraint::Max),
                    abs(4, 100.0, 30.0, 40.0, 20.0, Constraint::Center, Constraint::Center),
                    abs(5, 50.0, 50.0, 40.0, 20.0, Constraint::Scale, Constraint::Scale),
                    abs(6, 10.0, 70.0, 150.0, 20.0, Constraint::MinMax, Constraint::Min),
                ],
            ),
        ),
        f(
            "hug_container_min_max",
            node(
                1,
                al(
                    with(row(HUG, (0.0, 0.0)), |s| {
                        s.min.x = Some(150.0);
                        s.max.y = Some(25.0);
                    }),
                    |a| {
                        a.main_align = MainAlign::Center;
                        a.cross_align = Align::Center;
                    },
                ),
                vec![rect(2, 40.0, 30.0), rect(3, 30.0, 10.0)],
            ),
        ),
        f(
            "fixed_children_min_max",
            node(
                1,
                row(HUG, (0.0, 0.0)),
                vec![
                    LayoutNode::new(
                        2,
                        with(LayoutStyle::fixed(50.0, 50.0), |s| {
                            s.max.x = Some(30.0);
                            s.min.y = Some(60.0);
                        }),
                    ),
                    rect(3, 10.0, 10.0),
                ],
            ),
        ),
        f(
            "grid_fixed_hug_fr",
            node(
                1,
                al(
                    grid(
                        vec![Track::Fixed(50.0), Track::Hug, Track::Fr(1.0), Track::Fr(2.0)],
                        vec![Track::Hug, Track::Fixed(30.0)],
                        (10.0, 6.0),
                        FIXED,
                        (400.0, 120.0),
                    ),
                    |a| a.padding = Sides::all(8.0),
                ),
                vec![
                    rect(2, 20.0, 10.0),
                    rect(3, 35.0, 25.0),
                    boxed(4, FILL, 0.0, 0.0),
                    boxed(5, FILL, 0.0, 0.0),
                    rect(6, 45.0, 12.0),
                    text(7, 30.0, 14.0, 10.0),
                ],
            ),
        ),
        f(
            "grid_spans_explicit",
            node(
                1,
                al(grid(vec![Track::Hug, Track::Hug, Track::Hug], vec![], (5.0, 5.0), HUG, (0.0, 0.0)), |a| {
                    a.padding = Sides::all(2.0)
                }),
                vec![
                    rect(2, 30.0, 10.0),
                    rect(3, 20.0, 10.0),
                    placed(rect(4, 10.0, 30.0), Some(2), 1, Some(0), 2),
                    placed(rect(5, 50.0, 5.0), None, 2, None, 1),
                    placed(rect(6, 100.0, 10.0), Some(0), 3, None, 1),
                ],
            ),
        ),
        f(
            "grid_span_prefers_unsized_track",
            node(
                1,
                grid(vec![Track::Hug, Track::Hug, Track::Hug], vec![], (4.0, 4.0), HUG, (0.0, 0.0)),
                vec![
                    rect(2, 50.0, 10.0),
                    placed(rect(3, 200.0, 10.0), Some(0), 2, Some(1), 1),
                    placed(rect(4, 300.0, 10.0), Some(0), 3, Some(2), 1),
                ],
            ),
        ),
        f(
            "grid_hug_with_fr",
            node(
                1,
                grid(
                    vec![Track::Fr(1.0), Track::Fr(2.0), Track::Fixed(20.0)],
                    vec![Track::Fr(1.0), Track::Hug],
                    (10.0, 4.0),
                    HUG,
                    (0.0, 0.0),
                ),
                vec![
                    rect(2, 30.0, 10.0),
                    rect(3, 50.0, 20.0),
                    rect(4, 10.0, 10.0),
                    placed(rect(5, 90.0, 8.0), None, 2, None, 1),
                ],
            ),
        ),
        f(
            "grid_cell_alignment",
            node(
                1,
                al(
                    grid(
                        vec![Track::Fixed(100.0), Track::Fixed(60.0)],
                        vec![Track::Fixed(50.0), Track::Fixed(50.0)],
                        (0.0, 0.0),
                        FIXED,
                        (160.0, 100.0),
                    ),
                    |a| {
                        a.main_align = MainAlign::Center;
                        a.cross_align = Align::End;
                    },
                ),
                vec![
                    rect(2, 20.0, 10.0),
                    LayoutNode::new(
                        3,
                        with(LayoutStyle::fixed(20.0, 10.0), |s| {
                            s.justify_self = Some(Align::End);
                            s.align_self = Some(Align::Center);
                        }),
                    ),
                    LayoutNode::new(4, with(LayoutStyle::fixed(20.0, 10.0), |s| s.justify_self = Some(Align::Start))),
                    boxed(5, sz(Sizing::Fill, Sizing::Fixed), 0.0, 10.0),
                ],
            ),
        ),
        f(
            "grid_fill_items_with_stroke_margins",
            node(
                1,
                al(
                    grid(
                        vec![Track::Fixed(60.0), Track::Fixed(40.0)],
                        vec![Track::Fixed(40.0)],
                        (4.0, 0.0),
                        FIXED,
                        (104.0, 40.0),
                    ),
                    |a| a.strokes_in_layout = true,
                ),
                vec![
                    LayoutNode::new(
                        2,
                        LayoutStyle {
                            sizing: FILL,
                            max: Axes::new(None, Some(30.0)),
                            stroke: stroke(2.0, StrokeAlign::Outside),
                            ..LayoutStyle::default()
                        },
                    ),
                    LayoutNode::new(
                        3,
                        LayoutStyle {
                            sizing: FILL,
                            stroke: stroke(4.0, StrokeAlign::Center),
                            ..LayoutStyle::default()
                        },
                    ),
                ],
            ),
        ),
        f(
            "grid_auto_flow_definite_column",
            node(
                1,
                grid(
                    vec![Track::Fixed(30.0), Track::Fixed(30.0), Track::Fixed(30.0)],
                    vec![],
                    (2.0, 2.0),
                    HUG,
                    (0.0, 0.0),
                ),
                vec![
                    rect(2, 10.0, 10.0),
                    rect(3, 10.0, 15.0),
                    placed(rect(4, 10.0, 10.0), Some(0), 1, None, 1),
                    placed(rect(5, 10.0, 10.0), None, 1, Some(0), 1),
                    placed(rect(6, 60.0, 20.0), None, 2, None, 2),
                    rect(7, 10.0, 10.0),
                ],
            ),
        ),
        f(
            "wrap_gap_auto_lines",
            node(
                1,
                al(row(sz(Sizing::Fixed, Sizing::Hug), (130.0, 0.0)), |a| {
                    a.wrap = true;
                    a.gap = Gap::Auto;
                    a.cross_gap = 3.0;
                    a.cross_align = Align::End;
                }),
                vec![
                    rect(2, 40.0, 10.0),
                    rect(3, 40.0, 14.0),
                    rect(4, 40.0, 10.0),
                    rect(5, 70.0, 10.0),
                    rect(6, 50.0, 12.0),
                    rect(7, 100.0, 10.0),
                ],
            ),
        ),
        f(
            "vertical_fill_min_max",
            node(
                1,
                al(col(FIXED, (60.0, 240.0)), |a| a.gap = Gap::Fixed(5.0)),
                vec![
                    LayoutNode::new(
                        2,
                        LayoutStyle {
                            sizing: sz(Sizing::Fixed, Sizing::Fill),
                            min: Axes::new(None, Some(120.0)),
                            ..LayoutStyle::fixed(20.0, 0.0)
                        },
                    ),
                    LayoutNode::new(
                        3,
                        LayoutStyle {
                            sizing: sz(Sizing::Fill, Sizing::Fill),
                            max: Axes::new(Some(30.0), Some(20.0)),
                            ..LayoutStyle::fixed(0.0, 0.0)
                        },
                    ),
                    boxed(4, sz(Sizing::Fixed, Sizing::Fill), 10.0, 0.0),
                ],
            ),
        ),
        f(
            "baseline_with_stretch_and_overrides",
            node(
                1,
                al(row(sz(Sizing::Hug, Sizing::Fixed), (0.0, 60.0)), |a| {
                    a.cross_align = Align::Baseline;
                    a.padding = Sides::symmetric(4.0, 0.0);
                }),
                vec![
                    text(2, 20.0, 20.0, 16.0),
                    boxed(3, sz(Sizing::Fixed, Sizing::Fill), 10.0, 0.0),
                    LayoutNode::new(4, with(LayoutStyle::fixed(10.0, 10.0), |s| s.align_self = Some(Align::End))),
                    text(5, 20.0, 30.0, 10.0),
                ],
            ),
        ),
        f(
            "grid_row_locked_and_implicit_columns",
            node(
                1,
                grid(
                    vec![Track::Fixed(20.0), Track::Fixed(20.0)],
                    vec![Track::Fixed(15.0)],
                    (3.0, 3.0),
                    HUG,
                    (0.0, 0.0),
                ),
                vec![
                    placed(rect(2, 10.0, 10.0), None, 1, Some(1), 1),
                    placed(rect(3, 10.0, 10.0), None, 1, Some(1), 1),
                    placed(rect(4, 35.0, 10.0), Some(3), 1, None, 1),
                    rect(5, 10.0, 22.0),
                    placed(rect(6, 10.0, 10.0), None, 1, Some(1), 1),
                ],
            ),
        ),
        f(
            "deep_mixed_nesting",
            node(
                1,
                al(row(FIXED, (500.0, 220.0)), |a| {
                    a.padding = Sides::all(12.0);
                    a.gap = Gap::Fixed(12.0);
                    a.cross_align = Align::Center;
                }),
                vec![
                    node(
                        2,
                        al(col(sz(Sizing::Fixed, Sizing::Fill), (120.0, 0.0)), |a| {
                            a.gap = Gap::Auto;
                            a.padding = Sides::all(6.0);
                        }),
                        vec![
                            rect(3, 40.0, 20.0),
                            boxed(4, sz(Sizing::Fill, Sizing::Fixed), 0.0, 20.0),
                            text(5, 50.0, 12.0, 9.0),
                        ],
                    ),
                    node(
                        6,
                        al(col(sz(Sizing::Fill, Sizing::Hug), (0.0, 0.0)), |a| a.gap = Gap::Fixed(6.0)),
                        vec![
                            node(
                                7,
                                al(row(sz(Sizing::Fill, Sizing::Hug), (0.0, 0.0)), |a| {
                                    a.wrap = true;
                                    a.gap = Gap::Fixed(6.0);
                                    a.cross_gap = 6.0;
                                }),
                                (10..18).map(|k| rect(k, 30.0 + (k % 3) as f64 * 10.0, 16.0)).collect(),
                            ),
                            node(
                                20,
                                al(
                                    grid(
                                        vec![Track::Fr(1.0), Track::Fr(1.0)],
                                        vec![],
                                        (6.0, 6.0),
                                        sz(Sizing::Fill, Sizing::Hug),
                                        (0.0, 0.0),
                                    ),
                                    |_| {},
                                ),
                                vec![
                                    boxed(21, sz(Sizing::Fill, Sizing::Fixed), 0.0, 20.0),
                                    text(22, 40.0, 14.0, 11.0),
                                    placed(boxed(23, sz(Sizing::Fill, Sizing::Fixed), 0.0, 10.0), None, 2, None, 1),
                                ],
                            ),
                        ],
                    ),
                    node(
                        30,
                        al(row(HUG, (0.0, 0.0)), |a| a.cross_align = Align::Baseline),
                        vec![text(31, 20.0, 30.0, 24.0), text(32, 20.0, 12.0, 9.0)],
                    ),
                ],
            ),
        ),
    ]
}
