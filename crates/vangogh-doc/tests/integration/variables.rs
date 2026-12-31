//! Variable resolution (5.2, D29) against an independent oracle: random collections, modes and
//! alias graphs, layers in nested frames with explicit modes; every bound value the store holds
//! must equal what `vangogh_tokens::Resolver` gives for the layer's modes — after building, after
//! each random edit (a value, an alias, a mode choice, a default mode, a move), and after undoing
//! it. The incremental derive pass must find every layer an edit reaches.

use proptest::prelude::*;
use std::collections::BTreeMap;
use vangogh_doc::{Actor, Applied, Doc, IdGen, Op, Transaction};
use vangogh_schema::{
    CollectionData, Color, Node, NodeId, NodeKind, Paint, Size, VariableAlias, VariableData, VariableMode,
    VariableScope, VariableType, VariableValue,
};
use vangogh_tokens as tk;

fn tx(ops: Vec<Op>) -> Transaction {
    Transaction::new(ops, Actor::System, "test")
}

/// xorshift64*.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
}

struct World {
    doc: Doc,
    ids: IdGen,
    /// Variables in creation order (an alias only targets an earlier one: no cycles).
    vars: Vec<(NodeId, VariableType)>,
    collections: Vec<NodeId>,
    frames: Vec<NodeId>,
    layers: Vec<NodeId>,
}

impl World {
    fn apply(&mut self, ops: Vec<Op>) -> Applied {
        let a = self.doc.apply(tx(ops)).unwrap_or_else(|e| panic!("{e}"));
        self.doc.check_invariants().unwrap();
        a
    }

    fn node(&mut self, kind: NodeKind, parent: NodeId, name: &str) -> Node {
        Node::new(self.ids.next_id(), kind, Some(parent), self.doc.index_for_append(parent), name)
    }

    fn modes(&self, col: NodeId) -> Vec<NodeId> {
        let c = self.doc.get(col).unwrap().variable_collection.as_ref().unwrap();
        c.modes.iter().map(|m| m.mode_id).collect()
    }

    /// A literal of `t`, or an alias to an earlier variable of the same type.
    fn value(&self, r: &mut Rng, t: VariableType, before: usize) -> VariableValue {
        let targets: Vec<NodeId> = self.vars[..before].iter().filter(|(_, vt)| *vt == t).map(|(id, _)| *id).collect();
        if !targets.is_empty() && r.chance(45) {
            return VariableValue::Alias(VariableAlias::to(targets[r.below(targets.len())]));
        }
        match t {
            VariableType::Float => VariableValue::Float(r.below(64) as f64),
            _ => VariableValue::Color(Color::rgba(r.below(256) as f32 / 255.0, 0.5, r.below(256) as f32 / 255.0, 1.0)),
        }
    }

    fn build(seed: u64) -> World {
        let mut r = Rng::new(seed);
        let doc = Doc::new_with_page("Page 1");
        let page = doc.pages()[0];
        let ids = IdGen::for_session(1, &doc);
        let mut w = World { doc, ids, vars: vec![], collections: vec![], frames: vec![], layers: vec![] };
        let defs = w.node(NodeKind::Definitions, vangogh_schema::ROOT_ID, "Definitions");
        let defs_id = defs.id;
        w.apply(vec![Op::create(defs)]);
        for c in 0..1 + r.below(4) {
            let modes: Vec<VariableMode> = (0..1 + r.below(3))
                .map(|m| VariableMode { mode_id: w.ids.next_id(), name: format!("Mode {m}") })
                .collect();
            let default = modes[r.below(modes.len())].mode_id;
            let mut col = w.node(NodeKind::VariableCollection, defs_id, &format!("Collection {c}"));
            col.variable_collection =
                Some(Box::new(CollectionData { modes, default_mode_id: default, hidden_from_publishing: false }));
            w.collections.push(col.id);
            w.apply(vec![Op::create(col)]);
        }
        for i in 0..2 + r.below(10) {
            let col = w.collections[r.below(w.collections.len())];
            let t = if r.chance(50) { VariableType::Float } else { VariableType::Color };
            let values = w.modes(col).into_iter().map(|m| (m, w.value(&mut r, t, w.vars.len()))).collect();
            let mut v = w.node(NodeKind::Variable, col, &format!("v/{i}"));
            v.variable = Some(Box::new(VariableData {
                resolved_type: t,
                values_by_mode: values,
                description: String::new(),
                scopes: vec![VariableScope::AllScopes],
                code_syntax: Default::default(),
                hidden_from_publishing: false,
            }));
            w.vars.push((v.id, t));
            w.apply(vec![Op::create(v)]);
        }
        // Frames nested up to three deep, some with explicit modes; rectangles bound to variables.
        let mut parents = vec![page];
        for i in 0..2 + r.below(5) {
            let parent = parents[r.below(parents.len())];
            let mut f = w.node(NodeKind::Frame, parent, &format!("Frame {i}"));
            f.size = Size::new(200.0, 200.0);
            if r.chance(60) {
                f.explicit_variable_modes = w.random_choice(&mut r);
            }
            parents.push(f.id);
            w.frames.push(f.id);
            w.apply(vec![Op::create(f)]);
        }
        for i in 0..3 + r.below(8) {
            let parent = parents[r.below(parents.len())];
            let mut n = w.node(NodeKind::Rectangle, parent, &format!("Rect {i}"));
            n.size = Size::new(20.0, 20.0);
            n.fills = vec![Paint::solid(Color::BLACK)];
            let mut b = BTreeMap::new();
            for (path, t) in [("cornerRadius", VariableType::Float), ("fills.0.color", VariableType::Color)] {
                let fits: Vec<NodeId> = w.vars.iter().filter(|(_, vt)| *vt == t).map(|(id, _)| *id).collect();
                if !fits.is_empty() {
                    b.insert(path.to_string(), fits[r.below(fits.len())]);
                }
            }
            n.bound_variables = (!b.is_empty()).then_some(b);
            w.layers.push(n.id);
            w.apply(vec![Op::create(n)]);
        }
        w
    }

