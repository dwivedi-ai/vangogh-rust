//! `structure/empty-or-hidden`: layers in screens that draw nothing.

use super::quoted;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity, SuggestedFix};
use crate::heuristics::{has_visible_effects, has_visible_fill, has_visible_stroke, interactive, name_words};
use crate::index::Ctx;
use serde_json::json;
use vangogh_schema::NodeKind;

pub const ID: &str = "structure/empty-or-hidden";

pub struct EmptyOrHidden;

/// Names of layers that are empty on purpose (hit areas, spacers).
const INTENTIONAL: &[&str] = &["spacer", "space", "gap", "hit", "hitbox", "touch", "placeholder", "slot", "mask"];

impl Rule for EmptyOrHidden {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Empty or hidden layers",
            description: "Layers in screens that draw nothing: hidden layers, layers at 0% opacity, empty frames \
                          and groups, shapes with no visible fill or stroke, and empty text. They clutter the \
                          layer tree, confuse handoff and AI edits, and are often leftovers. Delete them unless \
                          they're there on purpose (spacers, hit areas and empty frames named as controls are \
                          skipped; so are layers inside component instances, and hidden layers of a main component \
                          that a boolean property shows or that a variant hides by design).",
            severity: Severity::Info,
            category: Category::Structure,
        }
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        let mut skip_until = 0;
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            let node = n.node;
            if i < skip_until || n.screen.is_none() || cx.is_screen(i) || n.in_instance {
                continue;
            }
            let parent_visible = n.parent.is_some_and(|p| cx.node(p).visible);
            // In a main component, hiding is how a design system works: a boolean property shows
            // the layer in instances, and a set's variants hide what their values don't show.
            let designed_hidden = || {
                n.main.is_some_and(|m| {
                    node.component_property_references.as_ref().is_some_and(|r| r.visible.is_some())
                        || cx.node(m).parent.is_some_and(|p| cx.node(p).node.kind == NodeKind::ComponentSet)
                })
            };
            let problem: Option<(&str, String)> = if !node.visible && parent_visible {
                skip_until = n.end;
                if designed_hidden() {
                    continue;
                }
                Some(("hidden", "is hidden".into()))
            } else if !n.visible {
                None
            } else if node.opacity <= 0.0 {
                skip_until = n.end;
                Some(("transparent", "is at 0% opacity".into()))
            } else {
                let empty = cx.children(i).next().is_none();
                let paints = has_visible_fill(node) || has_visible_stroke(node) || has_visible_effects(node);
                match node.kind {
                    NodeKind::Group | NodeKind::BooleanOp if empty => Some(("empty", "is an empty group".into())),
                    // An empty frame named or marked as a control is a hit area.
                    // A slot is empty in its main on purpose: instances fill it.
                    NodeKind::Frame
                        if empty
                            && !paints
                            && interactive(cx, i, true).is_none()
                            && node.component_property_references.as_ref().is_none_or(|r| r.slot.is_none()) =>
                    {
                        Some(("empty", "is an empty frame".into()))
                    }
                    NodeKind::Text if node.text.as_ref().is_none_or(|t| t.characters.trim().is_empty()) => {
                        Some(("emptyText", "is a text layer with no text".into()))
                    }
                    NodeKind::Rectangle
                    | NodeKind::Ellipse
                    | NodeKind::Polygon
                    | NodeKind::Star
                    | NodeKind::Vector
                    | NodeKind::Line
                        if !paints =>
                    {
                        Some(("noPaint", "has no visible fill or stroke".into()))
                    }
                    _ => None,
                }
            };
            let Some((code, what)) = problem else { continue };
            let on_purpose = || name_words(&node.name).iter().any(|w| INTENTIONAL.contains(&w.as_str()));
            if !n.in_scope || (matches!(code, "empty" | "noPaint") && on_purpose()) {
                continue;
            }
            let message = format!("{} {what}, so it draws nothing. Delete it if it isn't needed.", quoted(&node.name));
            let fix = SuggestedFix::new("Delete layer", "node.delete", json!({ "ids": [node.id] }));
            out.push(Issue::new(node.id, message, json!({ "problem": code })).with_fix(Some(fix)));
        }
    }
}
