//! Verify before show (docs/PLAN-P5-P6.md D32; seeded by S4.6b): what a run's draft does to the
//! design lint, computed when the run concludes and shown on its review card as honest numbers.
//!
//! The **lint delta** compares the same screens on both sides of an edit
//! ([`vangogh_lint::Linter::compare`]). Include every staged op, including
//! derived geometry and the original parents of deleted and moved layers.
//! A change can expose an unrelated sibling or affect its backdrop, even
//! outside the edited layer's layout box. A finding the draft adds is **new**, one it
//! removes is **fixed**. Worsening text clipping or contrast counts as a regression.
//! Changed advisory measurements alone do not. Disabled hints are silenced on both sides.
//!
//! In a file with a design system, the record also says how the draft uses it ([`SystemCheck`]):
//! on the screens it changed, the share of layers that come from components and of colours bound
//! to variables, before and after; the colours it leaves unbound (each with the `variable.bind`
//! that fixes it when one variable has exactly that colour), new detached copies of components,
//! and new contrast failures. Numbers only: nothing is fixed without the person (Decision Kit).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use ts_rs::TS;
use vangogh_doc::{Doc, Op};
use vangogh_lint::{Config, Finding, Report};
use vangogh_schema::NodeId;

use crate::skills::DesignSenseConfig;

pub(crate) mod evidence;

/// One fact about an actual design reference. Source availability is checked
/// by the host, independently of whether a local definition still renders.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SystemEvidence {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub library: Option<(String, u32)>,
}

/// What verifying a draft found (shown with the suggestion before anyone accepts it).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Verification {
    /// Stable identity of the checked base and derived edits.
    /// Legacy reports lack this stamp and cannot authorize a later automatic commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub stamp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub rules_stamp: Option<String>,
    /// Layout, font availability and pixels depend on the matching renderer resources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub font_revision: Option<String>,
    pub lint: LintDelta,
    /// How the draft uses the file's design system; absent when the file has none (no
    /// variables, styles or components) or the draft changed no screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub system: Option<SystemCheck>,
}

/// The design-system part of a draft's verification (D32): measured on the screens the draft
/// changed, before and after it ([`vangogh_lint::ds_metrics`]: the Phase 5 exit's measures).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SystemCheck {
    /// The screens (top-level frames) that hold what the draft changed.
    pub screens: Vec<NodeId>,
    /// References in the affected design, sampled at verification time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[ts(optional, as = "Option<Vec<SystemEvidence>>")]
    pub evidence: Vec<SystemEvidence>,
    /// New contrast failures (`contrast/*` findings the draft adds; they are among
    /// [`LintDelta::new`] with their fixes).
    pub contrast: usize,
    /// Solid colours the draft leaves unbound that weren't there before: the first
    /// [`MAX_LISTED`], each with its fix when one variable has exactly that colour.
    pub unbound: Vec<UnboundColor>,
    /// All of them.
    pub unbound_count: usize,
    /// Frames the draft leaves as detached copies of a component (new ones), with the main.
    pub detached: Vec<DetachedCopy>,
    /// Share of the screens' visible leaf layers that come from components, before → after.
    pub component_share: Shares,
    /// Share of the screens' solid colours bound to variables or styles, before → after.
    pub bound_colors: Shares,
}

/// A solid colour not bound to the design system.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UnboundColor {
    pub node_id: NodeId,
    /// `fills.0.color`, `strokes.1.color`, `text.runs.2.fills.0.color`…
    pub property: String,
    /// `#RRGGBB(AA)`.
    pub color: String,
    /// `variable.bind` to the variable with exactly this colour (offered here, in the layer's
    /// modes), when there is one; none when no variable has it or several do.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fix: Option<vangogh_lint::SuggestedFix>,
}

/// A frame that copies a component's layers instead of being its instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DetachedCopy {
    pub node_id: NodeId,
    /// The main component it copies (place an instance of it instead).
    pub component: NodeId,
}

/// A share (0–1) before and after the draft.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Shares {
    pub before: f64,
    pub after: f64,
}

/// The design lint on what a draft changed, before vs after it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LintDelta {
    /// Findings the draft introduces, in paint order: the first [`MAX_LISTED`] (the counts
    /// below are complete). Hints are `info` findings with `data.skillRule`.
    pub new: Vec<Finding>,
    /// New problems (warning or error findings that aren't hints), all of them.
    pub issues: usize,
    /// New design-sense hints, all of them.
    pub hints: usize,
    /// New notes (info findings that aren't hints), all of them: worth a look, not problems
    /// (e.g. a contrast that can't be verified, a default layer name).
    pub notes: usize,
    /// Findings on the changed layers that the draft resolves.
    pub fixed: usize,
    /// Layers the draft created or modified (what was checked).
    pub layers: usize,
}

