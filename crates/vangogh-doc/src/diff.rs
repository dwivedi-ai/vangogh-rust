//! The ops that turn a document into another one: restoring a version is one ordinary, undoable
//! transaction made of them (docs/10 § Version history), never a swap of the live document.

use crate::{Doc, Op};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use vangogh_schema::{Document, Node, NodeId, NodeKind, ROOT_ID};

/// The ops that make `live` equal to `target` when applied as one transaction (`Doc::apply`).
///
/// Order: property sets on layers both have, then creates and moves top-down through `target`'s
/// tree (a layer's new parent is in place before it arrives, so no move makes a cycle), then
/// deletes of the topmost layers `target` doesn't have (whatever survives was moved out first).
/// Created layers share `target`'s nodes. Empty when they are already equal.
///
/// Err when a layer has the same id in both but a different kind, or is part of an instance in
/// one and not the other: no op can change that (ids are never reused, so documents of one file's
/// history never differ like this).
pub fn diff_ops(live: &Doc, target: &Document) -> Result<Vec<Op>, String> {
    let have = &live.document().nodes;
    let order = top_down(target);
    let mut sets = vec![];
    let mut placed = vec![];
    for id in std::iter::once(ROOT_ID).chain(order.iter().copied()) {
        let t = target.nodes.get(&id).expect("listed from target");
        match have.get(&id) {
            None => placed.push(Op::Create { node: Arc::clone(t) }),
            Some(l) if Arc::ptr_eq(l, t) || l == t => {}
            Some(l) => {
                if l.kind != t.kind || l.instance_source.is_some() != t.instance_source.is_some() {
                    return Err(format!("layer {id} is a different kind of layer in the version"));
                }
                if id != ROOT_ID && (l.parent != t.parent || l.index != t.index) {
                    let parent = t.parent.expect("only the root has no parent");
                    placed.push(Op::Move { id, parent, index: t.index.clone() });
                }
                sets.extend(property_sets(l, t));
            }
        }
    }
    let deletes = have
        .values()
        .filter(|n| !target.nodes.contains_key(&n.id))
        .filter(|n| n.parent.is_some_and(|p| target.nodes.contains_key(&p)))
        .map(|n| Op::Delete { id: n.id });
    Ok(sets.into_iter().chain(placed).chain(deletes).collect())
}

/// The ops that make the subtree of `root` in `live` equal to `desired` (that subtree as it
/// should be: `root` and its descendants, parents listed with their children anywhere), when
/// applied as one transaction. `root` stays where it is. Same order and errors as [`diff_ops`].
/// What updating a library item copied into a file is. Layers inside instances (`instanceSource`)
/// are left alone on both sides: the instance pass derives them from their mains in the same
/// transaction (their ids are the pass's, not the source file's).
pub fn subtree_ops(live: &Doc, root: NodeId, desired: &[Node]) -> Result<Vec<Op>, String> {
    let want: HashMap<NodeId, &Node> = desired.iter().map(|n| (n.id, n)).collect();
    let here = live.get(root).ok_or_else(|| format!("{root} isn't in the file"))?;
    if !want.contains_key(&root) {
        return Err(format!("{root} isn't in what it should become"));
    }
    let mut children: HashMap<NodeId, Vec<&Node>> = HashMap::new();
    for n in desired.iter().filter(|n| n.id != root) {
        children.entry(n.parent.ok_or_else(|| format!("{} has no parent", n.id))?).or_default().push(n);
    }
    let (mut sets, mut placed) = (vec![], vec![]);
    let mut frontier = vec![root];
    let mut next = 0;
    while let Some(&id) = frontier.get(next) {
        next += 1;
        if want[&id].instance_source.is_some() && id != root {
            // Derived: only walked through (to the content of a slot in it).
            if let Some(kids) = children.get_mut(&id) {
                kids.sort_by(|a, b| (&a.index, a.id).cmp(&(&b.index, b.id)));
                frontier.extend(kids.iter().map(|k| k.id));
            }
            continue;
        }
        let mut t = want[&id].clone();
        if id == root {
            (t.parent, t.index) = (here.parent, here.index.clone());
        }
        match live.get(id) {
            None => placed.push(Op::create(t)),
            Some(l) if *l == t => {}
            Some(l) => {
                if l.kind != t.kind || l.instance_source.is_some() != t.instance_source.is_some() {
                    return Err(format!("layer {id} is a different kind of layer now"));
                }
                if l.parent != t.parent || l.index != t.index {
                    placed.push(Op::Move { id, parent: t.parent.expect("not the root"), index: t.index.clone() });
                }
                sets.extend(property_sets(l, &t));
            }
        }
        if let Some(kids) = children.get_mut(&id) {
            kids.sort_by(|a, b| (&a.index, a.id).cmp(&(&b.index, b.id)));
            frontier.extend(kids.iter().map(|k| k.id));
        }
    }
    if frontier.len() != desired.len() {
        return Err("what it should become isn't one tree under the root".into());
    }
    let deletes = live
        .subtree(root)
        .into_iter()
        .filter(|id| !want.contains_key(id))
        .filter(|id| live.get(*id).is_some_and(|n| n.instance_source.is_none()))
        .filter(|id| live.get(*id).and_then(|n| n.parent).is_some_and(|p| want.contains_key(&p)))
        .map(|id| Op::Delete { id });
    Ok(sets.into_iter().chain(placed).chain(deletes).collect())
}

