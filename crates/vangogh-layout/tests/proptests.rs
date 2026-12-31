//! Property tests: random trees never produce NaN or negative sizes; Fill children exactly fill
//! a fixed container; incremental relayout equals a full layout; RTL is the mirror image of LTR.

mod common;

use common::*;
use proptest::prelude::*;
use vangogh_layout::*;

fn arb_sizing() -> impl Strategy<Value = Sizing> {
    prop_oneof![Just(Sizing::Fixed), Just(Sizing::Hug), Just(Sizing::Fill)]
}

fn arb_len(max: f64) -> impl Strategy<Value = f64> {
    prop_oneof![Just(0.0), (0u32..=(max as u32 * 4)).prop_map(|v| v as f64 / 4.0), 0.0..max]
}

fn arb_opt_len() -> impl Strategy<Value = Option<f64>> {
    prop_oneof![4 => Just(None), 1 => arb_len(200.0).prop_map(Some)]
}

fn arb_align() -> impl Strategy<Value = Align> {
    prop_oneof![Just(Align::Start), Just(Align::Center), Just(Align::End), Just(Align::Baseline)]
}

fn arb_main_align() -> impl Strategy<Value = MainAlign> {
    prop_oneof![Just(MainAlign::Start), Just(MainAlign::Center), Just(MainAlign::End), Just(MainAlign::SpaceBetween)]
}

fn arb_constraint() -> impl Strategy<Value = Constraint> {
    prop_oneof![
        Just(Constraint::Min),
        Just(Constraint::Max),
        Just(Constraint::MinMax),
        Just(Constraint::Center),
        Just(Constraint::Scale)
    ]
}

fn arb_track() -> impl Strategy<Value = Track> {
    prop_oneof![
        arb_len(120.0).prop_map(Track::Fixed),
        (0u32..4).prop_map(|f| Track::Fr(f as f64 * 0.75)),
        Just(Track::Hug)
    ]
}

fn arb_line() -> impl Strategy<Value = GridLine> {
    (prop_oneof![3 => Just(None), 1 => (0u32..4).prop_map(Some)], 1u32..3)
        .prop_map(|(start, span)| GridLine { start, span })
}

fn arb_auto_layout() -> impl Strategy<Value = AutoLayout> {
    (
        (prop_oneof![2 => Just(LayoutMode::Horizontal), 2 => Just(LayoutMode::Vertical), 1 => Just(LayoutMode::Grid)], any::<bool>()),
        (prop_oneof![Just(Gap::Auto), (-10.0..30.0f64).prop_map(Gap::Fixed)], arb_len(20.0)),
        (arb_len(20.0), arb_len(20.0), arb_len(20.0), arb_len(20.0)),
        (arb_main_align(), arb_align(), arb_main_align()),
        (any::<bool>(), any::<bool>()),
        (prop::collection::vec(arb_track(), 0..4), prop::collection::vec(arb_track(), 0..3), arb_len(15.0), arb_len(15.0)),
    )
        .prop_map(|((mode, wrap), (gap, cross_gap), (t, r, b, l), (ma, ca, wa), (sil, rz), (columns, rows, cg, rg))| AutoLayout {
            mode,
            wrap,
            gap,
            cross_gap,
            padding: Sides { top: t, right: r, bottom: b, left: l },
            main_align: ma,
            cross_align: ca,
            wrap_content_align: wa,
            strokes_in_layout: sil,
            reverse_z: rz,
            grid: GridTracks { columns, rows, column_gap: cg, row_gap: rg },
        })
}

fn arb_style(container: bool) -> impl Strategy<Value = LayoutStyle> {
    let layout = if container { arb_auto_layout().prop_map(Some).boxed() } else { Just(None).boxed() };
    (
        (arb_sizing(), arb_sizing(), arb_len(300.0), arb_len(300.0)),
        (arb_opt_len(), arb_opt_len(), arb_opt_len(), arb_opt_len()),
        (prop::bool::weighted(0.1), prop::bool::weighted(0.9), -50.0..250.0f64, -50.0..250.0f64),
        (arb_constraint(), arb_constraint(), prop::option::of(arb_align()), prop::option::of(arb_align())),
        (arb_line(), arb_line()),
        (
            arb_len(6.0),
            arb_len(6.0),
            prop_oneof![Just(StrokeAlign::Inside), Just(StrokeAlign::Center), Just(StrokeAlign::Outside)],
            prop::bool::weighted(0.3),
        ),
        layout,
    )
        .prop_map(
            |(
                (sx, sy, w, h),
                (minx, miny, maxx, maxy),
                (absolute, visible, px, py),
                (cx, cy, als, js),
                (gc, gr),
                (sw, swr, sa, rtl),
                layout,
            )| {
                LayoutStyle {
                    visible,
                    position: Point::new(px, py),
                    size: Size::new(w, h),
                    sizing: Axes::new(sx, sy),
                    min: Axes::new(minx, miny),
                    max: Axes::new(maxx, maxy),
                    absolute,
                    constraints: Axes::new(cx, cy),
                    align_self: als,
                    justify_self: js,
                    grid: GridPlacement { column: gc, row: gr },
                    stroke: Stroke { widths: Sides { right: swr, ..Sides::all(sw) }, align: sa },
                    layout,
                    direction: if rtl { Direction::Rtl } else { Direction::Ltr },
                }
            },
        )
}

