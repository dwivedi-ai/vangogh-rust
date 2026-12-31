//! H1 R1: `set` ops through absent optional structs (`constraints.horizontal`, `layout.minW`,
//! `autoLayout.*`, `strokeStyle.*`). A failing transaction must leave the document exactly as it
//! was (no panic in rollback), and undoing a successful one must restore it exactly
//! (`None`, not `Some(default)`).

use proptest::prelude::*;
use serde_json::{Value, json};
use vangogh_doc::{Actor, Doc, Op, Transaction};
use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};

type MakeValue = fn(u8) -> Value;

const PATHS: &[(&str, MakeValue)] = &[
    ("constraints.horizontal", |k| json!(["min", "max", "stretch", "center", "scale"][k as usize % 5])),
    ("constraints.vertical", |k| json!(["min", "max", "stretch"][k as usize % 3])),
    ("layout.minW", |k| json!(k as f64)),
    ("layout.sizingH", |k| json!(["fixed", "hug", "fill"][k as usize % 3])),
    ("layout.absolute", |k| json!(k % 2 == 0)),
    ("strokeStyle.align", |k| json!(["inside", "center", "outside"][k as usize % 3])),
    ("strokeStyle.dashes", |k| json!([4 + k as u32, 2])),
    ("autoLayout.gap", |k| json!(k as f64)),
    ("autoLayout.grid.columnGap", |k| json!(k as f64)),
    ("opacity", |k| json!((k as f32) / 255.0)),
];

fn doc() -> (Doc, NodeId) {
    let mut d = Doc::new_with_page("Page 1");
    let page = d.pages()[0];
    let f = Node::new(NodeId::new(1, 1), NodeKind::Frame, Some(page), FractionalIndex::first(), "Frame");
    d.apply(Transaction::new(vec![Op::create(f)], Actor::System, "create")).unwrap();
    (d, NodeId::new(1, 1))
}

#[test]
fn a_failing_op_after_a_nested_optional_set_rolls_back_without_panicking() {
    let (mut d, id) = doc();
    let before = d.document().clone();
    let tx = Transaction::new(
        vec![Op::set(id, "constraints.horizontal", "max"), Op::set(id, "opacity", 5.0)],
        Actor::System,
        "bad",
    );
    assert!(d.apply(tx).is_err());
    assert_eq!(d.document(), &before);
    let v = d.version();
    // The next transaction works on an intact document.
    d.apply(Transaction::new(vec![Op::set(id, "name", "Card")], Actor::System, "rename")).unwrap();
    assert_eq!(d.version(), v + 1);
}

#[test]
fn undo_of_a_nested_optional_set_restores_none() {
    let (mut d, id) = doc();
    let before = d.document().clone();
    let applied = d.apply(Transaction::new(vec![Op::set(id, "layout.minW", 40.0)], Actor::System, "min")).unwrap();
    assert_eq!(applied.inverse, vec![Op::set_json(id, "layout", Value::Null)]);
    d.apply(Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
    assert_eq!(d.document(), &before);
    assert!(d.get(id).unwrap().layout.is_none());
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]

    /// Random sets over optional paths, optionally followed by an op that fails: failed
    /// transactions change nothing; successful ones undo exactly.
    #[test]
    fn nested_optional_sets_are_atomic_and_undo_exactly(
        sets in prop::collection::vec((0usize..PATHS.len(), any::<u8>()), 1..6),
        fail in any::<bool>(),
    ) {
        let (mut d, id) = doc();
        let before = d.document().clone();
        let mut ops: Vec<Op> = sets.iter().map(|(p, k)| Op::set_json(id, PATHS[*p].0, PATHS[*p].1(*k))).collect();
        if fail {
            ops.push(Op::set(id, "opacity", 7.0));
        }
        match d.apply(Transaction::new(ops, Actor::System, "t")) {
            Err(_) => prop_assert_eq!(d.document(), &before),
            Ok(applied) => {
                prop_assert!(!fail);
                d.apply(Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
                prop_assert_eq!(d.document(), &before);
            }
        }
    }
}