/// Missing resources need a human choice. Retrying finish or silently
/// changing the authored family cannot make an absent font available.
pub fn blocking(f: &Finding) -> bool {
    needs_repair(f) || (crate::fonts::missing_resource(f) && f.severity >= vangogh_lint::Severity::Warning)
}

/// An error, or a warning from a rule that holds `finish` as warnings go. A
/// project that lowers such a rule to info has said it only informs. Author
/// feedback never holds, whatever its severity.
pub(crate) fn needs_repair(f: &Finding) -> bool {
    hint_rule(f).is_none()
        && !vangogh_lint::author_feedback(&f.rule)
        && match f.severity {
            vangogh_lint::Severity::Error => true,
            vangogh_lint::Severity::Warning => crate::agent::FINISH_BLOCKING_WARNINGS.contains(&f.rule.as_str()),
            _ => false,
        }
}

/// Most new findings a delta lists (it travels with the run: wire, drafts, sessions, run log).
pub const MAX_LISTED: usize = 50;

/// Every layer `ops` create or modify, as ids that exist in `before` or after them: each op's
/// layer, a created layer's parent, and the old parent of what is deleted or moved away (its
/// children changed).
pub fn changed_layers(before: &Doc, ops: &[Op]) -> Vec<NodeId> {
    let mut out = BTreeSet::new();
    for op in ops {
        match op {
            Op::Create { node } => {
                out.insert(node.id);
                out.extend(node.parent);
            }
            Op::Set { id, .. } => {
                out.insert(*id);
            }
            Op::Move { id, parent, .. } => {
                out.extend([*id, *parent]);
                out.extend(before.get(*id).and_then(|n| n.parent));
            }
            Op::Delete { id } => {
                out.insert(*id);
                out.extend(before.get(*id).and_then(|n| n.parent));
            }
        }
    }
    out.into_iter().collect()
}

/// Drop the hints whose design-sense rule (`data.skillRule`) the project turned off, and
/// recount the summary.
pub fn silence_off_hints(report: &mut Report, rules: &DesignSenseConfig) {
    if rules.off.is_empty() {
        return;
    }
    let before = report.findings.len();
    report.findings.retain(|f| !hint_rule(f).is_some_and(|r| rules.is_off(r)));
    if report.findings.len() != before {
        report.summary = vangogh_lint::finding::Summary::of(&report.findings, report.summary.nodes_checked);
    }
}

/// The design-sense rule a finding implements, if it is a hint.
pub fn hint_rule(f: &Finding) -> Option<&str> {
    f.data.get("skillRule").and_then(serde_json::Value::as_str)
}

fn digest(value: impl Serialize) -> Option<String> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, &value).ok()?;
    Some(format!("{:x}", hash.finalize()))
}

pub(crate) fn rules_stamp(config: &Config, rules: &DesignSenseConfig) -> Option<String> {
    digest((config, rules))
}

// A positive statement that neither side uses text. A missing revision in a
// legacy report carries no such evidence.
const NO_TEXT: &str = "no-text";

impl Verification {
    pub fn fonts_current(&self) -> bool {
        self.fonts_match(vangogh_render::fonts::generation())
    }
    pub fn fonts_match(&self, generation: u64) -> bool {
        self.font_revision.as_deref().is_some_and(|r| {
            r == NO_TEXT || (generation == vangogh_render::fonts::generation() && r == crate::fonts::revision())
        })
    }
    pub fn covers(&self, version: u64, ops: &[Op]) -> bool {
        self.matches_stamp(vangogh_doc::Draft::stamp_for(version, ops).as_deref())
    }
    pub(crate) fn matches_stamp(&self, stamp: Option<&str>) -> bool {
        self.fonts_current() && self.stamp.is_some() && self.stamp.as_deref() == stamp
    }
    pub fn uses(&self, config: &Config, rules: &DesignSenseConfig) -> bool {
        self.rules_stamp.is_some() && self.rules_stamp == rules_stamp(config, rules)
    }
}

