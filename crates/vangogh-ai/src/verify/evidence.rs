//! Bound the cost of reference evidence independently of document size. The
//! prompt and receipt examine links used by actual layers, never the catalog
//! of every library a file happens to have enabled.
use super::SystemEvidence;
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use vangogh_doc::Doc;
use vangogh_schema::{Node, NodeId, NodeKind, ROOT_ID, VariableValue, override_key};

const MAX_NODES: usize = 384;
const MAX_LINES: usize = 16;

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Missing,
    Library,
    Mode,
    Override,
    Raw,
    Token,
}

#[derive(Default)]
struct Facts {
    rows: BTreeMap<Kind, BTreeSet<SystemEvidence>>,
    partial: bool,
    tokens: HashSet<(NodeId, NodeId)>,
}

// Limit untrusted names and text excerpts by character, including in receipts.
fn label(value: &str) -> String {
    let mut s = value.chars().map(|c| if c.is_control() { ' ' } else { c });
    let mut text: String = s.by_ref().take(40).collect();
    if s.next().is_some() {
        text.push('…');
    }
    text
}

impl Facts {
    fn finish(self) -> Vec<SystemEvidence> {
        let mut out: Vec<_> = self.rows.into_values().flatten().take(MAX_LINES + 1).collect();
        if !out.is_empty() && (self.partial || out.len() > MAX_LINES) {
            out.truncate(MAX_LINES - 1);
            out.push(SystemEvidence { text: "Showing a sample of design references.".into(), library: None });
        }
        out
    }

    fn add(&mut self, kind: Kind, text: String, library: Option<(String, u32)>) {
        let limit = if kind == Kind::Token { 12 } else { 8 };
        let rows = self.rows.entry(kind).or_default();
        let row = SystemEvidence { text, library };
        if rows.len() < limit {
            rows.insert(row);
        } else if !rows.contains(&row) {
            self.partial = true;
        }
    }

    fn library(&mut self, doc: &Doc, item: &Node) {
        let Some(source) = &item.library else { return };
        let name = doc
            .get(ROOT_ID)
            .and_then(|n| n.document.as_ref())
            .and_then(|d| d.libraries.iter().find(|l| l.file_key == source.file_key))
            .map_or(&source.file_key, |l| &l.name);
        self.add(
            Kind::Library,
            format!("Library {} · revision {}", label(name), label(&source.version)),
            source
                .version
                .parse()
                .ok()
                .filter(|v| *v != 0 && source.file_key.len() <= 255)
                .map(|v| (source.file_key.clone(), v)),
        );
    }

    fn token(&mut self, doc: &Doc, mut id: NodeId, at: NodeId) {
        // An alias may point into another library. Follow only its active
        // branch so an unused mode cannot be mistaken for a dependency.
        for depth in 0..8 {
            let Some(n) = doc.get(id) else { break };
            let Some(col) = n.parent.and_then(|p| doc.get(p)) else { break };
            let Some(mode) = doc.active_mode(col.id, at) else { break };
            let Some(m) = col.variable_collection.as_ref().and_then(|c| c.modes.iter().find(|m| m.mode_id == mode))
            else {
                break;
            };
            let Some(value) = n.variable.as_ref().and_then(|v| v.values_by_mode.get(&mode)) else { break };
            if !matches!(value, VariableValue::Alias(_)) && !self.tokens.insert((id, mode)) {
                return;
            }
            self.library(doc, n);
            self.add(Kind::Mode, format!("Mode · {} / {}", label(&col.name), label(&m.name)), None);
            if let VariableValue::Alias(alias) = value {
                if alias.id == id {
                    break;
                }
                if depth == 7 {
                    self.partial = true;
                    return;
                }
                id = alias.id;
                continue;
            }
            let literal = match value {
                VariableValue::Color(c) => c.to_hex(),
                VariableValue::Float(v) => v.to_string(),
                _ => return,
            };
            self.add(Kind::Token, format!("{} / {} · {literal}", label(&m.name), label(&n.name)), None);
            return;
        }
        self.add(Kind::Missing, format!("Unresolved token {id} on layer {at}"), None);
    }

    fn bindings(&mut self, doc: &Doc, node: &Node, at: NodeId) {
        if let Some(vars) = &node.bound_variables {
            self.partial |= vars.len() > 16;
            for (path, id) in vars.iter().take(16) {
                if crate::ds::inactive_gap(node, path) {
                    continue;
                }
                self.token(doc, *id, at);
            }
        }
    }

