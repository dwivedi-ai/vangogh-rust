//! `accessibility/missing-semantics`: interactive-looking layers need a role, and roles that are
//! announced need a name. Runs only when the file has semantics data.

use super::quoted;
use crate::ds::RoleExt;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity, SuggestedFix};
use crate::heuristics::{interactive, is_default_name, text_name};
use crate::index::Ctx;
use serde_json::json;
use vangogh_schema::{NodeId, NodeKind, Role, Semantics};

pub const ID: &str = "accessibility/missing-semantics";

pub struct MissingSemantics;

impl Rule for MissingSemantics {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Missing semantics",
            description: "Screen readers and generated code need to know what interactive layers are. A layer that \
                          looks like a button, link, tab, toggle or field should have that role, and a layer with \
                          a role that is announced (controls, images, dialogs) needs an accessible name: its label \
                          (alt text for images), or visible text inside it. Runs only once the file has semantics \
                          data, so it doesn't flag every button of a file nobody has annotated yet.",
            severity: Severity::Warning,
            category: Category::Accessibility,
        }
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        if !cx.has_semantics() {
            return;
        }
        let mut skip_until = 0;
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            if i < skip_until || !n.visible || n.in_instance || !n.node.kind.is_scene() {
                continue;
            }
            let sem = cx.semantics(i).cloned().unwrap_or_default();
            match sem.role {
                None => {
                    let Some(why) = interactive(cx, i, false) else { continue };
                    skip_until = n.end;
                    // Its main has no role either (instances take it from there): fix it there.
                    if !n.in_scope || cx.local_main(i).is_some() {
                        continue;
                    }
                    let role = why.role();
                    // Its name for screen readers: its visible text (read live, so never copied
                    // into a label that would go stale when the text changes), else its label,
                    // else a real layer name (which the fix writes as its label).
                    let text = visible_text(cx, i);
                    let label = sem.label.clone().or_else(|| {
                        (text.is_none() && !is_default_name(&n.node.name)).then(|| n.node.name.trim().to_string())
                    });
                    let message = format!(
                        "{} looks like a {} but has no role, so screen readers won't announce it as one. Set its \
                         role to {}{}.",
                        quoted(&n.node.name),
                        role_phrase(role),
                        role.as_str(),
                        if label.is_none() && text.is_none() { " and give it a label" } else { "" }
                    );
                    let data =
                        json!({ "problem": "noRole", "suggestedRole": role.as_str(), "detectedBy": why.reason() });
                    let fix = set_semantics(
                        n.id(),
                        format!("Set role: {}", role.as_str()),
                        Semantics { role: Some(role), label, ..sem },
                    );
                    out.push(Issue::new(n.id(), message, data).with_fix(Some(fix)));
                }
                Some(role) => {
                    if role.is_interactive() {
                        skip_until = n.end;
                    }
                    let named = |t: &Option<String>| t.as_deref().is_some_and(|l| !l.trim().is_empty());
                    let has_name = named(&sem.label) || (role == Role::Image && named(&sem.alt));
                    if !n.in_scope || !role.needs_name() || has_name || visible_text(cx, i).is_some() {
                        continue;
                    }
                    let suggestion = (!is_default_name(&n.node.name)).then(|| n.node.name.trim().to_string());
                    let image = role == Role::Image;
                    let what = if image { "alt text" } else { "an accessible name" };
                    let message = format!(
                        "{} has the role {} but no {what} (no {} and no text inside), so screen readers can't say \
                         what it is. Give it {}{}.",
                        quoted(&n.node.name),
                        role.as_str(),
                        if image { "alt" } else { "label" },
                        if image { "alt text" } else { "a label" },
                        suggestion.as_deref().map(|s| format!(" such as {}", quoted(s))).unwrap_or_default()
                    );
                    let data = json!({ "problem": "noName", "role": role.as_str(), "suggestedLabel": suggestion });
                    let fix = suggestion.map(|s| {
                        let label = format!("{} {}", if image { "Alt text" } else { "Label it" }, quoted(&s));
                        let with = if image {
                            Semantics { alt: Some(s), ..sem.clone() }
                        } else {
                            Semantics { label: Some(s), ..sem.clone() }
                        };
                        set_semantics(n.id(), label, with)
                    });
                    out.push(Issue::new(n.id(), message, data).with_fix(fix));
                }
            }
        }
    }
}

/// Write a layer's whole semantics (what it had, plus the change).
pub(crate) fn set_semantics(id: NodeId, label: String, semantics: Semantics) -> SuggestedFix {
    SuggestedFix::new(label, "node.setProperties", json!({ "ids": [id], "properties": { "semantics": semantics } }))
}

fn role_phrase(role: Role) -> &'static str {
    use Role::*;
    match role {
        Link => "link",
        TextField => "text field",
        Checkbox => "checkbox",
        Radio => "radio button",
        Switch => "toggle",
        Tab => "tab",
        MenuItem => "menu item",
        Slider => "slider",
        _ => "button",
    }
}

/// The first visible, non-empty text inside entry `i` (its accessible name from content).
fn visible_text(cx: &Ctx, i: usize) -> Option<String> {
    let n = cx.node(i);
    (i..n.end).find_map(|d| {
        let dn = cx.node(d);
        (dn.visible && dn.node.kind == NodeKind::Text)
            .then(|| dn.node.text.as_ref().and_then(|t| text_name(&t.characters)))
            .flatten()
    })
}
