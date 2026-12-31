//! Materialized instances (5.4, D28): an instance's layers follow its main in the same
//! transaction, minus what the instance overrides; nested instances, resized instances, modes,
//! undo, and a property test of "every instance layer = its source ⊕ overrides".

use proptest::prelude::*;
use std::collections::BTreeMap;
use vangogh_doc::{Actor, Doc, IdGen, Op, Transaction};
use vangogh_geometry::{Affine, Size};
use vangogh_schema::{
    AutoLayout, CollectionData, Color, Constraint, Constraints, InstanceData, Node, NodeId, NodeKind, Paint,
    VariableData, VariableMode, VariableScope, VariableType, VariableValue, override_key,
};

fn tx(ops: Vec<Op>) -> Transaction {
    Transaction::new(ops, Actor::System, "test")
}

struct F {
    doc: Doc,
    ids: IdGen,
    page: NodeId,
}

fn paint(hex: &str) -> Vec<Paint> {
    vec![Paint::solid(Color::from_hex(hex).unwrap())]
}

impl F {
    fn new() -> F {
        let doc = Doc::new_with_page("Page 1");
        let page = doc.pages()[0];
        let ids = IdGen::for_session(1, &doc);
        F { doc, ids, page }
    }

    fn node(&mut self, kind: NodeKind, parent: NodeId, name: &str, w: f64, h: f64) -> Node {
        let mut n = Node::new(self.ids.next_id(), kind, Some(parent), self.doc.index_for_append(parent), name);
        n.size = Size::new(w, h);
        n
    }

    fn apply(&mut self, ops: Vec<Op>) -> vangogh_doc::Applied {
        let a = self.doc.apply(tx(ops)).unwrap();
        self.doc.check_invariants().unwrap();
        self.doc.check_instances().unwrap();
        self.doc.check_resolved().unwrap();
        a
    }

    fn add(&mut self, n: Node) -> NodeId {
        let id = n.id;
        self.apply(vec![Op::create(n)]);
        id
    }

    fn rect(&mut self, parent: NodeId, name: &str, x: f64, hex: &str) -> NodeId {
        let mut r = self.node(NodeKind::Rectangle, parent, name, 20.0, 20.0);
        r.transform = Affine::translate(x, 10.0);
        r.fills = paint(hex);
        self.add(r)
    }

    fn instance(&mut self, of: NodeId, parent: NodeId, x: f64) -> NodeId {
        let mut i = self.node(NodeKind::Instance, parent, "I", 0.0, 0.0);
        i.transform = Affine::translate(x, 0.0);
        i.instance = Some(Box::new(InstanceData {
            component_id: of,
            component_properties: BTreeMap::new(),
            overrides: BTreeMap::new(),
            is_exposed_instance: false,
        }));
        self.add(i)
    }

    /// The layer of instance `inst` copied from `path`.
    fn copy(&self, inst: NodeId, path: &[NodeId]) -> &Node {
        self.doc
            .subtree(inst)
            .into_iter()
            .filter_map(|d| self.doc.get(d))
            .find(|n| n.instance_source.as_deref() == Some(path))
            .unwrap_or_else(|| panic!("{inst} has no layer from {path:?}"))
    }

    /// Override `unit` of the layer at `path` in `inst` with `value` (what commands record).
    fn override_(&mut self, inst: NodeId, path: &[NodeId], unit: &str, value: serde_json::Value) {
        let id = if path.is_empty() { inst } else { self.copy(inst, path).id };
        let mut data = self.doc.get(inst).unwrap().instance.as_deref().unwrap().clone();
        let units = data.overrides.entry(override_key(path)).or_default();
        units.push(unit.into());
        units.sort();
        units.dedup();
        self.apply(vec![Op::set(id, unit.to_string(), value), Op::set(inst, "instance", data)]);
    }
}

fn main_with(f: &mut F, name: &str) -> NodeId {
    let mut m = f.node(NodeKind::Component, f.page, name, 100.0, 40.0);
    m.fills = paint("#FFFFFF");
    f.add(m)
}

