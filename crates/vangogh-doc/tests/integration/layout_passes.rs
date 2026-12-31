//! How much layout work an edit costs (H1 R16): setting a look (name, fills, …) skips the
//! layout pass, and an edit lays out its auto-layout tree once, not again over its own results.
//! Its own process: it installs a text measurer that counts calls.

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use vangogh_doc::{Actor, Doc, IdGen, Op, Transaction};
use vangogh_schema::{
    Affine, AutoLayout, Color, LayoutItem, Node, NodeId, NodeKind, Paint, Size, Sizing, TextData, TextResize,
};

static MEASURED: AtomicUsize = AtomicUsize::new(0);
/// The tests count calls of one measurer: one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

fn measure(t: &TextData, _: Option<f64>) -> (f64, f64, Option<f64>, Option<f64>) {
    MEASURED.fetch_add(1, Ordering::SeqCst);
    (t.characters.chars().count() as f64 * 8.0, 16.0, Some(12.0), Some(12.0))
}

fn tx(ops: Vec<Op>) -> Transaction {
    Transaction::new(ops, Actor::System, "test")
}

/// A hugging horizontal auto-layout frame holding a rectangle and two texts.
fn setup() -> (Doc, NodeId, NodeId) {
    vangogh_doc::layout::set_text_measurer(measure);
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let mut ids = IdGen::for_session(1, &doc);
    let mut frame = Node::new(ids.next_id(), NodeKind::Frame, Some(page), doc.index_for_append(page), "Row");
    frame.auto_layout = Some(AutoLayout { gap: 8.0, ..Default::default() });
    frame.layout = Some(LayoutItem { sizing_h: Sizing::Hug, sizing_v: Sizing::Hug, ..Default::default() });
    let f = frame.id;
    doc.apply(tx(vec![Op::create(frame)])).unwrap();
    let mut rect = Node::new(ids.next_id(), NodeKind::Rectangle, Some(f), doc.index_for_append(f), "Box");
    rect.size = Size::new(40.0, 40.0);
    let r = rect.id;
    doc.apply(tx(vec![Op::create(rect)])).unwrap();
    for s in ["Hello", "world"] {
        let text = TextData { characters: s.into(), resize: TextResize::AutoWidth, ..TextData::default() };
        let mut n = Node::new(ids.next_id(), NodeKind::Text, Some(f), doc.index_for_append(f), s);
        n.text = Some(text);
        doc.apply(tx(vec![Op::create(n)])).unwrap();
    }
    assert_eq!(doc.get(f).unwrap().size, Size::new(40.0 + 8.0 + 40.0 + 8.0 + 40.0, 40.0));
    (doc, f, r)
}

#[test]
fn an_edit_lays_out_its_tree_once() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut doc, f, r) = setup();
    // What one layout of the tree from scratch measures (a copy keeps no layout tree).
    MEASURED.store(0, Ordering::SeqCst);
    assert!(crate::fresh_layout(&doc.clone()).is_empty());
    let once = MEASURED.load(Ordering::SeqCst);
    assert!(once > 0);
    // Resizing the rectangle reflows the row (its texts move, the frame grows) in one pass. A
    // copy has no kept layout tree: it lays the row out once, not again over its own results.
    let resize = || tx(vec![Op::set(r, "size", Size::new(60.0, 40.0))]);
    let mut copy = doc.clone();
    MEASURED.store(0, Ordering::SeqCst);
    let a = copy.apply(resize()).unwrap();
    assert!(a.tx.ops.len() > 1, "the row reflows");
    assert_eq!(copy.get(f).unwrap().size.w, 60.0 + 8.0 + 40.0 + 8.0 + 40.0);
    assert_eq!(MEASURED.load(Ordering::SeqCst), once, "the tree was laid out more than once");
    // The document keeps the tree it laid out last: the edit re-lays out only what it touches
    // (less measuring), with the same result.
    MEASURED.store(0, Ordering::SeqCst);
    let b = doc.apply(resize()).unwrap();
    assert!(MEASURED.load(Ordering::SeqCst) < once);
    assert_eq!((b.tx.ops, doc.document()), (a.tx.ops, copy.document()));
}

#[test]
fn setting_looks_skips_layout() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut doc, _, r) = setup();
    // Stale stored geometry (as an old file could have): a layout pass would move the box back.
    let stale = Affine::translate(500.0, 500.0);
    doc.apply(tx(vec![Op::set(r, "transform", stale)])).unwrap();
    assert_eq!(doc.get(r).unwrap().transform, Affine::IDENTITY, "a geometric set is laid out");
    let mut d = doc.clone();
    // Force the stale box in without the pass: a hidden layer is skipped by layout.
    d.apply(tx(vec![Op::set(r, "visible", false)])).unwrap();
    d.apply(tx(vec![Op::set(r, "transform", stale)])).unwrap();
    let looks = [
        Op::set(r, "name", "Renamed"),
        Op::set(r, "fills", vec![Paint::solid(Color::from_hex("#FF0000").unwrap())]),
        Op::set(r, "opacity", 0.5),
        Op::set(r, "locked", true),
    ];
    for op in looks {
        MEASURED.store(0, Ordering::SeqCst);
        let a = d.apply(tx(vec![op])).unwrap();
        assert_eq!(a.tx.ops.len(), 1, "{:?} ran the layout pass", a.tx.ops[0]);
        assert_eq!(MEASURED.load(Ordering::SeqCst), 0);
    }
    assert_eq!(d.get(r).unwrap().transform, stale);
}
