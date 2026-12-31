//! `consistency/duplicate-component`: a local component with the name of a library component.

use super::quoted;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity};
use crate::index::Ctx;
use serde_json::json;
use vangogh_schema::NodeKind;

pub const ID: &str = "consistency/duplicate-component";

pub struct DuplicateComponent;

impl Rule for DuplicateComponent {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Duplicates a library component",
            description: "A component made in this file with the same name as a component from an enabled library \
                          is usually a copy of it: its instances won't get the library's updates, and code ends up \
                          with two Buttons. Use the library's component, or rename this one if it is a different \
                          thing.",
            severity: Severity::Warning,
            category: Category::Consistency,
        }
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        let library = &cx.components().library;
        if library.is_empty() {
            return;
        }
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            let node = n.node;
            // A set stands for its variants; a variant is checked through its set.
            let lone = node.kind == NodeKind::Component
                && n.parent.is_none_or(|p| cx.node(p).node.kind != NodeKind::ComponentSet);
            if !n.in_scope || node.library.is_some() || !(lone || node.kind == NodeKind::ComponentSet) {
                continue;
            }
            let Some((lib, file)) = library.get(&node.name) else { continue };
            let message = format!(
                "The local component {} has the name of the library component {} (library {file}): its instances \
                 won't get the library's updates. Use the library's {}, or rename this one if it is different.",
                quoted(&node.name),
                quoted(&node.name),
                node.name
            );
            let data = json!({ "libraryComponent": lib, "library": file });
            out.push(Issue::new(n.id(), message, data));
        }
    }
}
