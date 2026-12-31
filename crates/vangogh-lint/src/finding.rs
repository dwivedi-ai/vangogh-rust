//! What the engine reports: [`Finding`]s with an optional [`SuggestedFix`], and a [`Summary`]
//! with the design health score.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use ts_rs::TS;
use vangogh_schema::NodeId;

/// How much a finding matters. Ordered: `Info < Warning < Error`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "LintSeverity")]
pub enum Severity {
    /// Worth a look; often intentional (hidden layers, fractional positions).
    Info,
    /// Likely a mistake or an inconsistency with the design system.
    Warning,
    /// A real problem for users (e.g. text people can't read).
    Error,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

/// The group a rule belongs to (how the lint panel sections findings).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "LintCategory")]
pub enum Category {
    /// Contrast, tap targets, semantics: can everyone use it?
    Accessibility,
    /// Spacing, type and color that follow the design system.
    Consistency,
    /// Layer tree hygiene: empty, hidden and invisible layers.
    Structure,
    /// Layer names that say what a layer is.
    Naming,
    /// Geometry: clipped text, off-pixel edges.
    Layout,
}

impl Category {
    pub const ALL: [Category; 5] =
        [Category::Accessibility, Category::Consistency, Category::Structure, Category::Naming, Category::Layout];

    pub fn as_str(self) -> &'static str {
        match self {
            Category::Accessibility => "accessibility",
            Category::Consistency => "consistency",
            Category::Structure => "structure",
            Category::Naming => "naming",
            Category::Layout => "layout",
        }
    }
}

/// A command that resolves a finding, in the exact form the command registry
/// (`vangogh_commands::Registry::exec` / `dry_run`, the AI tools) takes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "LintFix")]
pub struct SuggestedFix {
    /// Button text, e.g. "Use #6B7280 (4.6:1)".
    pub label: String,
    /// Registered command name, e.g. `node.setFill`.
    pub command: String,
    /// The command's arguments (camelCase JSON, valid for its schema).
    #[ts(type = "unknown")]
    #[schemars(with = "serde_json::Value")]
    pub args: serde_json::Value,
    /// `false` when the fix can't be applied yet: the command is planned but not registered
    /// (variables, auto layout, semantics), or no value fully resolves the finding.
    pub available: bool,
    /// Why the fix is unavailable (always set when `available` is false).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub reason: Option<String>,
}

impl SuggestedFix {
    /// A fix that can be applied now.
    pub fn new(label: impl Into<String>, command: &str, args: serde_json::Value) -> SuggestedFix {
        SuggestedFix { label: label.into(), command: command.into(), args, available: true, reason: None }
    }

    /// A fix that can't be applied yet, and why.
    pub fn unavailable(
        label: impl Into<String>,
        command: &str,
        args: serde_json::Value,
        reason: impl Into<String>,
    ) -> SuggestedFix {
        SuggestedFix {
            label: label.into(),
            command: command.into(),
            args,
            available: false,
            reason: Some(reason.into()),
        }
    }
}

/// One problem on one layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "LintFinding")]
pub struct Finding {
    /// Rule id, e.g. `contrast/text`.
    pub rule: String,
    pub severity: Severity,
    pub category: Category,
    /// The layer the finding is pinned to.
    #[ts(type = "string")]
    pub node_id: NodeId,
    /// The page that layer is on.
    #[ts(type = "string")]
    pub page_id: NodeId,
    /// The screen (top-level frame) the layer is in, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "string")]
    pub screen_id: Option<NodeId>,
    /// Human-readable, specific and actionable: what is wrong, by how much, and what to do.
    pub message: String,
    /// Structured details for tools and models (rule-specific; documented per rule).
    #[ts(type = "unknown")]
    #[schemars(with = "serde_json::Value")]
    pub data: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fix: Option<SuggestedFix>,
}

