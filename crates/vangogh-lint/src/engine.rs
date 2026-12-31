//! The [`Rule`] trait, the [`Linter`] registry and the run loop.

use crate::config::Config;
use crate::finding::{Category, Finding, Severity, SuggestedFix, Summary};
use crate::index::Ctx;
use crate::provider::Provider;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use ts_rs::TS;
use vangogh_doc::Doc;
use vangogh_schema::{NodeId, NodeKind};

/// Static description of a rule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuleMeta {
    /// Stable id, `<group>/<name>`, e.g. `contrast/text`.
    pub id: &'static str,
    /// Short title for lists ("Text contrast").
    pub title: &'static str,
    /// What it checks and why it matters, written for designers and for models.
    pub description: &'static str,
    pub severity: Severity,
    pub category: Category,
}

/// A rule as listed for people and tools: metadata plus its effective settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "LintRuleInfo")]
pub struct RuleInfo {
    pub id: String,
    pub title: String,
    pub description: String,
    pub category: Category,
    /// The rule's built-in severity.
    pub default_severity: Severity,
    /// Severity after the config's override.
    pub severity: Severity,
    pub enabled: bool,
    /// The config values the rule reads (JSON, as in `lint.json`).
    #[ts(type = "unknown")]
    #[schemars(with = "serde_json::Value")]
    pub options: serde_json::Value,
}

/// One problem a rule found, before the engine adds rule id, category, page and severity.
#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub node: NodeId,
    /// `None` = the rule's severity (or the config override). `Some` marks a secondary note with
    /// a fixed severity (e.g. "can't verify" infos), which overrides don't change.
    pub severity: Option<Severity>,
    pub message: String,
    pub data: serde_json::Value,
    pub fix: Option<SuggestedFix>,
}

impl Issue {
    pub fn new(node: NodeId, message: impl Into<String>, data: serde_json::Value) -> Issue {
        Issue { node, severity: None, message: message.into(), data, fix: None }
    }

    pub fn with_fix(mut self, fix: Option<SuggestedFix>) -> Issue {
        self.fix = fix;
        self
    }

    pub fn with_severity(mut self, severity: Severity) -> Issue {
        self.severity = Some(severity);
        self
    }
}

/// The layer a rule must measure again.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CheckTarget(NodeId);

impl CheckTarget {
    pub fn node(&self) -> NodeId {
        self.0
    }
}

impl Finding {
    pub fn recheck(&self) -> (String, CheckTarget) {
        (self.rule.clone(), CheckTarget(self.node_id))
    }
}

/// Previously failed checks that need positive evidence on this revision.
/// Disabled rules and layers that a rule could not measure stay pending.
pub type Rechecks = HashMap<String, HashSet<CheckTarget>>;

/// Collects a rule's issues.
#[derive(Debug, Default)]
pub struct Sink {
    issues: Vec<Issue>,
    pending: HashSet<CheckTarget>,
}

impl Sink {
    /// Record only a completed measurement, never a skipped check.
    pub fn passed(&mut self, id: NodeId) {
        if !self.pending.is_empty() {
            self.pending.remove(&CheckTarget(id));
        }
    }

    pub fn push(&mut self, issue: Issue) {
        self.issues.push(issue);
    }
}

/// A design rule. Implementations must be deterministic (no hash-order iteration, no clocks) and
/// report only nodes that are `in_scope`; the engine drops anything else.
pub trait Rule: Send + Sync {
    fn meta(&self) -> RuleMeta;

    /// The config values this rule reads, for [`RuleInfo::options`].
    fn options(&self, config: &Config) -> serde_json::Value {
        let _ = config;
        serde_json::Value::Null
    }

    fn check(&self, cx: &Ctx<'_>, out: &mut Sink);
}

/// Findings and their summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "LintReport")]
pub struct Report {
    pub findings: Vec<Finding>,
    pub summary: Summary,
}

/// A set of rules.
pub struct Linter {
    rules: Vec<Box<dyn Rule>>,
}

impl Default for Linter {
    fn default() -> Self {
        Linter::standard()
    }
}

impl Linter {
    pub fn empty() -> Linter {
        Linter { rules: vec![] }
    }

    /// Every built-in rule.
    pub fn standard() -> Linter {
        let mut l = Linter::empty();
        for r in crate::rules::standard() {
            l.register(r);
        }
        l
    }

    /// Add a rule. Panics if a rule with the same id is registered.
    pub fn register(&mut self, rule: Box<dyn Rule>) {
        let id = rule.meta().id;
        assert!(self.rules.iter().all(|r| r.meta().id != id), "lint rule {id} registered twice");
        self.rules.push(rule);
    }

    /// The registered rules with their effective settings under `config`.
    pub fn rules(&self, config: &Config) -> Vec<RuleInfo> {
        self.rules
            .iter()
            .map(|r| {
                let m = r.meta();
                RuleInfo {
                    id: m.id.into(),
                    title: m.title.into(),
                    description: m.description.into(),
                    category: m.category,
                    default_severity: m.severity,
                    severity: config.severity(m.id).unwrap_or(m.severity),
                    enabled: config.enabled(m.id),
                    options: r.options(config),
                }
            })
            .collect()
    }

