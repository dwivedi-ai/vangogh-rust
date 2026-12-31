//! Lint configuration (serde, camelCase). Lives at `<project>/.vangogh/config/lint.json` once
//! integrated; every field is optional and defaults to the values documented here.
//!
//! ```json
//! {
//!   "rules": { "naming/default-names": "off", "structure/off-pixel": "warning",
//!              "contrast/text": { "severity": "warning" } },
//!   "spacing": { "base": 8, "values": [0, 2, 4] },
//!   "typeScale": { "sizes": [12, 14, 16, 20, 24, 32] },
//!   "tapTarget": { "minSize": 48 },
//!   "contrast": { "normal": 7, "large": 4.5 },
//!   "reading": { "maxCharsPerLine": 80 }
//! }
//! ```

use crate::finding::Severity;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use vangogh_geometry::snap::{nearest_within, on_grid};
use vangogh_schema::Device;

/// Everything a lint run can be tuned with.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Config {
    /// Per-rule switches by rule id: `"off"`, a severity (`"error"`, `"warning"`, `"info"`), or
    /// `{ "enabled": bool, "severity": … }`. Rules not listed run with their defaults.
    pub rules: BTreeMap<String, RuleSetting>,
    pub spacing: SpacingConfig,
    pub type_scale: TypeScaleConfig,
    pub tap_target: TapTargetConfig,
    pub contrast: ContrastConfig,
    pub colors: ColorConfig,
    pub reading: ReadingConfig,
    pub separators: SeparatorConfig,
    pub primary_actions: PrimaryActionsConfig,
}

/// How one rule runs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum RuleSetting {
    /// `"off"` or a severity that replaces the rule's default.
    Level(RuleLevel),
    Detailed(RuleOverride),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum RuleLevel {
    Off,
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuleOverride {
    /// `false` turns the rule off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Severity of every finding of the rule.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub severity: Option<Severity>,
}

impl RuleSetting {
    pub fn enabled(&self) -> bool {
        match self {
            RuleSetting::Level(l) => *l != RuleLevel::Off,
            RuleSetting::Detailed(o) => o.enabled != Some(false),
        }
    }

    pub fn severity(&self) -> Option<Severity> {
        match self {
            RuleSetting::Level(RuleLevel::Off) => None,
            RuleSetting::Level(RuleLevel::Info) => Some(Severity::Info),
            RuleSetting::Level(RuleLevel::Warning) => Some(Severity::Warning),
            RuleSetting::Level(RuleLevel::Error) => Some(Severity::Error),
            RuleSetting::Detailed(o) => o.severity,
        }
    }
}

/// The spacing scale for gaps and padding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct SpacingConfig {
    /// Grid unit: every multiple of it is on the scale (default 0 = only `values`). With no base,
    /// values or spacing variables, spacing isn't checked: the design has declared no scale.
    pub base: f64,
    /// Extra on-scale values that aren't multiples of `base` (default none).
    pub values: Vec<f64>,
    /// Use the provider's spacing tokens as the scale when it has any (default true).
    pub use_tokens: bool,
    /// Gaps between stacked siblings larger than this aren't checked (section breaks; default 96).
    pub max_stack_gap: f64,
}

impl Default for SpacingConfig {
    fn default() -> Self {
        SpacingConfig { base: 0.0, values: vec![], use_tokens: true, max_stack_gap: 96.0 }
    }
}

/// Font sizes of the type scale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct TypeScaleConfig {
    /// Allowed font sizes in px (default none). With no sizes and no font-size variables, sizes
    /// aren't checked: the design has declared no scale.
    pub sizes: Vec<f64>,
    /// Use the provider's font-size tokens as the scale when it has any (default true).
    pub use_tokens: bool,
    /// More distinct font sizes than this on one screen is reported (info; default unset).
    pub max_sizes_per_screen: Option<usize>,
}

impl Default for TypeScaleConfig {
    fn default() -> Self {
        TypeScaleConfig { sizes: vec![], use_tokens: true, max_sizes_per_screen: None }
    }
}

/// Minimum touch target size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct TapTargetConfig {
    /// Smallest width and height of an interactive element in px (default 44: Apple HIG; use
    /// 48 for Material).
    pub min_size: f64,
    /// Screen devices the rule applies to (default phone and tablet).
    pub devices: Vec<Device>,
    /// Custom-size screens at most this wide count as phones (default 480; 0 = never).
    pub phone_max_width: f64,
}

