//! docs/14-style budget for the lint engine: a 10k-layer document linted in < 50 ms.
//! Also: comparing the screens one AI run changed, and the sampled-background worst case.
//!
//! The document is `common/scene.rs`: 47 phone screens × 214 layers (10k) with ~15 planted
//! problems per screen. `scene::with_system` adds color variables (most fills bound, some not)
//! and semantics, so every rule does real work.
//!
//! `cargo bench -p vangogh-lint`

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use vangogh_doc::Doc;
use vangogh_lint::{Config, Linter, lint_report};
use vangogh_schema::{GradientKind, Paint};

#[path = "common/scene.rs"]
mod scene;

fn bench(c: &mut Criterion) {
    let plain = scene::document(47);
    let doc = scene::with_system(plain.clone());
    let layers = plain.len();
    assert!(layers >= 10_000, "{layers}");
    let config = Config::default();
    let first_screen = [doc.children(doc.pages()[0])[0]];
    // What one AI run typically changes: one card and everything in it.
    let card = doc.children(first_screen[0])[3];
    let changed: Vec<_> = doc.subtree(card);
    // The worst case for the background: every card background a gradient, so every text in a
    // card is sampled across its box instead of resolved in one step.
    let mut d = doc.document().clone();
    for n in d.nodes.values_mut().filter(|n| n.name == "Background") {
        std::sync::Arc::make_mut(n).fills = vec![Paint::gradient(GradientKind::Linear, vangogh_schema::Color::WHITE)];
    }
    let gradients = Doc::from_document(d).unwrap();
    // Every card chooses Light or Dark: hundreds of mode choices, two distinct contexts.
    let modes = scene::with_mode_choices(doc.clone());

    let report = lint_report(&doc, None, &config, &());
    eprintln!(
        "{layers} layers → {} findings (score {}): {:?}",
        report.findings.len(),
        report.summary.score,
        report.summary.by_rule
    );

    let mut g = c.benchmark_group("lint");
    g.bench_function("10k layers, no design system", |b| b.iter(|| black_box(lint_report(&plain, None, &config, &()))));
    g.bench_function("10k layers, variables + semantics", |b| {
        b.iter(|| black_box(lint_report(&doc, None, &config, &())))
    });
    g.bench_function("10k layers, one screen in scope", |b| {
        b.iter(|| black_box(lint_report(&doc, Some(&first_screen), &config, &())))
    });
    g.bench_function("10k layers, compare: one card changed", |b| {
        b.iter(|| black_box(Linter::standard().compare(&doc, &doc, &changed, &config, &(), None)))
    });
    g.bench_function("10k layers, a mode choice on every card", |b| {
        b.iter(|| black_box(lint_report(&modes, None, &config, &())))
    });
    g.bench_function("10k layers, gradient card backgrounds (sampled)", |b| {
        b.iter(|| black_box(lint_report(&gradients, None, &config, &())))
    });
    g.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
