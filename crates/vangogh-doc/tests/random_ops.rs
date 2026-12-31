//! Property test: random transactions (valid and invalid) never corrupt the document,
//! failed transactions are no-ops, and undoing everything restores the original exactly.

use proptest::prelude::*;
use vangogh_doc::{Actor, Doc, History, IdGen, Op, Transaction};
use vangogh_schema::{Affine, Color, FractionalIndex, Node, NodeId, NodeKind, Paint, Size};

#[derive(Debug, Clone)]
enum Action {
    Create {
        kind: u8,
        parent_pick: usize,
        pos: usize,
    },
    SetOpacity {
        pick: usize,
        value: f32,
    },
    SetFill {
        pick: usize,
        hex: u32,
    },
    /// A text layer's font (other layers have no `text`: the op fails); the reverse index follows.
    SetFont {
        pick: usize,
        family: u8,
    },
    SetImageFill {
        pick: usize,
        image: u8,
    },
    SetSize {
        pick: usize,
        w: f64,
        h: f64,
    },
    Translate {
        pick: usize,
        x: f64,
        y: f64,
    },
    Rename {
        pick: usize,
        name: String,
    },
    Move {
        pick: usize,
        parent_pick: usize,
        pos: usize,
    },
    Delete {
        pick: usize,
    },
    BadPath {
        pick: usize,
    },
    Batch(Vec<Action>),
}

fn action() -> impl Strategy<Value = Action> {
    let leaf = prop_oneof![
        4 => (0u8..4, any::<usize>(), any::<usize>()).prop_map(|(kind, parent_pick, pos)| Action::Create { kind, parent_pick, pos }),
        2 => (any::<usize>(), -0.5f32..1.5).prop_map(|(pick, value)| Action::SetOpacity { pick, value }),
        2 => (any::<usize>(), any::<u32>()).prop_map(|(pick, hex)| Action::SetFill { pick, hex }),
        2 => (any::<usize>(), 0u8..3).prop_map(|(pick, family)| Action::SetFont { pick, family }),
        1 => (any::<usize>(), 0u8..2).prop_map(|(pick, image)| Action::SetImageFill { pick, image }),
        2 => (any::<usize>(), -10.0f64..500.0, -10.0f64..500.0).prop_map(|(pick, w, h)| Action::SetSize { pick, w, h }),
        2 => (any::<usize>(), -1e3f64..1e3, -1e3f64..1e3).prop_map(|(pick, x, y)| Action::Translate { pick, x, y }),
        1 => (any::<usize>(), "[a-zA-Z ]{0,12}").prop_map(|(pick, name)| Action::Rename { pick, name }),
        3 => (any::<usize>(), any::<usize>(), any::<usize>()).prop_map(|(pick, parent_pick, pos)| Action::Move { pick, parent_pick, pos }),
        2 => any::<usize>().prop_map(|pick| Action::Delete { pick }),
        1 => any::<usize>().prop_map(|pick| Action::BadPath { pick }),
    ];
    leaf.prop_recursive(2, 8, 4, |inner| prop::collection::vec(inner, 1..4).prop_map(Action::Batch))
}

fn pick(doc: &Doc, n: usize) -> NodeId {
    let ids: Vec<NodeId> = doc.document().nodes.keys().copied().collect();
    ids[n % ids.len()]
}

/// An index that places a child of `parent` at position `pos` (wrapped), ignoring `exclude`.
fn index_at(doc: &Doc, parent: NodeId, pos: usize, exclude: Option<NodeId>) -> FractionalIndex {
    let sibs: Vec<&Node> =
        doc.children(parent).iter().filter(|c| Some(**c) != exclude).filter_map(|c| doc.get(*c)).collect();
    let pos = pos % (sibs.len() + 1);
    FractionalIndex::between(pos.checked_sub(1).map(|i| &sibs[i].index), sibs.get(pos).map(|n| &n.index))
}