#[test]
fn main_edits_reach_instances_except_overrides_in_the_same_transaction() {
    let mut f = F::new();
    let main = main_with(&mut f, "Button");
    let bg = f.rect(main, "Bg", 0.0, "#111111");
    let icon = f.rect(main, "Icon", 40.0, "#222222");
    let (a, b) = (f.instance(main, f.page, 200.0), f.instance(main, f.page, 400.0));
    assert_eq!(f.doc.get(a).unwrap().size, Size::new(100.0, 40.0));
    assert_eq!(f.doc.get(a).unwrap().name, "Button");
    assert_eq!(f.doc.children(a).len(), 2);
    // B overrides the icon's fill.
    f.override_(b, &[icon], "fills", serde_json::to_value(paint("#FF0000")).unwrap());
    // One edit of the main: both fills change, one transaction, B's override stays.
    let applied = f.apply(vec![Op::set(bg, "fills", paint("#333333")), Op::set(icon, "fills", paint("#444444"))]);
    assert_eq!(f.copy(a, &[bg]).fills, paint("#333333"));
    assert_eq!(f.copy(b, &[bg]).fills, paint("#333333"));
    assert_eq!(f.copy(a, &[icon]).fills, paint("#444444"));
    assert_eq!(f.copy(b, &[icon]).fills, paint("#FF0000"), "overridden");
    assert!(applied.tx.ops.len() >= 5, "the propagation is part of the transaction");
    // Undo restores both.
    f.apply(applied.inverse);
    assert_eq!(f.copy(a, &[bg]).fills, paint("#111111"));
    // A layer added to the main appears in every instance; removed, it goes; reordered, it moves.
    let dot = f.rect(main, "Dot", 70.0, "#00FF00");
    assert_eq!(f.copy(a, &[dot]).fills, paint("#00FF00"));
    assert_eq!(f.doc.children(b).len(), 3);
    f.apply(vec![Op::Move { id: dot, parent: main, index: vangogh_schema::FractionalIndex::first() }]);
    assert_eq!(f.doc.children(a)[0], f.copy(a, &[dot]).id, "same order as the main");
    f.apply(vec![Op::Delete { id: dot }]);
    assert_eq!(f.doc.children(a).len(), 2);
    // The instance's own name and place are its own; the rest follows unless overridden.
    f.apply(vec![Op::set(main, "name", "Primary"), Op::set(main, "cornerRadius", 6.0)]);
    assert_eq!(f.doc.get(a).unwrap().name, "Primary");
    assert_eq!(f.doc.get(a).unwrap().corner_radius, 6.0);
    assert_eq!(f.doc.get(a).unwrap().transform, Affine::translate(200.0, 0.0));
    f.override_(a, &[], "name", "Save button".into());
    f.apply(vec![Op::set(main, "name", "Button")]);
    assert_eq!(f.doc.get(a).unwrap().name, "Save button");
}

#[test]
fn an_edit_two_mains_down_stops_at_an_override_on_the_way() {
    let mut f = F::new();
    let icon = main_with(&mut f, "Icon");
    let glyph = f.rect(icon, "Glyph", 0.0, "#000000");
    let button = main_with(&mut f, "Button");
    let plain = f.instance(icon, button, 0.0);
    let recoloured = f.instance(icon, button, 50.0);
    f.override_(recoloured, &[glyph], "fills", serde_json::to_value(paint("#00FF00")).unwrap());
    let inst = f.instance(button, f.page, 300.0);
    // The colour and the opacity change: the override keeps its colour, and only that.
    let applied = f.apply(vec![Op::set(glyph, "fills", paint("#FF0000")), Op::set(glyph, "opacity", 0.5)]);
    let (a, b) = (f.copy(inst, &[plain, glyph]), f.copy(inst, &[recoloured, glyph]));
    assert_eq!((&a.fills, a.opacity), (&paint("#FF0000"), 0.5));
    assert_eq!((&b.fills, b.opacity), (&paint("#00FF00"), 0.5));
    check_copies(&f.doc).unwrap();
    // The two sets asked for, both on each plain copy, the opacity alone on each recoloured one.
    assert_eq!(applied.tx.ops.len(), 2 + 2 * 2 + 2);
}

