//! Reverse indexes (TODO P4.6, docs/03 § Querying): which layers use a font family or an image
//! blob, kept exact by every op [`Doc::apply`](crate::Doc::apply) applies. What "where is this
//! used?" questions read — replace fonts, missing fonts, blob GC, selectors like
//! `Text[font="Inter"]` — instead of walking the whole document — and what the design system
//! needs (D27–D29): the instances of a component, the users of a variable (bindings and aliases),
//! of a style, and of a collection's modes. These also tell the store when a definition can't go
//! because something still uses it.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use vangogh_schema::{Node, NodeId, Paint};

/// Something a layer refers to by name or hash.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Ref {
    /// A font family used by a text layer's base style or any of its styled ranges.
    Font(String),
    /// An image blob (SHA-256 hash) used by a fill or stroke, including text ranges' fills.
    Image(String),
    /// A main component, used by its instances (`instance.componentId`).
    Component(NodeId),
    /// A variable, used by bindings (`boundVariables`) and by variables aliasing it.
    Variable(NodeId),
    /// A style, used by layers' `styles` links.
    Style(NodeId),
    /// A variable collection, whose mode a page or layer chooses (`explicitVariableModes`).
    Collection(NodeId),
}

impl Ref {
    /// A reference to a node (a design-system definition or a component).
    pub fn node(&self) -> Option<NodeId> {
        match self {
            Ref::Font(_) | Ref::Image(_) => None,
            Ref::Component(id) | Ref::Variable(id) | Ref::Style(id) | Ref::Collection(id) => Some(*id),
        }
    }
}

/// Revisions named by an edit. With a live document, ignore images the same layer
/// already used, so editing inherited text or paint settings survives a missing original.
/// Only inspect paint-bearing fields. Other strings, even image-shaped hashes, are data.
pub fn image_refs_in_ops(ops: &[crate::Op], live: Option<&crate::Doc>) -> std::collections::HashSet<String> {
    use crate::Op;
    use serde_json::Value;

    fn paints(value: &Value, push: &mut impl FnMut(&str)) {
        match value {
            Value::Array(list) => list.iter().for_each(|item| paints(item, push)),
            Value::Object(o) if value["type"] == "image" => {
                if let Some(hash) = o.get("hash").and_then(Value::as_str) {
                    push(hash);
                }
            }
            Value::Object(o) => {
                for key in ["runs", "style", "fills", "paints"] {
                    if let Some(nested) = o.get(key) {
                        paints(nested, push);
                    }
                }
            }
            _ => {}
        }
    }

    let mut out = std::collections::HashSet::new();
    for op in ops {
        let id = match op {
            Op::Create { node } => node.id,
            Op::Set { id, path, .. }
                if matches!(path.split('.').next(), Some("fills" | "strokes" | "style" | "text")) =>
            {
                *id
            }
            _ => continue,
        };
        let existing = std::cell::LazyCell::new(|| live.and_then(|doc| doc.get(id)).map(refs_of).unwrap_or_default());
        let mut add = |hash: &str| {
            if !existing.iter().any(|r| matches!(r, Ref::Image(h) if h == hash)) {
                out.insert(hash.to_owned());
            }
        };
        match op {
            Op::Create { node } => {
                for reference in refs_of(node) {
                    if let Ref::Image(hash) = reference {
                        add(&hash);
                    }
                }
            }
            Op::Set { path, value, .. } if path.ends_with(".hash") => {
                if let Some(hash) = value.as_str() {
                    add(hash);
                }
            }
            Op::Set { value, .. } => paints(value, &mut add),
            _ => {}
        }
    }
    out
}