    fn overrides(&mut self, doc: &Doc, node: &Node, before: Option<&Doc>) {
        let Some(owner) = doc.outer_instance(node.id) else { return };
        let Some(instance) = doc.get(owner).and_then(|n| n.instance.as_deref()) else { return };
        if instance.overrides.is_empty() {
            return;
        }
        let key = override_key(node.instance_source.as_deref().unwrap_or_default());
        let Some(units) = instance.overrides.get(&key) else { return };
        let prior = before
            .and_then(|d| d.get(owner))
            .and_then(|n| n.instance.as_deref())
            .filter(|i| i.component_id == instance.component_id)
            .and_then(|i| i.overrides.get(&key));
        let old = before.and_then(|d| d.get(node.id));
        let changed = old.map(|n| vangogh_doc::changed_units(n, node));
        self.partial |= units.len() > 4;
        for unit in units.iter().take(4) {
            let kind = if prior.is_some_and(|u| u.contains(unit)) && changed.as_ref().is_some_and(|c| !c.contains(unit))
            {
                "Retained override"
            } else {
                "Override"
            };
            let text = match (&node.text, unit.as_str()) {
                (Some(t), "text.characters") => format!("“{}”", label(&t.characters)),
                _ => label(unit),
            };
            self.add(Kind::Override, format!("{kind} · {} ({}) · {text}", label(&node.name), node.id), None);
        }
    }

    fn raw(&mut self, before: &Doc, node: &Node) {
        let old = before.get(node.id);
        for (prop, _) in vangogh_lint::Prop::SPACING {
            let Some(value) = prop.spacing_value(node) else { continue };
            if !prop.is_bound(node)
                && ((value != 0. && old.and_then(|n| prop.spacing_value(n)) != Some(value))
                    || old.is_some_and(|n| prop.is_bound(n)))
            {
                let path = prop.path();
                self.add(Kind::Raw, format!("Raw {path} · {} ({}) · {value}", label(&node.name), node.id), None);
            }
        }
    }
}

pub(crate) fn collect(doc: &Doc, roots: &[NodeId], review: Option<(&Doc, &[NodeId])>) -> Vec<SystemEvidence> {
    let mut facts = Facts::default();
    let mut seen = HashSet::new();
    let mut pending = VecDeque::new();
    let changed = review.map_or(&[][..], |(_, ids)| ids);
    // Start with affected roots and directly changed nodes, then inspect
    // nearby layers. Never materialize a large subtree just to take a sample.
    for &id in roots.iter().chain(changed) {
        if seen.len() == MAX_NODES {
            facts.partial = true;
            break;
        }
        if seen.insert(id) {
            pending.push_back(id);
        }
    }
    while let Some(id) = pending.pop_front() {
        let Some(node) = doc.get(id) else { continue };
        if matches!(node.kind, NodeKind::Document | NodeKind::Definitions)
            || (review.is_some() && node.kind == NodeKind::Page)
        {
            continue;
        }
        if let Some(instance) = &node.instance {
            if let Some(main) = doc.get(instance.component_id) {
                facts.library(doc, main);
            } else {
                facts.add(Kind::Missing, format!("Missing component {} on layer {id}", instance.component_id), None);
            }
        }
        if let Some(styles) = &node.styles {
            for (_, style, _) in styles.links() {
                if let Some(s) = doc.get(style) {
                    facts.library(doc, s);
                    facts.bindings(doc, s, id);
                } else {
                    facts.add(Kind::Missing, format!("Missing style {style} on layer {id}"), None);
                }
            }
        }
        facts.bindings(doc, node, id);
        facts.overrides(doc, node, review.map(|(d, _)| d));
        if let Some((before, _)) = review
            && changed.binary_search(&id).is_ok()
            && node.instance.is_none()
            && node.instance_source.is_none()
        {
            facts.raw(before, node);
        }
        for &child in doc.children(id) {
            if seen.len() == MAX_NODES {
                facts.partial = true;
                break;
            }
            if seen.insert(child) {
                pending.push_back(child);
            }
        }
    }
    facts.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_is_bounded_and_missing_tokens_stay_visible() {
        let mut facts = Facts::default();
        let doc = Doc::new_with_page("Page");
        facts.token(&doc, NodeId::new(9, 1), ROOT_ID);
        let name = label(&"🎨\n".repeat(50));
        assert_eq!(name.chars().count(), 41);
        assert!(!name.contains('\n'));
        for v in 1..=24 {
            facts.add(Kind::Library, format!("Kit {v}"), Some(("kit".into(), v)));
            facts.add(Kind::Token, format!("Gap {v}"), None);
        }
        let lines = facts.finish();
        assert_eq!(lines.len(), MAX_LINES);
        assert_eq!(lines.iter().filter(|l| l.library.is_some()).count(), 8);
        assert!(lines[0].text.contains("Unresolved token 9:1"));
        assert!(lines.last().unwrap().text.contains("sample"));
    }
}
