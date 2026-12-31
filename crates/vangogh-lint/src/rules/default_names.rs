//! `naming/default-names`: layers still called "Frame 3" or "Rectangle 12".

use super::quoted;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity, SuggestedFix};
use crate::heuristics::{is_default_name, is_default_name_of, suggest_name};
use crate::index::Ctx;
use serde_json::json;
use vangogh_schema::NodeKind;

pub const ID: &str = "naming/default-names";

pub struct DefaultNames;

impl Rule for DefaultNames {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Default layer names",
            description: "Layers named by the tool (\"Frame 3\", \"Rectangle 12\", \"Text\") don't say what they \
                          are, which slows down handoff, code generation and AI edits that find layers by name. \
                          The fix renames the layer after its content when that is clear (a button's label, a \
                          divider, a background). Parts of icons and boolean shapes and layers inside component \
                          instances are skipped.",
            severity: Severity::Info,
            category: Category::Naming,
        }
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            let node = n.node;
            if !n.in_scope || !node.kind.is_scene() || n.in_instance || !is_default_name_of(node.kind, &node.name) {
                continue;
            }
            if let Some(p) = n.parent.map(|p| cx.node(p)) {
                // Parts of a boolean shape or an icon are named by their whole.
                let icon = p.node.kind.is_scene() && p.bounds.w <= 48.0 && p.bounds.h <= 48.0;
                if p.node.kind == NodeKind::BooleanOp || (icon && node.kind != NodeKind::Text && !cx.is_screen(i)) {
                    continue;
                }
            }
            let suggestion = suggest_name(cx, i).filter(|s| !is_default_name(s) && s.trim() != node.name.trim());
            let message = match &suggestion {
                Some(s) => format!(
                    "{} has a default name. Rename it to say what it is, e.g. {}.",
                    quoted(&node.name),
                    quoted(s)
                ),
                None => format!("{} has a default name. Rename it to say what it is.", quoted(&node.name)),
            };
            let fix = suggestion.as_ref().map(|s| {
                SuggestedFix::new(
                    format!("Rename to {}", quoted(s)),
                    "node.rename",
                    json!({ "id": node.id, "name": s }),
                )
            });
            let data = json!({ "name": node.name, "suggested": suggestion });
            out.push(Issue::new(node.id, message, data).with_fix(fix));
        }
    }
}