/// Everything `n` refers to, each once.
pub fn refs_of(n: &Node) -> Vec<Ref> {
    let mut out = vec![];
    let mut push = |r: Ref| {
        if !out.contains(&r) {
            out.push(r);
        }
    };
    let images = |paints: &[Paint], push: &mut dyn FnMut(Ref)| {
        for p in paints {
            if let Paint::Image { hash, .. } = p {
                push(Ref::Image(hash.clone()));
            }
        }
    };
    images(&n.fills, &mut push);
    images(&n.strokes, &mut push);
    if let Some(i) = &n.instance {
        push(Ref::Component(i.component_id));
    }
    for v in n.bound_variables.iter().flat_map(|b| b.values()) {
        push(Ref::Variable(*v));
    }
    for v in n.variable.iter().flat_map(|v| v.aliases()) {
        push(Ref::Variable(v));
    }
    for (_, s, _) in n.styles.iter().flat_map(|s| s.links()) {
        push(Ref::Style(s));
    }
    for c in n.explicit_variable_modes.iter().flat_map(|m| m.keys()) {
        push(Ref::Collection(*c));
    }
    if let Some(paints) = n.style.as_ref().and_then(|s| s.paints.as_ref()) {
        images(paints, &mut push);
    }
    if let Some(t) = &n.text {
        push(Ref::Font(t.font_family.clone()));
        for run in &t.runs {
            if let Some(f) = &run.style.font_family {
                push(Ref::Font(f.clone()));
            }
            if let Some(fills) = &run.style.fills {
                images(fills, &mut push);
            }
        }
    }
    out
}

/// Ref → the layers using it. The sets are shared between copies of a document (drafts) and
/// copied when one of them changes a set.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct RefIndex {
    users: HashMap<Ref, Arc<BTreeSet<NodeId>>>,
    /// How many of `users`' keys refer to nodes: none (no design system) lets deletes skip the
    /// "still used?" check.
    node_refs: usize,
    /// How many are components: none (no instances) lets `Doc::apply` skip the instance pass.
    component_refs: usize,
}

impl RefIndex {
    pub fn build<'a>(nodes: impl Iterator<Item = &'a Node>) -> RefIndex {
        let mut index = RefIndex::default();
        for n in nodes {
            index.add(n);
        }
        index
    }

    pub fn add(&mut self, n: &Node) {
        for r in refs_of(n) {
            let (is_node, is_component) = (r.node().is_some(), matches!(r, Ref::Component(_)));
            let set = self.users.entry(r).or_default();
            if set.is_empty() {
                self.node_refs += usize::from(is_node);
                self.component_refs += usize::from(is_component);
            }
            Arc::make_mut(set).insert(n.id);
        }
    }

    pub fn remove(&mut self, n: &Node) {
        for r in refs_of(n) {
            if let Some(set) = self.users.get_mut(&r) {
                Arc::make_mut(set).remove(&n.id);
                if set.is_empty() {
                    self.node_refs -= usize::from(r.node().is_some());
                    self.component_refs -= usize::from(matches!(r, Ref::Component(_)));
                    self.users.remove(&r);
                }
            }
        }
    }

    /// Layer `id`, which referred to `before`, is now `new`.
    pub fn replace(&mut self, id: NodeId, before: &[Ref], new: &Node) {
        for r in before {
            if let Some(set) = self.users.get_mut(r) {
                Arc::make_mut(set).remove(&id);
                if set.is_empty() {
                    self.node_refs -= usize::from(r.node().is_some());
                    self.component_refs -= usize::from(matches!(r, Ref::Component(_)));
                    self.users.remove(r);
                }
            }
        }
        self.add(new);
    }

    /// `old` became `new` (same id).
    pub fn update(&mut self, old: &Node, new: &Node) {
        let (before, after) = (refs_of(old), refs_of(new));
        if before != after {
            self.remove(old);
            self.add(new);
        }
    }

    pub fn users(&self, r: &Ref) -> Option<&BTreeSet<NodeId>> {
        self.users.get(r).map(|s| &**s)
    }

    /// Whether anything refers to a node (a definition or component).
    pub fn has_node_refs(&self) -> bool {
        self.node_refs > 0
    }

    /// Whether the document has instances (of components it has or once had).
    pub fn has_instances(&self) -> bool {
        self.component_refs > 0
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Ref, &BTreeSet<NodeId>)> {
        self.users.iter().map(|(r, s)| (r, &**s))
    }
}
