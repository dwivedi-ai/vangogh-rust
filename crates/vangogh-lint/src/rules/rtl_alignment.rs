//! `structure/rtl-alignment`: text aligned to the left where reading starts at the right.

use super::quoted;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity, SuggestedFix};
use crate::index::Ctx;
use serde_json::json;
use vangogh_schema::{LayoutDirection, NodeKind, TextAlign, TextResize};

pub const ID: &str = "structure/rtl-alignment";

pub struct RtlAlignment;

impl Rule for RtlAlignment {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Left-aligned right-to-left text",
            description: "Auto layout mirrors in a right-to-left layout, but a text's alignment is physical: left \
                          stays left. Text in a right-to-left layer (its own or an ancestor's layout direction) \
                          that is aligned left starts on the wrong side, and so does text mostly in a \
                          right-to-left script (Arabic, Hebrew…) in a left-to-right layout (an info note: mixed \
                          pages can mean it). Only text whose box is wider than its lines can show it (fixed or \
                          auto-height text, or several lines). The fix aligns it right.",
            severity: Severity::Warning,
            category: Category::Layout,
        }
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            let node = n.node;
            if !n.in_scope || !n.visible || n.in_instance || node.kind != NodeKind::Text {
                continue;
            }
            let Some(t) = node.text.as_ref() else { continue };
            let lines = t.characters.trim().lines().count();
            if t.align != TextAlign::Left || (t.resize == TextResize::AutoWidth && lines < 2) {
                continue;
            }
            let script_rtl = mostly_rtl(&t.characters);
            let (message, severity) = match n.direction {
                LayoutDirection::Rtl => (
                    format!(
                        "{} is aligned left in a right-to-left layout, where lines start at the right. Align it \
                         right.",
                        quoted(&node.name)
                    ),
                    None,
                ),
                LayoutDirection::Ltr if script_rtl => (
                    format!(
                        "{} is right-to-left text aligned left, so its lines start on the wrong side. Align it \
                         right (or set its frame's layout direction to right-to-left).",
                        quoted(&node.name)
                    ),
                    Some(Severity::Info),
                ),
                LayoutDirection::Ltr => continue,
            };
            let fix = SuggestedFix::new("Align right", "text.setStyle", json!({ "ids": [node.id], "align": "right" }));
            let data = json!({ "direction": n.direction, "rtlScript": script_rtl });
            let mut issue = Issue::new(node.id, message, data).with_fix(Some(fix));
            if let Some(s) = severity {
                issue = issue.with_severity(s);
            }
            out.push(issue);
        }
    }
}

/// More strong right-to-left letters (Hebrew, Arabic, Syriac, Thaana, N'Ko and their
/// presentation forms) than other letters.
pub(crate) fn mostly_rtl(s: &str) -> bool {
    let (mut rtl, mut ltr) = (0usize, 0usize);
    for c in s.chars() {
        let u = c as u32;
        if matches!(u, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF) {
            rtl += c.is_alphabetic() as usize;
        } else if c.is_alphabetic() {
            ltr += 1;
        }
    }
    rtl > ltr
}

#[cfg(test)]
mod tests {
    use super::mostly_rtl;

    #[test]
    fn script_direction() {
        assert!(mostly_rtl("مرحبا بالعالم"));
        assert!(mostly_rtl("שלום עולם, vanGogh"));
        assert!(!mostly_rtl("Hello عالم"));
        assert!(!mostly_rtl("1234 —"));
    }
}