fn ops_for(doc: &Doc, ids: &mut IdGen, a: &Action) -> Vec<Op> {
    match a {
        Action::Create { kind, parent_pick, pos } => {
            let kind = [NodeKind::Frame, NodeKind::Group, NodeKind::Rectangle, NodeKind::Text][*kind as usize];
            let parent = pick(doc, *parent_pick);
            let index = index_at(doc, parent, *pos, None);
            let mut node = Node::new(ids.next_id(), kind, Some(parent), index, format!("{kind:?}"));
            node.size = Size::new(10.0, 10.0);
            vec![Op::create(node)]
        }
        Action::SetOpacity { pick: p, value } => vec![Op::set(pick(doc, *p), "opacity", value)],
        Action::SetFill { pick: p, hex } => {
            let c = Color::from_hex(&format!("{:06x}", hex & 0xFFFFFF)).unwrap();
            vec![Op::set(pick(doc, *p), "fills", vec![Paint::solid(c)])]
        }
        Action::SetFont { pick: p, family } => {
            vec![Op::set(pick(doc, *p), "text.fontFamily", ["Geist", "Inter", "Roboto"][*family as usize])]
        }
        Action::SetImageFill { pick: p, image } => {
            let hash = format!("{:064x}", *image as u64 + 1);
            vec![Op::set(pick(doc, *p), "fills", vec![Paint::image(hash, 4, 4)])]
        }
        Action::SetSize { pick: p, w, h } => vec![Op::set(pick(doc, *p), "size", Size::new(*w, *h))],
        Action::Translate { pick: p, x, y } => vec![Op::set(pick(doc, *p), "transform", Affine::translate(*x, *y))],
        Action::Rename { pick: p, name } => vec![Op::set(pick(doc, *p), "name", name)],
        Action::Move { pick: p, parent_pick, pos } => {
            let id = pick(doc, *p);
            let parent = pick(doc, *parent_pick);
            let index = index_at(doc, parent, *pos, Some(id));
            vec![Op::Move { id, parent, index }]
        }
        Action::Delete { pick: p } => vec![Op::Delete { id: pick(doc, *p) }],
        Action::BadPath { pick: p } => vec![Op::set(pick(doc, *p), "parent", "0:1")],
        Action::Batch(actions) => {
            // Plan against the current doc; later ops may become invalid, which is the point.
            actions.iter().flat_map(|a| ops_for(doc, ids, a)).collect()
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn random_transactions_keep_the_document_consistent(actions in prop::collection::vec(action(), 1..60)) {
        let mut doc = Doc::new_with_page("Page 1");
        let original = doc.document().clone();
        let mut ids = IdGen::for_session(7, &doc);
        let mut history = History::new(10_000);
        let mut applied_count = 0;

        for a in &actions {
            let before = doc.document().clone();
            let version = doc.version();
            let ops = ops_for(&doc, &mut ids, a);
            match doc.apply(Transaction::new(ops, Actor::System, "random")) {
                Ok(applied) => {
                    applied_count += 1;
                    history.record(&applied);
                    prop_assert_eq!(doc.version(), version + 1);
                }
                Err(_) => {
                    prop_assert_eq!(doc.document(), &before, "failed transaction changed the document");
                    prop_assert_eq!(doc.version(), version);
                }
            }
            if let Err(e) = doc.check_invariants() {
                return Err(TestCaseError::fail(format!("invariants broken after {a:?}: {e}")));
            }
        }

        let mut undone = 0;
        while history.can_undo() {
            history.undo(&mut doc, Actor::System).unwrap().expect("single-user undo always applies");
            doc.check_invariants().map_err(TestCaseError::fail)?;
            undone += 1;
        }
        prop_assert!(undone <= applied_count);
        prop_assert_eq!(doc.document(), &original);

        // Redo everything and undo again: still consistent and still round-trips.
        while history.can_redo() {
            history.redo(&mut doc, Actor::System).unwrap().expect("redo applies");
        }
        doc.check_invariants().map_err(TestCaseError::fail)?;
        while history.can_undo() {
            history.undo(&mut doc, Actor::System).unwrap().unwrap();
        }
        prop_assert_eq!(doc.document(), &original);
    }
}

#[test]
fn json_snapshot_round_trip() {
    let mut doc = Doc::new_with_page("Page 1");
    let p = doc.pages()[0];
    let mut ids = IdGen::for_session(1, &doc);
    let mut f = Node::new(ids.next_id(), NodeKind::Frame, Some(p), FractionalIndex::first(), "Login");
    f.size = Size::new(393.0, 852.0);
    doc.apply(Transaction::new(vec![Op::create(f)], Actor::System, "add")).unwrap();
    let json = serde_json::to_string(doc.document()).unwrap();
    let back = Doc::from_document(serde_json::from_str(&json).unwrap()).unwrap();
    assert_eq!(back.document(), doc.document());
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    /// Structure edits batched in one transaction (child lists are brought up to date once per
    /// transaction, H1 R17) end where applying them one by one does, and undo in one step.
    #[test]
    fn batched_structure_edits_match_one_by_one(actions in prop::collection::vec(action(), 1..40)) {
        let mut ids = IdGen::for_session(7, &Doc::new_with_page("Page 1"));
        let mut one_by_one = Doc::new_with_page("Page 1");
        let mut ops = vec![];
        for a in &actions {
            let planned = ops_for(&one_by_one, &mut ids, a);
            if one_by_one.apply(Transaction::new(planned.clone(), Actor::System, "one")).is_ok() {
                ops.extend(planned);
            }
        }
        let mut batched = Doc::new_with_page("Page 1");
        let original = batched.document().clone();
        let applied = batched.apply(Transaction::new(ops, Actor::System, "batch")).unwrap();
        batched.check_invariants().map_err(TestCaseError::fail)?;
        // The same tree (derived geometry may differ: groups refit once instead of per step).
        let tree = |d: &Doc| -> Vec<_> { d.document().nodes.values().map(|n| (n.id, n.parent, n.index.clone())).collect() };
        prop_assert_eq!(tree(&batched), tree(&one_by_one));
        for p in batched.document().nodes.keys() {
            prop_assert_eq!(batched.children(*p), one_by_one.children(*p));
        }
        batched.apply(Transaction::new(applied.inverse, Actor::System, "undo")).unwrap();
        batched.check_invariants().map_err(TestCaseError::fail)?;
        prop_assert_eq!(batched.document(), &original);
    }
}
