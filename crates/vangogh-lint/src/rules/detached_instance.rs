//! `consistency/detached-instance`: a frame that is a copy of a component's layers (what
//! detaching an instance leaves) no longer follows its main.

use super::quoted;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity};
use crate::index::Ctx;
use serde_json::json;
use vangogh_doc::Doc;
use vangogh_schema::{NodeId, NodeKind};

pub const ID: &str = "consistency/detached-instance";

pub struct DetachedInstance;

impl Rule for DetachedInstance {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Detached instance",
            description: "A frame detached from an instance whose layers are still the component's — the same \
                          tree of kinds and names — no longer follows the main: fixes and theme changes to the \
                          component skip it, and code can't use the component. Replace it with an instance (and \
                          set its properties); once it is reshaped into its own thing it isn't reported.",
            severity: Severity::Warning,
            category: Category::Consistency,
        }
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            if !n.in_scope || !n.visible {
                continue;
            }
            let Some(main) = detached_from(cx, i) else { continue };
            let name = cx.doc.instance_name(main).unwrap_or_default();
            let message = format!(
                "{} is a detached copy of the component {name}: it no longer follows the main, so changes to \
                 {name} skip it. Use an instance of {name} instead.",
                quoted(&n.node.name)
            );
            let data = json!({ "component": main, "componentName": name });
            out.push(Issue::new(n.id(), message, data));
        }
    }
}

/// The main component entry `i` is a detached copy of: a frame detached from an instance of it
/// (`detachedFrom`: the main by id, or a library copy of it by key) whose layers are still the
/// main's — reshaped into something of its own, it no longer counts.
pub(crate) fn detached_from(cx: &Ctx, i: usize) -> Option<NodeId> {
    let n = cx.node(i);
    let d = n.node.detached_from.as_deref().filter(|_| !n.in_instance)?;
    let main = Some(d.component_id)
        .filter(|m| cx.doc.get(*m).is_some_and(|m| m.kind == NodeKind::Component))
        .or_else(|| cx.components().by_key.get(d.component_key.as_deref()?).copied())?;
    (!cx.doc.children(main).is_empty() && same_tree(cx.doc, n.id(), main)).then_some(main)
}

/// Whether `copy`'s children are `main`'s, layer for layer: same kinds and names in the same
/// order, recursively. Nested instances match any instance (a swap may have changed it); a
/// slot's content is the instance's own; text layers match by kind (overridden text may have
/// renamed them).
fn same_tree(doc: &Doc, copy: NodeId, main: NodeId) -> bool {
    let (a, b) = (doc.children(copy), doc.children(main));
    a.len() == b.len()
        && a.iter().zip(b).all(|(c, m)| {
            let (Some(c), Some(m)) = (doc.get(*c), doc.get(*m)) else { return false };
            if c.kind != m.kind {
                return false;
            }
            match c.kind {
                NodeKind::Instance => true,
                NodeKind::Text => true,
                _ if m.component_property_references.as_ref().is_some_and(|r| r.slot.is_some()) => c.name == m.name,
                _ => c.name == m.name && same_tree(doc, c.id, m.id),
            }
        })
}
