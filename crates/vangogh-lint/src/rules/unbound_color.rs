//! `consistency/unbound-color`: raw colors that are (nearly) a color variable should be bound to it.

use super::{quoted, round2};
use crate::color::{Rgb, delta_e_lab, to_oklab};
use crate::config::Config;
use crate::ds::{Candidate, Prop, Value, best};
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity, SuggestedFix};
use crate::index::Ctx;
use serde_json::json;
use std::collections::HashMap;
use vangogh_schema::{Color, Node, NodeId, Paint, VariableType};

pub const ID: &str = "consistency/unbound-color";

pub struct UnboundColor;

/// Exact-match distance: below what 8-bit hex can show.
const SAME: f64 = 0.05;
/// Exact-match alpha difference (one 8-bit step).
const SAME_ALPHA: f32 = 1.0 / 255.0;

impl Rule for UnboundColor {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Unbound color",
            description: "A fill, stroke or text color typed in by hand that is (or nearly is) the value of a color \
                          variable offered for it — in the layer's modes, within the variable's scopes — should be \
                          bound to that variable, so it follows theme and mode changes and maps to the right token \
                          in code. An exact match is fixed by binding it; when several variables have that value \
                          the finding lists them, since only the owner knows which one is meant. Near misses \
                          (within the configured ΔE) are usually typos; their fix snaps the color to the variable's \
                          value. Runs only when the file has color variables.",
            severity: Severity::Warning,
            category: Category::Consistency,
        }
    }

    fn options(&self, config: &Config) -> serde_json::Value {
        json!({ "colors": config.colors })
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink) {
        if !cx.variables().iter().any(|v| v.data.resolved_type == VariableType::Color) {
            return;
        }
        let near = cx.config.colors.near_delta_e.max(SAME);
        // Files reuse a handful of colors: match each distinct color once per candidate list.
        let mut memo: HashMap<(*const Candidate, [u8; 4]), Match> = HashMap::new();
        for i in 0..cx.nodes().len() {
            let n = cx.node(i);
            // An instance's layers are its main's: bind them there.
            if !n.in_scope || !n.visible || n.in_instance || !n.node.kind.is_scene() {
                continue;
            }
            let node = n.node;
            let mut props: Vec<(Prop, &Paint)> = vec![];
            props.extend(node.fills.iter().enumerate().map(|(k, p)| (Prop::Fill(k), p)));
            if node.stroke_weight > 0.0 {
                props.extend(node.strokes.iter().enumerate().map(|(k, p)| (Prop::Stroke(k), p)));
            }
            if let Some(t) = &node.text {
                for (r, run) in t.runs.iter().enumerate() {
                    for (k, p) in run.style.fills.iter().flatten().enumerate() {
                        props.push((Prop::RunFill { run: r, paint: k }, p));
                    }
                }
            }
            for (prop, paint) in props {
                let Paint::Solid { color, .. } = paint else { continue };
                if !paint.is_drawn() || prop.is_bound(node) {
                    continue;
                }
                // Ranges can't be bound; the variables a text color may use are the layer's.
                let path = match prop {
                    Prop::RunFill { .. } => Prop::Fill(0).path(),
                    _ => prop.path(),
                };
                let offered = cx.offered(i, &path);
                if offered.is_empty() {
                    continue;
                }
                let found = memo
                    .entry((offered.as_ptr(), rgba8(color)))
                    .or_insert_with(|| matching(&offered, *color, near))
                    .clone();
                let issue = match found {
                    Match::None => continue,
                    Match::Exact(vars) => exact(cx, node, prop, *color, &vars),
                    Match::Near { var, color: token, delta_e } => {
                        near_miss(cx, node, prop, *color, var, token, delta_e)
                    }
                };
                out.push(issue);
            }
        }
    }
}

#[derive(Debug, Clone)]
enum Match {
    None,
    /// The variables (indexes) whose value it is, most specific scopes only.
    Exact(Vec<usize>),
    /// The nearest variable within the near ΔE.
    Near {
        var: usize,
        color: Color,
        delta_e: f64,
    },
}

fn rgba8(c: &Color) -> [u8; 4] {
    let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    [q(c.r), q(c.g), q(c.b), q(c.a)]
}

