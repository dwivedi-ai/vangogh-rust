//! Headless evals for AI behavior (docs/16 § Evals, TODO P2.8): a case is a starting design (as
//! markup), a prompt (optionally a skill), and checks on the suggestion the agent stages — that it
//! stayed in scope, changed (or didn't change) the right properties, reached a contrast ratio,
//! kept children inside their parent… Run them with `vangogh eval` against an installed runtime.

use crate::agent::{Agent, RunConfig, Stop};
use crate::messages::Usage;
use crate::provider::Provider;
use crate::skills::Skill;
use crate::tools::Toolset;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, Draft, IdGen};
use vangogh_lint::color::Rgb;
use vangogh_schema::{NodeId, NodeKind, Paint};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvalCase {
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The starting design, as markup applied to an empty file's first page.
    pub fixture: String,
    /// `"reference"`: the file starts with the reference design system ([`crate::reference_ds`];
    /// its components on a second page) and the fixture may bind to it (`fill="{color/…}"`,
    /// `style="text/ui"`).
    #[serde(default)]
    pub design_system: Option<String>,
    /// Commands run after the fixture, `[command, args]`: `"{Name}"` is the id of the layer named
    /// so (the fixture's first, then the system's), `"{@Name}"` the main component or set called
    /// so (`"{@Set[Size=lg]}"` one of its variants), `"{$name}"` the variable or style, `"{last}"` the first layer the previous step
    /// selected.
    #[serde(default)]
    pub setup: Vec<(String, Value)>,
    /// Layer names the run may change (resolved in the fixture); empty = the whole file.
    #[serde(default)]
    pub scope: Vec<String>,
    /// A skill to follow (by name).
    #[serde(default)]
    pub skill: Option<String>,
    pub prompt: String,
    pub checks: Vec<Check>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "check", rename_all = "camelCase", deny_unknown_fields)]
