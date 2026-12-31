//! vanGogh's design-quality lint engine (docs/12 F11, TODO P5.8).
//!
//! Machine-checkable design rules over a [`vangogh_doc::Doc`]: contrast, tap targets, semantics,
//! spacing and type scales, token use, clipped text, off-pixel geometry, empty layers and default
//! names. Each [`Finding`] is pinned to a layer, says what is wrong in words a designer (or a
//! model) can act on, carries structured `data`, and usually a [`SuggestedFix`]: a registered
//! `vangogh-commands` command with valid arguments, so "fix all findings" is a loop of
//! `Registry::exec` calls.
//!
//! ```
//! use vangogh_lint::{Config, lint_report};
//!
//! let doc = vangogh_doc::Doc::new_with_page("Page 1");
//! // The whole file (`&()`: no font metrics beyond the built-in table).
//! let report = lint_report(&doc, None, &Config::default(), &());
//! assert!(report.findings.is_empty() && report.summary.score == 100);
//! // One page or screen.
//! let page = doc.pages()[0];
//! let report = lint_report(&doc, Some(&[page]), &Config::default(), &());
//! for f in &report.findings {
//!     println!("{} {} {}: {}", f.severity.as_str(), f.rule, f.node_id, f.message);
//! }
//! // How much of it comes from the design system (components, bound colors).
//! let m = vangogh_lint::ds_metrics(&doc, Some(&[page]));
//! assert_eq!((m.library_share(), m.bound_color_share()), (1.0, 1.0));
//! ```
//!
//! Deterministic (same input → same findings in the same order), no I/O, and fast: one O(n) scene
//! index per run plus spatial buckets for "what is under this text" (10k layers in a few ms).
//! Everything about the design — auto layout, variables and their bindings (resolved in each
//! layer's modes), styles, semantics, components and instances, content direction — is read from
//! the document; the [`Provider`] supplies only what it can't hold (real font metrics).

mod backdrop;
pub mod color;
pub mod config;
pub mod ds;
mod engine;
pub mod finding;
pub mod fonts;
pub mod heuristics;
mod index;
pub mod metrics;
pub mod provider;
pub mod rules;
mod spatial;

pub use config::{
    ColorConfig, Config, ConfigError, ContrastConfig, PrimaryActionsConfig, ReadingConfig, RuleLevel, RuleOverride,
    RuleSetting, SeparatorConfig, SpacingConfig, TapTargetConfig, TypeScaleConfig,
};
pub use ds::{Prop, RoleExt, Side};
pub use engine::{CheckTarget, Issue, Linter, Rechecks, Report, Rule, RuleInfo, RuleMeta, Sink, lint, lint_report};
pub use finding::{Category, Finding, SCORE_WEIGHTS, Severity, SuggestedFix, Summary, health_score};
pub use index::{Ctx, LintNode};
pub use metrics::{DsMetrics, UnboundPaint, ds_metrics};
pub use provider::{CapSample, Provider};
pub use rules::RULE_IDS;

/// Rules whose findings only the author of a change can settle: the rendered
/// design cannot tell a mistake from intent. A host gives them to whoever is
/// making the change, as feedback they may judge intentional. They never
/// hold a submission and never reach a person's review.
pub const AUTHOR_FEEDBACK: &[&str] = &[rules::HIDDEN_ARROWHEAD];

/// Whether `rule` is [`AUTHOR_FEEDBACK`].
pub fn author_feedback(rule: &str) -> bool {
    AUTHOR_FEEDBACK.contains(&rule)
}