    /// Lint `doc` (or the subtrees of `scope`). Findings are sorted by layer (document order), then
    /// rule (registration order), then the order the rule reported them: deterministic for a
    /// given document, scope, config and provider.
    pub fn run(&self, doc: &Doc, scope: Option<&[NodeId]>, config: &Config, provider: &dyn Provider) -> Report {
        self.run_filtered(doc, scope, config, provider, None)
    }

    /// Lint the screens `changed` touches (and their pages' connectors) in both revisions, so the
    /// caller can match the two reports: no need to guess which earlier paint caused a finding.
    /// Only positive measurements in the new revision discharge `pending`.
    pub fn compare(
        &self,
        before: &Doc,
        after: &Doc,
        changed: &[NodeId],
        config: &Config,
        provider: &dyn Provider,
        pending: Option<&mut Rechecks>,
    ) -> (Report, Report) {
        let scope = affected(&[before, after], changed);
        let was = self.run(before, Some(&scope), config, provider);
        let now = self.run_filtered(after, Some(&scope), config, provider, pending);
        (was, now)
    }

    fn run_filtered(
        &self,
        doc: &Doc,
        scope: Option<&[NodeId]>,
        config: &Config,
        provider: &dyn Provider,
        mut pending: Option<&mut Rechecks>,
    ) -> Report {
        if scope.is_some_and(<[NodeId]>::is_empty) {
            return Report { findings: vec![], summary: Summary::of(&[], 0) };
        }
        let cx = Ctx::new(doc, scope, config, provider);
        let mut keyed: Vec<((usize, usize, usize), Finding)> = vec![];
        for (ri, rule) in self.rules.iter().enumerate() {
            let m = rule.meta();
            if !config.enabled(m.id) {
                continue;
            }
            let mut sink = Sink::default();
            let targets = pending.as_deref_mut().and_then(|p| p.get_mut(m.id));
            if let Some(ids) = targets {
                sink.pending = std::mem::take(ids);
                rule.check(&cx, &mut sink);
                *ids = sink.pending;
            } else {
                rule.check(&cx, &mut sink);
            }
            let severity = config.severity(m.id).unwrap_or(m.severity);
            for (seq, issue) in sink.issues.into_iter().enumerate() {
                let Some(i) = cx.index_of(issue.node) else { continue };
                let n = cx.node(i);
                if !n.in_scope {
                    continue;
                }
                let finding = Finding {
                    rule: m.id.into(),
                    severity: issue.severity.unwrap_or(severity),
                    category: m.category,
                    node_id: issue.node,
                    page_id: cx.node(n.page).id(),
                    screen_id: n.screen.map(|s| cx.node(s).id()),
                    message: issue.message,
                    data: issue.data,
                    fix: issue.fix,
                };
                keyed.push(((cx.document_order(i), ri, seq), finding));
            }
        }
        keyed.sort_by_key(|(k, _)| *k);
        let findings: Vec<Finding> = keyed.into_iter().map(|(_, f)| f).collect();
        let summary = Summary::of(&findings, cx.checked());
        Report { findings, summary }
    }
}

/// Lint with the standard rules: `lint(doc, None, &Config::default(), &())`.
pub fn lint(doc: &Doc, scope: Option<&[NodeId]>, config: &Config, provider: &dyn Provider) -> Vec<Finding> {
    Linter::standard().run(doc, scope, config, provider).findings
}

/// [`lint`] plus the [`Summary`].
pub fn lint_report(doc: &Doc, scope: Option<&[NodeId]>, config: &Config, provider: &dyn Provider) -> Report {
    Linter::standard().run(doc, scope, config, provider)
}

fn affected(docs: &[&Doc], changed: &[NodeId]) -> Vec<NodeId> {
    let mut roots = std::collections::BTreeSet::new();
    for doc in docs {
        roots.extend(changed.iter().filter_map(|id| screen_or_page(doc, *id)));
        let pages: HashSet<_> = roots.iter().filter_map(|id| doc.page_of(*id)).collect();
        for page in pages {
            if !roots.contains(&page) {
                roots.extend(crate::rules::page_connectors(doc, page));
            }
        }
    }
    roots.into_iter().collect()
}

/// The screen (a frame directly on a page or in a section) holding `id`, else its page.
fn screen_or_page(doc: &Doc, id: NodeId) -> Option<NodeId> {
    let mut at = doc.get(id)?;
    loop {
        if at.kind == NodeKind::Page {
            return Some(at.id);
        }
        let parent = doc.get(at.parent?)?;
        if at.kind == NodeKind::Frame && parent.kind.is_screen_parent() {
            return Some(at.id);
        }
        at = parent;
    }
}
