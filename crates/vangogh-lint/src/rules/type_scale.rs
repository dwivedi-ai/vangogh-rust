//! `consistency/type-scale`: font sizes should come from the type scale, and a screen shouldn't
//! use too many of them.

use super::{px, quoted};
use crate::config::{Config, nearest_on_scale, on_scale, scale_neighbors};
use crate::ds::{Prop, scale_values};
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity, SuggestedFix};
use crate::heuristics::text_name;
use crate::index::Ctx;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;
use vangogh_schema::{NodeKind, VariableScope};

pub const ID: &str = "consistency/type-scale";

pub struct TypeScale;

/// Sizes as integer hundredths of a px, so they can be set members.
fn key(v: f64) -> i64 {
    (v * 100.0).round() as i64
}

impl Rule for TypeScale {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Type scale",
            description: "Font sizes should come from the type scale the design declares (the file's font-size \
                          variables, or the project's configured sizes) so text hierarchy stays consistent and \
                          maps to text styles in code. Without a declared scale, sizes are not checked. Each \
                          off-scale size is reported with the nearest scale size as the fix. A project can also \
                          set a limit on distinct sizes per screen (info).",
            severity: Severity::Warning,
            category: Category::Consistency,
        }
    }

    fn options(&self, config: &Config) -> serde_json::Value {
        json!({ "typeScale": config.type_scale })
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        let cfg = &cx.config.type_scale;
        // The scale per mode context: the font-size variables there, else the configured sizes.
        let mut scales: HashMap<u32, Rc<(Vec<f64>, &str)>> = HashMap::new();
        let mut scale_at = |i: usize| -> Rc<(Vec<f64>, &str)> {
            scales
                .entry(cx.node(i).modes)
                .or_insert_with(|| {
                    let tokens: Vec<f64> = if cfg.use_tokens {
                        scale_values(cx, i, VariableScope::FontSize).into_iter().filter(|v| *v > 0.0).collect()
                    } else {
                        vec![]
                    };
                    Rc::new(if tokens.is_empty() {
                        (cfg.sizes.clone(), "the project type scale")
                    } else {
                        (tokens, "the font-size variables")
                    })
                })
                .clone()
        };
        // Distinct sizes per screen (for the too-many-sizes note).
        let mut per_screen: BTreeMap<usize, BTreeSet<i64>> = BTreeMap::new();
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            if !n.visible || n.node.kind != NodeKind::Text {
                continue;
            }
            let Some(td) = n.node.text.as_ref() else { continue };
            // size → spans using it (UTF-16 ranges, whether they inherit the layer size).
            let mut sizes: BTreeMap<i64, Vec<(usize, usize, bool)>> = BTreeMap::new();
            for span in td.nonblank_spans() {
                let own = span.style.and_then(|s| s.font_size);
                let size = own.unwrap_or(td.font_size);
                sizes.entry(key(size)).or_default().push((span.start, span.end, own.is_none()));
            }
            if let Some(s) = n.screen {
                per_screen.entry(s).or_default().extend(sizes.keys().copied());
            }
            // An instance's text follows its main: findings belong there.
            if !n.in_scope || n.in_instance {
                continue;
            }
            let at = scale_at(i);
            let (scale, from) = (&at.0, at.1);
            if scale.is_empty() {
                continue;
            }
            let bound = Prop::FontSize.is_bound(n.node);
            let label = text_name(&td.characters).unwrap_or_else(|| n.node.name.clone());
            let base_override = td.runs.iter().any(|r| r.style.font_size.is_some());
            for (k, spans) in &sizes {
                let size = *k as f64 / 100.0;
                if on_scale(size, 0.0, scale) || (bound && spans.iter().all(|s| s.2)) {
                    continue;
                }
                let Some(target) = nearest_on_scale(size, 0.0, scale) else { continue };
                let choices = match scale_neighbors(size, 0.0, scale) {
                    (Some(b), Some(a)) => format!("{} or {}", px(b), px(a)),
                    (b, a) => px(b.or(a).unwrap_or(target)),
                };
                let whole = spans.len() == 1 && spans[0].0 == 0 && spans[0].1 == td.len16();
                let message = format!(
                    "{}{} uses {} px, outside {from} (nearest: {choices}).",
                    if whole { "" } else { "Part of " },
                    quoted(&label),
                    px(size)
                );
                // Layer-wide when every character has this size, or the size is the layer's own
                // and no range overrides sizes; else the single range that has it.
                let fix = if whole || (spans.iter().all(|s| s.2) && !base_override) {
                    Some(SuggestedFix::new(
                        format!("Use {} px", px(target)),
                        "text.setStyle",
                        json!({ "ids": [n.id()], "fontSize": target }),
                    ))
                } else if let [(start, end, _)] = spans.as_slice() {
                    Some(SuggestedFix::new(
                        format!("Use {} px for this range", px(target)),
                        "text.setRangeStyle",
                        json!({ "id": n.id(), "start": start, "end": end, "fontSize": target }),
                    ))
                } else {
                    None
                };
                let ranges: Vec<_> = spans.iter().map(|s| json!({ "start": s.0, "end": s.1 })).collect();
                let data = json!({ "fontSize": size, "suggested": target, "scale": scale, "ranges": ranges });
                out.push(Issue::new(n.id(), message, data).with_fix(fix));
            }
        }
        for (s, sizes) in per_screen {
            let n = cx.node(s);
            let Some(max) = cfg.max_sizes_per_screen else { break };
            if !n.in_scope || sizes.len() <= max {
                continue;
            }
            let list: Vec<f64> = sizes.iter().map(|k| *k as f64 / 100.0).collect();
            let shown: Vec<String> = list.iter().map(|v| px(*v)).collect();
            let message = format!(
                "{} uses {} font sizes ({} px), above the lint threshold of {}. Check whether similar roles match.",
                quoted(&n.node.name),
                list.len(),
                shown.join(", "),
                max
            );
            let data = json!({ "sizes": list, "max": max });
            out.push(Issue::new(n.id(), message, data).with_severity(Severity::Info));
        }
    }
}
