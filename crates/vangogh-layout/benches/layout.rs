//! docs/14 budget: incremental relayout after one property change in a 10k-node nested auto
//! layout ≤ 4 ms.
//!
//! The document: a fixed-width page (vertical, hug height) → 100 sections (horizontal, Fill
//! width, wrap) → 10 cards each (vertical, hug) → a header row (hug) with 3 leaves and a body
//! column (hug) with 4 leaves. 10 101 nodes, 5 levels; texts are measured leaves with baselines.
//!
//! `cargo bench -p vangogh-layout`

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use vangogh_layout::*;

fn text(id: u64, w: f64) -> LayoutNode {
    LayoutNode::new(id, LayoutStyle { sizing: Axes::splat(Sizing::Hug), ..LayoutStyle::default() })
        .with_measure(Measure::Static(baseline_at(w)))
}

/// A 16 px line of text `w` wide, its baseline at 12.
fn baseline_at(w: f64) -> Measured {
    Measured { first_baseline: Some(12.0), last_baseline: Some(12.0), ..Measured::size(w, 16.0) }
}

fn container(
    id: u64,
    mode: LayoutMode,
    sizing: Axes<Sizing>,
    width: f64,
    f: impl FnOnce(&mut AutoLayout),
) -> LayoutStyle {
    let mut al = AutoLayout { mode, gap: Gap::Fixed(8.0), padding: Sides::all(8.0), ..AutoLayout::default() };
    f(&mut al);
    let _ = id;
    LayoutStyle { sizing, size: Size::new(width, 0.0), layout: Some(al), ..LayoutStyle::default() }
}

/// Returns the tree, the id of a leaf deep inside it and of a card next to the leaf's card.
fn document() -> (LayoutNode, NodeId, NodeId) {
    let mut next = 1u64;
    let mut id = || {
        next += 1;
        next
    };
    let hug = Axes::splat(Sizing::Hug);
    let mut sections = Vec::new();
    for s in 0..100 {
        let mut cards = Vec::new();
        for c in 0..10 {
            let header = LayoutNode::new(
                id(),
                container(0, LayoutMode::Horizontal, hug, 0.0, |a| a.cross_align = Align::Baseline),
            )
            .with_children(vec![
                text(id(), 40.0 + (c % 3) as f64),
                LayoutNode::new(id(), LayoutStyle::fixed(12.0, 12.0)),
                text(id(), 24.0),
            ]);
            let body = LayoutNode::new(id(), container(0, LayoutMode::Vertical, hug, 0.0, |_| {})).with_children(vec![
                text(id(), 80.0 + s as f64 % 7.0),
                text(id(), 64.0),
                LayoutNode::new(id(), LayoutStyle::fixed(90.0, 40.0)),
                text(id(), 50.0),
            ]);
            cards.push(
                LayoutNode::new(id(), container(0, LayoutMode::Vertical, hug, 0.0, |a| a.padding = Sides::all(12.0)))
                    .with_children(vec![header, body]),
            );
        }
        let section = container(0, LayoutMode::Horizontal, Axes::new(Sizing::Fill, Sizing::Hug), 0.0, |a| {
            a.wrap = true;
            a.cross_gap = 12.0;
        });
        sections.push(LayoutNode::new(id(), section).with_children(cards));
    }
    let root = LayoutNode::new(
        1,
        container(0, LayoutMode::Vertical, Axes::new(Sizing::Fixed, Sizing::Hug), 1440.0, |a| a.gap = Gap::Fixed(16.0)),
    )
    .with_children(sections);
    // A text in the header of a card in the middle of the page.
    let leaf = root.children[50].children[5].children[0].children[0].id;
    let card = root.children[50].children[3].id;
    (root, leaf, card)
}

fn count(n: &LayoutNode) -> usize {
    1 + n.children.iter().map(count).sum::<usize>()
}

fn bench(c: &mut Criterion) {
    let (doc, leaf, card) = document();
    assert!(count(&doc) > 10_000);

    c.bench_function("full layout, 10k nested auto layout", |b| {
        b.iter_batched(|| LayoutTree::new(doc.clone()).unwrap(), |mut t| black_box(t.compute()), BatchSize::LargeInput)
    });

    let mut t = LayoutTree::new(doc.clone()).unwrap();
    t.compute();
    let mut flip = false;
    c.bench_function("incremental: one leaf text changes width (10k)", |b| {
        b.iter(|| {
            flip = !flip;
            let w = if flip { 41.5 } else { 40.0 };
            t.set_measure(leaf, Some(Measure::Static(baseline_at(w)))).unwrap();
            black_box(t.compute())
        })
    });

    let mut flip = false;
    c.bench_function("incremental: one card toggles visibility (10k)", |b| {
        b.iter(|| {
            flip = !flip;
            let mut s = t.style(card).unwrap().clone();
            s.visible = !flip;
            t.set_style(card, s).unwrap();
            black_box(t.compute())
        })
    });

    let root = t.root();
    let mut flip = false;
    c.bench_function("worst case: page width changes, every section re-wraps (10k)", |b| {
        b.iter(|| {
            flip = !flip;
            let mut s = t.style(root).unwrap().clone();
            s.size.width = if flip { 1200.0 } else { 1440.0 };
            t.set_style(root, s).unwrap();
            black_box(t.compute())
        })
    });
}

criterion_group!(benches, bench);
criterion_main!(benches);