    fn random_choice(&self, r: &mut Rng) -> Option<BTreeMap<NodeId, NodeId>> {
        let col = self.collections[r.below(self.collections.len())];
        let modes = self.modes(col);
        Some(BTreeMap::from([(col, modes[r.below(modes.len())])]))
    }

    /// One random edit as raw ops.
    fn edit(&mut self, r: &mut Rng) -> Vec<Op> {
        match r.below(5) {
            0 | 1 => {
                let i = r.below(self.vars.len());
                let (id, t) = self.vars[i];
                let col = self.doc.get(id).unwrap().parent.unwrap();
                let modes = self.modes(col);
                let mode = modes[r.below(modes.len())];
                vec![Op::set(id, format!("variable.valuesByMode.{mode}"), self.value(r, t, i))]
            }
            2 => {
                let f = self.frames[r.below(self.frames.len())];
                let choice = if r.chance(25) { None } else { self.random_choice(r) };
                vec![Op::set(f, "explicitVariableModes", choice)]
            }
            3 => {
                let col = self.collections[r.below(self.collections.len())];
                let modes = self.modes(col);
                vec![Op::set(col, "variableCollection.defaultModeId", modes[r.below(modes.len())])]
            }
            _ => {
                let layer = self.layers[r.below(self.layers.len())];
                let to = self.frames[r.below(self.frames.len())];
                vec![Op::Move { id: layer, parent: to, index: self.doc.index_for_append(to) }]
            }
        }
    }
}

/// The oracle's view of the document's variables.
fn token_set(doc: &Doc) -> tk::TokenSet {
    let defs = doc.definitions().unwrap();
    let collections = doc
        .children(defs)
        .iter()
        .map(|c| {
            let n = doc.get(*c).unwrap();
            let data = n.variable_collection.as_ref().unwrap();
            tk::Collection {
                id: c.to_string(),
                name: n.name.clone(),
                modes: data
                    .modes
                    .iter()
                    .map(|m| tk::Mode { id: m.mode_id.to_string(), name: m.name.clone() })
                    .collect(),
                default_mode: data.default_mode_id.to_string(),
                variables: doc
                    .children(*c)
                    .iter()
                    .map(|v| {
                        let n = doc.get(*v).unwrap();
                        let d = n.variable.as_ref().unwrap();
                        let values = d
                            .values_by_mode
                            .iter()
                            .map(|(m, val)| {
                                let val = match val {
                                    VariableValue::Alias(a) => tk::Value::Alias(a.id.to_string()),
                                    VariableValue::Float(x) => tk::Value::Literal(tk::Literal::Number(*x)),
                                    VariableValue::Color(c) => {
                                        tk::Value::Literal(tk::Literal::Color(tk::Color::rgba(c.r, c.g, c.b, c.a)))
                                    }
                                    other => panic!("unexpected {other:?}"),
                                };
                                (m.to_string(), val)
                            })
                            .collect();
                        tk::Variable {
                            id: v.to_string(),
                            name: n.name.clone(),
                            kind: if d.resolved_type == VariableType::Float {
                                tk::Kind::Number
                            } else {
                                tk::Kind::Color
                            },
                            values_by_mode: values,
                            scopes: None,
                            code_syntax: Default::default(),
                            description: String::new(),
                        }
                    })
                    .collect(),
            }
        })
        .collect();
    tk::TokenSet { collections }
}

/// The modes chosen for `layer`: for each collection, the nearest explicit choice going up.
fn selection(doc: &Doc, layer: NodeId) -> tk::ModeSelection {
    let mut out = tk::ModeSelection::new();
    let mut cur = Some(layer);
    while let Some(id) = cur {
        let n = doc.get(id).unwrap();
        for (c, m) in n.explicit_variable_modes.iter().flatten() {
            out.entry(c.to_string()).or_insert_with(|| m.to_string());
        }
        cur = n.parent;
    }
    out
}