#[test]
fn a_variants_instances_take_their_sets_name() {
    let mut f = F::new();
    let set = f.node(NodeKind::ComponentSet, f.page, "Button", 200.0, 100.0);
    let set = f.add(set);
    let small = f.node(NodeKind::Component, set, "Size=sm", 100.0, 40.0);
    let small = f.add(small);
    let inst = f.instance(small, f.page, 300.0);
    f.apply(vec![Op::set(set, "name", "Action")]);
    assert_eq!(f.doc.get(inst).unwrap().name, "Action");
    // Nothing else of the set is theirs.
    let applied = f.apply(vec![Op::set(set, "component.description", "Primary action")]);
    assert_eq!(applied.tx.ops.len(), 1);
    f.apply(vec![Op::set(small, "name", "Size=xs")]);
    assert_eq!(f.doc.get(inst).unwrap().name, "Action");
}

#[test]
fn a_raw_edit_without_an_override_is_put_back() {
    let mut f = F::new();
    let main = main_with(&mut f, "Button");
    let bg = f.rect(main, "Bg", 0.0, "#111111");
    let a = f.instance(main, f.page, 200.0);
    let copy = f.copy(a, &[bg]).id;
    let applied = f.apply(vec![Op::set(copy, "fills", paint("#ABCDEF"))]);
    assert_eq!(f.copy(a, &[bg]).fills, paint("#111111"), "the instance holds its main's value");
    assert!(applied.inverse.is_empty() || f.doc.get(copy).unwrap().fills == paint("#111111"));
}

#[test]
fn nested_three_deep_follow_the_innermost_main() {
    let mut f = F::new();
    let c = main_with(&mut f, "Icon");
    let leaf = f.rect(c, "Glyph", 0.0, "#000000");
    let b = main_with(&mut f, "Button");
    let ic = f.instance(c, b, 10.0);
    let a = main_with(&mut f, "Card");
    let bt = f.instance(b, a, 20.0);
    let top = f.instance(a, f.page, 500.0);
    let path = [bt, ic, leaf];
    assert_eq!(f.copy(top, &path).fills, paint("#000000"));
    assert_eq!(f.copy(top, &[bt, ic]).kind, NodeKind::Instance);
    // Edit the innermost main: B's, A's and the page instance's copies follow, one transaction.
    f.apply(vec![Op::set(leaf, "fills", paint("#0000FF"))]);
    assert_eq!(f.copy(bt, &[ic, leaf]).fills, paint("#0000FF"));
    assert_eq!(f.copy(top, &path).fills, paint("#0000FF"));
    // An override inside the main (B's icon recoloured) reaches A's copy and the page's, and an
    // override at the top wins over it.
    f.override_(ic, &[leaf], "fills", serde_json::to_value(paint("#00FF00")).unwrap());
    assert_eq!(f.copy(bt, &[ic, leaf]).fills, paint("#00FF00"));
    assert_eq!(f.copy(top, &path).fills, paint("#00FF00"));
    f.override_(top, &path, "fills", serde_json::to_value(paint("#FF0000")).unwrap());
    f.apply(vec![Op::set(leaf, "fills", paint("#123456"))]);
    assert_eq!(f.copy(top, &path).fills, paint("#FF0000"));
    assert_eq!(f.copy(bt, &[ic, leaf]).fills, paint("#00FF00"));
    // Swapping the nested icon (an override of the copy's component) rebuilds it from the new main.
    let c2 = main_with(&mut f, "Star");
    let star = f.rect(c2, "Star glyph", 0.0, "#FFFF00");
    let mut swapped = f.copy(top, &[bt, ic]).instance.as_deref().unwrap().clone();
    swapped.component_id = c2;
    f.override_(top, &[bt, ic], "instance.componentId", serde_json::to_value(&swapped).unwrap()["componentId"].clone());
    // (`override_` set `instance.componentId` on the copy.)
    assert_eq!(f.copy(top, &[bt, ic, star]).fills, paint("#FFFF00"));
    assert!(f.doc.subtree(top).iter().all(|d| f.doc.get(*d).unwrap().instance_source.as_deref() != Some(&path[..])));
    f.apply(vec![Op::set(star, "fills", paint("#FFFFFE"))]);
    assert_eq!(f.copy(top, &[bt, ic, star]).fills, paint("#FFFFFE"));
}

