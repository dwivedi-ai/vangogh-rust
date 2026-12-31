//! Incremental relayout: dirtiness bubbles up only through hugging ancestors and down only to
//! children whose size changed; results always equal a full layout.

mod common;

use common::*;
use vangogh_layout::*;

/// page (fixed 1000 wide, hug height) → 20 rows (Fill width, hug height) → 10 cards each.
/// `fixed_cards`: cards are fixed 80 × 60 (a relayout boundary); otherwise they hug.
fn page(fixed_cards: bool) -> LayoutNode {
    let mut rows = Vec::new();
    for r in 0..20u64 {
        let cards = (0..10u64)
            .map(|c| {
                let id = 1000 + r * 100 + c * 10;
                let style = if fixed_cards { col(FIXED, (80.0, 60.0)) } else { col(HUG, (0.0, 0.0)) };
                node(
                    id,
                    al(style, |a| a.padding = Sides::all(4.0)),
                    vec![text(id + 1, 40.0, 16.0, 12.0), rect(id + 2, 20.0, 20.0)],
                )
            })
            .collect();
        rows.push(node(
            100 + r,
            al(row(sz(Sizing::Fill, Sizing::Hug), (0.0, 0.0)), |a| a.gap = Gap::Fixed(4.0)),
            cards,
        ));
    }
    node(1, col(sz(Sizing::Fixed, Sizing::Hug), (1000.0, 0.0)), rows)
}

fn same_as_full(t: &LayoutTree, mirror: LayoutNode) {
    let fresh = tree(mirror);
    assert_eq!(layouts(t), layouts(&fresh));
}

#[test]
fn first_compute_arranges_everything_and_a_clean_compute_does_nothing() {
    let mut t = LayoutTree::new(page(false)).unwrap();
    let stats = t.compute();
    assert_eq!(stats.arranged as usize, layouts(&t).len());
    assert_eq!(t.compute(), LayoutStats::default());
}

#[test]
fn a_change_inside_a_fixed_card_stays_inside_it() {
    let mut t = tree(page(true));
    let leaf = NodeId(1000 + 5 * 100 + 3 * 10 + 1);
    let style = t.style(leaf).unwrap().clone();
    t.set_style(leaf, style).unwrap();
    let stats = t.compute();
    // The card (boundary) re-arranges and the leaf with it; nothing above the card does.
    assert_eq!(stats.arranged, 2, "{stats:?}");
}

#[test]
fn a_change_bubbles_through_hugging_ancestors_only() {
    let mut mirror = page(false);
    let mut t = tree(mirror.clone());
    let leaf = NodeId(1000 + 5 * 100 + 3 * 10 + 1);
    let m = Measure::Static(baseline_at(55.0, 16.0, 12.0));
    t.set_measure(leaf, Some(m.clone())).unwrap();
    let stats = t.compute();
    // Root, the row, the card, the leaf, plus the cards after it in the row (their x moved, not
    // their size: they are re-positioned without re-arranging their subtrees).
    assert!(stats.arranged <= 4, "{stats:?}");
    assert!(stats.measured <= 6, "{stats:?}");
    mirror.children[5].children[3].children[0].measure = Some(m);
    same_as_full(&t, mirror);
    assert_eq!(t.layout(NodeId(1000 + 5 * 100 + 3 * 10)).unwrap().width, 63.0);
    assert_eq!(t.layout(NodeId(1000 + 5 * 100 + 4 * 10)).unwrap().x, (48.0 + 4.0) * 3.0 + 63.0 + 4.0);
}

#[test]
fn fill_children_follow_a_resized_parent() {
    let mut mirror = node(
        1,
        row(FIXED, (300.0, 50.0)),
        vec![
            node(
                2,
                row(sz(Sizing::Fill, Sizing::Fill), (0.0, 0.0)),
                vec![boxed(3, FILL, 0.0, 0.0), boxed(4, FILL, 0.0, 0.0)],
            ),
            rect(5, 100.0, 50.0),
        ],
    );
    let mut t = tree(mirror.clone());
    assert_eq!(t.layout(NodeId(3)).unwrap().width, 100.0);
    let s = with(t.style(NodeId(5)).unwrap().clone(), |s| s.size.width = 50.0);
    mirror.children[1].style = s.clone();
    t.set_style(NodeId(5), s).unwrap();
    let stats = t.compute();
    assert_eq!(t.layout(NodeId(3)).unwrap().width, 125.0);
    assert_eq!(stats.arranged, 5);
    same_as_full(&t, mirror);
}

#[test]
fn baseline_changes_propagate_past_a_size_boundary() {
    // The card is fixed-size, but the row aligns baselines: a new baseline inside the card moves it.
    let card = |id, b| node(id, col(FIXED, (50.0, 40.0)), vec![text(id + 1, 30.0, 16.0, b)]);
    let mut mirror =
        node(1, al(row(HUG, (0.0, 0.0)), |a| a.cross_align = Align::Baseline), vec![card(10, 12.0), card(20, 12.0)]);
    let mut t = tree(mirror.clone());
    assert_eq!(t.layout(NodeId(10)).unwrap().y, 0.0);
    let m = Measure::Static(baseline_at(30.0, 16.0, 4.0));
    t.set_measure(NodeId(11), Some(m.clone())).unwrap();
    t.compute();
    mirror.children[0].children[0].measure = Some(m);
    same_as_full(&t, mirror);
    assert_eq!(t.layout(NodeId(10)).unwrap().y, 8.0);
}

#[test]
fn hidden_toggle_relayouts_siblings() {
    let mut mirror = page(false);
    let mut t = tree(mirror.clone());
    let id = NodeId(1000 + 2 * 100 + 10);
    let s = with(t.style(id).unwrap().clone(), |s| s.visible = false);
    t.set_style(id, s.clone()).unwrap();
    mirror.children[2].children[1].style = s;
    t.compute();
    same_as_full(&t, mirror);
}

#[test]
fn unknown_ids_are_errors() {
    let mut t = tree(page(true));
    assert_eq!(t.set_style(NodeId(77), LayoutStyle::default()), Err(LayoutError::UnknownNode(NodeId(77))));
    assert!(t.layout(NodeId(77)).is_none());
}
