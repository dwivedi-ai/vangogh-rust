//! `hierarchy/primary-count`: more than one visually dominant (filled) button in one group.

use super::{quoted, round2};
use crate::backdrop::{Ground, ground, stack};
use crate::color::{Rgb, contrast};
use crate::config::Config;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity};
use crate::heuristics::{interactive, name_words, text_name};
use crate::index::Ctx;
use serde_json::json;
use std::collections::BTreeMap;
use vangogh_schema::NodeKind;
use vangogh_schema::Role;

pub const ID: &str = "hierarchy/primary-count";

pub struct PrimaryCount;

/// Words of a label that dismiss or step back: "Cancel", "No thanks", "Not now", "Go back".
const DISMISS_WORDS: &[&str] = &[
    "cancel", "no", "not", "later", "skip", "dismiss", "decline", "reject", "deny", "dont", "close", "back", "discard",
    "never",
];

/// A filled button that stands out from what is behind it.
struct Primary {
    entry: usize,
    label: String,
    fill: Rgb,
    background: Rgb,
    ratio: f64,
}

impl Rule for PrimaryCount {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Competing actions",
            description: "Several prominent actions can make the next step unclear. A hint when one group \
                          (the buttons' parent, through single-child wrappers) holds two or more primary buttons \
                          with different labels. A primary button is one detected as a button (role, name, \
                          component, or a filled box around one short label) whose solid fill has at least 3:1 \
                          contrast with the solid background behind it (`primaryActions.minFillContrast`). Not \
                          flagged: repeated actions (cards that each say “Add to cart”), and a pair whose second \
                          choice dismisses (“Cancel”, “Not now”), since the yes and the no of one decision may \
                          rightly weigh the same.",
            severity: Severity::Info,
            category: Category::Layout,
        }
    }

    fn options(&self, config: &Config) -> serde_json::Value {
        json!({ "primaryActions": config.primary_actions })
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        for s in cx.screens().collect::<Vec<_>>() {
            // A screen with nothing in scope can't hold a reportable group.
            if !(s..cx.node(s).end).any(|i| cx.node(i).in_scope) {
                continue;
            }
            // Primaries by their group (entry index), in paint order.
            let mut groups: BTreeMap<usize, Vec<Primary>> = BTreeMap::new();
            let mut skip_until = 0;
            for i in s + 1..cx.node(s).end {
                let n = cx.node(i);
                if i < skip_until || !n.visible || n.in_instance {
                    continue;
                }
                let Some(why) = interactive(cx, i, true) else { continue };
                // The outermost interactive element is the button; its parts aren't separate ones.
                skip_until = n.end;
                if why.role() != Role::Button {
                    continue;
                }
                if let Some(p) = primary(cx, i) {
                    groups.entry(group_of(cx, i)).or_default().push(p);
                }
            }
            for (g, primaries) in groups {
                report(cx, g, &primaries, out);
            }
        }
    }
}

/// The group a button belongs to: its parent, or above single-child wrappers.
fn group_of(cx: &Ctx, i: usize) -> usize {
    let mut at = i;
    while let Some(p) = cx.node(at).parent {
        if cx.is_screen(p) || cx.children(p).filter(|c| cx.node(*c).visible).count() > 1 {
            return p;
        }
        at = p;
    }
    at
}

/// The button at entry `i` if it is filled and stands out: its own solid fill, or a filled shape
/// under nearly all of it (a background rectangle).
fn primary(cx: &Ctx, i: usize) -> Option<Primary> {
    let n = cx.node(i);
    let area = |e: usize| cx.node(e).bounds.w * cx.node(e).bounds.h;
    let filled = |e: usize| {
        let en = cx.node(e);
        (en.node.kind.is_frame_like() || matches!(en.node.kind, NodeKind::Rectangle | NodeKind::Ellipse))
            && en.visible
            && stack(&en.node.fills).ok().flatten().is_some_and(|(_, a)| a * en.opacity >= 0.9)
    };
    let fill_entry = if filled(i) { i } else { cx.children(i).find(|c| filled(*c) && area(*c) >= 0.9 * area(i))? };
    let f = cx.node(fill_entry);
    let (color, alpha) = stack(&f.node.fills).ok().flatten()?;
    let Ok(Ground::Uniform { seen, .. }) = ground(cx, fill_entry) else { return None };
    let background = seen.bg;
    let fill = seen.show(color, alpha * f.node.opacity as f64);
    let ratio = contrast(fill, background);
    if ratio + 1e-9 < cx.config.primary_actions.min_fill_contrast {
        return None;
    }
    // The label: the first visible text inside, else the layer name.
    let text = (i + 1..n.end).find(|t| {
        let tn = cx.node(*t);
        tn.visible
            && tn.node.kind == NodeKind::Text
            && tn.node.text.as_ref().is_some_and(|d| text_name(&d.characters).is_some())
    });
    let label = text
        .and_then(|t| cx.node(t).node.text.as_ref().and_then(|d| text_name(&d.characters)))
        .unwrap_or_else(|| n.node.name.clone());
    Some(Primary { entry: i, label, fill, background, ratio })
}

fn dismisses(label: &str) -> bool {
    name_words(&label.replace('\'', "")).iter().any(|w| DISMISS_WORDS.contains(&w.as_str()))
}

fn report(cx: &Ctx, group: usize, primaries: &[Primary], out: &mut Sink) {
    if primaries.len() < 2 {
        return;
    }
    let mut labels: Vec<String> = vec![];
    for p in primaries {
        let l = p.label.trim().to_lowercase();
        if !labels.contains(&l) {
            labels.push(l);
        }
    }
    // The same action repeated (one per card or row) isn't a competing choice.
    if labels.len() < 2 {
        return;
    }
    // A yes and a no of one decision may weigh the same (design-sense act-equal).
    if primaries.len() == 2 && primaries.iter().any(|p| dismisses(&p.label)) {
        return;
    }
    let g = cx.node(group);
    let names: Vec<String> = primaries.iter().map(|p| quoted(&p.label)).collect();
    let listed = match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => names.join(""),
    };
    let message = format!(
        "{} has {} prominent buttons, {listed}, at least {:.1}:1 against the background. \
         If one is the next step, distinguish it. Equal choices can share emphasis.",
        quoted(&g.node.name),
        primaries.len(),
        primaries.iter().map(|p| p.ratio).fold(f64::INFINITY, f64::min),
    );
    let buttons: Vec<serde_json::Value> = primaries
        .iter()
        .map(|p| {
            json!({
                "id": cx.node(p.entry).id().to_string(),
                "label": p.label,
                "fill": p.fill.to_hex(),
                "background": p.background.to_hex(),
                "ratio": round2(p.ratio),
            })
        })
        .collect();
    let data = json!({
        "count": primaries.len(),
        "buttons": buttons,
        "minFillContrast": cx.config.primary_actions.min_fill_contrast,
        "skillRule": "act-primary",
    });
    out.push(Issue::new(g.id(), message, data));
}