#[test]
fn a_resized_instance_places_its_layers_by_their_constraints() {
    let mut f = F::new();
    let main = main_with(&mut f, "Bar");
    let left = f.rect(main, "Left", 0.0, "#111111");
    let right = f.rect(main, "Right", 80.0, "#222222");
    f.apply(vec![Op::set(
        right,
        "constraints",
        Constraints { horizontal: Constraint::Max, vertical: Constraint::Min },
    )]);
    let wide = f.rect(main, "Wide", 0.0, "#333333");
    f.apply(vec![
        Op::set(wide, "size", Size::new(100.0, 5.0)),
        Op::set(wide, "constraints", Constraints { horizontal: Constraint::Stretch, vertical: Constraint::Min }),
    ]);
    let i = f.instance(main, f.page, 0.0);
    f.override_(i, &[], "size", serde_json::to_value(Size::new(200.0, 40.0)).unwrap());
    assert_eq!(f.copy(i, &[left]).transform.e, 0.0);
    assert_eq!(f.copy(i, &[right]).transform.e, 180.0);
    assert_eq!(f.copy(i, &[wide]).size.w, 200.0);
    // The main moves its right layer: the instance follows, through the constraint.
    f.apply(vec![Op::set(right, "transform", Affine::translate(70.0, 10.0))]);
    assert_eq!(f.copy(i, &[right]).transform.e, 170.0);
    // Without the size override it is the main's size again.
    let mut data = f.doc.get(i).unwrap().instance.as_deref().unwrap().clone();
    data.overrides.clear();
    f.apply(vec![Op::set(i, "instance", data)]);
    assert_eq!(f.doc.get(i).unwrap().size, Size::new(100.0, 40.0));
    assert_eq!(f.copy(i, &[right]).transform.e, 70.0);
}

#[test]
fn auto_layout_instances_lay_themselves_out() {
    let mut f = F::new();
    let main = main_with(&mut f, "Row");
    f.apply(vec![Op::set(main, "autoLayout", AutoLayout { gap: 8.0, ..Default::default() })]);
    let a = f.rect(main, "A", 0.0, "#111111");
    let b = f.rect(main, "B", 0.0, "#222222");
    let i = f.instance(main, f.page, 300.0);
    let (ma, mb) = (f.doc.get(a).unwrap().transform, f.doc.get(b).unwrap().transform);
    assert_eq!(f.copy(i, &[a]).transform, ma);
    assert_eq!(f.copy(i, &[b]).transform, mb);
    f.apply(vec![Op::set(main, "autoLayout.gap", 20.0)]);
    assert_eq!(f.copy(i, &[b]).transform, f.doc.get(b).unwrap().transform);
    // A hidden layer leaves the flow in the instance too.
    f.override_(i, &[a], "visible", false.into());
    assert_eq!(f.copy(i, &[b]).transform.e, f.doc.get(main).unwrap().auto_layout.as_ref().unwrap().padding.left);
}

