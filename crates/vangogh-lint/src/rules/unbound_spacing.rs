//! `consistency/unbound-spacing`: gaps, padding and corner radii typed in by hand that are the
//! value of a variable offered for them should be bound to it.

use super::unbound_color::list;
use super::{px, quoted};
use crate::ds::{Prop, Value, best};
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity, SuggestedFix};
use crate::index::Ctx;
use serde_json::json;
use vangogh_schema::{NodeId, NodeKind, VariableType};

pub const ID: &str = "consistency/unbound-spacing";

pub struct UnboundSpacing;

/// Equal within what a designer types (and what px rounding shows).
const SAME: f64 = 0.005;

impl Rule for UnboundSpacing {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Unbound spacing",
            description: "An auto-layout gap or padding, or a corner radius, typed in by hand that equals a number \
                          variable offered for it (in the layer's modes, within the variable's scopes) should be \
                          bound to it, so it follows the system when the brand or density changes and maps to the \
                          token in code. The fix binds it; when several variables have the value, the finding lists \
                          them, since only the owner knows which one is meant. Zero is never reported. Runs only \
                          when the file has number variables.",
            severity: Severity::Warning,
            category: Category::Consistency,
        }
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        if !cx.variables().iter().any(|v| v.data.resolved_type == VariableType::Float) {
            return;
        }
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            // An instance's layers are its main's: bind them there. A component set's own layout
            // and outline arrange its variants for the designer (editor chrome, like Figma's set
            // outline): they are never part of a design.
            if !n.in_scope
                || !n.visible
                || n.in_instance
                || !n.node.kind.is_scene()
                || n.node.kind == NodeKind::ComponentSet
            {
                continue;
            }
            let node = n.node;
            for (prop, label) in Prop::SPACING {
                let Some(v) = prop.spacing_value(node) else { continue };
                if !v.is_finite() || v.abs() < SAME || prop.is_bound(node) {
                    continue;
                }
                let offered = cx.offered(i, &prop.path());
                let found = best(&offered, |c| matches!(c.value, Value::Number(x) if (x - v).abs() < SAME));
                if found.is_empty() {
                    continue;
                }
                let names: Vec<&str> = found.iter().map(|c| cx.variables()[c.var].name).collect();
                let ids: Vec<NodeId> = found.iter().map(|c| cx.variables()[c.var].id).collect();
                let subject = format!("The {label} of {} ({} px)", quoted(&node.name), px(v));
                let (message, fix) = match names.as_slice() {
                    [name] => {
                        let path = prop.path();
                        let mut args = json!({ "ids": [node.id], "path": path, "variable": ids[0] });
                        // spacing_value only offers active gaps, so a distributed
                        // gap here is the minimum in a wrapping stack.
                        let minimum = vangogh_doc::layout::gap_distribution(node, &path).is_some();
                        if minimum {
                            let Value::Number(token) = found[0].value else { unreachable!() };
                            args["expectedMinimum"] = json!({
                                "mode":node.auto_layout.as_ref().unwrap().mode, "gap":v, "token":token
                            });
                        }
                        (
                            format!("{subject} is the value of {name} but isn't bound to it. Bind it."),
                            (!minimum || !vangogh_doc::layout::spacing_locked(cx.doc, node.id))
                                .then(|| SuggestedFix::new(format!("Bind {label} to {name}"), "variable.bind", args)),
                        )
                    }
                    _ => (
                        format!(
                            "{subject} is the value of {} but isn't bound to any of them. Bind it to the one it \
                             means.",
                            list(&names)
                        ),
                        None,
                    ),
                };
                let data = json!({ "property": prop.path(), "value": v, "variables": names, "variableIds": ids });
                out.push(Issue::new(node.id, message, data).with_fix(fix));
            }
        }
    }
}