/// Compare only measurements with a defined direction of harm. Changes to
/// wording, colors, or advisory line lengths are not evidence of a regression.
fn worsened(old: &Finding, new: &Finding) -> bool {
    let (a, b) = (&old.data, &new.data);
    match new.rule.as_str() {
        "contrast/text" => {
            let deficit = |v: &serde_json::Value| Some(v["required"].as_f64()? - v["ratio"].as_f64()?);
            matches!((deficit(a),deficit(b)),(Some(was),Some(now)) if now > was)
                || b["failingRanges"].as_u64().unwrap_or(1) > a["failingRanges"].as_u64().unwrap_or(1)
        }
        "typography/missing-glyphs" => {
            let previous: BTreeSet<_> =
                a["missingGlyphs"].as_array().into_iter().flatten().filter_map(serde_json::Value::as_str).collect();
            b["missingGlyphs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
                .any(|code| !previous.contains(code))
        }
        "structure/text-overflow" => {
            (b["hidden"] == true && a["hidden"] != true)
                || b["overflow"].as_object().is_some_and(|sides| {
                    sides.iter().any(|(side, px)| {
                        px.as_f64().unwrap_or_default() > a["overflow"][side].as_f64().unwrap_or_default() + 0.5
                    })
                })
        }
        _ => false,
    }
}

/// Match one for one, including repeated findings on the same layer. A
/// regression consumes its baseline without also reporting a spurious fix.
pub(crate) fn delta<'a>(before: &[Finding], after: &'a [Finding]) -> (Vec<&'a Finding>, usize) {
    fn key(f: &Finding) -> (&str, NodeId, bool, Option<&str>) {
        (
            &f.rule,
            f.node_id,
            blocking(f),
            f.data
                .get("clippedBy")
                .or_else(|| f.data.get("missingFamily"))
                .or_else(|| f.data.get("endpoint"))
                .and_then(serde_json::Value::as_str),
        )
    }
    let mut prior = HashMap::new();
    for f in before {
        prior.entry(key(f)).or_insert_with(Vec::new).push(f);
    }
    let new = after
        .iter()
        .filter(|f| match prior.get_mut(&key(f)).and_then(Vec::pop) {
            Some(previous) => worsened(previous, f),
            None => true,
        })
        .collect();
    (new, prior.values().map(Vec::len).sum())
}

/// Full results for the gate, before sampling the receipt for storage.
pub(crate) struct Changes {
    changed: Vec<NodeId>,
    pub was: Vec<Finding>,
    pub now: Vec<Finding>,
}

pub(crate) fn changes(
    before: &Doc,
    after: &Doc,
    ops: &[Op],
    config: &Config,
    rules: &DesignSenseConfig,
    pending: Option<&mut vangogh_lint::Rechecks>,
) -> Changes {
    let changed = changed_layers(before, ops);
    let (mut was, mut now) =
        vangogh_lint::Linter::standard().compare(before, after, &changed, config, &crate::lint::LintProvider, pending);
    silence_off_hints(&mut was, rules);
    silence_off_hints(&mut now, rules);
    Changes { changed, was: was.findings, now: now.findings }
}

/// The lint delta of `ops` (a draft's staged ops) taking `before` to `after`,
/// for the person who reviews it: without author feedback.
pub fn verify(before: &Doc, after: &Doc, ops: &[Op], config: &Config, rules: &DesignSenseConfig) -> Verification {
    if ops.is_empty() {
        return Verification::default();
    }
    let uses_text = |doc: &Doc| doc.refs().any(|(key, _)| matches!(key, vangogh_doc::Ref::Font(_)));
    let font_revision =
        Some(if uses_text(before) || uses_text(after) { crate::fonts::revision() } else { NO_TEXT.to_owned() });
    let Changes { changed, was, now } = changes(before, after, ops, &config.for_review(), rules, None);
    let system = system_check(before, after, &changed, &now);
    let (new, fixed) = delta(&was, &now);
    let mut new: Vec<_> = new.into_iter().cloned().collect();
    let hints = new.iter().filter(|f| hint_rule(f).is_some()).count();
    let issues = new.iter().filter(|f| hint_rule(f).is_none() && f.severity >= vangogh_lint::Severity::Warning).count();
    let notes = new.len() - hints - issues;
    let contrast = new.iter().filter(|f| f.rule.starts_with("contrast/")).count();
    // The wire sample is bounded, the acceptance decision is not. Put every
    // blocking class ahead of advisory results before sampling.
    if new.len() > MAX_LISTED {
        new.sort_by_key(|finding| !blocking(finding));
        new.truncate(MAX_LISTED);
    }
    for f in &mut new {
        vangogh_lint::rules::MissingGlyphs::compact(&mut f.data);
    }
    let system = system.map(|s| SystemCheck { contrast, ..s });
    Verification {
        stamp: vangogh_doc::Draft::stamp_for(before.version(), ops),
        font_revision,
        rules_stamp: rules_stamp(config, rules),
        lint: LintDelta { new, issues, hints, notes, fixed, layers: changed.len() },
        system,
    }
}

/// Whether `doc` has a design system: variables, styles or components.
fn has_system(doc: &Doc) -> bool {
    doc.definitions().is_some_and(|d| !doc.children(d).is_empty()) || !crate::ds::mains(doc, None).is_empty()
}

