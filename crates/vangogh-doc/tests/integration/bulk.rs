//! Bulk structure edits scale linearly (H1 R17): deleting every layer of a page, and undoing
//! it, edit the page's child list once per transaction, not once per layer. Compared as a ratio
//! between two sizes, so the test doesn't depend on the machine or its load.

use std::time::Instant;
use vangogh_doc::{Actor, Doc, IdGen, Op, Transaction};
use vangogh_schema::{FractionalIndex, Node, NodeKind};

/// A page of `n` sibling layers, and the transaction that deletes them.
fn siblings(n: usize) -> (Doc, Vec<Op>) {
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let mut ids = IdGen::for_session(1, &doc);
    let indexes = FractionalIndex::n_between(None, None, n);
    let create: Vec<Op> = indexes
        .into_iter()
        .map(|index| Op::create(Node::new(ids.next_id(), NodeKind::Rectangle, Some(page), index, "R")))
        .collect();
    doc.apply(Transaction::new(create, Actor::System, "create")).unwrap();
    let delete: Vec<Op> = doc.children(page).iter().map(|id| Op::Delete { id: *id }).collect();
    (doc, delete)
}

/// Seconds to delete the layers of `page` in one transaction, and to undo that.
fn delete_and_undo((doc, delete): &(Doc, Vec<Op>)) -> [f64; 2] {
    let page = doc.pages()[0];
    let mut d = doc.clone();
    let t = Instant::now();
    let applied = d.apply(Transaction::new(delete.clone(), Actor::System, "delete")).unwrap();
    let del = t.elapsed().as_secs_f64();
    let t = Instant::now();
    d.apply(Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
    let undo = t.elapsed().as_secs_f64();
    assert_eq!(d.children(page), doc.children(page));
    [del, undo]
}

#[test]
fn deleting_many_siblings_and_undoing_it_is_linear() {
    let (small, large) = (siblings(2_000), siblings(20_000));
    // The fastest round of each size: a crowded machine slows some rounds, a quadratic edit slows
    // all of them. 10× the layers take about 10× the time when linear, about 100× when quadratic.
    let (mut few, mut many) = ([f64::MAX; 2], [f64::MAX; 2]);
    let mut grew = [f64::MAX; 2];
    for _ in 0..20 {
        for (best, page) in [(&mut few, &small), (&mut many, &large)] {
            let took = delete_and_undo(page);
            *best = [best[0].min(took[0]), best[1].min(took[1])];
        }
        grew = [many[0] / few[0], many[1] / few[1]];
        if grew.iter().all(|x| *x < 30.0) {
            break;
        }
    }
    let [del, undo] = grew;
    eprintln!("10× the layers: delete {del:.1}×, undo {undo:.1}×");
    assert!(del < 30.0, "deleting 10× the layers took {del:.0}× as long");
    assert!(undo < 30.0, "undoing 10× the deletes took {undo:.0}× as long");
}