fn arb_measure() -> impl Strategy<Value = Option<Measure>> {
    prop_oneof![
        2 => Just(None),
        1 => (arb_len(120.0), arb_len(60.0), prop::option::of(0.0..60.0f64))
            .prop_map(|(w, h, b)| Some(Measure::Static(Measured { size: Size::new(w, h), first_baseline: b, last_baseline: b }))),
        1 => (1u32..40, 3.0..12.0f64, 10.0..24.0f64).prop_map(|(chars, glyph, line)| {
            Some(wrapping_text(0, HUG, chars, glyph, line).measure.unwrap())
        }),
    ]
}

fn arb_leaf() -> impl Strategy<Value = LayoutNode> {
    (arb_style(false), arb_measure()).prop_map(|(style, measure)| LayoutNode {
        id: NodeId(0),
        style,
        measure,
        children: vec![],
    })
}

fn arb_tree() -> impl Strategy<Value = LayoutNode> {
    arb_leaf().prop_recursive(4, 48, 5, |inner| {
        (arb_style(true), prop::collection::vec(inner, 0..5)).prop_map(|(style, children)| LayoutNode {
            id: NodeId(0),
            style,
            measure: None,
            children,
        })
    })
}

fn number(n: &mut LayoutNode, next: &mut u64) {
    n.id = NodeId(*next);
    *next += 1;
    for c in &mut n.children {
        number(c, next);
    }
}

fn numbered(mut n: LayoutNode) -> LayoutNode {
    number(&mut n, &mut 1);
    n
}

fn find_mut(n: &mut LayoutNode, id: NodeId) -> Option<&mut LayoutNode> {
    if n.id == id {
        return Some(n);
    }
    n.children.iter_mut().find_map(|c| find_mut(c, id))
}

fn snapshot(t: &LayoutTree) -> Vec<(NodeId, Layout)> {
    layouts(t)
}

fn sane(l: &Layout) -> bool {
    let f = |v: f64| v.is_finite();
    f(l.x)
        && f(l.y)
        && f(l.width)
        && f(l.height)
        && l.width >= 0.0
        && l.height >= 0.0
        && l.first_baseline.is_none_or(f)
        && l.last_baseline.is_none_or(f)
}

#[derive(Debug, Clone)]
enum Mutation {
    Style(u64, Box<(LayoutStyle, LayoutStyle)>),
    Measure(u64, Option<Measure>),
}

fn arb_mutation() -> impl Strategy<Value = Mutation> {
    prop_oneof![
        4 => (any::<u64>(), arb_style(false), arb_style(true)).prop_map(|(k, a, b)| Mutation::Style(k, Box::new((a, b)))),
        1 => (any::<u64>(), arb_measure()).prop_map(|(k, m)| Mutation::Measure(k, m)),
    ]
}

/// Apply `m` to both the incremental tree and the mirror input tree.
fn apply(t: &mut LayoutTree, mirror: &mut LayoutNode, m: Mutation) {
    let ids: Vec<NodeId> = layouts(t).into_iter().map(|(id, _)| id).collect();
    let pick = |k: u64| ids[(k % ids.len() as u64) as usize];
    match m {
        Mutation::Style(k, styles) => {
            let (leaf, container) = *styles;
            let id = pick(k);
            let is_root = id == mirror.id;
            let node = find_mut(mirror, id).unwrap();
            let mut s = if node.style.layout.is_some() { container } else { leaf };
            if is_root {
                s.visible = true;
            }
            node.style = s.clone();
            t.set_style(id, s).unwrap();
        }
        Mutation::Measure(k, m) => {
            let id = pick(k);
            find_mut(mirror, id).unwrap().measure = m.clone();
            t.set_measure(id, m).unwrap();
        }
    }
}