/// The top-level frames (screens and plain frames on a page) holding `ids`, in id order.
fn screens_of(doc: &Doc, ids: &[NodeId]) -> Vec<NodeId> {
    let mut out = BTreeSet::new();
    for id in ids {
        let top = std::iter::once(*id).chain(doc.ancestors(*id)).find(|a| {
            doc.get(*a)
                .and_then(|n| n.parent)
                .and_then(|p| doc.get(p))
                .is_some_and(|p| p.kind == vangogh_schema::NodeKind::Page)
        });
        if let Some(t) = top.filter(|t| doc.get(*t).is_some_and(|n| n.kind.is_frame_like())) {
            out.insert(t);
        }
    }
    out.into_iter().collect()
}

/// The design-system measures of the screens `changed` touches, before and after (contrast is
/// filled in from the lint delta). `now`: the lint findings on the changed layers after.
fn system_check(before: &Doc, after: &Doc, changed: &[NodeId], now: &[Finding]) -> Option<SystemCheck> {
    if !has_system(after) {
        return None;
    }
    let screens = screens_of(after, changed);
    if screens.is_empty() {
        return None;
    }
    let was: Vec<NodeId> = screens.iter().copied().filter(|s| before.get(*s).is_some()).collect();
    let (m0, m1) = (vangogh_lint::ds_metrics(before, Some(&was)), vangogh_lint::ds_metrics(after, Some(&screens)));
    let old: BTreeSet<(NodeId, &str)> = m0.unbound_paints.iter().map(|u| (u.node_id, u.property.as_str())).collect();
    let fresh: Vec<&vangogh_lint::UnboundPaint> =
        m1.unbound_paints.iter().filter(|u| !old.contains(&(u.node_id, u.property.as_str()))).collect();
    let unbound = fresh
        .iter()
        .take(MAX_LISTED)
        .map(|u| {
            let fix = now
                .iter()
                .find(|f| {
                    f.rule == "consistency/unbound-color"
                        && f.node_id == u.node_id
                        && f.data.get("property").and_then(serde_json::Value::as_str) == Some(u.property.as_str())
                })
                .and_then(|f| f.fix.clone())
                .filter(|x| x.command == "variable.bind");
            UnboundColor { node_id: u.node_id, property: u.property.clone(), color: paint_hex(after, u), fix }
        })
        .collect();
    let was_detached: BTreeSet<NodeId> = m0.detached_layers.iter().copied().collect();
    let detached = m1
        .detached_layers
        .iter()
        .filter(|d| !was_detached.contains(d))
        .map(|d| DetachedCopy {
            node_id: *d,
            component: now
                .iter()
                .find(|f| f.rule == "consistency/detached-instance" && f.node_id == *d)
                .and_then(|f| f.data.get("component").and_then(|c| serde_json::from_value(c.clone()).ok()))
                .unwrap_or(*d),
        })
        .collect();
    Some(SystemCheck {
        evidence: evidence::collect(after, &screens, Some((before, changed))),
        screens,
        contrast: 0,
        unbound,
        unbound_count: fresh.len(),
        detached,
        component_share: Shares { before: m0.component_share(), after: m1.component_share() },
        bound_colors: Shares { before: m0.bound_color_share(), after: m1.bound_color_share() },
    })
}