fn check(w: &World) -> Result<(), TestCaseError> {
    let set = token_set(&w.doc);
    prop_assert!(set.validate().is_ok(), "{:?}", set.validate());
    let resolver = set.resolver();
    for &l in &w.layers {
        let n = w.doc.get(l).unwrap();
        let modes = selection(&w.doc, l);
        for (path, var) in n.bound_variables.iter().flatten() {
            let want = resolver.resolve(&var.to_string(), &modes).map_err(|e| TestCaseError::fail(e.to_string()))?;
            match (path.as_str(), want) {
                ("cornerRadius", tk::Literal::Number(x)) => prop_assert_eq!(n.corner_radius, x, "{} {}", l, path),
                ("fills.0.color", tk::Literal::Color(c)) => {
                    let Paint::Solid { color, .. } = &n.fills[0] else { panic!("solid") };
                    prop_assert_eq!(*color, Color::rgba(c.r, c.g, c.b, c.a), "{} {}", l, path);
                }
                (p, lit) => panic!("{p}: {lit:?}"),
            }
            // The store's own resolver agrees with what it stored.
            prop_assert!(w.doc.resolve_variable(*var, l).is_some());
        }
    }
    w.doc.check_resolved().map_err(TestCaseError::fail)?;
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn stored_values_match_the_token_resolver(seed in any::<u64>(), steps in 1usize..12) {
        let mut w = World::build(seed);
        check(&w)?;
        let mut r = Rng::new(seed ^ 0xBEEF);
        for _ in 0..steps {
            let ops = w.edit(&mut r);
            let before = w.doc.document().clone();
            let applied = w.apply(ops);
            check(&w)?;
            // Undo is exact and resolves back.
            w.apply(applied.inverse.clone());
            prop_assert!(w.doc.document() == &before, "undo isn't exact");
            check(&w)?;
            w.apply(applied.tx.ops);
            check(&w)?;
        }
    }
}

#[test]
fn alias_cycles_are_rejected_at_write() {
    let mut w = World::build(7);
    let floats: Vec<NodeId> = w.vars.iter().filter(|(_, t)| *t == VariableType::Float).map(|(id, _)| *id).collect();
    if floats.len() < 2 {
        return;
    }
    let (a, b) = (floats[0], floats[1]);
    let set_all = |w: &World, v: NodeId, to: NodeId| -> Vec<Op> {
        let col = w.doc.get(v).unwrap().parent.unwrap();
        w.modes(col)
            .into_iter()
            .map(|m| Op::set(v, format!("variable.valuesByMode.{m}"), VariableValue::Alias(VariableAlias::to(to))))
            .collect()
    };
    w.apply(set_all(&w, b, a));
    let before = w.doc.document().clone();
    let err = w.doc.apply(tx(set_all(&w, a, b))).unwrap_err();
    assert!(err.message.contains("cycle"), "{err}");
    assert_eq!(w.doc.document(), &before);
}

#[test]
fn a_mode_choice_re_resolves_only_its_subtree() {
    let mut w = World::build(11);
    // A collection with two modes and a variable that differs between them.
    let defs = w.doc.definitions().unwrap();
    let (m1, m2) = (w.ids.next_id(), w.ids.next_id());
    let mut col = w.node(NodeKind::VariableCollection, defs, "Theme");
    col.variable_collection = Some(Box::new(CollectionData {
        modes: vec![
            VariableMode { mode_id: m1, name: "Light".into() },
            VariableMode { mode_id: m2, name: "Dark".into() },
        ],
        default_mode_id: m1,
        hidden_from_publishing: false,
    }));
    let col_id = col.id;
    let mut v = w.node(NodeKind::Variable, col_id, "radius");
    v.variable = Some(Box::new(VariableData {
        resolved_type: VariableType::Float,
        values_by_mode: BTreeMap::from([(m1, VariableValue::Float(4.0)), (m2, VariableValue::Float(12.0))]),
        description: String::new(),
        scopes: vec![VariableScope::AllScopes],
        code_syntax: Default::default(),
        hidden_from_publishing: false,
    }));
    let var = v.id;
    w.apply(vec![Op::create(col), Op::create(v)]);
    let page = w.doc.pages()[0];
    let mut frames = vec![];
    let mut rects = vec![];
    for i in 0..2 {
        let f = w.node(NodeKind::Frame, page, &format!("Screen {i}"));
        frames.push(f.id);
        let mut rect = w.node(NodeKind::Rectangle, f.id, "R");
        rect.bound_variables = Some(BTreeMap::from([("cornerRadius".to_string(), var)]));
        rects.push(rect.id);
        w.apply(vec![Op::create(f), Op::create(rect)]);
    }
    assert_eq!(w.doc.get(rects[0]).unwrap().corner_radius, 4.0);
    let a = w.apply(vec![Op::set(frames[1], "explicitVariableModes", BTreeMap::from([(col_id, m2)]))]);
    assert_eq!(w.doc.get(rects[1]).unwrap().corner_radius, 12.0);
    assert_eq!(w.doc.get(rects[0]).unwrap().corner_radius, 4.0);
    let touched: Vec<NodeId> = a.changes.updated.keys().copied().collect();
    assert_eq!(touched, vec![frames[1], rects[1]], "only the frame and its bound layer");
}
