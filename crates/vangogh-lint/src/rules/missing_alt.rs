//! `accessibility/missing-alt`: images need alt text (or to be marked decorative). Runs only when
//! the file has semantics data.

use super::missing_semantics::set_semantics;
use super::quoted;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity};
use crate::heuristics::{has_image_fill, interactive, is_default_name};
use crate::index::Ctx;
use serde_json::json;
use vangogh_schema::{NodeKind, Role, Semantics};

pub const ID: &str = "accessibility/missing-alt";

pub struct MissingAlt;

impl Rule for MissingAlt {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Missing alt text",
            description: "An image (a shape or an empty frame filled with a picture) without semantics is skipped by \
                          screen readers and gets no alt in code. Describe what it shows in its alt text, or mark \
                          it decorative (role presentation) when it adds nothing. The fix uses the layer's name as \
                          the alt text when it is a real name. Images that look like buttons are left to the \
                          missing-semantics rule. Runs only once the file has semantics data.",
            severity: Severity::Warning,
            category: Category::Accessibility,
        }
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        if !cx.has_semantics() {
            return;
        }
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            let node = n.node;
            let sem = cx.semantics(i).cloned().unwrap_or_default();
            let named = |t: &Option<String>| t.as_deref().is_some_and(|t| !t.trim().is_empty());
            // A role (image, presentation…) is the missing-semantics rule's business.
            if !n.in_scope
                || !n.visible
                || n.in_instance
                || !has_image_fill(node)
                || sem.role.is_some()
                || named(&sem.alt)
                || named(&sem.label)
            {
                continue;
            }
            let picture = match node.kind {
                NodeKind::Rectangle | NodeKind::Ellipse => true,
                // A frame with content on its picture uses it as a background.
                k if k.is_frame_like() => cx.children(i).all(|c| !cx.node(c).visible),
                _ => false,
            };
            // Instances show their main's image (and alt): annotate the main.
            if !picture || cx.local_main(i).is_some() || interactive(cx, i, false).is_some() {
                continue;
            }
            let suggestion = (!is_default_name(&node.name)).then(|| node.name.trim().to_string());
            let message = format!(
                "Image {} has no alt text, so screen readers skip what it shows. Describe it{}, or mark it \
                 decorative (role presentation).",
                quoted(&node.name),
                suggestion.as_deref().map(|s| format!(" (e.g. {})", quoted(s))).unwrap_or_default()
            );
            let fix = suggestion.as_ref().map(|s| {
                set_semantics(
                    node.id,
                    format!("Alt text {}", quoted(s)),
                    Semantics { role: Some(Role::Image), alt: Some(s.clone()), ..sem.clone() },
                )
            });
            let data = json!({ "suggestedAlt": suggestion });
            out.push(Issue::new(node.id, message, data).with_fix(fix));
        }
    }
}