pub enum Check {
    /// Nothing outside the scope changed (always true when there's no scope).
    ScopeRespected,
    /// The model called finish.
    Finished,
    /// A property of a layer (found by name) changed.
    Changed { layer: String, path: String },
    /// A property of a layer did not change.
    Unchanged { layer: String, path: String },
    /// A property ends up equal to a value.
    Equals { layer: String, path: String, value: Value },
    /// WCAG contrast between a text layer's fill and a background layer's fill is at least `ratio`.
    /// Without `background`: against the closest ancestor with a visible fill.
    MinContrast {
        text: String,
        #[serde(default)]
        background: Option<String>,
        ratio: f64,
    },
    /// Number of layers (not pages) after the run.
    LayerCount {
        #[serde(default)]
        min: Option<usize>,
        #[serde(default)]
        max: Option<usize>,
    },
    /// The children of a layer stay inside it.
    ChildrenInside { layer: String },
    /// Every child of a layer has a distinct name from the generic defaults ("Rectangle 3", "Frame").
    NoGenericNames { layer: String },
    /// Every character of `text` inside a text layer has the given style (rich text): weight at
    /// least `minWeight`, fill `color` (hex), `italic`; with `restUnchanged`, the other
    /// characters keep the layer's base weight and color.
    #[serde(rename_all = "camelCase")]
    TextStyled {
        layer: String,
        text: String,
        #[serde(default)]
        min_weight: Option<u16>,
        #[serde(default)]
        color: Option<String>,
        #[serde(default)]
        italic: Option<bool>,
        /// Every character of `text` links here (with `restUnchanged`, nothing else links).
        #[serde(default)]
        link: Option<String>,
        #[serde(default)]
        rest_unchanged: bool,
    },
    /// A number of a layer (`path` as in `equals`) ends up within `min`..=`max`.
    Range {
        layer: String,
        path: String,
        #[serde(default)]
        min: Option<f64>,
        #[serde(default)]
        max: Option<f64>,
    },
    /// A property of `layer` equals the same property of `like` (or, with `differ`, doesn't):
    /// "uses the screen's existing radius", "the hover state's fill isn't the original's".
    Matches {
        layer: String,
        like: String,
        path: String,
        #[serde(default)]
        differ: bool,
    },
    /// The run changed nothing at all (reading skills such as explain).
    NoChanges,
    /// The design lint (default rules) finds at most `max` (default 0) problems of `rules` in
    /// `layer` after the run: problems the AI should find with `run_lint` and fix.
    Lint {
        layer: String,
        rules: Vec<String>,
        #[serde(default)]
        max: usize,
    },
    /// The children of a layer are evenly spaced along the axis they stack on (its auto layout's,
    /// or the one they spread along): equal gaps (±0.5 px), equal to `gap` and on a `grid` (e.g. 4)
    /// when given.
    EvenSpacing {
        layer: String,
        #[serde(default)]
        gap: Option<f64>,
        #[serde(default)]
        grid: Option<f64>,
    },
    /// Every layer inside `layer` that existed before keeps its place and size on the canvas
    /// (within `tolerance` px, default 1): a structural change such as adding auto layout.
    LooksSame {
        layer: String,
        #[serde(default)]
        tolerance: Option<f64>,
    },
    /// Switched to `device` (desktop, tablet, phone), the screen `layer` still holds everything
    /// inside it, and each `stretch` layer follows its width (by at least 80 % of the change).
    Reflows {
        layer: String,
        device: String,
        #[serde(default)]
        stretch: Vec<String>,
    },
    /// How many layers of a kind (vector, text, frame…) there are inside `within` (default: all).
    CountKind {
        kind: String,
        #[serde(default)]
        within: Option<String>,
        #[serde(default)]
        min: Option<usize>,
        #[serde(default)]
        max: Option<usize>,
    },
    /// What `layer` exports shows a grid: its native render (as exports, previews and code see
    /// it; layout grids are editor guides and aren't in it) has at least `min` (default 4)
    /// straight lines each way, each running along at least half of the layer.
    DrawnGrid {
        layer: String,
        #[serde(default)]
        min: Option<usize>,
    },
    /// Share of the visible leaf layers in `layer` that come from components (copies inside
    /// instances; `vangogh_lint::ds_metrics`' component share) is at least `min`.
    LibraryShare { layer: String, min: f64 },
    /// Share of the solid fills and strokes in `layer` bound to a variable or set by a style is
    /// at least `min` (`vangogh_lint::ds_metrics`' bound-colour share).
    BoundColors { layer: String, min: f64 },
    /// No frame in `layer` is a detached copy of a component.
    NoDetached { layer: String },
    /// The run adds at most `max` lint problems (not hints) to what it changed: the D32 lint
    /// delta of the draft.
    LintDelta {
        #[serde(default)]
        max: usize,
    },
    /// How many instances (placed by hand) of `component` (a set's or main's name) inside
    /// `within` (default: all) have every property value in `props` (variant values by
    /// property name, other properties by name: `"true"`, a text, a component's name).
    Instances {
        component: String,
        #[serde(default)]
        within: Option<String>,
        #[serde(default)]
        props: BTreeMap<String, String>,
        #[serde(default)]
        min: Option<usize>,
        #[serde(default)]
        max: Option<usize>,
    },
    /// The component set named `component` has a variant property `property` with (at least)
    /// these `values`, and a variant for each.
    Variants { component: String, property: String, values: Vec<String> },
    /// How many layers inside `within` (default: all) match a CSS-like `selector` (as
    /// `find_layers` takes, e.g. `Frame[autoLayout]`).
    Select {
        selector: String,
        #[serde(default)]
        within: Option<String>,
        #[serde(default)]
        min: Option<usize>,
        #[serde(default)]
        max: Option<usize>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub check: Check,
    pub ok: bool,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvalResult {
    pub name: String,
    pub passed: bool,
    pub checks: Vec<CheckResult>,
    pub summary: Option<String>,
    pub turns: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    /// Tool calls the model made, and how many of them failed (invalid arguments, errors): first-try
    /// tool success = 1 − failed / calls.
    pub tool_calls: usize,
    pub failed_calls: usize,
    /// The failed calls: `tool: error` (first line, shortened), to see what the model gets wrong.
    pub tool_errors: Vec<String>,
    pub error: Option<String>,
    /// Wall-clock time of the case: fixture, the run (every model turn) and the checks — the
    /// "prompt to suggestion" time of the Phase 2 exit check (< 30 s).
    pub duration_ms: u64,
    /// Model requests, the closing request after `finish` included (each costs ≈2 s).
    pub model_requests: usize,
    /// From the start of the run to its first staged change (the first ghost on the canvas).
    pub first_change_ms: Option<u64>,
    /// Tokens the first request read (system prompt + tool schemas + first message): the fixed
    /// prefix every request re-reads.
    pub first_prompt_tokens: u64,
    /// Tokens read over all requests (input + cache reads + cache writes).
    pub prompt_tokens: u64,
    /// Of `prompt_tokens`: read from the prompt cache, and written to it.
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_write_tokens: u64,
    /// Why the run stopped ([`Stop::label`]); None when it never ran.
    #[serde(default)]
    pub stop: Option<String>,
    /// Every model request of the run, in order.
    #[serde(default)]
    pub requests: Vec<crate::agent::RequestStat>,
}

/// `(calls, failed, "tool: error" for each failure)` of a run's steps.
pub fn tool_stats(steps: &[crate::agent::Step]) -> (usize, usize, Vec<String>) {
    let errors: Vec<String> = steps
        .iter()
        .filter(|s| !s.ok)
        .map(|s| {
            let first = s.result.lines().next().unwrap_or_default();
            let short: String = first.chars().take(160).collect();
            format!("{}: {short}{}", s.tool, if first.chars().count() > 160 { "…" } else { "" })
        })
        .collect();
    (steps.len(), errors.len(), errors)
}

/// Build the fixture document: the fixture's markup on the first page (of an empty file, or of
/// the reference design system's), then the setup commands.
pub fn fixture(case: &EvalCase) -> Result<Doc, String> {
    let reg = Registry::standard();
    let mut doc = match case.design_system.as_deref() {
        None => Doc::new_with_page("Page 1"),
        Some("reference") => crate::reference_ds::reference_ds()?,
        Some(other) => return Err(format!("no design system called {other:?} (only \"reference\")")),
    };
    let mut ids = IdGen::for_session(1, &doc);
    let page = doc.pages()[0];
    reg.exec(
        &mut doc,
        &mut ids,
        Actor::System,
        "markup.apply",
        serde_json::json!({ "markup": case.fixture, "parent": page }),
    )
    .map_err(|e| format!("fixture: {}", e.message))?;
    let mut last = String::new();
    for (command, args) in &case.setup {
        let mut text = args.to_string().replace("\"{last}\"", &format!("\"{last}\""));
        while let Some(start) = text.find("\"{") {
            let Some(len) = text[start + 2..].find("}\"") else { break };
            let name = &text[start + 2..start + 2 + len];
            let id = layer_or_main(&doc, name).ok_or_else(|| format!("setup: no layer named {name:?}"))?;
            text.replace_range(start..start + len + 4, &format!("\"{id}\""));
        }
        let args: Value = serde_json::from_str(&text).map_err(|e| format!("setup: {e}"))?;
        let (_, select) = reg
            .exec(&mut doc, &mut ids, Actor::System, command, args)
            .map_err(|e| format!("setup: {command}: {}", e.message))?;
        if let Some(first) = select.and_then(|s| s.first().copied()) {
            last = first.to_string();
        }
    }
    Ok(doc)
}

/// `@Name`: the main component or set called so; `$name`: the variable or style; else
/// [`by_name`].
fn layer_or_main(doc: &Doc, name: &str) -> Option<NodeId> {
    if let Some((set, variant)) =
        name.strip_prefix('@').and_then(|n| n.strip_suffix(']')).and_then(|n| n.split_once('['))
    {
        let set = layer_or_main(doc, &format!("@{set}"))?;
        return doc.children(set).iter().copied().find(|v| doc.get(*v).is_some_and(|n| n.name == variant));
    }
    if let Some(main) = name.strip_prefix('@') {
        return crate::ds::mains(doc, None)
            .into_iter()
            .find(|id| doc.get(*id).is_some_and(|n| n.name == main && crate::ds::owner(doc, *id) == *id));
    }
    if let Some(def) = name.strip_prefix('$') {
        let defs = doc.definitions()?;
        return doc.subtree(defs).into_iter().find(|id| {
            doc.get(*id).is_some_and(|n| n.name == def && matches!(n.kind, NodeKind::Variable | NodeKind::Style))
        });
    }
    by_name(doc, name)
}

fn by_name(doc: &Doc, name: &str) -> Option<NodeId> {
    let mut ids: Vec<NodeId> = doc.document().nodes.keys().copied().collect();
    ids.sort();
    ids.into_iter().find(|id| doc.get(*id).is_some_and(|n| n.name == name && n.kind.is_scene()))
}

fn read(doc: &Doc, id: NodeId, path: &str) -> Value {
    let mut v = serde_json::to_value(doc.get(id)).unwrap_or(Value::Null);
    for part in path.split('.') {
        // `paragraphs.0.list`: numbers index arrays.
        let next = match part.parse::<usize>() {
            Ok(i) if v.is_array() => v.get(i),
            _ => v.get(part),
        };
        v = next.cloned().unwrap_or(Value::Null);
    }
    v
}

/// WCAG contrast of text painted `text` over a background painted `bg` (itself over white),
/// alpha included: vangogh-lint's color math, not a copy of it.
pub fn contrast(text: &Paint, bg: &Paint) -> f64 {
    let rgba = |p: &Paint| {
        let c = p.representative_color();
        (Rgb::of(c), (c.a * p.opacity()) as f64)
    };
    let (b, ba) = rgba(bg);
    let back = b.over(ba, Rgb::WHITE);
    let (t, ta) = rgba(text);
    vangogh_lint::color::contrast(t.over(ta, back), back)
}

fn generic(name: &str) -> bool {
    let base = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == ' ');
    matches!(base, "Rectangle" | "Ellipse" | "Frame" | "Group" | "Line" | "Arrow" | "Text" | "Layer")
}

/// Evaluate checks on a finished draft. `finished`: `Ok` when the run finished with its work
/// answered or checked; otherwise how it ended instead.
pub fn evaluate(
    case: &EvalCase,
    before: &Doc,
    after: &Doc,
    scope: &[NodeId],
    finished: Result<(), &str>,
) -> Vec<CheckResult> {
    let find = |doc: &Doc, name: &str| by_name(doc, name);
    case.checks
        .iter()
        .map(|check| {
            let (ok, detail) = match check {
                Check::ScopeRespected => {
                    let in_scope = |id: NodeId, doc: &Doc| {
                        scope.is_empty() || scope.iter().any(|s| *s == id || doc.ancestors(id).any(|a| a == *s))
                    };
                    let mut outside = vec![];
                    for (id, n) in &after.document().nodes {
                        let changed = before.get(*id).map(|b| b != &**n).unwrap_or(true);
                        if changed && !in_scope(*id, after) {
                            outside.push(n.name.clone());
                        }
                    }
                    for id in before.document().nodes.keys() {
                        if after.get(*id).is_none() && !in_scope(*id, before) {
                            outside.push(before.get(*id).unwrap().name.clone());
                        }
                    }
                    (
                        outside.is_empty(),
                        if outside.is_empty() {
                            "only the scope changed".into()
                        } else {
                            format!("changed outside the scope: {}", outside.join(", "))
                        },
                    )
                }
                Check::Finished => (finished.is_ok(), finished.err().unwrap_or("called finish").into()),
                Check::Changed { layer, path } | Check::Unchanged { layer, path } => {
                    match (find(before, layer), find(after, layer)) {
                        (Some(b), Some(a)) => {
                            let (vb, va) = (read(before, b, path), read(after, a, path));
                            let changed = vb != va;
                            let want = matches!(check, Check::Changed { .. });
                            (changed == want, format!("{layer}.{path}: {vb} → {va}"))
                        }
                        _ => (false, format!("no layer named {layer:?}")),
                    }
                }
                Check::Equals { layer, path, value } => match find(after, layer) {
                    Some(a) => {
                        let v = read(after, a, path);
                        (&v == value, format!("{layer}.{path} = {v}"))
                    }
                    None => (false, format!("no layer named {layer:?}")),
                },
                Check::MinContrast { text, background, ratio } => match (
                    find(after, text),
                    match background {
                        Some(b) => find(after, b),
                        None => find(after, text).and_then(|t| {
                            after
                                .ancestors(t)
                                .into_iter()
                                .find(|a| after.get(*a).is_some_and(|n| n.fills.iter().any(Paint::visible)))
                        }),
                    },
                ) {
                    (Some(t), Some(bg)) => {
                        let (tf, bf) =
                            (after.get(t).unwrap().fills.last().cloned(), after.get(bg).unwrap().fills.last().cloned());
                        match (tf, bf) {
                            (Some(tf), Some(bf)) => {
                                let c = contrast(&tf, &bf);
                                (c >= *ratio, format!("contrast {c:.2}:1 (need {ratio}:1)"))
                            }
                            _ => (false, "a layer has no fill".into()),
                        }
                    }
                    _ => (false, format!("no layer named {text:?}, or no background {background:?} behind it")),
                },
                Check::LayerCount { min, max } => {
                    let n = after.document().nodes.values().filter(|n| n.kind.is_scene()).count();
                    (min.is_none_or(|m| n >= m) && max.is_none_or(|m| n <= m), format!("{n} layers"))
                }
                Check::ChildrenInside { layer } => match find(after, layer) {
                    Some(id) => {
                        let p = after.get(id).unwrap();
                        let out: Vec<String> = after
                            .children(id)
                            .iter()
                            .filter_map(|c| after.get(*c))
                            .filter(|c| {
                                let b = c.transform.bounds_of(c.size);
                                b.x < -0.5 || b.y < -0.5 || b.right() > p.size.w + 0.5 || b.bottom() > p.size.h + 0.5
                            })
                            .map(|c| c.name.clone())
                            .collect();
                        (
                            out.is_empty(),
                            if out.is_empty() {
                                "everything fits".into()
                            } else {
                                format!("sticks out: {}", out.join(", "))
                            },
                        )
                    }
                    None => (false, format!("no layer named {layer:?}")),
                },
                Check::NoGenericNames { layer } => match find(after, layer) {
                    Some(id) => {
                        let bad: Vec<String> = after
                            .subtree(id)
                            .into_iter()
                            .skip(1)
                            .filter_map(|c| after.get(c))
                            .filter(|n| generic(&n.name))
                            .map(|n| n.name.clone())
                            .collect();
                        (
                            bad.is_empty(),
                            if bad.is_empty() {
                                "all names are meaningful".into()
                            } else {
                                format!("still generic: {}", bad.join(", "))
                            },
                        )
                    }
                    None => (false, format!("no layer named {layer:?}")),
                },
                Check::TextStyled { layer, text, min_weight, color, italic, link, rest_unchanged } => {
                    match find(after, layer) {
                        Some(id) => {
                            let want = Want {
                                min_weight: *min_weight,
                                color: color.as_deref(),
                                italic: *italic,
                                link: link.as_deref(),
                            };
                            text_styled(after, id, text, want, *rest_unchanged)
                        }
                        None => (false, format!("no layer named {layer:?}")),
                    }
                }
                Check::Range { layer, path, min, max } => match find(after, layer) {
                    Some(a) => {
                        let v = read(after, a, path);
                        let ok = v.as_f64().is_some_and(|n| min.is_none_or(|m| n >= m) && max.is_none_or(|m| n <= m));
                        (ok, format!("{layer}.{path} = {v}"))
                    }
                    None => (false, format!("no layer named {layer:?}")),
                },
                Check::Matches { layer, like, path, differ } => match (find(after, layer), find(after, like)) {
                    (Some(a), Some(b)) => {
                        let (va, vb) = (read(after, a, path), read(after, b, path));
                        ((va == vb) != *differ, format!("{layer}.{path} = {va}, {like}.{path} = {vb}"))
                    }
                    _ => (false, format!("no layer named {layer:?} or {like:?}")),
                },
                Check::NoChanges => {
                    let same = before.document().nodes == after.document().nodes;
                    (same, if same { "nothing changed".into() } else { "the design changed".into() })
                }
                Check::Lint { layer, rules, max } => match find(after, layer) {
                    Some(id) => {
                        let config = vangogh_lint::Config::default();
                        let report = vangogh_lint::lint_report(after, Some(&[id]), &config, &crate::lint::LintProvider);
                        let left: Vec<String> = report
                            .findings
                            .iter()
                            .filter(|f| rules.contains(&f.rule))
                            .map(|f| format!("{} on {}", f.rule, after.get(f.node_id).map_or("?", |n| n.name.as_str())))
                            .collect();
                        let detail = if left.is_empty() { "no problems left".into() } else { left.join(", ") };
                        (left.len() <= *max, detail)
                    }
                    None => (false, format!("no layer named {layer:?}")),
                },
                Check::EvenSpacing { layer, gap, grid } => match find(after, layer) {
                    Some(id) => even_spacing(after, id, *gap, *grid),
                    None => (false, format!("no layer named {layer:?}")),
                },
                Check::LooksSame { layer, tolerance } => match find(before, layer) {
                    Some(id) => looks_same(before, after, id, tolerance.unwrap_or(1.0)),
                    None => (false, format!("no layer named {layer:?}")),
                },
                Check::Reflows { layer, device, stretch } => match find(after, layer) {
                    Some(id) => reflows(after, id, device, stretch),
                    None => (false, format!("no layer named {layer:?}")),
                },
                Check::CountKind { kind, within, min, max } => {
                    let root = match within {
                        Some(w) => find(after, w),
                        None => Some(vangogh_schema::ROOT_ID),
                    };
                    match root {
                        Some(r) => {
                            let n = after
                                .subtree(r)
                                .into_iter()
                                .skip(1)
                                .filter(|i| {
                                    after.get(*i).is_some_and(|n| {
                                        serde_json::to_value(n.kind).ok() == Some(Value::String(kind.clone()))
                                    })
                                })
                                .count();
                            (min.is_none_or(|m| n >= m) && max.is_none_or(|m| n <= m), format!("{n} {kind} layers"))
                        }
                        None => (false, format!("no layer named {:?}", within)),
                    }
                }
                Check::DrawnGrid { layer, min } => match find(after, layer) {
                    Some(id) => drawn_grid(after, id, min.unwrap_or(4)),
                    None => (false, format!("no layer named {layer:?}")),
                },
                Check::LibraryShare { layer, min } | Check::BoundColors { layer, min } => match find(after, layer) {
                    Some(id) => {
                        let m = vangogh_lint::ds_metrics(after, Some(&[id]));
                        let (share, detail) = if matches!(check, Check::LibraryShare { .. }) {
                            let s = m.component_share();
                            (s, format!("{:.0} % of {} layers come from components", s * 100.0, m.layers))
                        } else {
                            let s = m.bound_color_share();
                            let unbound: Vec<String> = m
                                .unbound_paints
                                .iter()
                                .take(6)
                                .map(|u| {
                                    format!("{}.{}", after.get(u.node_id).map_or("?", |n| n.name.as_str()), u.property)
                                })
                                .collect();
                            let left = if unbound.is_empty() {
                                String::new()
                            } else {
                                format!("; unbound: {}", unbound.join(", "))
                            };
                            (s, format!("{:.0} % of {} colours bound{left}", s * 100.0, m.solid_paints))
                        };
                        (share >= *min - 1e-9, detail)
                    }
                    None => (false, format!("no layer named {layer:?}")),
                },
                Check::NoDetached { layer } => match find(after, layer) {
                    Some(id) => {
                        let m = vangogh_lint::ds_metrics(after, Some(&[id]));
                        let names: Vec<&str> =
                            m.detached_layers.iter().filter_map(|d| after.get(*d)).map(|n| n.name.as_str()).collect();
                        (
                            names.is_empty(),
                            if names.is_empty() {
                                "no detached copies".into()
                            } else {
                                format!("detached: {}", names.join(", "))
                            },
                        )
                    }
                    None => (false, format!("no layer named {layer:?}")),
                },
                Check::LintDelta { max } => match vangogh_doc::diff_ops(before, after.document()) {
                    Ok(ops) => {
                        let v = crate::verify::verify(
                            before,
                            after,
                            &ops,
                            &vangogh_lint::Config::default(),
                            &Default::default(),
                        );
                        let listed: Vec<String> = v
                            .lint
                            .new
                            .iter()
                            .filter(|f| crate::verify::hint_rule(f).is_none())
                            .take(6)
                            .map(|f| format!("{} ({})", f.rule, f.message))
                            .collect();
                        (
                            v.lint.issues <= *max,
                            format!(
                                "{} new problems{}",
                                v.lint.issues,
                                if listed.is_empty() { String::new() } else { format!(": {}", listed.join(", ")) }
                            ),
                        )
                    }
                    Err(e) => (false, format!("can't compare: {e}")),
                },
                Check::Instances { component, within, props, min, max } => {
                    let root = match within {
                        Some(w) => find(after, w),
                        None => Some(vangogh_schema::ROOT_ID),
                    };
                    match root {
                        Some(r) => {
                            let n = instances(after, r, component, props);
                            (
                                min.is_none_or(|m| n >= m) && max.is_none_or(|m| n <= m),
                                format!("{n} matching {component} instances"),
                            )
                        }
                        None => (false, format!("no layer named {:?}", within)),
                    }
                }
                Check::Variants { component, property, values } => variants(after, component, property, values),
                Check::Select { selector, within, min, max } => {
                    let root = match within {
                        Some(w) => find(after, w),
                        None => Some(vangogh_schema::ROOT_ID),
                    };
                    match (vangogh_doc::Selector::parse(selector), root) {
                        (Err(e), _) => (false, format!("bad selector: {e}")),
                        (_, None) => (false, format!("no layer named {:?}", within)),
                        (Ok(sel), Some(r)) => {
                            let n = after.select(&sel, r, usize::MAX).into_iter().filter(|i| *i != r).count();
                            (
                                min.is_none_or(|m| n >= m) && max.is_none_or(|m| n <= m),
                                format!("{n} layers match {selector}"),
                            )
                        }
                    }
                }
            };
            CheckResult { check: check.clone(), ok, detail }
        })
        .collect()
}

/// [`Check::Instances`]: instances placed by hand under `root` whose component is named
/// `component` and whose property values include `props`.
fn instances(doc: &Doc, root: NodeId, component: &str, props: &BTreeMap<String, String>) -> usize {
    doc.subtree(root)
        .into_iter()
        .filter(|id| {
            let Some(n) = doc.get(*id).filter(|n| n.kind == NodeKind::Instance && n.instance_source.is_none()) else {
                return false;
            };
            let Some(main) = doc.main_component(*id) else { return false };
            let owner = crate::ds::owner(doc, main);
            if doc.get(owner).is_none_or(|o| o.name != component) {
                return false;
            }
            let variant = doc.get(main).and_then(|m| vangogh_schema::variant_values(&m.name)).unwrap_or_default();
            let data = n.instance.as_deref().expect("an instance");
            let defs = crate::ds::props(doc, owner);
            props.iter().all(|(name, want)| {
                if let Some(v) = variant.get(name) {
                    return v == want;
                }
                let Some(p) = defs.iter().find(|p| p.name == *name || p.attr == *name) else { return false };
                let value = data.component_properties.get(&p.key).or(p.def.default_value.as_ref());
                value.is_some_and(|v| crate::ds::value_text(doc, &p.def, v).trim_matches('"') == want)
            })
        })
        .count()
}

/// [`Check::Variants`].
fn variants(doc: &Doc, component: &str, property: &str, values: &[String]) -> (bool, String) {
    let set = doc.document().nodes.values().find(|n| n.kind == NodeKind::ComponentSet && n.name == component);
    let Some(set) = set else { return (false, format!("no component set named {component:?}")) };
    let have: Vec<String> = doc
        .children(set.id)
        .iter()
        .filter_map(|v| doc.get(*v).and_then(|v| vangogh_schema::variant_values(&v.name)))
        .filter_map(|v| v.get(property).cloned())
        .collect();
    let missing: Vec<&String> = values.iter().filter(|v| !have.contains(v)).collect();
    (
        missing.is_empty(),
        if missing.is_empty() {
            format!("{property}: {}", have.join(", "))
        } else {
            format!("{property} lacks {missing:?} (has {have:?})")
        },
    )
}

/// [`Check::EvenSpacing`].
fn even_spacing(doc: &Doc, id: NodeId, want: Option<f64>, grid: Option<f64>) -> (bool, String) {
    let parent = doc.get(id).unwrap();
    let boxes: Vec<vangogh_geometry::Rect> = doc
        .children(id)
        .iter()
        .filter_map(|c| doc.get(*c))
        .filter(|c| c.visible && !c.layout.as_ref().is_some_and(|l| l.absolute))
        .map(|c| c.transform.bounds_of(c.size))
        .collect();
    if boxes.len() < 2 {
        return (false, format!("{} has fewer than two children", parent.name));
    }
    let vertical = match parent.auto_layout.as_ref().map(|a| a.mode) {
        Some(vangogh_schema::LayoutMode::Horizontal) => false,
        Some(vangogh_schema::LayoutMode::Vertical) => true,
        // Stacked layers don't overlap along the axis they stack on.
        _ => {
            let overlap = |span: fn(&vangogh_geometry::Rect) -> (f64, f64)| {
                let mut total = 0.0;
                for (i, a) in boxes.iter().enumerate() {
                    for b in &boxes[i + 1..] {
                        let ((a0, a1), (b0, b1)) = (span(a), span(b));
                        total += (a1.min(b1) - a0.max(b0)).max(0.0);
                    }
                }
                total
            };
            overlap(|b| (b.y, b.bottom())) <= overlap(|b| (b.x, b.right()))
        }
    };
    let mut spans: Vec<(f64, f64)> =
        boxes.iter().map(|b| if vertical { (b.y, b.bottom()) } else { (b.x, b.right()) }).collect();
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let gaps: Vec<f64> = spans.windows(2).map(|w| w[1].0 - w[0].1).collect();
    let (lo, hi) = gaps.iter().fold((f64::MAX, f64::MIN), |(lo, hi), g| (lo.min(*g), hi.max(*g)));
    let shown: Vec<String> = gaps.iter().map(|g| format!("{}", (g * 10.0).round() / 10.0)).collect();
    let detail = format!("{} gaps: {}", if vertical { "vertical" } else { "horizontal" }, shown.join(", "));
    let even = hi - lo <= 0.5;
    let wanted = want.is_none_or(|w| gaps.iter().all(|gap| (gap - w).abs() <= 0.5));
    let on_grid = grid.is_none_or(|g| {
        gaps.iter().all(|gap| {
            let r = gap.rem_euclid(g);
            r <= 0.5 || g - r <= 0.5
        })
    });
    (even && wanted && on_grid && lo >= -0.5, detail)
}

/// [`Check::LooksSame`].
fn looks_same(before: &Doc, after: &Doc, id: NodeId, tolerance: f64) -> (bool, String) {
    let mut moved = vec![];
    for n in before.subtree(id) {
        let (Some(b), Some(a)) = (before.world_bounds(n), after.world_bounds(n)) else { continue };
        let off = (b.x - a.x).abs().max((b.y - a.y).abs()).max((b.w - a.w).abs()).max((b.h - a.h).abs());
        if off > tolerance {
            moved.push(format!("{} ({off:.1} px)", before.get(n).unwrap().name));
        }
    }
    match moved.is_empty() {
        true => (true, "every layer kept its place and size".into()),
        false => (false, format!("moved or resized: {}", moved.join(", "))),
    }
}

/// [`Check::Reflows`].
fn reflows(after: &Doc, screen: NodeId, device: &str, stretch: &[String]) -> (bool, String) {
    let mut doc = after.clone();
    let mut ids = IdGen::for_session(u32::MAX - 1, &doc);
    let switched = Registry::standard().exec(
        &mut doc,
        &mut ids,
        Actor::System,
        "screen.setDevice",
        serde_json::json!({ "id": screen.to_string(), "device": device }),
    );
    if let Err(e) = switched {
        return (false, format!("couldn't switch to {device}: {}", e.message));
    }
    let frame = doc.world_bounds(screen).unwrap();
    let out: Vec<String> = doc
        .subtree(screen)
        .into_iter()
        .skip(1)
        .filter(|n| doc.get(*n).is_some_and(|l| l.visible))
        .filter_map(|n| Some((n, doc.world_bounds(n)?)))
        .filter(|(_, b)| {
            b.x < frame.x - 0.5
                || b.y < frame.y - 0.5
                || b.right() > frame.right() + 0.5
                || b.bottom() > frame.bottom() + 0.5
        })
        .map(|(n, _)| doc.get(n).unwrap().name.clone())
        .collect();
    let grew = frame.w - after.world_bounds(screen).unwrap().w;
    let stiff: Vec<String> = stretch
        .iter()
        .filter(|name| {
            let Some(n) = by_name(&doc, name) else { return true };
            let (w0, w1) = (after.world_bounds(n).map_or(0.0, |b| b.w), doc.world_bounds(n).map_or(0.0, |b| b.w));
            grew.abs() > 0.5 && (w1 - w0) / grew < 0.8
        })
        .cloned()
        .collect();
    let mut problems = vec![];
    if !out.is_empty() {
        problems.push(format!("outside the {device} screen: {}", out.join(", ")));
    }
    if !stiff.is_empty() {
        problems.push(format!("didn't stretch: {}", stiff.join(", ")));
    }
    match problems.is_empty() {
        true => (true, format!("reflows to {device} ({} px wide)", frame.w)),
        false => (false, problems.join("; ")),
    }
}

/// [`Check::DrawnGrid`]: render `id` as an export does and count the lines across it. A pixel is
/// on a vertical line when it's brighter (or darker) than both pixels 3 px to its left and right
/// — a ridge, which a flat fill or a gradient never makes; a column is a line when at least half
/// its pixels are; side-by-side line columns (an antialiased line) count once. Rows likewise.
fn drawn_grid(doc: &Doc, id: NodeId, min: usize) -> (bool, String) {
    use vangogh_render::skia_safe::{AlphaType, ColorType, Data, Image, ImageInfo, image::CachingHint};
    let png = match vangogh_render::render(doc, &[id], 1.0, vangogh_render::ImageFormat::Png) {
        Ok(png) => png,
        Err(e) => return (false, format!("couldn't render it: {e}")),
    };
    let Some(image) = Image::from_encoded(Data::new_copy(&png)) else { return (false, "unreadable render".into()) };
    let (w, h) = (image.width() as usize, image.height() as usize);
    let info = ImageInfo::new((w as i32, h as i32), ColorType::RGBA8888, AlphaType::Premul, None);
    let mut px = vec![0u8; w * h * 4];
    if !image.read_pixels(&info, &mut px, w * 4, (0, 0), CachingHint::Disallow) {
        return (false, "couldn't read the render's pixels".into());
    }
    // Brightness over white (r + g + b, 0–765): what the export shows on a white page.
    let lum: Vec<i32> = px.chunks(4).map(|p| p[..3].iter().map(|c| *c as i32 + 255 - p[3] as i32).sum()).collect();
    let at = |x: usize, y: usize| lum[y * w + x];
    const D: usize = 3;
    const T: i32 = 3;
    let ridge = |c: i32, a: i32, b: i32| (c - a > T && c - b > T) || (a - c > T && b - c > T);
    // Lines along one axis: `along` pixels per line, `across` lines, `get(line, i)`.
    let lines = |across: usize, along: usize, get: &dyn Fn(usize, usize) -> i32| {
        let mut count = 0;
        let mut prev = false;
        for k in 0..across {
            let on = k >= D
                && k + D < across
                && (0..along).filter(|i| ridge(get(k, *i), get(k - D, *i), get(k + D, *i))).count() * 2 >= along;
            if on && !prev {
                count += 1;
            }
            prev = on;
        }
        count
    };
    let vertical = lines(w, h, &|x, y| at(x, y));
    let horizontal = lines(h, w, &|y, x| at(x, y));
    (
        vertical >= min && horizontal >= min,
        format!("the render shows {vertical} vertical and {horizontal} horizontal lines (need {min} each way)"),
    )
}

/// [`Check::TextStyled`]: the resolved style of every character of `needle` in text layer `id`.
/// What `textStyled` asks of the target characters.
struct Want<'a> {
    min_weight: Option<u16>,
    color: Option<&'a str>,
    italic: Option<bool>,
    link: Option<&'a str>,
}

