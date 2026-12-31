//! A missing requested family is meaningful even when the fallback looks good.

use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity};
use crate::index::Ctx;
use serde_json::json;
use std::collections::{BTreeMap, HashMap};

pub const ID: &str = "typography/missing-font";

pub struct MissingFont;

impl Rule for MissingFont {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Missing font",
            description: "The requested font family is unavailable. The renderer uses a fallback and keeps the requested name. Install the family or choose a replacement to check the final text layout.",
            severity: Severity::Warning,
            category: Category::Consistency,
        }
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        let mut matches = HashMap::new();
        for n in cx.nodes().iter().filter(|n| n.in_scope && n.visible && n.opacity > 0.0) {
            let Some(t) = n.node.text.as_ref().filter(|t| !t.characters.is_empty()) else { continue };
            let mut missing = BTreeMap::new();
            let mut measured = true;
            for span in t.spans() {
                let style = span.style;
                let family = style.and_then(|s| s.font_family.as_deref()).unwrap_or(&t.font_family);
                let weight = style.and_then(|s| s.font_weight).unwrap_or(t.font_weight);
                let italic = style.and_then(|s| s.italic).unwrap_or(t.italic);
                let resolved = matches
                    .entry((family, weight, italic))
                    .or_insert_with(|| cx.provider.resolved_family(family, weight, italic));
                match resolved.as_deref() {
                    Some(actual) if !family.eq_ignore_ascii_case(actual) => {
                        missing.insert(family, actual.to_owned());
                    }
                    Some(_) => {}
                    None => measured = false,
                }
            }
            if missing.is_empty() && measured {
                out.passed(n.id());
            }
            if missing.is_empty() {
                continue;
            }
            let drawn = cx.rendered_text(n.id()).map(|r| r.families).unwrap_or_default();
            let rendered = drawn.iter().map(|name| super::quoted(name)).collect::<Vec<_>>().join(", ");
            for (family, actual) in missing {
                let note = if drawn.is_empty() {
                    format!("The default fallback is {}.", super::quoted(&actual))
                } else {
                    format!("This layer renders with {rendered}.")
                };
                out.push(Issue::new(
                    n.id(),
                    format!(
                        "{} is unavailable. {note} Install the requested family or choose a replacement.",
                        super::quoted(family)
                    ),
                    json!({"missingFamily":family,"resolvedFamily":actual,"drawnFamilies":drawn}),
                ));
            }
        }
    }
}
