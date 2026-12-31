//! The kept layout tree (H1 R16) is invisible: after any sequence of edits, the document is
//! exactly where a fresh layout of every auto-layout frame puts it. Property test over random
//! edits of nested auto layout (sizes, sizing, visibility, gaps, padding, absolute layers,
//! creates, deletes, moves, failing transactions and undo).

use crate::fresh_layout;
use proptest::prelude::*;
use vangogh_doc::{Actor, Doc, History, IdGen, Op, Transaction};
use vangogh_schema::{
    Affine, AutoLayout, LayoutItem, LayoutMode, MainAlign, Node, NodeId, NodeKind, Padding, Size, Sizing,
};

fn tx(ops: Vec<Op>) -> Transaction {
    Transaction::new(ops, Actor::System, "test")
}

/// A hugging column of hugging rows of boxes, with a fixed-size frame holding a row.
fn fixture() -> (Doc, IdGen) {
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let mut ids = IdGen::for_session(1, &doc);
    let hug = Some(LayoutItem { sizing_h: Sizing::Hug, sizing_v: Sizing::Hug, ..Default::default() });
    let mut add = |doc: &mut Doc, parent: NodeId, kind: NodeKind, al: Option<LayoutMode>| {
        let mut n = Node::new(ids.next_id(), kind, Some(parent), doc.index_for_append(parent), "n");
        n.size = Size::new(20.0, 10.0);
        if let Some(mode) = al {
            n.auto_layout = Some(AutoLayout { mode, gap: 4.0, padding: Padding::all(2.0), ..Default::default() });
            n.layout = hug;
        }
        let id = n.id;
        doc.apply(tx(vec![Op::create(n)])).unwrap();
        id
    };
    let col = add(&mut doc, page, NodeKind::Frame, Some(LayoutMode::Vertical));
    for _ in 0..3 {
        let row = add(&mut doc, col, NodeKind::Frame, Some(LayoutMode::Horizontal));
        for _ in 0..3 {
            add(&mut doc, row, NodeKind::Rectangle, None);
        }
    }
    let plain = add(&mut doc, col, NodeKind::Frame, None);
    let inner = add(&mut doc, plain, NodeKind::Frame, Some(LayoutMode::Horizontal));
    add(&mut doc, inner, NodeKind::Rectangle, None);
    (doc, ids)
}

#[test]
fn space_between_only_uses_the_stored_minimum_when_wrapping() {
    let (mut doc, _) = fixture();
    let column = doc.children(doc.pages()[0])[0];
    let row = doc.children(column)[0];
    let second = doc.children(row)[1];
    let position = |doc: &Doc| {
        let t = doc.get(second).unwrap().transform;
        (t.e, t.f)
    };
    // 100 px inside the padding, three 20 px boxes. Auto leaves 20 px between them.
    doc.apply(tx(vec![
        Op::set(row, "size", Size::new(104., 54.)),
        Op::set(row, "layout", LayoutItem::default()),
        Op::set(row, "autoLayout.gap", 40.),
    ]))
    .unwrap();
    assert_eq!(position(&doc), (62., 2.));
    doc.apply(tx(vec![Op::set(row, "autoLayout.mainAlign", MainAlign::SpaceBetween)])).unwrap();
    assert_eq!(position(&doc), (42., 2.));
    doc.apply(tx(vec![Op::set(row, "autoLayout.gap", 52.)])).unwrap();
    assert_eq!(position(&doc), (42., 2.));
    assert!(fresh_layout(&doc.clone()).is_empty());
    let wrapped = doc.apply(tx(vec![Op::set(row, "autoLayout.wrap", true)])).unwrap();
    // With a 52 px minimum, only two fit. Their distributed gap grows to 60.
    assert_eq!(position(&doc), (82., 2.));
    assert_eq!(doc.get(doc.children(row)[2]).unwrap().transform, Affine::translate(2., 12.));
    doc.apply(tx(wrapped.inverse)).unwrap();
    assert_eq!(position(&doc), (42., 2.));
    doc.apply(tx(vec![Op::set(row, "autoLayout.mode", LayoutMode::Vertical)])).unwrap();
    assert_eq!(position(&doc), (2., 22.));
    doc.apply(tx(vec![Op::set(row, "autoLayout.mainAlign", MainAlign::Start)])).unwrap();
    assert_eq!(position(&doc), (2., 64.));
    assert!(fresh_layout(&doc.clone()).is_empty());
}

#[derive(Debug, Clone)]
enum Edit {
    Size(usize, f64, f64),
    Sizing(usize, u8, u8),
    Hide(usize, bool),
    Gap(usize, f64),
    Padding(usize, f64),
    Absolute(usize, bool),
    Translate(usize, f64),
    Create(usize),
    Delete(usize),
    Move(usize, usize),
    /// A transaction that fails after a valid edit (rolled back).
    Fail(usize, f64),
    Undo,
}