#[test]
fn bound_layers_resolve_in_the_instances_modes() {
    let mut f = F::new();
    let defs = f.node(NodeKind::Definitions, vangogh_schema::ROOT_ID, "Definitions", 0.0, 0.0);
    let defs = f.add(defs);
    let (light, dark) = (f.ids.next_id(), f.ids.next_id());
    let mut col = f.node(NodeKind::VariableCollection, defs, "Theme", 0.0, 0.0);
    col.variable_collection = Some(Box::new(CollectionData {
        modes: vec![
            VariableMode { mode_id: light, name: "Light".into() },
            VariableMode { mode_id: dark, name: "Dark".into() },
        ],
        default_mode_id: light,
        hidden_from_publishing: false,
    }));
    let col = f.add(col);
    let mut v = f.node(NodeKind::Variable, col, "bg", 0.0, 0.0);
    let c = |h: &str| VariableValue::Color(Color::from_hex(h).unwrap());
    v.variable = Some(Box::new(VariableData {
        resolved_type: VariableType::Color,
        values_by_mode: BTreeMap::from([(light, c("#FFFFFF")), (dark, c("#000000"))]),
        description: String::new(),
        scopes: vec![VariableScope::AllScopes],
        code_syntax: Default::default(),
        hidden_from_publishing: false,
    }));
    let v = f.add(v);
    let main = main_with(&mut f, "Card");
    let bg = f.rect(main, "Bg", 0.0, "#FFFFFF");
    f.apply(vec![Op::set(bg, "boundVariables", BTreeMap::from([("fills.0.color".to_string(), v)]))]);
    let mut frame = f.node(NodeKind::Frame, f.page, "Dark screen", 400.0, 400.0);
    frame.explicit_variable_modes = Some(BTreeMap::from([(col, dark)]));
    let frame = f.add(frame);
    let i = f.instance(main, frame, 0.0);
    assert_eq!(f.copy(i, &[bg]).fills, paint("#000000"), "resolved in the frame's Dark mode");
    // The variable changes: both the main (Light) and the instance (Dark) follow.
    f.apply(vec![Op::set(v, format!("variable.valuesByMode.{dark}"), c("#222222"))]);
    assert_eq!(f.copy(i, &[bg]).fills, paint("#222222"));
    assert_eq!(f.doc.get(bg).unwrap().fills, paint("#FFFFFF"));
    // Moved to Light: re-resolved.
    f.apply(vec![Op::Move { id: i, parent: f.page, index: f.doc.index_for_append(f.page) }]);
    assert_eq!(f.copy(i, &[bg]).fills, paint("#FFFFFF"));
}

#[test]
fn deleting_a_main_keeps_its_instances_and_undo_brings_it_back() {
    let mut f = F::new();
    let main = main_with(&mut f, "Button");
    let bg = f.rect(main, "Bg", 0.0, "#111111");
    let i = f.instance(main, f.page, 200.0);
    let before = f.doc.document().clone();
    let applied = f.apply(vec![Op::Delete { id: main }]);
    assert_eq!(f.doc.main_component(i), None);
    assert_eq!(f.copy(i, &[bg]).fills, paint("#111111"));
    f.apply(applied.inverse);
    assert_eq!(f.doc.document(), &before);
}

#[test]
fn materialized_ids_are_derived_the_same_everywhere() {
    let mut f = F::new();
    let main = main_with(&mut f, "Button");
    let bg = f.rect(main, "Bg", 0.0, "#111111");
    let mut g = f.doc.clone();
    let i = f.instance(main, f.page, 0.0);
    // Another replica applying the same transaction mints the same ids.
    let created = f.doc.get(i).unwrap().clone();
    g.apply(tx(vec![Op::create(created)])).unwrap();
    assert_eq!(f.doc.document(), g.document());
    let id = f.copy(i, &[bg]).id;
    assert!(id.session >= vangogh_doc::DERIVED_SESSIONS);
}

#[test]
fn a_restore_may_move_a_frame_into_a_main_before_moving_a_main_out_of_it() {
    // Version: main C deep in frames G2/G, frame H inside main K. Now: C inside H, H on the page.
    // Restoring moves H (shallower) into K before C (deeper) leaves H: fine at the end.
    let mut f = F::new();
    let k = main_with(&mut f, "K");
    let g2 = f.node(NodeKind::Frame, f.page, "G2", 300.0, 300.0);
    let g2 = f.add(g2);
    let g = f.node(NodeKind::Frame, g2, "G", 200.0, 200.0);
    let g = f.add(g);
    let h = f.node(NodeKind::Frame, k, "H", 50.0, 20.0);
    let h = f.add(h);
    let c = f.node(NodeKind::Component, g, "C", 10.0, 10.0);
    let c = f.add(c);
    f.rect(c, "Dot", 0.0, "#FF0000");
    let i = f.instance(k, f.page, 400.0);
    let version = f.doc.document().clone();
    f.apply(vec![Op::Move { id: h, parent: f.page, index: f.doc.index_for_append(f.page) }]);
    f.apply(vec![Op::Move { id: c, parent: h, index: f.doc.index_for_append(h) }]);
    f.apply(vec![Op::set(k, "fills", paint("#00FF00"))]);
    assert_eq!(f.doc.get(i).unwrap().fills, paint("#00FF00"));
    let now = f.doc.document().clone();
    for target in [&version, &now, &version] {
        let ops = vangogh_doc::diff_ops(&f.doc, target).unwrap();
        f.apply(ops);
        assert_eq!(f.doc.document(), target);
    }
    // A main still inside a main at the end is refused, as ever.
    let err = f.doc.apply(tx(vec![Op::Move { id: c, parent: h, index: f.doc.index_for_append(h) }])).unwrap_err();
    assert_eq!(err.code, "invalid_parent");
}