/// How many layers differ between two documents: in `to` only, in `from` only, and in both but
/// changed (properties or place). What "12 layers changed" counts: layers on pages only — not
/// the document, pages, nor Definitions (variables, styles, library copies), which would make a
/// file with one screen and one library button "706 layers".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, ts_rs::TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LayerChanges {
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
}

/// Whether `id` is a layer on a page of `doc`.
fn on_page(doc: &Document, id: NodeId) -> bool {
    let Some(n) = doc.nodes.get(&id) else { return false };
    if !n.kind.is_scene() {
        return false;
    }
    let mut up = n.parent;
    while let Some(p) = up.and_then(|p| doc.nodes.get(&p)) {
        if p.kind == NodeKind::Page {
            return true;
        }
        up = p.parent;
    }
    false
}

impl LayerChanges {
    pub fn between(from: &Document, to: &Document) -> LayerChanges {
        let mut c = LayerChanges::default();
        for (id, t) in to.nodes.iter() {
            let (now, was) = (on_page(to, *id), on_page(from, *id));
            match from.nodes.get(id) {
                _ if !now && !was => {}
                None => c.added += 1,
                Some(_) if !was => c.added += 1,
                Some(_) if !now => c.removed += 1,
                Some(f) if !Arc::ptr_eq(f, t) && f != t => c.changed += 1,
                Some(_) => {}
            }
        }
        c.removed += from.nodes.keys().filter(|id| !to.nodes.contains_key(id) && on_page(from, **id)).count();
        c
    }

    pub fn total(&self) -> usize {
        self.added + self.removed + self.changed
    }
}

/// `target`'s layers below the root, parents before children, siblings in order.
fn top_down(target: &Document) -> Vec<NodeId> {
    let mut children: HashMap<NodeId, Vec<&Node>> = HashMap::new();
    for n in target.nodes.values() {
        if let Some(p) = n.parent {
            children.entry(p).or_default().push(n);
        }
    }
    let mut out = vec![];
    let mut next = 0;
    let mut frontier = vec![ROOT_ID];
    while let Some(&parent) = frontier.get(next) {
        next += 1;
        if let Some(kids) = children.get_mut(&parent) {
            kids.sort_by(|a, b| (&a.index, a.id).cmp(&(&b.index, b.id)));
            for k in kids.iter() {
                out.push(k.id);
                frontier.push(k.id);
            }
        }
    }
    out
}