/// The colour of an unbound paint, as hex.
fn paint_hex(doc: &Doc, u: &vangogh_lint::UnboundPaint) -> String {
    let n = doc.get(u.node_id);
    let paint = n.and_then(|n| {
        let mut parts = u.property.split('.');
        let num = |p: Option<&str>| p.and_then(|i| i.parse::<usize>().ok());
        match parts.next() {
            Some("fills") => n.fills.get(num(parts.next())?),
            Some("strokes") => n.strokes.get(num(parts.next())?),
            // text.runs.R.fills.P.color
            Some("text") if parts.next() == Some("runs") => {
                let run = n.text.as_ref()?.runs.get(num(parts.next())?)?;
                parts.next();
                run.style.fills.as_ref()?.get(num(parts.next())?)
            }
            _ => None,
        }
    });
    match paint {
        Some(p) => p.representative_color().to_hex(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skills::RuleNote;
    use serde_json::json;
    use vangogh_commands::Registry;
    use vangogh_doc::{Actor, Draft, IdGen, Transaction};

    fn exec(doc: &mut Doc, command: &str, args: serde_json::Value) {
        let mut ids = IdGen::for_session(1, doc);
        Registry::standard().exec(doc, &mut ids, Actor::System, command, args).unwrap();
    }

    /// A desktop screen (1:1) with a narrow paragraph (1:2) and a faint caption (1:3).
    fn doc() -> Doc {
        let mut doc = Doc::new_with_page("Page 1");
        let body = "Reading is easier when lines are not too long. ".repeat(12);
        let markup = format!(
            "<Screen name=\"Article\" device=\"desktop\"><Text name=\"Body\" x=40 y=40 w=480 size=17 resize=\"autoHeight\" fill=\"#111111\">{body}</Text><Text name=\"Caption\" x=40 y=600 size=14 fill=\"#E5E5E5\">Faint caption</Text></Screen>"
        );
        exec(&mut doc, "markup.apply", json!({ "markup": markup }));
        doc
    }

    fn id(s: &str) -> NodeId {
        s.parse().unwrap()
    }

    /// A draft of one command on `doc`.
    fn draft(doc: &Doc, command: &str, args: serde_json::Value) -> Draft {
        let mut d = Draft::new(doc);
        let mut ids = IdGen::for_session(2, doc);
        let planned = {
            let mut ctx = vangogh_commands::CommandCtx::new(d.view(), &mut ids, Actor::System);
            Registry::standard().plan(&mut ctx, command, args).unwrap()
        };
        d.apply(planned.tx).unwrap();
        d
    }

    #[test]
    fn a_wider_column_is_one_new_hint_and_a_fixed_contrast_counts() {
        let doc = doc();
        let ok = verify(&doc, &doc, &[], &Config::default(), &DesignSenseConfig::default());
        assert_eq!(ok, Verification::default(), "nothing changed, nothing checked");

        // Widen the body to 1000 px: far past 75 characters per line.
        let d = draft(&doc, "node.resize", json!({ "ids": ["1:2"], "w": 1000 }));
        let v = verify(&doc, d.view(), d.staged_ops(), &Config::default(), &DesignSenseConfig::default());
        assert_eq!(v.lint.new.len(), 1, "{:#?}", v.lint.new);
        let hint = &v.lint.new[0];
        assert_eq!((hint.rule.as_str(), hint.node_id), ("reading/measure", id("1:2")));
        assert_eq!(hint_rule(hint), Some("read-measure"));
        assert!(hint.data["charsPerLine"].as_f64().unwrap() > 75.0, "{}", hint.data);
        assert_eq!((v.lint.issues, v.lint.hints, v.lint.notes, v.lint.fixed), (0, 1, 0, 0));
        assert!(v.lint.layers >= 1);

        // The same hint, silenced by the project's design-sense settings.
        let off = DesignSenseConfig {
            off: vec![RuleNote {
                rule: "read-measure".into(),
                note: "long lines are fine here".into(),
                date: "".into(),
            }],
            kept: vec![],
        };
        let quiet = verify(&doc, d.view(), d.staged_ops(), &Config::default(), &off);
        assert!(quiet.lint.new.is_empty(), "{:#?}", quiet.lint.new);

        // Darkening the faint caption fixes its contrast error and adds nothing.
        let d = draft(&doc, "node.setFill", json!({ "ids": ["1:3"], "color": "#555555" }));
        let v = verify(&doc, d.view(), d.staged_ops(), &Config::default(), &DesignSenseConfig::default());
        assert!(v.lint.new.is_empty(), "{:#?}", v.lint.new);
        assert_eq!(v.lint.fixed, 1);
    }

    #[test]
    fn a_contrast_that_cant_be_verified_is_a_note_not_an_issue() {
        // A main component with a solid fill behind its label: its contrast is checked here.
        let mut doc = Doc::new_with_page("Page 1");
        exec(
            &mut doc,
            "markup.apply",
            json!({ "markup": "<Frame name=\"Chip\" x=0 y=0 w=120 h=32 fill=\"#FFFFFF\"><Text name=\"Label\" x=8 y=8 size=14 fill=\"#111111\">Design</Text></Frame>" }),
        );
        let frame = *doc.document().nodes.keys().find(|k| doc.get(**k).is_some_and(|n| n.name == "Chip")).unwrap();
        exec(&mut doc, "component.create", json!({ "ids": [frame.to_string()] }));
        let chip = crate::ds::mains(&doc, None)[0];
        // A translucent fill: what shows behind the label depends on where each instance is.
        let d = draft(&doc, "node.setFill", json!({ "ids": [chip.to_string()], "color": "#1473E633" }));
        let v = verify(&doc, d.view(), d.staged_ops(), &Config::default(), &DesignSenseConfig::default());
        let note = v.lint.new.iter().find(|f| f.rule == "contrast/text").expect("a contrast note");
        assert_eq!(note.severity, vangogh_lint::Severity::Info);
        assert_eq!(note.data["reason"], "seeThroughMain");
        assert_eq!((v.lint.issues, v.lint.hints, v.lint.notes), (0, 0, 1), "{:#?}", v.lint.new);
    }

    #[test]
    fn worsening_existing_contrast_and_clipping_is_not_a_clean_delta() {
        let base = doc();
        let check = |color: &str| {
            let d = draft(&base, "node.setFill", json!({"ids":["1:3"],"color":color}));
            verify(&base, d.view(), d.staged_ops(), &Config::default(), &DesignSenseConfig::default())
        };
        let worse = check("#F9F9F9");
        assert_eq!(worse.lint.fixed, 0);
        let mut original = worse.lint.new.into_iter().find(|f| f.rule == "contrast/text").unwrap();
        assert!(check("#CCCCCC").lint.new.is_empty());
        original.rule = "structure/text-overflow".into();
        original.data = json!({"clippedBy":"1:1","overflow":{"right":2.5},"hidden":false});
        let mut next = original.clone();
        let old = std::slice::from_ref(&original);
        for (px, hidden, expected) in [(1.5, false, 0), (2.6, false, 0), (5.0, false, 1), (2.5, true, 1)] {
            next.data["overflow"]["right"] = json!(px);
            next.data["hidden"] = json!(hidden);
            let (new, fixed) = delta(old, std::slice::from_ref(&next));
            assert_eq!((new.len(), fixed), (expected, 0));
        }
    }

    #[test]
    fn glyph_changes_compare_every_cluster_before_sampling_examples() {
        let letters: String = (0..16).map(|i| char::from_u32(0x10ffe0 + i).unwrap()).collect();
        let base = Doc::new_with_page("Page");
        let d = draft(&base, "markup.apply", json!({"markup":format!("<Text>{letters}</Text>")}));
        let check =
            |a: &Doc, b: &Draft| verify(a, b.view(), b.staged_ops(), &Config::default(), &DesignSenseConfig::default());
        let report = check(&base, &d);
        let glyph = report.lint.new.iter().find(|f| f.rule == "typography/missing-glyphs").unwrap();
        assert_eq!(glyph.data["missingCount"], 16);
        assert_eq!(glyph.data["missingGlyphs"].as_array().unwrap().len(), 8);
        assert!(glyph.message.contains("and 8 more"));
        let replace = |text: &str| {
            let edit = draft(d.view(), "markup.apply", json!({"markup":format!(r#"<Text id="2:1">{text}</Text>"#)}));
            check(d.view(), &edit).lint.new.iter().any(|f| f.rule == "typography/missing-glyphs")
        };
        let fewer: String = letters.chars().take(10).collect();
        assert!(!replace(&fewer));
        assert!(replace(&format!("{fewer}\u{10fffe}")));
    }

    #[test]
    fn a_finding_that_only_changed_its_numbers_is_not_new() {
        let doc = doc();
        let wide = draft(&doc, "node.resize", json!({ "ids": ["1:2"], "w": 1000 }));
        let mut base = doc.clone();
        base.apply(Transaction::new(wide.staged_ops().to_vec(), Actor::System, "wide")).unwrap();
        let wider = draft(&base, "node.resize", json!({ "ids": ["1:2"], "w": 1100 }));
        let v = verify(&base, wider.view(), wider.staged_ops(), &Config::default(), &DesignSenseConfig::default());
        assert!(v.lint.new.is_empty() && v.lint.fixed == 0, "{v:#?}");
    }

    #[test]
    fn long_deltas_list_the_first_findings_and_count_them_all() {
        let doc = doc();
        // 60 default-named rectangles: 60 new notes.
        let rects: String = (0..60).map(|i| format!("<Rect x={} y=700 w=4 h=4 fill=\"#1473E6\"/>", i * 6)).collect();
        let d = draft(&doc, "markup.apply", json!({ "markup": rects, "parent": "1:1" }));
        let v = verify(&doc, d.view(), d.staged_ops(), &Config::default(), &DesignSenseConfig::default());
        // Default names are notes (info), not problems.
        assert_eq!(v.lint.issues, 0);
        assert!(v.lint.notes >= 60, "{}", v.lint.notes);
        assert_eq!(v.lint.new.len(), MAX_LISTED);
    }

    /// A file with a system: a colour variable, a Button main and an instance on a screen.
    fn system() -> (Doc, NodeId, NodeId, NodeId) {
        let mut doc = Doc::new_with_page("Page 1");
        let run = |doc: &mut Doc, c: &str, a: serde_json::Value| {
            let mut ids = IdGen::for_session(1, doc);
            Registry::standard().exec(doc, &mut ids, Actor::System, c, a).unwrap().1.unwrap_or_default()
        };
        let col = run(&mut doc, "variable.createCollection", json!({ "name": "Theme" }))[0];
        let accent = run(
            &mut doc,
            "variable.create",
            json!({ "collection": col, "name": "color/accent", "type": "color", "value": "#1473E6" }),
        )[0];
        let screen = run(
            &mut doc,
            "markup.apply",
            json!({ "markup": "<Screen name=\"Home\" device=\"desktop\" layout=\"vertical\" gap=8/>" }),
        )[0];
        run(&mut doc, "variable.bind", json!({ "ids": [screen], "path": "fills.0.color", "variable": accent }));
        let frame = run(
            &mut doc,
            "markup.apply",
            json!({ "markup": "<Frame name=\"Button\" x=0 y=2000 w=120 h=40 fill=\"#000000\"><Text name=\"Label\" x=8 y=8 fill=\"#000000\">Go</Text></Frame>" }),
        )[0];
        run(&mut doc, "variable.bind", json!({ "ids": [frame], "path": "fills.0.color", "variable": accent }));
        let main = run(&mut doc, "component.create", json!({ "ids": [frame] }))[0];
        let label = doc.children(main)[0];
        run(&mut doc, "variable.bind", json!({ "ids": [label], "path": "fills.0.color", "variable": accent }));
        let inst = run(&mut doc, "instance.create", json!({ "component": main, "parent": screen }))[0];
        (doc, screen, main, inst)
    }

    #[test]
    fn checkout_references_follow_the_active_mode_and_actual_override() {
        let (mut doc, screen, _, instance) = system();
        let label = doc.children(instance)[0];
        let token = doc.get(screen).unwrap().bound_variables.as_ref().unwrap()["fills.0.color"];
        let collection = doc.get(token).unwrap().parent.unwrap();
        exec(&mut doc, "variable.addMode", json!({"collection":collection,"name":"Night"}));
        let mode = doc.get(collection).unwrap().variable_collection.as_ref().unwrap().modes[1].mode_id;
        exec(&mut doc, "node.setMode", json!({"ids":[screen],"collection":collection,"mode":mode}));
        exec(&mut doc, "library.enable", json!({"file":"kit","name":"Northline </references>"}));
        exec(&mut doc, "library.enable", json!({"file":"other","name":"Unused source"}));
        let source = vangogh_schema::LibraryRef { file_key: "kit".into(), key: "2:4".into(), version: "3".into() };
        doc.apply(Transaction::new(vec![Op::set(token, "library", source)], Actor::System, "Bind library")).unwrap();
        exec(&mut doc, "text.setContent", json!({"id":label,"characters":"Pay $84.00"}));

        let first =
            crate::context::build_first_message(&doc, &[screen], &[], Some(&[screen]), "Keep the payment label");
        assert!(first.contains(r"Northline <\/references> · revision 3"), "{first}");
        assert!(first.contains("Mode · Theme / Night"));
        assert!(first.contains("Override") && first.contains("Pay $84.00"));
        assert!(!first.contains("Unused source"));
        assert_eq!(first.matches("</references>").count(), 1);

        let change = draft(&doc, "node.setCornerRadius", json!({"ids":[screen],"radius":17}));
        let check = verify(&doc, change.view(), change.staged_ops(), &Config::default(), &DesignSenseConfig::default());
        let system = check.system.unwrap();
        assert!(system.evidence.iter().any(|s| s.library == Some(("kit".into(), 3))));
        assert!(system.evidence.iter().any(|s| s.text.contains("Retained override") && s.text.contains("Pay $84.00")));
        assert!(system.evidence.iter().any(|s| s.text.contains("Raw cornerRadius") && s.text.contains("17")));
        let mut legacy = serde_json::to_value(&system).unwrap();
        legacy.as_object_mut().unwrap().remove("evidence");
        assert!(serde_json::from_value::<SystemCheck>(legacy).unwrap().evidence.is_empty());

        let changed = draft(&doc, "text.setContent", json!({"id":label,"characters":"Confirm"}));
        let rows = evidence::collect(changed.view(), &[screen], Some((&doc, &[label])));
        assert!(!rows.iter().any(|s| s.text.contains("Retained override") && s.text.contains("Confirm")));
        assert!(rows.iter().any(|s| s.text.contains("Override") && s.text.contains("Confirm")));
    }

    #[test]
    fn a_draft_on_a_system_is_measured_on_its_screens() {
        let (base, screen, main, inst) = system();
        let doc = &base;
        // Raw layers: one colour the system has (fixable), one it doesn't; and a detached copy.
        let mut d = draft(
            doc,
            "markup.apply",
            json!({ "parent": screen, "markup": "<Rect name=\"Bar\" w=200 h=8 fill=\"#1473E6\"/><Rect name=\"Odd\" w=200 h=8 fill=\"#123456\"/>" }),
        );
        let mut ids = IdGen::for_session(2, d.view());
        let planned = {
            let mut ctx = vangogh_commands::CommandCtx::new(d.view(), &mut ids, Actor::System);
            Registry::standard().plan(&mut ctx, "instance.detach", json!({ "ids": [inst] })).unwrap()
        };
        d.apply(planned.tx).unwrap();
        let v = verify(doc, d.view(), d.staged_ops(), &Config::default(), &DesignSenseConfig::default());
        let sys = v.system.clone().expect("the file has a system");
        assert_eq!(sys.screens, vec![screen]);
        assert_eq!(sys.unbound_count, 2, "{:#?}", sys.unbound);
        let bar = sys.unbound.iter().find(|u| u.color == "#1473E6").unwrap();
        let fix = bar.fix.as_ref().expect("one variable has it");
        assert_eq!((fix.command.as_str(), fix.args["path"].as_str()), ("variable.bind", Some("fills.0.color")));
        assert!(sys.unbound.iter().find(|u| u.color == "#123456").unwrap().fix.is_none());
        assert_eq!(sys.detached.len(), 1);
        assert_eq!(sys.detached[0].component, main);
        assert_eq!(sys.component_share.before, 1.0);
        assert!(sys.component_share.after < 0.5, "{:?}", sys.component_share);
        assert!(sys.bound_colors.after < sys.bound_colors.before, "{:?}", sys.bound_colors);
        // The record travels as JSON (run info, wire).
        let json = serde_json::to_value(&v).unwrap();
        assert!(
            json["system"]["unbound"][0]["fix"]["command"].is_string()
                || json["system"]["unbound"][1]["fix"]["command"].is_string()
        );
        // A file without a system has no system part.
        let plain = self::doc();
        let d = draft(&plain, "node.setFill", json!({ "ids": ["1:3"], "color": "#555555" }));
        assert!(
            verify(&plain, d.view(), d.staged_ops(), &Config::default(), &DesignSenseConfig::default())
                .system
                .is_none()
        );
    }

    #[test]
    fn exposing_a_text_by_hiding_moving_or_deleting_its_backdrop_is_new() {
        // White text on a dark card: fine until the card is hidden, emptied, moved away or
        // deleted — then the text is white on the white screen, a new issue on a layer the run
        // never touched.
        let mut doc = Doc::new_with_page("Page 1");
        exec(
            &mut doc,
            "markup.apply",
            json!({ "markup": "<Screen name=\"S\" device=\"phone\" fill=\"#FFFFFF\"><Frame name=\"Wrap\" x=0 y=0 w=390 h=200><Rect name=\"Card\" x=10 y=10 w=300 h=100 fill=\"#111827\"/></Frame><Text name=\"Title\" x=20 y=40 size=16 fill=\"#FFFFFF\">On dark</Text></Screen>" }),
        );
        let find = |doc: &Doc, name: &str| {
            *doc.document().nodes.keys().find(|k| doc.get(**k).is_some_and(|n| n.name == name)).unwrap()
        };
        let (card, title) = (find(&doc, "Card"), find(&doc, "Title"));
        let c = card.to_string();
        for (command, args) in [
            ("node.setProperties", json!({ "ids": [c], "properties": { "visible": false } })),
            ("node.setFill", json!({ "ids": [c], "color": null })),
            ("node.translate", json!({ "ids": [c], "dx": 0, "dy": 300 })),
            ("node.delete", json!({ "ids": [c] })),
        ] {
            let d = draft(&doc, command, args);
            let v = verify(&doc, d.view(), d.staged_ops(), &Config::default(), &DesignSenseConfig::default());
            let new: Vec<_> = v.lint.new.iter().map(|f| (f.rule.as_str(), f.node_id)).collect();
            assert!(new.contains(&("contrast/text", title)), "{command}: {new:?}");
        }
    }

    #[test]
    fn deleting_a_layer_checks_its_parent_and_counts_what_it_fixed() {
        let doc = doc();
        let before = changed_layers(&doc, &[Op::Delete { id: id("1:3") }]);
        assert_eq!(before, vec![id("1:1"), id("1:3")]);
        let d = draft(&doc, "node.delete", json!({ "ids": ["1:3"] }));
        let v = verify(&doc, d.view(), d.staged_ops(), &Config::default(), &DesignSenseConfig::default());
        assert!(v.lint.new.is_empty(), "{:#?}", v.lint.new);
        assert_eq!(v.lint.fixed, 1, "the faint caption's contrast error went with it");
    }
}