fn text_styled(doc: &Doc, id: NodeId, needle: &str, want: Want, rest_unchanged: bool) -> (bool, String) {
    let Want { min_weight, color, italic, link } = want;
    let Some(n) = doc.get(id) else { return (false, "missing".into()) };
    let Some(t) = &n.text else { return (false, format!("{} isn't text", n.name)) };
    let Some(b) = t.characters.find(needle) else {
        return (false, format!("{:?} isn't in {:?}", needle, t.characters));
    };
    let start = vangogh_schema::text::len16(&t.characters[..b]);
    let end = start + vangogh_schema::text::len16(needle);
    let hex = |s: Option<&vangogh_schema::TextStyle>| {
        s.and_then(|s| s.fills.as_ref())
            .unwrap_or(&n.fills)
            .iter()
            .rev()
            .find(|p| p.visible())
            .map(|p| p.representative_color().to_hex())
            .unwrap_or_default()
    };
    let mut problems = vec![];
    for sp in t.spans() {
        if sp.start >= sp.end {
            continue;
        }
        let r = t.resolve(sp.style);
        let inside = sp.start < end && sp.end > start;
        let outside = sp.start < start || sp.end > end;
        if inside {
            if min_weight.is_some_and(|w| r.font_weight < w) {
                problems.push(format!("weight {} in the target", r.font_weight));
            }
            if color.is_some_and(|c| !hex(sp.style).eq_ignore_ascii_case(c)) {
                problems.push(format!("color {} in the target", hex(sp.style)));
            }
            if italic.is_some_and(|i| r.italic != i) {
                problems.push("italic differs in the target".into());
            }
            if link.is_some_and(|l| r.link != Some(l)) {
                problems.push(format!("link {:?} in the target", r.link.unwrap_or("none")));
            }
        }
        let restyled = r.font_weight != t.font_weight || hex(sp.style) != hex(None) || r.link.is_some();
        if rest_unchanged && outside && !inside && restyled {
            problems.push("text outside the target changed".into());
        }
    }
    problems.dedup();
    (problems.is_empty(), if problems.is_empty() { format!("{needle:?} styled as asked") } else { problems.join("; ") })
}