/// One `Set` per top-level property that differs (an absent optional property is set to null).
fn property_sets(live: &Node, target: &Node) -> Vec<Op> {
    let (Value::Object(l), Value::Object(t)) =
        (serde_json::to_value(live).expect("nodes serialize"), serde_json::to_value(target).expect("nodes serialize"))
    else {
        unreachable!("nodes serialize as objects")
    };
    let structural = |k: &str| matches!(k, "id" | "kind" | "parent" | "index");
    let mut keys: Vec<&String> = l.keys().chain(t.keys()).filter(|k| !structural(k)).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter(|k| l.get(*k) != t.get(*k))
        .map(|k| Op::set_json(target.id, k.clone(), t.get(k).cloned().unwrap_or(Value::Null)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Actor, Transaction};
    use vangogh_schema::{FractionalIndex, NodeKind};

    fn node(id: NodeId, kind: NodeKind, parent: NodeId, index: &str, name: &str) -> Op {
        Op::create(Node::new(id, kind, Some(parent), FractionalIndex(index.into()), name))
    }

    fn apply(d: &mut Doc, ops: Vec<Op>) {
        d.apply(Transaction::new(ops, Actor::System, "t")).unwrap();
    }

    fn page() -> NodeId {
        NodeId::new(0, 1)
    }

    #[test]
    fn restores_creates_deletes_moves_reorders_and_properties_and_undoes_back() {
        let (f, g, r, s) = (NodeId::new(1, 1), NodeId::new(1, 2), NodeId::new(1, 3), NodeId::new(1, 4));
        let mut d = Doc::new_with_page("Page 1");
        apply(
            &mut d,
            vec![
                node(f, NodeKind::Frame, page(), "a", "F"),
                node(g, NodeKind::Frame, page(), "b", "G"),
                node(r, NodeKind::Rectangle, f, "a", "R"),
            ],
        );
        let saved = d.document().clone();
        // Later: R moves into G and is renamed, F goes (and a new S comes), G gets a new page.
        let p2 = NodeId::new(1, 9);
        apply(
            &mut d,
            vec![
                Op::Move { id: r, parent: g, index: FractionalIndex("a".into()) },
                Op::set(r, "name", "R2"),
                Op::set(g, "opacity", 0.5),
                Op::Delete { id: f },
                node(s, NodeKind::Ellipse, g, "b", "S"),
                node(p2, NodeKind::Page, ROOT_ID, "b", "Page 2"),
                Op::Move { id: g, parent: p2, index: FractionalIndex("a".into()) },
            ],
        );
        let before = d.document().clone();
        let ops = diff_ops(&d, &saved).unwrap();
        let applied = d.apply(Transaction::new(ops, Actor::System, "restore")).unwrap();
        assert_eq!(d.document().nodes.iter().collect::<Vec<_>>(), saved.nodes.iter().collect::<Vec<_>>());
        assert!(diff_ops(&d, &saved).unwrap().is_empty(), "nothing left to change");
        assert_eq!(LayerChanges::between(&saved, d.document()).total(), 0);
        d.revert(applied).unwrap();
        assert_eq!(d.document().nodes.iter().collect::<Vec<_>>(), before.nodes.iter().collect::<Vec<_>>());
        let c = LayerChanges::between(&saved, &before);
        // S added; F removed; R, G changed (pages and the document aren't layers).
        assert_eq!((c.added, c.removed, c.changed), (1, 1, 2));
    }

    /// Only layers on pages count: not pages, nor what Definitions hold (library mains and
    /// their layers, variables).
    #[test]
    fn layer_changes_count_layers_on_pages_only() {
        let (frame, defs, main, inner) = (NodeId::new(1, 1), NodeId::new(1, 2), NodeId::new(1, 3), NodeId::new(1, 4));
        let empty = Doc::new_with_page("Page 1").document().clone();
        let mut d = Doc::new_with_page("Page 1");
        apply(
            &mut d,
            vec![
                node(frame, NodeKind::Frame, page(), "a", "Screen"),
                node(defs, NodeKind::Definitions, ROOT_ID, "b", "Definitions"),
                node(main, NodeKind::Component, defs, "a", "Button"),
                node(inner, NodeKind::Rectangle, main, "a", "Bg"),
                node(NodeId::new(1, 5), NodeKind::Page, ROOT_ID, "c", "Page 2"),
            ],
        );
        let c = LayerChanges::between(&empty, d.document());
        assert_eq!((c.added, c.removed, c.changed), (1, 0, 0), "the screen only");
        let back = LayerChanges::between(d.document(), &empty);
        assert_eq!((back.added, back.removed, back.changed), (0, 1, 0));
    }

    #[test]
    fn a_layer_that_changed_kind_is_refused() {
        let id = NodeId::new(1, 1);
        let mut a = Doc::new_with_page("P");
        apply(&mut a, vec![node(id, NodeKind::Frame, page(), "a", "X")]);
        let mut b = Doc::new_with_page("P");
        apply(&mut b, vec![node(id, NodeKind::Rectangle, page(), "a", "X")]);
        assert!(diff_ops(&a, b.document()).is_err());
    }

    /// Variables, modes, mode choices and bindings restore like any layer (5.2), both ways: back
    /// to a version with an older value, another mode and a binding, and back to one with none of
    /// it. The bound values come out as the version stored them.
    #[test]
    fn restores_variables_modes_and_bindings() {
        use std::collections::BTreeMap;
        use vangogh_schema::{
            CollectionData, Color, Paint, VariableData, VariableMode, VariableScope, VariableType, VariableValue,
        };
        let (defs, col, var, r, f) =
            (NodeId::new(1, 1), NodeId::new(1, 2), NodeId::new(1, 3), NodeId::new(1, 4), NodeId::new(1, 5));
        let (light, dark, dim) = (NodeId::new(1, 10), NodeId::new(1, 11), NodeId::new(1, 12));
        let mut d = Doc::new_with_page("Page 1");
        let empty = d.document().clone();
        let mut c = Node::new(col, NodeKind::VariableCollection, Some(defs), FractionalIndex("a".into()), "Theme");
        c.variable_collection = Some(Box::new(CollectionData {
            modes: vec![
                VariableMode { mode_id: light, name: "Light".into() },
                VariableMode { mode_id: dark, name: "Dark".into() },
            ],
            default_mode_id: light,
            hidden_from_publishing: false,
        }));
        let color = |hex: &str| VariableValue::Color(Color::from_hex(hex).unwrap());
        let mut v = Node::new(var, NodeKind::Variable, Some(col), FractionalIndex("a".into()), "bg");
        v.variable = Some(Box::new(VariableData {
            resolved_type: VariableType::Color,
            values_by_mode: BTreeMap::from([(light, color("#FFFFFF")), (dark, color("#000000"))]),
            description: String::new(),
            scopes: vec![VariableScope::AllScopes],
            code_syntax: Default::default(),
            hidden_from_publishing: false,
        }));
        let mut frame = Node::new(f, NodeKind::Frame, Some(page()), FractionalIndex("a".into()), "F");
        frame.explicit_variable_modes = Some(BTreeMap::from([(col, dark)]));
        let mut rect = Node::new(r, NodeKind::Rectangle, Some(f), FractionalIndex("a".into()), "R");
        rect.fills = vec![Paint::solid(Color::WHITE)];
        rect.bound_variables = Some(BTreeMap::from([("fills.0.color".to_string(), var)]));
        apply(
            &mut d,
            vec![
                node(defs, NodeKind::Definitions, ROOT_ID, "b", "Definitions"),
                Op::create(c),
                Op::create(v),
                Op::create(frame),
                Op::create(rect),
            ],
        );
        let saved = d.document().clone();
        // Later: a third mode, a new dark value, the frame on Auto, the binding gone, then the
        // variable deleted.
        let mut three = d.get(col).unwrap().variable_collection.as_deref().unwrap().clone();
        three.modes.push(VariableMode { mode_id: dim, name: "Dim".into() });
        apply(
            &mut d,
            vec![
                Op::set(col, "variableCollection", three),
                Op::set(var, format!("variable.valuesByMode.{dim}"), color("#333333")),
                Op::set(var, format!("variable.valuesByMode.{dark}"), color("#111111")),
                Op::set(f, "explicitVariableModes", Value::Null),
            ],
        );
        apply(&mut d, vec![Op::set(r, "boundVariables", Value::Null), Op::Delete { id: var }]);
        for target in [&saved, &empty, &saved] {
            let ops = diff_ops(&d, target).unwrap();
            d.apply(Transaction::new(ops, Actor::System, "restore")).unwrap();
            assert_eq!(d.document().nodes.iter().collect::<Vec<_>>(), target.nodes.iter().collect::<Vec<_>>());
            d.check_invariants().unwrap();
            d.check_resolved().unwrap();
        }
    }
}