// ---------------------------------------------------------------- property test

/// The definition, checked independently of the pass: every layer of every instance (without
/// swapped nested instances) has its source's value for each property the instance takes from
/// its main and doesn't override.
fn check_copies(doc: &Doc) -> Result<(), String> {
    for n in doc.document().nodes.values() {
        let (Some(data), None) = (n.instance.as_deref(), &n.instance_source) else { continue };
        let Some(main) = doc.main_component(n.id) else { continue };
        for d in doc.subtree(n.id).into_iter().skip(1) {
            let c = doc.get(d).unwrap();
            let Some(path) = &c.instance_source else { continue };
            // The source layer: the main's own, or inside the main's nested instance path[0].
            let src = if path.len() == 1 {
                doc.get(path[0])
            } else {
                doc.subtree(path[0])
                    .into_iter()
                    .filter_map(|x| doc.get(x))
                    .find(|x| x.instance_source.as_deref() == Some(&path[1..]))
            };
            let Some(src) = src else { return Err(format!("{d}: no source for {path:?}")) };
            if !doc.is_ancestor(main, src.id) {
                return Err(format!("{d}: source {} isn't in main {main}", src.id));
            }
            let overridden = data.overrides.get(&override_key(path)).cloned().unwrap_or_default();
            for key in ["fills", "strokes", "opacity", "name", "cornerRadius", "effects", "visible"] {
                if overridden.iter().any(|u| u == key) {
                    continue;
                }
                let (a, b) = (serde_json::to_value(c).unwrap(), serde_json::to_value(src).unwrap());
                if a.get(key) != b.get(key) {
                    return Err(format!(
                        "{d} ({path:?}).{key} = {:?}, source {} has {:?}",
                        a.get(key),
                        src.id,
                        b.get(key)
                    ));
                }
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    /// Random edits of mains, overrides on instances, layers added and removed, and undo of any
    /// of them: every instance layer stays its source ⊕ the overrides, and undo is exact.
    #[test]
    fn every_instance_layer_is_its_source_with_overrides(steps in prop::collection::vec((0u8..10, any::<u64>()), 1..24)) {
        let mut f = F::new();
        let icon = main_with(&mut f, "Icon");
        let glyph = f.rect(icon, "Glyph", 0.0, "#000000");
        let button = main_with(&mut f, "Button");
        let label = f.rect(button, "Label", 0.0, "#111111");
        let nested = f.instance(icon, button, 50.0);
        let card = main_with(&mut f, "Card");
        let in_card = f.instance(button, card, 0.0);
        // Those inside mains too: what they override is what their main's instances copy.
        let mut insts = vec![
            f.instance(button, f.page, 300.0),
            f.instance(card, f.page, 600.0),
            f.instance(icon, f.page, 900.0),
            nested,
            in_card,
        ];
        let mut layers = vec![glyph, label];
        let mut undo: Vec<Vec<Op>> = vec![];
        let mains = [icon, button, card];
        let holder = f.node(NodeKind::Frame, f.page, "Holder", 500.0, 500.0);
        let holder = f.add(holder);
        let mut versions = vec![f.doc.document().clone()];
        for (kind, r) in steps {
            let hex = format!("#{:06X}", r & 0xFF_FFFF);
            let pick = |v: &[NodeId]| v[(r >> 24) as usize % v.len()];
            let ops = match kind {
                0 => vec![Op::set(pick(&layers), "fills", paint(&hex))],
                1 => vec![Op::set(pick(&layers), "opacity", (r % 100) as f64 / 100.0)],
                2 => {
                    let m = pick(&mains);
                    let mut n = Node::new(f.ids.next_id(), NodeKind::Ellipse, Some(m), f.doc.index_for_append(m), "New");
                    n.size = Size::new(5.0, 5.0);
                    n.fills = paint(&hex);
                    layers.push(n.id);
                    vec![Op::create(n)]
                }
                3 if layers.len() > 2 => {
                    let id = layers.remove(2 + (r as usize % (layers.len() - 2)));
                    vec![Op::Delete { id }]
                }
                4 => {
                    // An override on a random instance layer.
                    let i = pick(&insts);
                    let copies: Vec<NodeId> = f.doc.subtree(i).into_iter().skip(1)
                        .filter(|d| f.doc.get(*d).unwrap().instance_source.is_some()).collect();
                    if copies.is_empty() { continue; }
                    let c = copies[r as usize % copies.len()];
                    let path = f.doc.get(c).unwrap().instance_source.clone().unwrap();
                    let mut data = f.doc.get(i).unwrap().instance.as_deref().unwrap().clone();
                    let units = data.overrides.entry(override_key(&path)).or_default();
                    if !units.iter().any(|u| u == "fills") { units.push("fills".into()); units.sort(); }
                    vec![Op::set(c, "fills", paint(&hex)), Op::set(i, "instance", data)]
                }
                5 => {
                    let i = pick(&insts);
                    let mut data = f.doc.get(i).unwrap().instance.as_deref().unwrap().clone();
                    if data.overrides.is_empty() { continue; }
                    data.overrides.clear();
                    vec![Op::set(i, "instance", data)]
                }
                6 => match undo.pop() { Some(inv) => inv, None => continue },
                // Structure: a main into the holder frame and back, the holder into a main and
                // back (refused while the main is in it).
                7 => {
                    let m = pick(&mains);
                    let to = if f.doc.get(m).unwrap().parent == Some(holder) { f.page } else { holder };
                    vec![Op::Move { id: m, parent: to, index: f.doc.index_for_append(to) }]
                }
                8 => {
                    let to = if f.doc.get(holder).unwrap().parent == Some(f.page) { pick(&mains) } else { f.page };
                    vec![Op::Move { id: holder, parent: to, index: f.doc.index_for_append(to) }]
                }
                // Restore an earlier version (one transaction of `diff_ops`).
                9 => {
                    let v = &versions[r as usize % versions.len()];
                    let ops = vangogh_doc::diff_ops(&f.doc, v).map_err(TestCaseError::fail)?;
                    if ops.is_empty() { continue; }
                    let before = f.doc.document().clone();
                    let applied = f.doc.apply(tx(ops)).map_err(|e| TestCaseError::fail(format!("restore: {e}")))?;
                    prop_assert!(f.doc.document().nodes == v.nodes, "restored exactly");
                    // Undoing the restore gives back what was there.
                    let mut g = f.doc.clone();
                    g.apply(tx(applied.inverse.clone())).map_err(|e| TestCaseError::fail(e.to_string()))?;
                    prop_assert!(g.document() == &before, "undoing the restore isn't exact");
                    undo.push(applied.inverse);
                    f.doc.check_instances().map_err(TestCaseError::fail)?;
                    layers.retain(|l| f.doc.get(*l).is_some());
                    insts.retain(|l| f.doc.get(*l).is_some());
                    continue;
                }
                _ => continue,
            };
            let before = f.doc.document().clone();
            let applied = match f.doc.apply(tx(ops)) {
                Ok(a) => a,
                Err(e) if kind >= 7 && matches!(e.code.as_str(), "invalid_parent" | "cycle") => continue,
                Err(e) => return Err(TestCaseError::fail(e.to_string())),
            };
            versions.push(f.doc.document().clone());
            f.doc.check_invariants().map_err(TestCaseError::fail)?;
            f.doc.check_instances().map_err(TestCaseError::fail)?;
            check_copies(&f.doc).map_err(TestCaseError::fail)?;
            if kind != 6 {
                // Undo is exact.
                let mut g = f.doc.clone();
                g.apply(tx(applied.inverse.clone())).map_err(|e| TestCaseError::fail(e.to_string()))?;
                prop_assert!(g.document() == &before, "undo isn't exact");
                undo.push(applied.inverse);
            }
            layers.retain(|l| f.doc.get(*l).is_some());
            insts.retain(|l| f.doc.get(*l).is_some());
        }
        let _ = (nested, in_card);
    }
}
