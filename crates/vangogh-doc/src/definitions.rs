//! What layers need from their file's design system when they leave it (P5 5.8, 5.9; D31):
//! copied to another file, instances need their mains, bound properties their variables, styled
//! ones their styles — and a library publishes its items with what they use.
//! [`Doc::definitions_closure`] and [`Doc::definitions_of`] gather them; the receiving file
//! copies in what it doesn't have yet (`vangogh-commands`' library import).

use crate::doc::Doc;
use crate::refs::{Ref, refs_of};
use std::collections::BTreeSet;
use vangogh_schema::{ComponentPropertyType, ComponentPropertyValue, Node, NodeId, NodeKind};

/// The definitions node `n` refers to directly: its main, the variables it binds or aliases,
/// its styles, the collections it chooses modes of, the components its instance-swap values,
/// defaults and preferred values name; a variable's collection. Ids as written (they may be
/// missing).
pub fn uses(n: &Node) -> Vec<NodeId> {
    let mut out = vec![];
    for r in refs_of(n) {
        match r {
            Ref::Component(id) | Ref::Variable(id) | Ref::Style(id) | Ref::Collection(id) => out.push(id),
            Ref::Font(_) | Ref::Image(_) => {}
        }
    }
    if n.kind == NodeKind::Variable {
        out.extend(n.parent);
    }
    let swaps = n.instance.iter().flat_map(|i| i.component_properties.values().cloned());
    let defaults = n.component.iter().flat_map(|c| c.component_property_definitions.values()).flat_map(|d| {
        let default = d.default_value.clone().filter(|_| d.kind == ComponentPropertyType::InstanceSwap);
        default.into_iter().chain(d.preferred_values.iter().map(|p| ComponentPropertyValue::String(p.key.clone())))
    });
    for v in swaps.chain(defaults) {
        if let ComponentPropertyValue::String(s) = v
            && let Ok(id) = s.parse::<NodeId>()
        {
            out.push(id);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

impl Doc {
    /// The definitions the layers `ids` (and everything under them) use, and what those use in
    /// turn: each main component (with its set, every variant and their layers — a variant
    /// switch needs them all), each variable (with its collection, and the variables it
    /// aliases), each style (and the variables it binds), each collection a layer chooses a mode
    /// of. In an order a copy can be created in: collections, variables, styles, then component
    /// sets and mains, parents before children. Definitions among `ids` are left out.
    pub fn definitions_closure(&self, ids: &[NodeId]) -> Vec<Node> {
        let copied: BTreeSet<NodeId> = ids.iter().flat_map(|id| self.subtree(*id)).collect();
        self.gather(copied.iter().copied().collect(), &copied, vec![])
    }

    /// Definitions `items` (sets, mains, variables, styles, collections) with what they use, in
    /// [`Doc::definitions_closure`]'s order: what a library publishes, or hands a file that uses
    /// some of its items.
    pub fn definitions_of(&self, items: &[NodeId]) -> Vec<Node> {
        let roots: Vec<NodeId> = items.iter().filter_map(|i| self.definition_root(*i)).collect();
        self.gather(vec![], &BTreeSet::new(), roots)
    }

    /// The definitions used from `queue` (and by what those use) besides `copied`, starting
    /// with `start`.
    fn gather(&self, mut queue: Vec<NodeId>, copied: &BTreeSet<NodeId>, start: Vec<NodeId>) -> Vec<Node> {
        let mut roots: BTreeSet<NodeId> = BTreeSet::new();
        let mut order: Vec<NodeId> = vec![];
        let mut add = |root: NodeId, queue: &mut Vec<NodeId>| {
            if copied.contains(&root) || !roots.insert(root) {
                return;
            }
            order.push(root);
            // What a definition holds uses things too (a main's layers, a style's variables).
            queue.extend(self.subtree(root));
        };
        for r in start {
            add(r, &mut queue);
        }
        while let Some(id) = queue.pop() {
            let Some(n) = self.get(id) else { continue };
            for root in uses(n).into_iter().filter_map(|u| self.definition_root(u)) {
                add(root, &mut queue);
            }
        }
        let rank = |id: &NodeId| match self.get(*id).map(|n| n.kind) {
            Some(NodeKind::VariableCollection) => 0,
            Some(NodeKind::Variable) => 1,
            Some(NodeKind::Style) => 2,
            _ => 3,
        };
        order.sort_by_key(|id| rank(id));
        let mut out = vec![];
        for root in order {
            let n = self.get(root).expect("found");
            // A collection goes alone (its variables only as needed); a main or set whole.
            let nodes = match n.kind {
                NodeKind::VariableCollection | NodeKind::Variable | NodeKind::Style => vec![root],
                _ => self.subtree(root),
            };
            out.extend(nodes.into_iter().filter_map(|d| self.get(d)).cloned());
        }
        out
    }

    /// What copying definition `id` copies whole: a variant's set, else itself. `None` for what
    /// isn't a definition (or is gone).
    fn definition_root(&self, id: NodeId) -> Option<NodeId> {
        let n = self.get(id)?;
        match n.kind {
            NodeKind::Component => match n.parent.and_then(|p| self.get(p)) {
                Some(p) if p.kind == NodeKind::ComponentSet => Some(p.id),
                _ => Some(id),
            },
            NodeKind::ComponentSet | NodeKind::Variable | NodeKind::Style | NodeKind::VariableCollection => Some(id),
            _ => None,
        }
    }
}