impl Default for TapTargetConfig {
    fn default() -> Self {
        TapTargetConfig { min_size: 44.0, devices: vec![Device::Phone, Device::Tablet], phone_max_width: 480.0 }
    }
}

/// WCAG contrast thresholds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ContrastConfig {
    /// Minimum ratio for body text (default 4.5, WCAG AA; 7 for AAA).
    pub normal: f64,
    /// Minimum ratio for large text (default 3, WCAG AA; 4.5 for AAA).
    pub large: f64,
    /// Text this size or larger is large (default 24 px = 18 pt).
    pub large_size: f64,
    /// Bold text this size or larger is large (default 18.66 px = 14 pt).
    pub large_bold_size: f64,
    /// Font weight that counts as bold (default 700).
    pub bold_weight: u16,
    /// Hint when text sits across backgrounds that differ and fails over part of its box
    /// (default true; text failing everywhere is reported either way).
    pub mixed_backgrounds: bool,
}

impl Default for ContrastConfig {
    fn default() -> Self {
        ContrastConfig {
            normal: 4.5,
            large: 3.0,
            large_size: 24.0,
            large_bold_size: 18.66,
            bold_weight: 700,
            mixed_backgrounds: true,
        }
    }
}

/// Line length of running text (`reading/measure`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ReadingConfig {
    /// More characters per line than this is a hint (default 75: the top of Bringhurst's 45–75).
    pub max_chars_per_line: f64,
    /// Only text that fills at least this many lines at its measure is running text (default 2:
    /// a short caption in a wide box is as long as its words, not its box).
    pub min_full_lines: usize,
}

impl Default for ReadingConfig {
    fn default() -> Self {
        ReadingConfig { max_chars_per_line: 75.0, min_full_lines: 2 }
    }
}

/// Separators and borders people can see (`structure/invisible-separator`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct SeparatorConfig {
    /// A line, divider or border below this contrast with what is behind it is invisible
    /// (default 1.1).
    pub min_contrast: f64,
}

impl Default for SeparatorConfig {
    fn default() -> Self {
        SeparatorConfig { min_contrast: 1.1 }
    }
}

/// What counts as a primary (visually dominant) button (`hierarchy/primary-count`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct PrimaryActionsConfig {
    /// A button whose solid fill has at least this contrast with what is behind it is filled
    /// and dominant (default 3: WCAG 1.4.11's bar for a shape people must see).
    pub min_fill_contrast: f64,
}

impl Default for PrimaryActionsConfig {
    fn default() -> Self {
        PrimaryActionsConfig { min_fill_contrast: 3.0 }
    }
}

/// Matching raw colors to color tokens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ColorConfig {
    /// A raw color within this distance of a token (ΔE in OKLab × 100; ~1 is barely visible)
    /// "nearly matches" it (default 2.5).
    pub near_delta_e: f64,
}

impl Default for ColorConfig {
    fn default() -> Self {
        ColorConfig { near_delta_e: 2.5 }
    }
}

/// A config file that can't be used.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("lint config is not valid JSON for its schema: {0}")]
    Json(#[from] serde_json::Error),
    #[error("lint config: {}", .0.join("; "))]
    Invalid(Vec<String>),
}