/// Run a property on a thread with a large stack: proptest's generation and shrinking of these
/// deeply nested strategies needs more than the default 2 MiB test-thread stack in debug builds
/// (the engine itself handles 200-deep trees on 2 MiB).
fn check<S: Strategy>(
    cases: u32,
    strategy: impl FnOnce() -> S + Send + 'static,
    test: impl Fn(S::Value) -> Result<(), TestCaseError> + Send + 'static,
) {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            // `PROPTEST_CASES` overrides the case count for longer local runs.
            let cases = std::env::var("PROPTEST_CASES").ok().and_then(|v| v.parse().ok()).unwrap_or(cases);
            let mut runner =
                proptest::test_runner::TestRunner::new(ProptestConfig { cases, ..ProptestConfig::default() });
            if let Err(e) = runner.run(&strategy(), test) {
                panic!("{e}");
            }
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn random_trees_produce_finite_non_negative_layouts() {
    check(512, arb_tree, |root| {
        let root = numbered(root);
        let t = tree(root);
        for (id, l) in layouts(&t) {
            prop_assert!(sane(&l), "{id}: {l:?}");
        }
        Ok(())
    });
}

#[test]
fn relayout_equals_full_layout() {
    check(
        512,
        || (arb_tree(), prop::collection::vec(arb_mutation(), 1..6), any::<bool>()),
        |(root, muts, batch)| {
            let mut mirror = numbered(root);
            let mut t = tree(mirror.clone());
            for m in muts {
                apply(&mut t, &mut mirror, m);
                if !batch {
                    t.compute();
                }
            }
            t.compute();
            let fresh = tree(mirror.clone());
            prop_assert_eq!(snapshot(&t), snapshot(&fresh));
            Ok(())
        },
    );
}

#[test]
fn fill_children_exactly_fill_a_fixed_container() {
    let strategy = || {
        (
            any::<bool>(),
            1usize..7,
            0.0..20.0f64,
            (0.0..30.0f64, 0.0..30.0f64, 0.0..30.0f64, 0.0..30.0f64),
            0.0..900.0f64,
            0.0..400.0f64,
            arb_main_align(),
        )
    };
    check(512, strategy, |(vertical, n, gap, pad, extra, cross, main_align)| {
        let padding = Sides { top: pad.0, right: pad.1, bottom: pad.2, left: pad.3 };
        let main_axis = if vertical { Axis::Y } else { Axis::X };
        let main = padding.sum(main_axis) + gap * (n - 1) as f64 + extra;
        let cross_size = padding.sum(main_axis.cross()) + cross;
        let size = if vertical { (cross_size, main) } else { (main, cross_size) };
        let style = al(stack(if vertical { LayoutMode::Vertical } else { LayoutMode::Horizontal }, FIXED, size), |a| {
            a.gap = Gap::Fixed(gap);
            a.padding = padding;
            a.main_align = main_align;
        });
        let children = (0..n).map(|k| boxed(k as u64 + 2, FILL, 13.0, 17.0)).collect();
        let t = tree(node(1, style, children));
        let ls: Vec<Layout> = (0..n).map(|k| *t.layout(NodeId(k as u64 + 2)).unwrap()).collect();
        let along = |l: &Layout| if vertical { (l.y, l.height, l.x, l.width) } else { (l.x, l.width, l.y, l.height) };
        let tol = 1e-9 * main.max(1.0);
        let start = padding.start(main_axis);
        prop_assert!((along(&ls[0]).0 - start).abs() <= tol);
        let last = along(&ls[n - 1]);
        prop_assert!((last.0 + last.1 - (main - padding.end(main_axis))).abs() <= tol, "{ls:?}");
        let sum: f64 = ls.iter().map(|l| along(l).1).sum();
        prop_assert!((sum - extra).abs() <= tol, "sum {sum} vs {extra}");
        for l in &ls {
            let a = along(l);
            prop_assert!((a.2 - padding.start(main_axis.cross())).abs() <= tol);
            prop_assert!((a.3 - cross).abs() <= tol);
            prop_assert!((a.1 - extra / n as f64).abs() <= tol);
        }
        Ok(())
    });
}

/// The tree seen in a mirror: every direction flipped, left and right padding and strokes swapped.
fn mirrored(mut n: LayoutNode) -> LayoutNode {
    let swap = |s: &mut Sides<f64>| std::mem::swap(&mut s.left, &mut s.right);
    let st = &mut n.style;
    st.direction = match st.direction {
        Direction::Ltr => Direction::Rtl,
        Direction::Rtl => Direction::Ltr,
    };
    swap(&mut st.stroke.widths);
    if let Some(al) = &mut st.layout {
        swap(&mut al.padding);
    }
    n.children = n.children.into_iter().map(mirrored).collect();
    n
}

#[test]
fn rtl_mirrors_ltr() {
    check(512, arb_tree, |root| {
        let root = numbered(root);
        let a = tree(root.clone());
        let b = tree(mirrored(root));
        let parents = parents(&a);
        for (id, la) in layouts(&a) {
            let lb = b.layout(id).unwrap();
            let s = a.style(id).unwrap();
            // In-flow children of auto-layout containers mirror inside their parent; everything
            // else (the root, hidden, absolute and plain-frame children) is placed physically.
            let parent = parents.get(&id).copied();
            let in_flow = s.visible && !s.absolute && parent.is_some_and(|p| a.style(p).unwrap().layout.is_some());
            let x = if in_flow { a.layout(parent.unwrap()).unwrap().width - la.x - la.width } else { la.x };
            let tol = 1e-9 * (1.0 + la.x.abs() + la.width.abs() + x.abs());
            prop_assert!((lb.x - x).abs() <= tol, "{id}: x {} vs {x} ({la:?} / {lb:?})", lb.x);
            prop_assert_eq!(
                (lb.y, lb.width, lb.height, lb.first_baseline, lb.last_baseline),
                (la.y, la.width, la.height, la.first_baseline, la.last_baseline),
                "{}",
                id
            );
        }
        Ok(())
    });
}