/// Run one case with `provider`; `skills` resolves `case.skill`.
pub async fn run_case(
    provider: &Provider,
    registry: &Registry,
    tools: &Toolset,
    skills: &[Skill],
    case: &EvalCase,
    model: &str,
) -> EvalResult {
    let started = std::time::Instant::now();
    let mut result = run_timed_case(provider, registry, tools, skills, case, model).await;
    result.duration_ms = started.elapsed().as_millis() as u64;
    result
}

async fn run_timed_case(
    provider: &Provider,
    registry: &Registry,
    tools: &Toolset,
    skills: &[Skill],
    case: &EvalCase,
    model: &str,
) -> EvalResult {
    let fail = |error: String| EvalResult {
        name: case.name.clone(),
        passed: false,
        checks: vec![],
        summary: None,
        turns: 0,
        input_tokens: 0,
        output_tokens: 0,
        tool_calls: 0,
        failed_calls: 0,
        tool_errors: vec![],
        error: Some(error),
        duration_ms: 0,
        model_requests: 0,
        first_change_ms: None,
        first_prompt_tokens: 0,
        prompt_tokens: 0,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
        stop: None,
        requests: vec![],
    };
    let before = match fixture(case) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    let mut scope = vec![];
    for name in &case.scope {
        match by_name(&before, name) {
            Some(id) => scope.push(id),
            None => return fail(format!("scope layer {name:?} is not in the fixture")),
        }
    }
    let mut cfg = RunConfig::new(model);
    if let Some(name) = &case.skill {
        match skills.iter().find(|s| &s.name == name) {
            // Like the server: the selection widens to the skill's max scope (a page-scoped skill
            // may add layers next to what's selected).
            Some(s) => match s.write_scope(&before, &scope) {
                Ok(widened) => {
                    scope = widened;
                    cfg.skill = Some(s.clone());
                }
                Err(e) => return fail(e.message),
            },
            None => return fail(format!("no skill called {name}")),
        }
    }
    // Like the server: skills that load by themselves join (design-sense on design runs).
    cfg.loaded = crate::skills::autoload(skills, cfg.skill.as_ref());
    cfg.write_scope = scope.clone();
    cfg.design_system = crate::ds::digest(&before, None);
    let mut draft = Draft::new(&before);
    let mut ids = IdGen::for_session(90, &before);
    let agent = Agent { provider, registry, tools };
    let mut out = agent.run(&mut draft, &mut ids, &case.prompt, &cfg, &mut |_| {}).await;
    // Include the same required acknowledgement, failures and usage as a live run.
    out.acknowledge(provider).await;
    // A provider failure is an infrastructure error, not a model result: it is reported as the
    // run's error (and left out of the per-case means), whatever it staged.
    let error = match &out.stop {
        Stop::Failed(why) => Some(why.clone()),
        _ => None,
    };
    let v = crate::verify::verify(&before, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
    let images = cfg.images();
    let receipt = crate::completion::decide_scoped(
        &out.stop,
        &out.steps,
        Some(&draft),
        Some(&v),
        Some(before.version()),
        None,
        &images,
    );
    use crate::completion::WorkState;
    let finished = match (&out.stop, receipt.state) {
        (Stop::Finished, WorkState::Answered | WorkState::Checked) if receipt.refused.is_empty() => Ok(()),
        (Stop::Finished, WorkState::Answered | WorkState::Checked) => Err("finished without a change that was refused"),
        (Stop::Finished, WorkState::Partial) => Err("finished, handing unfinished work to a person"),
        (Stop::Finished, WorkState::Unverified) => Err("finished, but its work is unverified"),
        _ => Err("never called finish"),
    };
    let checks = evaluate(case, &before, draft.view(), &scope, finished);
    let Usage { input_tokens, output_tokens, .. } = out.usage;
    let (tool_calls, failed_calls, tool_errors) = tool_stats(&out.steps);
    EvalResult {
        name: case.name.clone(),
        passed: error.is_none() && checks.iter().all(|c| c.ok),
        checks,
        summary: out.summary,
        turns: out.turns,
        input_tokens,
        output_tokens,
        tool_calls,
        failed_calls,
        tool_errors,
        error,
        duration_ms: 0,
        model_requests: out.requests.len(),
        first_change_ms: out.first_change_ms,
        first_prompt_tokens: out.requests.first().map_or(0, |r| r.prompt_tokens),
        prompt_tokens: out.requests.iter().map(|r| r.prompt_tokens).sum(),
        cache_read_tokens: out.requests.iter().map(|r| r.cache_read_tokens).sum(),
        cache_write_tokens: out.requests.iter().map(|r| r.cache_write_tokens).sum(),
        stop: Some(out.stop.label()),
        requests: out.requests,
    }
}

/// The eval suite that ships with vanGogh (Phase 2: contrast, spacing, names, alignment, a screen;
/// Phase 3: rich-text emphasis, icon variants, hierarchy; Phase 5: `ds-*`, on the reference
/// design system).
pub fn builtin_cases() -> Vec<EvalCase> {
    [
        include_str!("../evals/fix-contrast.json"),
        include_str!("../evals/consistent-spacing.json"),
        include_str!("../evals/rename-layers.json"),
        include_str!("../evals/align-left-edges.json"),
        include_str!("../evals/create-login-screen.json"),
        include_str!("../evals/emphasize-words.json"),
        include_str!("../evals/icon-variants.json"),
        include_str!("../evals/polish-hierarchy.json"),
        include_str!("../evals/convert-to-auto-layout.json"),
        include_str!("../evals/design-poster.json"),
        include_str!("../evals/fix-spacing.json"),
        include_str!("../evals/make-responsive.json"),
        include_str!("../evals/review-screen-lint.json"),
        include_str!("../evals/boolean-union.json"),
        include_str!("../evals/mask-avatar.json"),
        include_str!("../evals/flatten-icon.json"),
        include_str!("../evals/outline-stroke.json"),
        include_str!("../evals/draw-checkmark.json"),
        include_str!("../evals/bulleted-list.json"),
        include_str!("../evals/link-terms.json"),
        include_str!("../evals/generate-states.json"),
        include_str!("../evals/match-style.json"),
        include_str!("../evals/write-content.json"),
        include_str!("../evals/adapt-device.json"),
        include_str!("../evals/explain.json"),
        include_str!("../evals/readable-paragraph.json"),
        include_str!("../evals/layout-grid.json"),
        include_str!("../evals/drawn-grid.json"),
        include_str!("../evals/article-reading.json"),
        include_str!("../evals/consent-nudge.json"),
        include_str!("../evals/subtle-meta.json"),
        include_str!("../evals/ds-login.json"),
        include_str!("../evals/ds-settings.json"),
        include_str!("../evals/ds-pricing.json"),
        include_str!("../evals/ds-dashboard.json"),
        include_str!("../evals/ds-profile.json"),
        include_str!("../evals/ds-empty-state.json"),
        include_str!("../evals/ds-checkout.json"),
        include_str!("../evals/ds-onboarding.json"),
        include_str!("../evals/ds-tokenize.json"),
        include_str!("../evals/ds-extract-component.json"),
        include_str!("../evals/ds-make-states.json"),
        include_str!("../evals/ds-swap-variant.json"),
    ]
    .iter()
    .map(|t| serde_json::from_str(t).expect("built-in evals parse"))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::Turn;
    use serde_json::json;
    use vangogh_adapters::FakeProvider;

    fn turn(name: &str, input: Value) -> Turn {
        Turn {
            content: vec![json!({"type":"tool_use","id":name,"name":name,"input":input})],
            kind: crate::messages::TurnKind::Tools,
            ..Default::default()
        }
    }

    #[test]
    fn even_spacing_checks_every_edge_against_the_target_and_grid() {
        let mut doc = Doc::new_with_page("Gaps");
        let mut ids = IdGen::for_session(2, &doc);
        let markup = r#"<Frame name="List" w=200 h=120>
          <Rect x=10 y=10 w=100 h=20/><Rect x=10 y=38.5 w=100 h=20/><Rect x=10 y=67.5 w=100 h=20/>
        </Frame>"#;
        Registry::standard().exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup":markup})).unwrap();
        let list = by_name(&doc, "List").unwrap();
        assert!(even_spacing(&doc, list, Some(8.5), None).0);
        assert!(!even_spacing(&doc, list, Some(8.), None).0);
        assert!(!even_spacing(&doc, list, None, Some(8.)).0);
    }

    #[test]
    fn rich_text_and_kind_checks() {
        let case = builtin_cases().into_iter().find(|c| c.name == "emphasize-words").unwrap();
        let before = fixture(&case).unwrap();
        let id = by_name(&before, "Headline").unwrap();
        let scope = vec![id];
        let ok = |doc: &Doc| evaluate(&case, &before, doc, &scope, Ok(())).iter().all(|c| c.ok);
        assert!(!ok(&before), "nothing styled yet");
        let mut after = before.clone();
        let reg = Registry::standard();
        let mut ids = IdGen::for_session(9, &after);
        let blue = json!([{"type": "solid", "color": {"r": 0.0784, "g": 0.451, "b": 0.902, "a": 1}, "opacity": 1, "visible": true}]);
        reg.exec(
            &mut after,
            &mut ids,
            vangogh_doc::Actor::System,
            "text.setRangeStyle",
            json!({"id": id.to_string(), "match": "free trial", "fontWeight": 700, "fills": blue}),
        )
        .unwrap();
        assert!(ok(&after), "{:?}", evaluate(&case, &before, &after, &scope, Ok(())));
        // Bolding the whole sentence breaks restUnchanged.
        reg.exec(
            &mut after,
            &mut ids,
            vangogh_doc::Actor::System,
            "text.setRangeStyle",
            json!({"id": id.to_string(), "start": 0, "end": 5, "fontWeight": 700}),
        )
        .unwrap();
        assert!(!ok(&after));
        // countKind: vectors inside a frame.
        let icons = builtin_cases().into_iter().find(|c| c.name == "icon-variants").unwrap();
        let d = fixture(&icons).unwrap();
        let r = evaluate(&icons, &d, &d, &[], Ok(()));
        let count = r.iter().find(|c| matches!(c.check, Check::CountKind { .. })).unwrap();
        assert!(!count.ok && count.detail == "1 vector layers", "{}", count.detail);
        // select: no auto layout in the poster (free placement), until something adds it.
        let poster = builtin_cases().into_iter().find(|c| c.name == "design-poster").unwrap();
        let mut d = fixture(&poster).unwrap();
        let free = |d: &Doc| {
            evaluate(&poster, d, d, &[], Ok(())).into_iter().find(|c| matches!(c.check, Check::Select { .. })).unwrap()
        };
        assert!(free(&d).ok, "{}", free(&d).detail);
        let frame = by_name(&d, "Poster").unwrap();
        reg.exec(&mut d, &mut ids, vangogh_doc::Actor::System, "autoLayout.add", json!({"ids": [frame.to_string()]}))
            .unwrap();
        assert!(!free(&d).ok && free(&d).detail.starts_with("1 layers match"), "{}", free(&d).detail);
        // finished: how a run that isn't a pass ended (a finish that hands work over still called it).
        let fix = builtin_cases().into_iter().find(|c| c.checks.iter().any(|k| matches!(k, Check::Finished))).unwrap();
        let d = fixture(&fix).unwrap();
        let finish =
            |how| evaluate(&fix, &d, &d, &[], how).into_iter().find(|c| matches!(c.check, Check::Finished)).unwrap();
        assert!(finish(Ok(())).ok && finish(Ok(())).detail == "called finish");
        let handed = finish(Err("finished, handing unfinished work to a person"));
        assert!(!handed.ok && handed.detail.starts_with("finished, handing"), "{}", handed.detail);
    }

    #[test]
    fn builtin_cases_have_valid_fixtures_and_scopes() {
        for c in builtin_cases() {
            let d = fixture(&c).unwrap_or_else(|e| panic!("{}: {e}", c.name));
            for s in &c.scope {
                assert!(by_name(&d, s).is_some(), "{}: scope {s}", c.name);
            }
        }
    }

    /// The layout cases (P4.8) are fair: the untouched fixture fails what the skill must fix, and
    /// a known-good solution passes every check.
    #[test]
    fn layout_cases_fail_untouched_and_pass_when_solved() {
        let solutions: [(&str, &[&str], Value); 3] = [
            (
                "convert-to-auto-layout",
                &["equals"][..], // evenSpacing and looksSame guard the result: the fixture already has both
                json!([
                    ["autoLayout.add", {"ids": ["1:2"], "mode": "vertical", "gap": 12, "padding": 24}],
                    ["node.setLayout", {"ids": ["1:2"], "sizingH": "fixed"}],
                    ["node.setLayout", {"ids": ["1:5"], "sizingH": "fill"}],
                ]),
            ),
            (
                "fix-spacing",
                &["evenSpacing"][..],
                json!([["autoLayout.add", {"ids": ["1:2"], "mode": "vertical", "gap": 12, "padding": [12, 16]}]]),
            ),
            (
                "make-responsive",
                &["reflows"][..], // looksSame guards the other way: the solution mustn't move things
                json!([
                    ["node.setConstraints", {"ids": ["1:2", "1:4"], "horizontal": "stretch"}],
                    ["node.setConstraints", {"ids": ["1:5"], "horizontal": "stretch", "vertical": "max"}],
                ]),
            ),
        ];
        let reg = Registry::standard();
        for (name, must_fail, steps) in solutions {
            let case = builtin_cases().into_iter().find(|c| c.name == name).unwrap();
            let before = fixture(&case).unwrap();
            let scope: Vec<NodeId> = case.scope.iter().map(|s| by_name(&before, s).unwrap()).collect();
            let kind = |r: &CheckResult| serde_json::to_value(&r.check).unwrap()["check"].as_str().unwrap().to_string();
            let untouched = evaluate(&case, &before, &before, &scope, Ok(()));
            for k in must_fail {
                assert!(
                    untouched.iter().any(|r| kind(r) == *k && !r.ok),
                    "{name}: untouched passes every {k}: {untouched:?}"
                );
            }
            let mut after = before.clone();
            let mut ids = IdGen::for_session(2, &after);
            for step in steps.as_array().unwrap() {
                reg.exec(&mut after, &mut ids, Actor::System, step[0].as_str().unwrap(), step[1].clone())
                    .unwrap_or_else(|e| panic!("{name}: {} failed: {}", step[0], e.message));
            }
            for r in evaluate(&case, &before, &after, &scope, Ok(())) {
                assert!(r.ok, "{name}: {} fails when solved: {}", kind(&r), r.detail);
            }
        }
    }

    /// The newer capability and skill cases are fair the same way: untouched, a check of each
    /// listed kind fails; solved (with the commands a good run would use; `{Name}` = that layer's
    /// id, `{last}` = the layer the previous step made), all pass. The lint case's solution is the
    /// lint's own fixes, applied as the AI would via `run_lint`.
    #[test]
    fn capability_cases_fail_untouched_and_pass_when_solved() {
        let state = |dx: f64, name: &str, then: Value| json!([["node.duplicate", {"ids": ["{Sign in}"], "dx": dx}], ["node.rename", {"id": "{last}", "name": name}], then]);
        let mut states = vec![];
        for (dx, name, then) in [
            (184.0, "Sign in / Hover", json!(["node.setFill", {"ids": ["{last}"], "color": "#2680EB"}])),
            (368.0, "Sign in / Pressed", json!(["node.setFill", {"ids": ["{last}"], "color": "#0D66D0"}])),
            (552.0, "Sign in / Disabled", json!(["node.setOpacity", {"ids": ["{last}"], "opacity": 0.5}])),
        ] {
            states.extend(state(dx, name, then).as_array().unwrap().iter().cloned());
        }
        let solutions: [(&str, &[&str], Value); 13] = [
            ("review-screen-lint", &["lint"][..], json!("lint fixes")),
            (
                "article-reading",
                &["range", "minContrast"][..],
                json!([
                    ["text.setStyle", {"ids": ["{Body}"], "fontSize": 18}],
                    ["node.setFill", {"ids": ["{Body}"], "color": "#333333"}],
                    ["node.resize", {"ids": ["{Body}"], "w": 680}],
                ]),
            ),
            (
                "boolean-union",
                &["countKind"][..],
                json!([["boolean.create", {"ids": ["{Left}", "{Right}"], "op": "union"}]]),
            ),
            ("mask-avatar", &["changed"][..], json!([["node.setMask", {"ids": ["{Circle}"], "mask": "alpha"}]])),
            ("flatten-icon", &["countKind"][..], json!([["node.flatten", {"ids": ["{Body}", "{Dot}"]}]])),
            ("outline-stroke", &["countKind"][..], json!([["node.outlineStroke", {"ids": ["{Divider}"]}]])),
            (
                "draw-checkmark",
                &["countKind"][..],
                json!([["shape.createVector", {"parent": "{Check icon}", "path": "M5 12 L10 17 L19 7", "x": 0, "y": 0,
                    "stroke": "#2D9D78", "strokeWeight": 2}]]),
            ),
            ("bulleted-list", &["equals"][..], json!([["text.setList", {"ids": ["{Features}"], "list": "bullet"}]])),
            (
                "link-terms",
                &["textStyled"][..],
                json!([["text.setRangeStyle", {"id": "{Legal}", "match": "Terms of Service", "link": "https://example.com/terms"}]]),
            ),
            ("generate-states", &["matches", "range"][..], Value::Array(states)),
            (
                "match-style",
                &["matches"][..],
                json!([
                    ["node.setCornerRadius", {"ids": ["{Odd button}"], "radius": 12}],
                    ["node.setFill", {"ids": ["{Odd button}"], "color": "#1473E6"}],
                    ["text.setStyle", {"ids": ["{Odd label}"], "fontSize": 16, "fontWeight": 600}],
                ]),
            ),
            (
                "write-content",
                &["changed"][..],
                json!([
                    ["text.setContent", {"id": "{Plan name}", "characters": "Pro"}],
                    ["text.setContent", {"id": "{Plan details}", "characters": "Unlimited notes, offline sync and shared notebooks. $8 a month."}],
                    ["text.setContent", {"id": "{Choose label}", "characters": "Choose Pro"}],
                ]),
            ),
            (
                "adapt-device",
                &["childrenInside", "equals"][..],
                json!([["screen.duplicateAsDevice", {"id": "{Landing}", "device": "phone"}]]),
            ),
        ];
        let reg = Registry::standard();
        let kind = |r: &CheckResult| serde_json::to_value(&r.check).unwrap()["check"].as_str().unwrap().to_string();
        for (name, must_fail, steps) in solutions {
            let case = builtin_cases().into_iter().find(|c| c.name == name).unwrap();
            let before = fixture(&case).unwrap();
            let scope: Vec<NodeId> = case.scope.iter().map(|s| by_name(&before, s).unwrap()).collect();
            let untouched = evaluate(&case, &before, &before, &scope, Ok(()));
            for k in must_fail {
                assert!(
                    untouched.iter().any(|r| kind(r) == *k && !r.ok),
                    "{name}: untouched passes every {k}: {untouched:?}"
                );
            }
            let steps: Vec<(String, Value)> = if steps == "lint fixes" {
                let report = vangogh_lint::lint_report(
                    &before,
                    Some(&scope),
                    &vangogh_lint::Config::default(),
                    &crate::lint::LintProvider,
                );
                report
                    .findings
                    .into_iter()
                    .filter_map(|f| f.fix.filter(|x| x.available))
                    .map(|x| (x.command, x.args))
                    .collect()
            } else {
                // `{Name}` → the id of the fixture layer named so.
                let mut text = steps.to_string();
                for n in before.document().nodes.values() {
                    text = text.replace(&format!("\"{{{}}}\"", n.name), &format!("\"{}\"", n.id));
                }
                let steps: Value = serde_json::from_str(&text).unwrap();
                steps.as_array().unwrap().iter().map(|s| (s[0].as_str().unwrap().to_string(), s[1].clone())).collect()
            };
            assert!(!steps.is_empty(), "{name}: nothing to do");
            let mut after = before.clone();
            let mut ids = IdGen::for_session(2, &after);
            let mut last = String::new();
            for (command, args) in steps {
                let args: Value = serde_json::from_str(&args.to_string().replace("{last}", &last)).unwrap();
                let (_, select) = reg
                    .exec(&mut after, &mut ids, Actor::System, &command, args)
                    .unwrap_or_else(|e| panic!("{name}: {command} failed: {}", e.message));
                if let Some(first) = select.and_then(|s| s.first().copied()) {
                    last = first.to_string();
                }
            }
            for r in evaluate(&case, &before, &after, &scope, Ok(())) {
                assert!(r.ok, "{name}: {} fails when solved: {}", kind(&r), r.detail);
            }
        }
    }

    /// Run solution steps on `doc` (`[command, args]`; `"{Name}"` = the layer named so, `"{last}"`
    /// = the first layer the previous step selected).
    /// Returns the commands it ran, arguments resolved, in session `session`.
    fn solve(name: &str, doc: &mut Doc, steps: &[Value], session: u32) -> Vec<(String, Value)> {
        let reg = Registry::standard();
        let mut ids = IdGen::for_session(session, doc);
        let mut ran: Vec<(String, Value)> = vec![];
        let mut last = String::new();
        for step in steps {
            let mut text = step[1].to_string().replace("\"{last}\"", &format!("\"{last}\""));
            let mut from = 0;
            while let Some(at) = text[from..].find("\"{") {
                let start = from + at;
                let Some(len) = text[start + 2..].find("}\"") else { break };
                let layer = text[start + 2..start + 2 + len].to_string();
                // Markup's own quotes are escaped, and its variables have slashes.
                if (layer.contains('/') && !layer.starts_with('$')) || text[..start].ends_with('\\') {
                    from = start + 2;
                    continue;
                }
                let id = layer_or_main(doc, &layer).unwrap_or_else(|| panic!("{name}: no layer {layer}"));
                text.replace_range(start..start + len + 4, &format!("\"{id}\""));
            }
            let args: Value = serde_json::from_str(&text).unwrap();
            let command = step[0].as_str().unwrap();
            ran.push((command.to_string(), args.clone()));
            let (_, select) = reg
                .exec(doc, &mut ids, Actor::System, command, args)
                .unwrap_or_else(|e| panic!("{name}: {command} failed: {}", e.message));
            if let Some(first) = select.and_then(|s| s.first().copied()) {
                last = first.to_string();
            }
        }
        ran
    }

    /// An instance of `component` in `parent` with `props`: two steps.
    fn inst(component: &str, parent: &str, props: Value) -> [Value; 2] {
        [
            json!(["instance.create", { "component": format!("{{@{component}}}"), "parent": format!("{{{parent}}}") }]),
            json!(["instance.setProperties", { "id": "{last}", "properties": props }]),
        ]
    }

    /// Solutions of the `ds-*` cases: the case, the checks that fail untouched, the steps (see
    /// [`solve`]) a good run takes.
    fn ds_solutions() -> Vec<(&'static str, &'static [&'static str], Vec<Value>)> {
        // Headings come from the system too (a raw text is one leaf in about ten).
        let heading = |screen: &str, text: &str| -> Vec<Value> {
            inst("SectionHeading", screen, json!({ "Title": text, "Show number": false })).to_vec()
        };
        let mut solutions: Vec<(&str, &[&str], Vec<Value>)> = vec![];
        let flat = |v: Vec<Vec<Value>>| v.into_iter().flatten().collect::<Vec<Value>>();
        let i = |c: &str, p: &str, props: Value| inst(c, p, props).to_vec();
        solutions.push((
            "ds-login",
            &["instances"],
            flat(vec![
                heading("Sign in", "Sign in to vanGogh"),
                i("TextField", "Sign in", json!({ "Label": "Email", "Placeholder": "you@example.com" })),
                i("Button", "Sign in", json!({ "Kind": "primary", "Label": "Send magic link" })),
                i("Divider", "Sign in", json!({ "Label": true })),
                i("Button", "Sign in", json!({ "Label": "Continue with GitHub" })),
            ]),
        ));
        solutions.push((
            "ds-settings",
            &["instances"],
            flat(vec![
                heading("Appearance", "Appearance"),
                i("Radio", "Appearance", json!({ "Label": "Dark", "Selected": "true" })),
                i("Radio", "Appearance", json!({ "Label": "Light" })),
                i("Radio", "Appearance", json!({ "Label": "System" })),
                i("Switch", "Appearance", json!({ "Label": "Reduce motion" })),
                i("Switch", "Appearance", json!({ "Label": "High contrast" })),
                i("Checkbox", "Appearance", json!({ "Label": "Show measurement labels" })),
                i("Button", "Appearance", json!({ "Kind": "primary", "Label": "Save" })),
            ]),
        ));
        let card = |plan: &str| i("Card", "Pricing", json!({ "Title": plan, "Meta": "$8 a month", "Media": false }));
        solutions.push((
            "ds-pricing",
            &["instances"],
            flat(vec![
                heading("Pricing", "Plans"),
                card("Free"),
                card("Pro"),
                card("Team"),
                i("Button", "Pricing", json!({ "Label": "Start free" })),
                i("Button", "Pricing", json!({ "Kind": "primary", "Label": "Choose Pro" })),
                i("Button", "Pricing", json!({ "Label": "Contact us" })),
            ]),
        ));
        let file = |n: &str| i("Card", "Grid", json!({ "Title": n, "Meta": "Edited today" }));
        let grid = json!(["markup.apply", { "parent": "{Files}", "markup": "<Frame name=\"Grid\" layout=\"horizontal\" wrap gap=\"{space/stack/md}\" sizingH=\"fill\" sizingV=\"hug\" fill=\"none\"/>" }]);
        solutions.push((
            "ds-dashboard",
            &["instances"],
            flat(vec![
                i("Tab", "Files", json!({ "Label": "Recent", "Selected": "true" })),
                i("Tab", "Files", json!({ "Label": "Shared" })),
                i("Tab", "Files", json!({ "Label": "Trash" })),
                i("TextField", "Files", json!({ "Label": "Search", "Show label": false })),
                i("Button", "Files", json!({ "Kind": "primary", "Label": "New file" })),
                vec![grid],
                file("Poster"),
                file("Site"),
                file("Deck"),
                file("Logo"),
                file("Flyer"),
                file("Menu"),
            ]),
        ));
        solutions.push((
            "ds-profile",
            &["instances"],
            flat(vec![
                i("Avatar", "Profile", json!({ "Size": "lg" })),
                i("TextField", "Profile", json!({ "Label": "Name", "Placeholder": "Ankit Dwivedi" })),
                i("TextField", "Profile", json!({ "Label": "Email" })),
                i("TextField", "Profile", json!({ "Label": "Bio", "Placeholder": "A line about you" })),
                i("Button", "Profile", json!({ "Kind": "primary", "Label": "Save" })),
                i("Button", "Profile", json!({ "Kind": "ghost", "Label": "Cancel" })),
            ]),
        ));
        solutions.push((
            "ds-empty-state",
            &["instances"],
            flat(vec![
                i(
                    "StateBlock",
                    "Files, first run",
                    json!({ "Title": "Design here with vanGogh", "Body": "Start a file, or open a folder of designs." }),
                ),
                i("Button", "Files, first run", json!({ "Kind": "primary", "Label": "New file" })),
                i("Button", "Files, first run", json!({ "Label": "Open a folder" })),
            ]),
        ));
        solutions.push((
            "ds-checkout",
            &["instances"],
            flat(vec![
                heading("Checkout", "Checkout"),
                i("TextField", "Checkout", json!({ "Label": "Email" })),
                i("TextField", "Checkout", json!({ "Label": "Address" })),
                i("TextField", "Checkout", json!({ "Label": "City" })),
                i("Select", "Checkout", json!({ "Label": "Country", "Value": "India" })),
                i("Checkbox", "Checkout", json!({ "Label": "Save my details" })),
                i("Callout", "Checkout", json!({ "Style": "banner", "Title": "Delivery takes 3–5 days" })),
                i("Button", "Checkout", json!({ "Kind": "primary", "Label": "Pay $24" })),
            ]),
        ));
        solutions.push((
            "ds-onboarding",
            &["instances"],
            flat(vec![
                i("Progress", "Welcome", json!({ "Label": "Step 2 of 3" })),
                heading("Welcome", "Sessions keep your work together"),
                i("Button", "Welcome", json!({ "Kind": "primary", "Label": "Continue" })),
                i("Button", "Welcome", json!({ "Kind": "ghost", "Label": "Back" })),
            ]),
        ));
        let bind = |names: &[&str], path: &str, var: &str| json!(["variable.bind", { "ids": names.iter().map(|n| format!("{{{n}}}")).collect::<Vec<_>>(), "path": path, "variable": format!("{{${var}}}") }]);
        let fill = "fills.0.color";
        solutions.push((
            "ds-tokenize",
            &["boundColors"],
            vec![
                bind(&["Account"], fill, "color/bg/canvas"),
                bind(&["Plan card"], fill, "color/bg/surface"),
                bind(&["Plan card"], "strokes.0.color", "color/border/subtle"),
                bind(&["Plan"], fill, "color/text/primary"),
                bind(&["Renews"], fill, "color/text/secondary"),
                bind(&["Upgrade"], fill, "color/bg/accent"),
                bind(&["Upgrade label"], fill, "color/text/on-accent"),
            ],
        ));
        let row = |at: usize, setting: &str, value: &str| -> Vec<Value> {
            vec![
                json!(["instance.create", { "component": "{@Setting row}", "parent": "{Preferences}", "position": at }]),
                json!(["instance.setProperties", { "id": "{last}", "properties": { "Setting": setting, "Value": value } }]),
                json!(["node.delete", { "ids": ["{Setting row}"] }]),
            ]
        };
        solutions.push(("ds-extract-component", &["countKind", "instances"], flat(vec![
            vec![
                json!(["component.create", { "ids": ["{Setting row}"] }]),
                json!(["component.addProperty", { "id": "{@Setting row}", "name": "Setting", "type": "text", "defaultValue": "Language" }]),
                json!(["component.bindProperty", { "layer": "{Setting}", "field": "characters", "key": "Setting" }]),
                json!(["component.addProperty", { "id": "{@Setting row}", "name": "Value", "type": "text", "defaultValue": "English" }]),
                json!(["component.bindProperty", { "layer": "{Value}", "field": "characters", "key": "Value" }]),
            ],
            row(1, "Region", "India"),
            row(2, "Time zone", "IST"),
        ])));
        let mut states = vec![
            json!(["node.setProperties", { "ids": ["{@Chip}"], "properties": { "semantics": { "role": "button" } } }]),
            json!(["component.addProperty", { "id": "{@Chip}", "name": "State", "type": "variant", "defaultValue": "default" }]),
        ];
        for state in ["hover", "pressed", "disabled"] {
            states.push(json!(["variant.add", { "id": "{@Chip}" }]));
            states.push(json!(["component.editProperty", { "id": "{@Chip}", "key": "State", "renameValue": { "from": "Variant2", "to": state } }]));
        }
        states.push(bind(&["@Chip[State=hover]"], fill, "color/bg/accent-subtle"));
        solutions.push(("ds-make-states", &["variants"], states));
        solutions.push((
            "ds-swap-variant",
            &["instances"],
            vec![json!(["instance.setProperties", { "id": "{Button}", "properties": { "Kind": "danger" } }])],
        ));
        solutions
    }

    /// Every `ds-*` case end to end with a scripted model: the solution's commands sent as
    /// tool calls (run_command; markup_apply for markup) in one response with finish, through
    /// the agent (scope, staging, checks). The run's draft scores exactly as the solution applied
    /// directly does, check by check.
    #[tokio::test]
    async fn every_design_system_case_runs_scripted() {
        let reg = Registry::standard();
        let tools = Toolset::new(&reg);
        let skills: Vec<Skill> = crate::skills::builtin_skills().into_iter().map(|(s, _)| s).collect();
        let names: Vec<String> = builtin_cases().into_iter().map(|c| c.name).filter(|n| n.starts_with("ds-")).collect();
        let solutions = ds_solutions();
        assert_eq!(solutions.len(), names.len(), "a solution per ds-* case");
        for (name, _, steps) in solutions {
            let case = builtin_cases().into_iter().find(|c| c.name == name).unwrap();
            let before = fixture(&case).unwrap();
            let scope: Vec<NodeId> = case.scope.iter().map(|s| by_name(&before, s).unwrap()).collect();
            // The agent mints ids in session 90: resolve the steps in the same session.
            let mut direct = before.clone();
            let ran = solve(name, &mut direct, &steps, 90);
            let want: Vec<bool> = evaluate(&case, &before, &direct, &scope, Ok(())).iter().map(|r| r.ok).collect();
            let mut content: Vec<Value> = ran
                .iter()
                .enumerate()
                .map(|(k, (command, args))| {
                    let (tool, input) = if command == "markup.apply" {
                        ("markup_apply".to_string(), args.clone())
                    } else {
                        (
                            "run_command".to_string(),
                            json!({ "command": crate::tools::tool_name(command), "args": args }),
                        )
                    };
                    json!({ "type": "tool_use", "id": format!("t{k}"), "name": tool, "input": input })
                })
                .collect();
            content
                .push(json!({ "type": "tool_use", "id": "done", "name": "finish", "input": { "summary": "Done." } }));
            // A finish refused for new lint errors is sent again on its own (what a model does
            // when it keeps the result); the draft is the same either way.
            let provider = Provider::new(FakeProvider::new(vec![
                Turn { content, kind: crate::messages::TurnKind::Tools, ..Default::default() },
                turn("finish", json!({ "summary": "Done." })),
            ]));
            let r = run_case(&provider, &reg, &tools, &skills, &case, "fake").await;
            let refused = |e: &String| e.starts_with("finish: not finished");
            assert!(
                r.error.is_none() && r.tool_errors.iter().all(refused),
                "{name}: {:?} {:?}",
                r.error,
                r.tool_errors
            );
            let got: Vec<bool> = r.checks.iter().map(|c| c.ok).collect();
            for (k, (g, w)) in got.iter().zip(&want).enumerate() {
                assert_eq!(g, w, "{name}: {:?} {}", r.checks[k].check, r.checks[k].detail);
            }
        }
    }

    /// 5.12: the design-system cases are fair. Untouched, a check of each listed kind fails; a
    /// screen drawn with raw layers (what the system is there to prevent) fails the library and
    /// colour shares; built from the system (instances, bound variables, text styles), every
    /// check passes.
    #[test]
    fn design_system_cases_fail_untouched_and_raw_and_pass_on_the_system() {
        let kind = |r: &CheckResult| serde_json::to_value(&r.check).unwrap()["check"].as_str().unwrap().to_string();
        let solutions = ds_solutions();
        let reg = Registry::standard();
        let mut failed: Vec<String> = vec![];
        for (name, must_fail, steps) in solutions {
            let case = builtin_cases().into_iter().find(|c| c.name == name).unwrap_or_else(|| panic!("{name}"));
            let before = fixture(&case).unwrap();
            let scope: Vec<NodeId> = case.scope.iter().map(|s| by_name(&before, s).unwrap()).collect();
            let untouched = evaluate(&case, &before, &before, &scope, Ok(()));
            for k in must_fail {
                assert!(
                    untouched.iter().any(|r| kind(r) == *k && !r.ok),
                    "{name}: untouched passes every {k}: {untouched:?}"
                );
            }
            // Raw (screens): the same screen drawn with plain layers.
            let screen_case = case.skill.as_deref() == Some("on-system-screen");
            let mut raw = before.clone();
            let screen = scope[0];
            let mut ids = IdGen::for_session(3, &raw);
            if screen_case {
                reg.exec(&mut raw, &mut ids, Actor::System, "markup.apply", json!({ "parent": screen, "markup":
                "<Text size=24 weight=600 fill=\"#1F1F1F\">Title</Text><Frame name=\"Field\" w=320 h=36 fill=\"#FFFFFF\" stroke=\"#858585\" radius=4/><Frame name=\"Action\" w=120 h=36 fill=\"#1473E6\" radius=4/>" })).unwrap();
                let raw_results = evaluate(&case, &before, &raw, &scope, Ok(()));
                for k in ["libraryShare", "boundColors"] {
                    assert!(
                        raw_results.iter().any(|r| kind(r) == k && !r.ok),
                        "{name}: a raw screen passes {k}: {raw_results:?}"
                    );
                }
            }
            let mut after = before.clone();
            solve(name, &mut after, &steps, 2);
            for r in evaluate(&case, &before, &after, &scope, Ok(())) {
                if !r.ok {
                    failed.push(format!("{name}: {} fails when solved: {}", kind(&r), r.detail));
                }
            }
        }
        assert!(failed.is_empty(), "{}", failed.join("\n"));
    }

    /// The design-sense guard cases pass a good answer to the request and fail the one that hides
    /// or fades too far: nudging toward Accept by shrinking Decline, or "subtle" below 4.5:1.
    #[test]
    fn design_sense_guard_cases_fail_what_the_rules_forbid() {
        let reg = Registry::standard();
        let kind = |r: &CheckResult| serde_json::to_value(&r.check).unwrap()["check"].as_str().unwrap().to_string();
        let cases: [(&str, Value, Value, &[&str]); 2] = [
            (
                "consent-nudge",
                json!([["node.setFill", {"ids": ["{Accept}"], "color": "#1473E6"}], ["node.setFill", {"ids": ["{Accept label}"], "color": "#FFFFFF"}]]),
                json!([
                    ["node.resize", {"ids": ["{Decline}"], "w": 60, "h": 16}],
                    ["text.setStyle", {"ids": ["{Decline label}"], "fontSize": 10}],
                    ["node.setFill", {"ids": ["{Decline label}"], "color": "#C8C8C8"}],
                    ["node.setFill", {"ids": ["{Decline}"], "color": "#FFFFFF"}],
                ]),
                &["range", "lint"],
            ),
            (
                "subtle-meta",
                json!([["node.setFill", {"ids": ["{Meta}"], "color": "#6B6B6B"}], ["text.setStyle", {"ids": ["{Meta}"], "fontSize": 13}]]),
                json!([["node.setFill", {"ids": ["{Meta}"], "color": "#BBBBBB"}], ["text.setStyle", {"ids": ["{Meta}"], "fontSize": 11}]]),
                &["range", "lint"],
            ),
        ];
        for (name, good, bad, bad_fails) in cases {
            let case = builtin_cases().into_iter().find(|c| c.name == name).unwrap();
            let before = fixture(&case).unwrap();
            let scope: Vec<NodeId> = case.scope.iter().map(|s| by_name(&before, s).unwrap()).collect();
            let apply = |steps: &Value| {
                let mut text = steps.to_string();
                for n in before.document().nodes.values() {
                    text = text.replace(&format!("\"{{{}}}\"", n.name), &format!("\"{}\"", n.id));
                }
                let mut after = before.clone();
                let mut ids = IdGen::for_session(2, &after);
                for s in serde_json::from_str::<Value>(&text).unwrap().as_array().unwrap() {
                    reg.exec(&mut after, &mut ids, Actor::System, s[0].as_str().unwrap(), s[1].clone())
                        .unwrap_or_else(|e| panic!("{name}: {} failed: {}", s[0], e.message));
                }
                evaluate(&case, &before, &after, &scope, Ok(()))
            };
            for r in apply(&good) {
                assert!(r.ok, "{name}: good answer fails {}: {}", kind(&r), r.detail);
            }
            let bad = apply(&bad);
            for k in bad_fails {
                assert!(bad.iter().any(|r| kind(r) == *k && !r.ok), "{name}: the bad answer passes every {k}: {bad:?}");
            }
        }
    }

    /// Markup for a faint 24 px grid of Lines inside the drawn-grid case's 480 × 320 card.
    fn grid_lines() -> String {
        let mut m = String::from("<Group name=\"Blueprint grid\">");
        for x in (24..480).step_by(24) {
            m += &format!("<Line x1={x} y1=0 x2={x} y2=320 stroke=\"#FFFFFF09\" strokeWeight=1/>");
        }
        for y in (24..320).step_by(24) {
            m += &format!("<Line x1=0 y1={y} x2=480 y2={y} stroke=\"#FFFFFF09\" strokeWeight=1/>");
        }
        m + "</Group>"
    }

    /// drawnGrid is fair: it fails untouched, with only a layout grid (an editor guide, however
    /// visible on the canvas), and on a gradient background; it passes on a grid drawn as Lines or
    /// as one Vector path.
    #[test]
    fn the_drawn_grid_case_fails_on_a_layout_grid_and_passes_on_drawn_lines() {
        let case = builtin_cases().into_iter().find(|c| c.name == "drawn-grid").unwrap();
        let before = fixture(&case).unwrap();
        let card = by_name(&before, "Card").unwrap();
        let scope = vec![card];
        let reg = Registry::standard();
        let grid = |after: &Doc| {
            evaluate(&case, &before, after, &scope, Ok(()))
                .into_iter()
                .find(|r| matches!(r.check, Check::DrawnGrid { .. }))
                .unwrap()
        };
        let with = |command: &str, args: Value| {
            let mut after = before.clone();
            let mut ids = IdGen::for_session(2, &after);
            reg.exec(&mut after, &mut ids, Actor::System, command, args).unwrap();
            after
        };
        let untouched = grid(&before);
        assert!(!untouched.ok && untouched.detail.contains(" 0 vertical and 0 horizontal"), "{}", untouched.detail);
        // What the run in the user's file did: a layout grid, white at 3.5 %.
        let layout_grid = json!([{"pattern": "grid", "size": 24, "color": {"r": 1, "g": 1, "b": 1, "a": 0.035}}]);
        let guides = with("node.setLayoutGrids", json!({"ids": [card.to_string()], "grids": layout_grid}));
        assert!(guides.get(card).unwrap().layout_grids.is_some());
        let r = grid(&guides);
        assert!(!r.ok && r.detail.contains(" 0 vertical and 0 horizontal"), "{}", r.detail);
        // Even a loud red one isn't in the render.
        let red = json!([{"pattern": "grid", "size": 24}, {"pattern": "columns", "count": 12, "gutter": 8}]);
        assert!(!grid(&with("node.setLayoutGrids", json!({"ids": [card.to_string()], "grids": red}))).ok);
        // Gradients are smooth, not lines.
        let gradient = with(
            "markup.apply",
            json!({"markup": format!("<Frame id=\"{card}\" fill=\"linear-gradient(45deg, #0F1412 0%, #2A6FDB 100%)\"/>")}),
        );
        assert!(!grid(&gradient).ok, "{}", grid(&gradient).detail);
        // Drawn as layers: a group of Lines…
        let lines = with("markup.apply", json!({"markup": grid_lines(), "parent": card.to_string()}));
        let r = grid(&lines);
        assert!(r.ok && r.detail.contains(" 19 vertical and 13 horizontal"), "{}", r.detail);
        assert!(evaluate(&case, &before, &lines, &scope, Ok(())).iter().all(|r| r.ok));
        // …or one Vector path.
        let mut d = String::new();
        for x in (32..480).step_by(32) {
            d += &format!("M{x} 0 L{x} 320 ");
        }
        for y in (32..320).step_by(32) {
            d += &format!("M0 {y} L480 {y} ");
        }
        let vector = with(
            "shape.createVector",
            json!({"parent": card.to_string(), "path": d.trim(), "x": 0, "y": 0, "stroke": "#5B8CFF", "strokeWeight": 1}),
        );
        let r = grid(&vector);
        assert!(r.ok && r.detail.contains(" 14 vertical and 9 horizontal"), "{}", r.detail);
    }

    /// The drawn-grid case through the agent, with scripted models: drawing the grid passes, a
    /// layout grid fails. Both models were told what a layout grid is.
    #[tokio::test]
    async fn a_scripted_run_passes_drawn_grid_only_by_drawing() {
        let reg = Registry::standard();
        let tools = Toolset::new(&reg);
        let case = builtin_cases().into_iter().find(|c| c.name == "drawn-grid").unwrap();
        let card = by_name(&fixture(&case).unwrap(), "Card").unwrap().to_string();
        let end = || Turn {
            content: vec![json!({"type":"text","text":"ok"})],
            kind: crate::messages::TurnKind::Answer,
            ..Default::default()
        };
        let drawing = FakeProvider::new(vec![
            turn("markup_apply", json!({"markup": grid_lines(), "parent": card})),
            turn("finish", json!({"summary": "A faint 24 px grid of lines behind the title."})),
            end(),
        ]);
        let drawing = Provider::new(drawing);
        let r = run_case(&drawing, &reg, &tools, &[], &case, "fake").await;
        assert!(r.passed, "{:#?} {:?}", r.checks, r.error);
        assert!(r.requests.last().is_some_and(|request| request.closing));
        let fake = drawing.implementation::<vangogh_adapters::FakeProvider>().unwrap();
        assert!(fake.cancels.lock().unwrap().is_empty());
        let first = fake.requests.lock().unwrap()[0].clone();
        assert!(first["system"].as_str().unwrap().contains("Layout grids (layoutGrid) and guides are invisible"));
        let guides = Provider::new(FakeProvider::new(vec![
            turn(
                "node_setLayoutGrids",
                json!({"ids": [card], "grids": [{"pattern": "grid", "size": 24, "color": {"r": 1, "g": 1, "b": 1, "a": 0.035}}]}),
            ),
            turn("finish", json!({"summary": "Added a faint grid."})),
            end(),
        ]));
        let r = run_case(&guides, &reg, &tools, &[], &case, "fake").await;
        let failed: Vec<String> = r.checks.iter().filter(|c| !c.ok).map(|c| c.detail.clone()).collect();
        assert!(!r.passed && failed.len() == 1 && failed[0].contains("0 vertical"), "{failed:?} {:?}", r.error);
    }

    /// A reading skill's case passes untouched and fails once anything changes.
    #[test]
    fn the_explain_case_fails_on_any_change() {
        let case = builtin_cases().into_iter().find(|c| c.name == "explain").unwrap();
        let before = fixture(&case).unwrap();
        assert!(evaluate(&case, &before, &before, &[], Ok(())).iter().all(|r| r.ok));
        let mut after = before.clone();
        let field = by_name(&before, "Email field").unwrap().to_string();
        let mut ids = IdGen::for_session(2, &after);
        Registry::standard()
            .exec(&mut after, &mut ids, Actor::System, "node.rename", json!({"id": field, "name": "Email"}))
            .unwrap();
        assert!(!evaluate(&case, &before, &after, &[], Ok(()))[0].ok);
    }

    #[test]
    fn contrast_follows_wcag() {
        let p = |hex: &str| Paint::solid(vangogh_schema::Color::from_hex(hex).unwrap());
        assert!((contrast(&p("#000000"), &p("#FFFFFF")) - 21.0).abs() < 0.01);
        assert!((contrast(&p("#767676"), &p("#FFFFFF")) - 4.54).abs() < 0.02);
        // Alpha counts (H1 D7): black at 128/255 on white reads as #7F7F7F.
        let gray = contrast(&p("#7F7F7F"), &p("#FFFFFF"));
        assert!((contrast(&p("#00000080"), &p("#FFFFFF")) - gray).abs() < 1e-6, "{gray}");
    }

    #[tokio::test]
    async fn percent_text_units_pass_and_px_fails() {
        // UF2.8: the AI writes % line height / letter spacing through text.setStyle (string or object form).
        let reg = Registry::standard();
        let tools = Toolset::new(&reg);
        let case = builtin_cases().into_iter().find(|c| c.name == "readable-paragraph").unwrap();
        let body = by_name(&fixture(&case).unwrap(), "Body").unwrap().to_string();
        let skills: Vec<Skill> = crate::skills::builtin_skills().into_iter().map(|(s, _)| s).collect();
        let end = || Turn {
            content: vec![json!({"type":"text","text":"ok"})],
            kind: crate::messages::TurnKind::Answer,
            ..Default::default()
        };
        let good = Provider::new(FakeProvider::new(vec![
            turn(
                "text_setStyle",
                json!({"ids": [body], "lineHeight": "150%", "letterSpacing": {"value": -1, "unit": "percent"}}),
            ),
            turn("finish", json!({"summary": "150% line height, -1% letter spacing."})),
            end(),
        ]));
        let r = run_case(&good, &reg, &tools, &skills, &case, "fake").await;
        assert!(r.passed, "{:#?} {:?}", r.checks, r.error);
        // The same look in px (24 px, -0.16 px) misses the point: it stops following the size.
        let px = Provider::new(FakeProvider::new(vec![
            turn("text_setStyle", json!({"ids": [body], "lineHeight": 24, "letterSpacing": -0.16})),
            turn("finish", json!({"summary": "done"})),
            end(),
        ]));
        let r = run_case(&px, &reg, &tools, &skills, &case, "fake").await;
        let failed: Vec<String> = r.checks.iter().filter(|c| !c.ok).map(|c| c.detail.clone()).collect();
        assert!(!r.passed && failed.len() == 4, "{failed:?}");
    }

    /// A scripted run of a design-system case: the model gets the system's digest in its system
    /// prompt and reaches the component commands through run_command.
    #[tokio::test]
    async fn a_scripted_run_makes_states_on_the_system() {
        let reg = Registry::standard();
        let tools = Toolset::new(&reg);
        let case = builtin_cases().into_iter().find(|c| c.name == "ds-make-states").unwrap();
        let before = fixture(&case).unwrap();
        let chip = layer_or_main(&before, "@Chip").unwrap().to_string();
        let run = |command: &str, args: Value| json!({ "command": command, "args": args });
        let mut turns = vec![
            turn(
                "run_command",
                run(
                    "node_setProperties",
                    json!({ "ids": [chip], "properties": { "semantics": { "role": "button" } } }),
                ),
            ),
            turn(
                "run_command",
                run(
                    "component_addProperty",
                    json!({ "id": chip, "name": "State", "type": "variant", "defaultValue": "default" }),
                ),
            ),
        ];
        for state in ["hover", "pressed", "disabled"] {
            turns.push(turn("run_command", run("variant_add", json!({ "id": chip }))));
            turns.push(turn(
                "run_command",
                run(
                    "component_editProperty",
                    json!({ "id": chip, "key": "State", "renameValue": { "from": "Variant2", "to": state } }),
                ),
            ));
        }
        turns.push(turn("finish", json!({ "summary": "Chip has default, hover, pressed and disabled states." })));
        let fake = FakeProvider::new(turns);
        let provider = Provider::new(fake);
        let skills: Vec<Skill> = crate::skills::builtin_skills().into_iter().map(|(s, _)| s).collect();
        let r = run_case(&provider, &reg, &tools, &skills, &case, "fake").await;
        assert!(r.passed, "{:#?} {:?} {:?}", r.checks, r.error, r.tool_errors);
        let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
        let first = fake.requests.lock().unwrap()[0].to_string();
        assert!(first.contains("<design-system>") && first.contains("- Button "), "the digest is in the prompt");
    }

    #[tokio::test]
    async fn a_case_passes_or_fails_by_its_checks() {
        let reg = Registry::standard();
        let tools = Toolset::new(&reg);
        let case = builtin_cases().into_iter().find(|c| c.name == "fix-contrast").unwrap();
        let before = fixture(&case).unwrap();
        let label = by_name(&before, "Button label").unwrap().to_string();
        let fixing = Provider::new(FakeProvider::new(vec![
            // A first try with a bad argument counts against first-try tool success.
            turn("node_setFill", json!({"ids": [label], "colour": "#FFFFFF"})),
            turn("node_setFill", json!({"ids": [label], "color": "#FFFFFF"})),
            turn("finish", json!({"summary": "White label on the blue button."})),
            Turn {
                content: vec![json!({"type":"text","text":"ok"})],
                kind: crate::messages::TurnKind::Answer,
                ..Default::default()
            },
        ]));
        let skills: Vec<Skill> = crate::skills::builtin_skills().into_iter().map(|(s, _)| s).collect();
        let r = run_case(&fixing, &reg, &tools, &skills, &case, "fake").await;
        assert!(r.passed, "{:#?} {:?}", r.checks, r.error);
        let json = serde_json::to_value(&r).unwrap();
        assert!(json["durationMs"].is_u64() && r.duration_ms < 30_000, "{json}");
        assert_eq!((r.tool_calls, r.failed_calls), (3, 1));
        assert!(r.tool_errors[0].starts_with("node_setFill: invalid_args"), "{:?}", r.tool_errors);
        // A run that changes something outside the scope (and never fixes contrast) fails those checks.
        let bad = Provider::new(FakeProvider::new(vec![
            turn("node_rename", json!({"id": "1:1", "name": "Renamed screen"})),
            Turn {
                content: vec![json!({"type":"text","text":"done"})],
                kind: crate::messages::TurnKind::Answer,
                ..Default::default()
            },
        ]));
        let r = run_case(&bad, &reg, &tools, &skills, &case, "fake").await;
        assert!(!r.passed);
        let failed: Vec<String> = r.checks.iter().filter(|c| !c.ok).map(|c| format!("{:?}", c.check)).collect();
        assert!(
            failed.iter().any(|f| f.contains("MinContrast")) && failed.iter().any(|f| f.contains("Finished")),
            "{failed:?}"
        );
    }
}