fn matching(offered: &[Candidate], color: Color, near: f64) -> Match {
    let lab = to_oklab(Rgb::of(color));
    let distance = |c: &Candidate, alpha: f32| match c.value {
        Value::Color(t) if (t.a - color.a).abs() <= alpha => Some((delta_e_lab(lab, to_oklab(Rgb::of(t))), t)),
        _ => None,
    };
    let exact = best(offered, |c| distance(c, SAME_ALPHA).is_some_and(|(d, _)| d <= SAME));
    if !exact.is_empty() {
        return Match::Exact(exact.iter().map(|c| c.var).collect());
    }
    offered
        .iter()
        .filter_map(|c| distance(c, 0.02).filter(|(d, _)| *d <= near).map(|(d, t)| (c, d, t)))
        .min_by(|a, b| a.1.total_cmp(&b.1).then(b.0.rank.cmp(&a.0.rank)).then(a.0.var.cmp(&b.0.var)))
        .map_or(Match::None, |(c, d, t)| Match::Near { var: c.var, color: t, delta_e: d })
}

fn what(prop: Prop) -> &'static str {
    match prop {
        Prop::Fill(_) => "Fill",
        Prop::Stroke(_) => "Stroke",
        Prop::RunFill { .. } => "Text color",
        _ => "Color",
    }
}

fn exact(cx: &Ctx, node: &Node, prop: Prop, color: Color, vars: &[usize]) -> Issue {
    let hex = color.to_hex();
    let names: Vec<&str> = vars.iter().map(|v| cx.variables()[*v].name).collect();
    let ids: Vec<NodeId> = vars.iter().map(|v| cx.variables()[*v].id).collect();
    let data = json!({
        "property": prop.path(),
        "color": hex,
        "variables": names,
        "variableIds": ids,
        "exact": true,
    });
    let subject = format!("{} {hex} of {}", what(prop), quoted(&node.name));
    let (message, fix) = match (prop, names.as_slice()) {
        (Prop::RunFill { .. }, _) => (
            format!(
                "{subject} is the value of {} but text ranges can't be bound, so it won't follow theme changes. \
                 Color the whole layer with the variable instead.",
                list(&names)
            ),
            None,
        ),
        (_, [name]) => (
            format!(
                "{subject} is the value of {name} but isn't bound to it, so it won't follow theme changes. Bind it."
            ),
            Some(SuggestedFix::new(
                format!("Bind to {name}"),
                "variable.bind",
                json!({ "ids": [node.id], "path": prop.path(), "variable": ids[0] }),
            )),
        ),
        _ => (
            format!(
                "{subject} is the value of {} but isn't bound to any of them, so it won't follow theme changes. Bind \
                 it to the one it means.",
                list(&names)
            ),
            None,
        ),
    };
    Issue::new(node.id, message, data).with_fix(fix)
}

/// `a`, `a or b`, `a, b or c`.
pub(crate) fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

fn near_miss(cx: &Ctx, node: &Node, prop: Prop, color: Color, var: usize, token: Color, d: f64) -> Issue {
    let v = cx.variables()[var];
    let name = v.name;
    let message = format!(
        "{} {} of {} is almost {name} ({}, ΔE {:.1}): likely meant to be it. Use the variable.",
        what(prop),
        color.to_hex(),
        quoted(&node.name),
        token.to_hex(),
        d
    );
    let data = json!({
        "property": prop.path(),
        "color": color.to_hex(),
        "variables": [name],
        "variableIds": [v.id],
        "variableColor": token.to_hex(),
        "deltaE": round2(d),
        "exact": false,
    });
    Issue::new(node.id, message, data).with_fix(snap_fix(node, prop, token, name))
}

/// Replace just that paint's color with the variable's value (opacity and visibility kept); the
/// next run offers the binding.
fn snap_fix(node: &Node, prop: Prop, token: Color, name: &str) -> Option<SuggestedFix> {
    let recolor = |list: &[Paint], k: usize| -> Vec<Paint> {
        let mut out = list.to_vec();
        if let Some(Paint::Solid { color, .. }) = out.get_mut(k) {
            *color = token;
        }
        out
    };
    let label = format!("Snap to {name} ({})", token.to_hex());
    let (command, args) = match prop {
        Prop::Fill(k) => {
            ("node.setPaints", json!({ "ids": [node.id], "list": "fills", "paints": recolor(&node.fills, k) }))
        }
        Prop::Stroke(k) => {
            ("node.setPaints", json!({ "ids": [node.id], "list": "strokes", "paints": recolor(&node.strokes, k) }))
        }
        Prop::RunFill { run, paint } => {
            let r = node.text.as_ref()?.runs.get(run)?;
            let fills = recolor(r.style.fills.as_deref()?, paint);
            ("text.setRangeStyle", json!({ "id": node.id, "start": r.start, "end": r.end, "fills": fills }))
        }
        _ => return None,
    };
    Some(SuggestedFix::new(label, command, args))
}