fn edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        4 => (any::<usize>(), 0.0f64..80.0, 0.0f64..40.0).prop_map(|(i, w, h)| Edit::Size(i, w, h)),
        2 => (any::<usize>(), 0u8..3, 0u8..3).prop_map(|(i, h, v)| Edit::Sizing(i, h, v)),
        1 => (any::<usize>(), any::<bool>()).prop_map(|(i, b)| Edit::Hide(i, b)),
        1 => (any::<usize>(), -5.0f64..20.0).prop_map(|(i, g)| Edit::Gap(i, g)),
        1 => (any::<usize>(), 0.0f64..12.0).prop_map(|(i, p)| Edit::Padding(i, p)),
        1 => (any::<usize>(), any::<bool>()).prop_map(|(i, b)| Edit::Absolute(i, b)),
        1 => (any::<usize>(), -30.0f64..30.0).prop_map(|(i, x)| Edit::Translate(i, x)),
        1 => any::<usize>().prop_map(Edit::Create),
        1 => any::<usize>().prop_map(Edit::Delete),
        1 => (any::<usize>(), any::<usize>()).prop_map(|(i, j)| Edit::Move(i, j)),
        1 => (any::<usize>(), 0.0f64..80.0).prop_map(|(i, w)| Edit::Fail(i, w)),
        1 => Just(Edit::Undo),
    ]
}

fn layers(doc: &Doc) -> Vec<NodeId> {
    doc.document()
        .nodes
        .values()
        .filter(|n| matches!(n.kind, NodeKind::Frame | NodeKind::Rectangle))
        .map(|n| n.id)
        .collect()
}

fn frames(doc: &Doc) -> Vec<NodeId> {
    doc.document().nodes.values().filter(|n| n.kind == NodeKind::Frame).map(|n| n.id).collect()
}

fn ops_for(doc: &Doc, ids: &mut IdGen, e: &Edit) -> Vec<Op> {
    let pick = |v: Vec<NodeId>, i: usize| v[i % v.len()];
    let sizing = |k: u8| [Sizing::Fixed, Sizing::Hug, Sizing::Fill][k as usize];
    if frames(doc).is_empty() {
        return vec![]; // everything was deleted
    }
    match *e {
        Edit::Size(i, w, h) => vec![Op::set(pick(layers(doc), i), "size", Size::new(w, h))],
        Edit::Sizing(i, h, v) => {
            let id = pick(layers(doc), i);
            let item = LayoutItem {
                sizing_h: sizing(h),
                sizing_v: sizing(v),
                ..doc.get(id).unwrap().layout.unwrap_or_default()
            };
            vec![Op::set(id, "layout", item)]
        }
        Edit::Hide(i, b) => vec![Op::set(pick(layers(doc), i), "visible", !b)],
        Edit::Gap(i, g) => {
            let id = pick(frames(doc), i);
            if doc.get(id).unwrap().auto_layout.is_none() {
                return vec![];
            }
            vec![Op::set(id, "autoLayout.gap", g)]
        }
        Edit::Padding(i, p) => {
            let id = pick(frames(doc), i);
            if doc.get(id).unwrap().auto_layout.is_none() {
                return vec![];
            }
            vec![Op::set(id, "autoLayout.padding", Padding::all(p))]
        }
        Edit::Absolute(i, b) => {
            let id = pick(layers(doc), i);
            let item = LayoutItem { absolute: b, ..doc.get(id).unwrap().layout.unwrap_or_default() };
            vec![Op::set(id, "layout", item)]
        }
        Edit::Translate(i, x) => vec![Op::set(pick(layers(doc), i), "transform", Affine::translate(x, x / 2.0))],
        Edit::Create(i) => {
            let parent = pick(frames(doc), i);
            let mut n =
                Node::new(ids.next_id(), NodeKind::Rectangle, Some(parent), doc.index_for_append(parent), "new");
            n.size = Size::new(15.0, 15.0);
            vec![Op::create(n)]
        }
        Edit::Delete(i) => vec![Op::Delete { id: pick(layers(doc), i) }],
        Edit::Move(i, j) => {
            let (id, parent) = (pick(layers(doc), i), pick(frames(doc), j));
            vec![Op::Move { id, parent, index: doc.index_for_append(parent) }]
        }
        Edit::Fail(i, w) => {
            let id = pick(layers(doc), i);
            vec![Op::set(id, "size", Size::new(w, w)), Op::set(id, "opacity", 7.0)]
        }
        Edit::Undo => vec![],
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn kept_layout_trees_match_a_fresh_layout(edits in prop::collection::vec(edit(), 1..40)) {
        let (mut doc, mut ids) = fixture();
        let mut history = History::new(100);
        for e in &edits {
            if let Edit::Undo = e {
                let _ = history.undo(&mut doc, Actor::System);
            } else {
                let ops = ops_for(&doc, &mut ids, e);
                if ops.is_empty() {
                    continue;
                }
                if let Ok(a) = doc.apply(tx(ops)) {
                    history.record(&a);
                }
            }
            // A copy starts without kept trees: its layout is computed from scratch.
            let fresh = fresh_layout(&doc.clone());
            prop_assert!(fresh.is_empty(), "after {e:?}: a fresh layout still moves {fresh:?}");
        }
    }
}