impl Config {
    /// Parse and validate a `lint.json`. Unknown rule ids are errors (likely typos).
    /// Unknown keys (typos like `spacng`) are errors too, and so is anything but an object.
    pub fn from_json(text: &str) -> Result<Config, ConfigError> {
        let value: serde_json::Value = serde_json::from_str(text)?;
        if !value.is_object() {
            let found = match value {
                serde_json::Value::Array(_) => "an array",
                serde_json::Value::String(_) => "a string",
                serde_json::Value::Number(_) => "a number",
                serde_json::Value::Bool(_) => "a boolean",
                _ => "null",
            };
            let msg = format!(r#"the config must be a JSON object like {{"rules": {{…}}}}, not {found}"#);
            return Err(ConfigError::Invalid(vec![msg]));
        }
        // Parsed from the text (not the value) so errors keep their line and column.
        let c: Config = serde_json::from_str(text)?;
        let problems = c.problems();
        if problems.is_empty() { Ok(c) } else { Err(ConfigError::Invalid(problems)) }
    }

    /// Everything wrong with the values (empty when usable): unknown rule ids, non-positive sizes.
    pub fn problems(&self) -> Vec<String> {
        let known = crate::rules::RULE_IDS;
        let mut out = vec![];
        for id in self.rules.keys() {
            if !known.contains(&id.as_str()) {
                out.push(format!("unknown rule {id:?} (rules: {})", known.join(", ")));
            }
        }
        let finite_pos = |v: f64| v.is_finite() && v > 0.0;
        if !(self.spacing.base.is_finite() && self.spacing.base >= 0.0) {
            out.push("spacing.base must be 0 or more".into());
        }
        if self.spacing.values.iter().any(|v| !(v.is_finite() && *v >= 0.0)) {
            out.push("spacing.values must be 0 or more".into());
        }
        if !finite_pos(self.spacing.max_stack_gap) {
            out.push("spacing.maxStackGap must be positive".into());
        }
        if self.type_scale.sizes.iter().any(|v| !finite_pos(*v)) {
            out.push("typeScale.sizes must be positive".into());
        }
        if !finite_pos(self.tap_target.min_size) {
            out.push("tapTarget.minSize must be positive".into());
        }
        if !(self.tap_target.phone_max_width.is_finite() && self.tap_target.phone_max_width >= 0.0) {
            out.push("tapTarget.phoneMaxWidth must be 0 or more".into());
        }
        let c = &self.contrast;
        for (name, v) in [("normal", c.normal), ("large", c.large)] {
            if !(v.is_finite() && (1.0..=21.0).contains(&v)) {
                out.push(format!("contrast.{name} must be a ratio between 1 and 21"));
            }
        }
        if !finite_pos(c.large_size) || !finite_pos(c.large_bold_size) {
            out.push("contrast.largeSize and largeBoldSize must be positive".into());
        }
        if !(self.reading.max_chars_per_line.is_finite() && self.reading.max_chars_per_line >= 1.0) {
            out.push("reading.maxCharsPerLine must be 1 or more".into());
        }
        for (name, v) in [
            ("separators.minContrast", self.separators.min_contrast),
            ("primaryActions.minFillContrast", self.primary_actions.min_fill_contrast),
        ] {
            if !(v.is_finite() && (1.0..=21.0).contains(&v)) {
                out.push(format!("{name} must be a ratio between 1 and 21"));
            }
        }
        if !(self.colors.near_delta_e.is_finite() && self.colors.near_delta_e >= 0.0) {
            out.push("colors.nearDeltaE must be 0 or more".into());
        }
        out
    }

    /// Whether `rule` runs, given its default.
    pub fn enabled(&self, rule: &str) -> bool {
        self.rules.get(rule).is_none_or(RuleSetting::enabled)
    }

    /// The configured severity override of `rule`.
    pub fn severity(&self, rule: &str) -> Option<Severity> {
        self.rules.get(rule).and_then(RuleSetting::severity)
    }

    /// These settings for a person's review: [`crate::AUTHOR_FEEDBACK`] rules off.
    pub fn for_review(&self) -> Config {
        let mut review = self.clone();
        for &rule in crate::AUTHOR_FEEDBACK {
            review.rules.insert(rule.into(), RuleSetting::Level(RuleLevel::Off));
        }
        review
    }
}

/// `v` is on a scale of `base` multiples plus `values` (within 0.01 px).
pub(crate) fn on_scale(v: f64, base: f64, values: &[f64]) -> bool {
    const EPS: f64 = 0.01;
    let v = v.abs();
    nearest_within(v, values.iter().copied(), EPS).is_some() || on_grid(v, base, EPS)
}

/// The on-scale values nearest to `v` below and above (either may be missing).
pub(crate) fn scale_neighbors(v: f64, base: f64, values: &[f64]) -> (Option<f64>, Option<f64>) {
    let mut below: Option<f64> = None;
    let mut above: Option<f64> = None;
    let mut consider = |s: f64| {
        if s < v && below.is_none_or(|b| s > b) {
            below = Some(s);
        }
        if s > v && above.is_none_or(|a| s < a) {
            above = Some(s);
        }
    };
    for s in values {
        consider(*s);
    }
    if base > 0.0 {
        let k = (v / base).floor();
        consider(k * base);
        consider((k + 1.0) * base);
    }
    (below, above)
}

/// The nearest on-scale value (ties go to the larger, roomier one).
pub(crate) fn nearest_on_scale(v: f64, base: f64, values: &[f64]) -> Option<f64> {
    match scale_neighbors(v, base, values) {
        (Some(b), Some(a)) => Some(if v - b < a - v { b } else { a }),
        (b, a) => b.or(a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_partial_json_with_rule_settings() {
        let c = Config::from_json(
            r#"{"rules": {"naming/default-names": "off", "structure/off-pixel": "warning",
                "contrast/text": {"severity": "info"}, "accessibility/tap-target": {"enabled": false}},
                "tapTarget": {"minSize": 48}}"#,
        )
        .unwrap();
        assert!(!c.enabled("naming/default-names"));
        assert!(!c.enabled("accessibility/tap-target"));
        assert!(c.enabled("contrast/text") && c.enabled("structure/empty-or-hidden"));
        assert_eq!(c.severity("structure/off-pixel"), Some(Severity::Warning));
        assert_eq!(c.severity("contrast/text"), Some(Severity::Info));
        assert_eq!(c.severity("naming/default-names"), None);
        assert_eq!(c.tap_target.min_size, 48.0);
        assert_eq!(c.contrast.normal, 4.5);
        assert_eq!(serde_json::from_str::<Config>("{}").unwrap(), Config::default());
    }

    #[test]
    fn rejects_unknown_rules_and_bad_values() {
        let e = Config::from_json(r#"{"rules": {"contrast/txt": "off"}, "tapTarget": {"minSize": 0}}"#).unwrap_err();
        let msg = e.to_string();
        assert!(msg.contains("contrast/txt") && msg.contains("minSize"), "{msg}");
        assert!(Config::from_json(r#"{"rules": {"contrast/text": "loud"}}"#).is_err());
        assert!(Config::from_json(r#"{"contrast": {"normal": 30}}"#).is_err());
        let e = Config::from_json(r#"{"separators": {"minContrast": 0.5}, "reading": {"maxCharsPerLine": 0}}"#)
            .unwrap_err()
            .to_string();
        assert!(e.contains("separators.minContrast") && e.contains("reading.maxCharsPerLine"), "{e}");
    }

    #[test]
    fn rejects_typos_and_non_objects() {
        // serde fills a struct from a sequence, and ignored unknown keys, so these passed.
        let e = Config::from_json(r#"{"spacng": {"base": 8}}"#).unwrap_err().to_string();
        assert!(e.contains("unknown field `spacng`") && e.contains("spacing") && e.contains("line 1"), "{e}");
        let e = Config::from_json(r#"{"spacing": {"bse": 8}}"#).unwrap_err().to_string();
        assert!(e.contains("unknown field `bse`") && e.contains("base"), "{e}");
        let e = Config::from_json("[]").unwrap_err().to_string();
        assert!(e.contains("must be a JSON object") && e.contains("not an array"), "{e}");
        assert!(Config::from_json("7").unwrap_err().to_string().contains("not a number"));
        // A valid config round-trips.
        let c = Config::from_json(r#"{"rules": {"contrast/text": "error"}, "spacing": {"base": 8}}"#).unwrap();
        assert_eq!(Config::from_json(&serde_json::to_string(&c).unwrap()).unwrap(), c);
        assert_eq!(c.spacing.base, 8.0);
    }

    #[test]
    fn scale_math() {
        let v = [0.0, 1.0, 2.0];
        assert!(on_scale(12.0, 4.0, &v) && on_scale(2.0, 4.0, &v) && on_scale(0.0, 4.0, &v));
        assert!(!on_scale(13.0, 4.0, &v) && !on_scale(6.0, 4.0, &v) && !on_scale(12.5, 4.0, &v));
        assert_eq!(nearest_on_scale(13.0, 4.0, &v), Some(12.0));
        assert_eq!(nearest_on_scale(15.0, 4.0, &v), Some(16.0));
        assert_eq!(nearest_on_scale(6.0, 4.0, &v), Some(8.0));
        assert_eq!(nearest_on_scale(3.0, 4.0, &v), Some(4.0));
        assert_eq!(scale_neighbors(13.0, 4.0, &v), (Some(12.0), Some(16.0)));
        assert_eq!(nearest_on_scale(15.0, 0.0, &[12.0, 14.0, 16.0]), Some(16.0));
        assert_eq!(nearest_on_scale(99.0, 0.0, &[12.0, 14.0, 16.0]), Some(16.0));
    }
}
