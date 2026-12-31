//! Document store benchmarks (TODO P0.4.14): `cargo bench -p vangogh-doc`.
//! Applying and drafting must stay interactive on 100k-node files.

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use std::hint::black_box;
use vangogh_doc::{Actor, Doc, Draft, Op, Query, Selector, Transaction};
use vangogh_geometry::Affine;
use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};

fn rect(id: NodeId, parent: NodeId, index: FractionalIndex, i: u64) -> Node {
    let mut n = Node::new(id, NodeKind::Rectangle, Some(parent), index, format!("Rect {i}"));
    n.transform = Affine::translate((i % 100) as f64 * 12.0, (i / 100) as f64 * 12.0);
    n
}

/// `n` rectangles in frames of 100 on one page, created in one transaction.
fn big_doc(n: u64) -> (Doc, Vec<NodeId>) {
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let mut ops = vec![];
    let mut frames = vec![];
    let frame_count = n.div_ceil(100);
    let frame_idx = FractionalIndex::n_between(None, None, frame_count as usize);
    let mut counter = 0u32;
    for (f, fi) in frame_idx.into_iter().enumerate() {
        counter += 1;
        let fid = NodeId::new(1, counter);
        let mut frame = Node::new(fid, NodeKind::Frame, Some(page), fi, format!("Frame {f}"));
        frame.size = vangogh_geometry::Size::new(1200.0, 1200.0);
        ops.push(Op::create(frame));
        frames.push(fid);
        let kids = FractionalIndex::n_between(None, None, 100);
        for (k, ki) in kids.into_iter().enumerate() {
            let i = f as u64 * 100 + k as u64;
            if i >= n {
                break;
            }
            counter += 1;
            ops.push(Op::create(rect(NodeId::new(1, counter), fid, ki, i)));
        }
    }
    doc.apply(Transaction::new(ops, Actor::System, "seed")).unwrap();
    (doc, frames)
}

fn benches(c: &mut Criterion) {
    let mut g = c.benchmark_group("doc");
    g.sample_size(10);

    g.bench_function("apply 10k creates (one transaction)", |b| {
        b.iter_batched(|| (), |_| black_box(big_doc(10_000)), BatchSize::PerIteration)
    });

    let (doc100k, frames) = big_doc(100_000);
    let target = doc100k.children(frames[500])[50];
    g.bench_function("set one property on a 100k-node doc", |b| {
        b.iter_batched_ref(
            || doc100k.clone(),
            |d| {
                d.apply(Transaction::new(vec![Op::set(target, "opacity", 0.5)], Actor::System, "set")).unwrap();
            },
            BatchSize::LargeInput,
        )
    });

    let (doc10k, frames10k) = big_doc(10_000);
    g.bench_function("delete a 10k-node subtree (100 frames)", |b| {
        b.iter_batched_ref(
            || doc10k.clone(),
            |d| {
                let ops = frames10k.iter().map(|f| Op::Delete { id: *f }).collect();
                d.apply(Transaction::new(ops, Actor::System, "delete")).unwrap();
            },
            BatchSize::LargeInput,
        )
    });

    // 100k rectangles directly on one page (the renderer benchmark's file): loading validates
    // every node's place in its parent's children list.
    let flat = {
        let mut doc = Doc::new_with_page("Page 1");
        let page = doc.pages()[0];
        let ops = FractionalIndex::n_between(None, None, 100_000)
            .into_iter()
            .enumerate()
            .map(|(i, ix)| Op::create(rect(NodeId::new(2, i as u32 + 1), page, ix, i as u64)))
            .collect();
        doc.apply(Transaction::new(ops, Actor::System, "seed")).unwrap();
        doc.document().clone()
    };
    g.bench_function("load a 100k-sibling document", |b| {
        b.iter_batched(|| flat.clone(), |d| black_box(Doc::from_document(d).unwrap()), BatchSize::LargeInput)
    });
    g.bench_function("draft of a 100k-node doc", |b| b.iter(|| black_box(Draft::new(&doc100k))));

    g.bench_function("query by name over 100k nodes", |b| {
        let q = Query { name: Some("rect 99999".into()), ..Default::default() };
        b.iter(|| black_box(doc100k.query(&q).unwrap()))
    });
    // Every layer is tested: combinators walk up, `:has` walks down each frame.
    for sel in [
        "Frame > Rect[name$=\"99\"][x>=100]",
        "Frame:has(> Rect[name=\"Rect 99999\"])",
        "Rect:visible + Rect",
        "*[bound=\"color/bg/*\"], Instance[component=\"Button\"][variant.size=lg]",
    ] {
        let parsed = Selector::parse(sel).unwrap();
        g.bench_function(format!("select {sel} over 100k nodes"), |b| {
            b.iter(|| black_box(doc100k.select(&parsed, vangogh_schema::ROOT_ID, 1000)))
        });
    }
    g.finish();
}

criterion_group!(doc, benches);
criterion_main!(doc);