/// Counts and the design health score of one lint run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "LintSummary")]
pub struct Summary {
    pub total: usize,
    pub errors: usize,
    pub warnings: usize,
    pub infos: usize,
    /// Findings per category (every category present, zeros included).
    pub by_category: BTreeMap<Category, usize>,
    /// Findings per rule id (only rules with findings).
    pub by_rule: BTreeMap<String, usize>,
    /// Layers the run looked at (scene layers in scope).
    pub nodes_checked: usize,
    /// Findings that come with an applicable fix.
    pub fixable: usize,
    /// Design health, 0–100 (see [`health_score`]).
    pub score: u8,
}

/// Penalty weight of one finding of each severity in [`health_score`].
pub const SCORE_WEIGHTS: [(Severity, f64); 3] =
    [(Severity::Error, 8.0), (Severity::Warning, 3.0), (Severity::Info, 0.5)];

/// Design health score, 0–100.
///
/// `score = round(100 · exp(−penalty / tolerance))` where
/// `penalty = 8·errors + 3·warnings + 0.5·infos` and `tolerance = 25 + nodes_checked / 4`.
///
/// - No findings → 100. Each finding lowers the score; errors weigh 16× an info.
/// - Larger scopes tolerate proportionally more findings (a 400-layer page with one warning scores
///   higher than a 10-layer card with one warning), but the score never reaches 0 exactly.
/// - Monotonic: more or worse findings never raise the score.
///
/// Rough guide: 90+ polished, 70–89 minor issues, 40–69 needs a pass, < 40 broken basics.
pub fn health_score(errors: usize, warnings: usize, infos: usize, nodes_checked: usize) -> u8 {
    let w = |s: Severity| SCORE_WEIGHTS.iter().find(|(k, _)| *k == s).map(|(_, w)| *w).unwrap_or(0.0);
    let penalty =
        w(Severity::Error) * errors as f64 + w(Severity::Warning) * warnings as f64 + w(Severity::Info) * infos as f64;
    let tolerance = 25.0 + nodes_checked as f64 / 4.0;
    (100.0 * (-penalty / tolerance).exp()).round().clamp(0.0, 100.0) as u8
}

impl Summary {
    pub fn of(findings: &[Finding], nodes_checked: usize) -> Summary {
        let count = |s: Severity| findings.iter().filter(|f| f.severity == s).count();
        let (errors, warnings, infos) = (count(Severity::Error), count(Severity::Warning), count(Severity::Info));
        let mut by_category: BTreeMap<Category, usize> = Category::ALL.iter().map(|c| (*c, 0)).collect();
        let mut by_rule = BTreeMap::new();
        for f in findings {
            *by_category.entry(f.category).or_default() += 1;
            *by_rule.entry(f.rule.clone()).or_default() += 1;
        }
        Summary {
            total: findings.len(),
            errors,
            warnings,
            infos,
            by_category,
            by_rule,
            nodes_checked,
            fixable: findings.iter().filter(|f| f.fix.as_ref().is_some_and(|x| x.available)).count(),
            score: health_score(errors, warnings, infos, nodes_checked),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_is_100_without_findings_and_monotonic() {
        assert_eq!(health_score(0, 0, 0, 0), 100);
        assert_eq!(health_score(0, 0, 0, 10_000), 100);
        let mut last = 100;
        for e in 0..20 {
            let s = health_score(e, 0, 0, 40);
            assert!(s <= last);
            last = s;
        }
        assert!(health_score(1, 0, 0, 40) < health_score(0, 1, 0, 40));
        assert!(health_score(0, 1, 0, 40) < health_score(0, 0, 1, 40));
        // Bigger scopes tolerate the same findings better.
        assert!(health_score(0, 1, 0, 400) > health_score(0, 1, 0, 10));
        assert_eq!(health_score(1000, 1000, 1000, 1), 0);
    }

    #[test]
    fn severity_orders_and_serializes() {
        assert!(Severity::Error > Severity::Warning && Severity::Warning > Severity::Info);
        assert_eq!(serde_json::to_value(Severity::Warning).unwrap(), "warning");
        assert_eq!(serde_json::to_value(Category::Accessibility).unwrap(), "accessibility");
    }
}
