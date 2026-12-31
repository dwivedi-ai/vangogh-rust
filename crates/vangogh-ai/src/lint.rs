//! The design lint as a read-only AI tool (`run_lint`, TODO P5.8.1 integration): machine-checked
//! problems (contrast, tap targets, spacing and type scales, clipped text, off-pixel geometry,
//! empty layers, default names) with fixes the model applies through the regular command tools.

mod scope;
pub(crate) use scope::hide_unreadable;

use crate::agent::RunConfig;
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, Weak};
use vangogh_doc::Doc;
use vangogh_lint::provider::RenderedText;
use vangogh_lint::{Report, Severity};
use vangogh_schema::NodeId;

/// Most findings one `run_lint` answer lists (the summary still counts them all).
pub const MAX_FINDINGS: usize = 60;

/// The lint provider vanGogh runs with (AI checks, `run_lint`, the lint endpoint, run verification):
/// the renderer's real fonts for `reading/measure` ([`average_advance`]). (The lint reads the
/// design itself — auto layout, variables, semantics, components — from the document.)
#[derive(Debug, Clone, Copy, Default)]
pub struct LintProvider;

impl vangogh_lint::Provider for LintProvider {
    fn painted_bounds(&self, doc: &Doc, node: &vangogh_schema::Node) -> Option<vangogh_schema::Rect> {
        Some(vangogh_render::page_paint_bounds(doc, node))
    }

    /// Paired composition in the real renderer. Image paints are not loaded
    /// here, so an end whose composition includes one is not judged.
    fn caps(&self, doc: &Doc, ends: &[(NodeId, usize)], scale: f32) -> Vec<Option<vangogh_lint::CapSample>> {
        let composition = vangogh_render::Composition::new(doc, &vangogh_render::NoImages, None).at_scale(scale);
        ends.iter()
            .map(|&(id, vertex)| {
                let e = composition.cap(id, vertex)?;
                Some(vangogh_lint::CapSample { footprint: e.footprint, visible: e.visible, faint: e.faint })
            })
            .collect()
    }

    fn rendered_text(&self, node: &Arc<vangogh_schema::Node>) -> Option<RenderedText> {
        // A write, a lint call and completion can run on different workers.
        // Skia paragraphs stay thread-local. Share only the small report for
        // the exact immutable layer. A weak handle prevents address reuse
        // without retaining its strings, images or other document data.
        type Evidence = (Weak<vangogh_schema::Node>, u64, RenderedText);
        static CACHE: LazyLock<Mutex<HashMap<usize, Evidence>>> = LazyLock::new(Mutex::default);
        let key = Arc::as_ptr(node) as usize;
        let generation = vangogh_render::fonts::generation();
        let cache = || CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, found, report)) = cache().get(&key)
            && *found == generation
        {
            return Some(report.clone());
        }
        let ink = vangogh_render::text_ink(node)?;
        let report =
            RenderedText { bounds: ink.bounds, families: ink.families(), missing: ink.coverage.missing.clone() };
        let mut cache = cache();
        if cache.len() >= 4096 {
            cache.clear();
        }
        cache.insert(key, (Arc::downgrade(node), generation, report.clone()));
        Some(report)
    }

    fn resolved_family(&self, family: &str, weight: u16, italic: bool) -> Option<String> {
        let text = vangogh_schema::TextData {
            font_family: family.to_owned(),
            font_weight: weight,
            italic,
            ..Default::default()
        };
        let m = vangogh_render::fonts::resolve(&text.resolve(None))?;
        Some(if m.available { text.font_family } else { m.face.family_name() })
    }

    fn average_advance(&self, family: &str, weight: u16, italic: bool) -> Option<f64> {
        average_advance(family, weight, italic)
    }
}

/// Running text for measuring a font's average advance: ordinary English prose with spaces,
/// punctuation, capitals and a few digits at their usual frequency (what a reading column holds).
pub const ADVANCE_SAMPLE: &str = "Most people read a page in a pattern, not line by line. They look at the \
    first words of a heading, scan down the left edge, and stop where something answers their question. A line \
    of 50 to 75 characters is easiest to follow: shorter lines break the rhythm, and longer ones make the eye \
    lose its place on the way back. Good type gives each paragraph room, keeps related things close, and makes \
    the one action that matters easy to find. In 2001, a study of reading on screens found that 55 characters \
    per line balanced speed and comprehension.";

/// The average advance per character (em) of running text in `family` at `weight` and `italic`,
/// measured by laying [`ADVANCE_SAMPLE`] out with the renderer (shaping, kerning and variable
/// axes as the canvas draws them). `None` when the family isn't bundled, registered or installed:
/// the canvas would draw a stand-in, and the lint's table of measured families knows the real
/// font better than the stand-in does. Cached per font generation.
pub fn average_advance(family: &str, weight: u16, italic: bool) -> Option<f64> {
    type Key = (String, u16, bool, u64);
    static CACHE: Mutex<Option<HashMap<Key, Option<f64>>>> = Mutex::new(None);
    let key = (family.to_ascii_lowercase(), weight, italic, vangogh_render::fonts::generation());
    if let Some(hit) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().get(&key) {
        return *hit;
    }
    let measured = has_family(family, weight, italic).then(|| {
        let text = vangogh_schema::TextData {
            characters: ADVANCE_SAMPLE.into(),
            font_family: family.into(),
            font_weight: weight,
            italic,
            font_size: 100.0,
            resize: vangogh_schema::TextResize::AutoWidth,
            ..Default::default()
        };
        let (width, ..) = vangogh_render::text_metrics(&text, None);
        width / (100.0 * ADVANCE_SAMPLE.chars().count() as f64)
    });
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().insert(key, measured);
    measured
}

fn has_family(family: &str, weight: u16, italic: bool) -> bool {
    use vangogh_lint::Provider;
    LintProvider.resolved_family(family, weight, italic).is_some_and(|f| f == family)
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    #[serde(default)]
    scope: Option<Vec<NodeId>>,
    #[serde(default)]
    rules: Option<Vec<String>>,
}

/// The `run_lint` tool's input schema.
pub fn input_schema() -> Value {
    serde_json::json!({
        "type": "object",
        "properties": {
            "scope": {
                "type": "array", "items": { "type": "string" },
                "description": "Layer ids to check (screens, frames, any layer). Default: the run's scope."
            },
            "rules": {
                "type": "array", "items": { "type": "string", "enum": vangogh_lint::RULE_IDS },
                "description": "Only these rules (default: every rule the project enables)."
            }
        },
        "additionalProperties": false
    })
}

/// Lint what the run may read. Returns (ok, text for the model).
pub fn run(doc: &Doc, cfg: &RunConfig, input: &Value) -> (bool, String) {
    let input: Input = match serde_json::from_value(input.clone()) {
        Ok(i) => i,
        Err(e) => return (false, format!("invalid_args: {e}")),
    };
    let scope = match input.scope.filter(|s| !s.is_empty()) {
        Some(ids) => {
            if let Some(id) = ids.iter().find(|id| doc.get(**id).is_none()) {
                return (false, format!("node {id} does not exist"));
            }
            let readable = scope::within(doc, cfg.read_roots.as_deref());
            if let Some(id) = ids.iter().find(|id| !readable(**id)) {
                return (false, format!("{id} is outside what this project lets the AI read"));
            }
            Some(ids)
        }
        // The run's scope, else what it may read, else the whole file.
        None if !cfg.write_scope.is_empty() => Some(cfg.write_scope.clone()),
        None => cfg.read_roots.clone(),
    };
    let mut report = vangogh_lint::lint_report(doc, scope.as_deref(), &cfg.lint, &LintProvider);
    crate::verify::silence_off_hints(&mut report, &cfg.rules);
    // `rules: []` means no filter, not "check nothing and call it healthy".
    if let Some(rules) = input.rules.as_ref().filter(|r| !r.is_empty()) {
        if let Some(bad) = rules.iter().find(|r| !vangogh_lint::RULE_IDS.contains(&r.as_str())) {
            return (false, format!("unknown rule {bad:?}; rules: {}", vangogh_lint::RULE_IDS.join(", ")));
        }
        report.findings.retain(|f| rules.contains(&f.rule));
    }
    hide_unreadable(doc, cfg, &mut report.findings);
    if cfg.read_roots.is_some() || !cfg.write_scope.is_empty() || input.rules.is_some_and(|rules| !rules.is_empty()) {
        report.summary = vangogh_lint::finding::Summary::of(&report.findings, report.summary.nodes_checked);
    }
    (true, render(&report))
}

/// A report as the model reads it: the summary, then one finding per line, most severe first,
/// each with the fix to apply (`command` + JSON args, as the command tools take them).
pub fn render(report: &Report) -> String {
    let s = &report.summary;
    if report.findings.is_empty() {
        return format!("No problems found in {} layers (health {}/100).", s.nodes_checked, s.score);
    }
    let mut out = format!(
        "Health {}/100 · {} errors, {} warnings, {} notes in {} layers ({} with a fix).",
        s.score, s.errors, s.warnings, s.infos, s.nodes_checked, s.fixable
    );
    let mut findings: Vec<_> = report.findings.iter().collect();
    findings.sort_by_key(|f| priority(f));
    for f in findings.iter().take(MAX_FINDINGS) {
        out.push('\n');
        out.push_str(&finding_line(f));
    }
    if findings.len() > MAX_FINDINGS {
        out.push_str(&format!("\n(first {MAX_FINDINGS} of {}; pass scope or rules to see the rest)", findings.len()));
    }
    out
}

/// Keep finish blockers ahead of advisory results of the same severity.
/// Otherwise a long list of spacing suggestions can hide a clipped label.
pub(crate) fn priority(f: &vangogh_lint::Finding) -> std::cmp::Reverse<(Severity, bool)> {
    std::cmp::Reverse((f.severity, crate::verify::blocking(f)))
}

/// One finding as the model reads it: `- error rule on id: message Fix: tool {args}`.
pub fn finding_line(f: &vangogh_lint::Finding) -> String {
    let severity = match f.severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "note",
    };
    let mut line = format!("- {severity} {} on {}: {}", f.rule, f.node_id, f.message);
    if let Some(fix) = f.fix.as_ref().filter(|x| x.available) {
        let label = match f.rule.as_str() {
            "consistency/off-scale-spacing" | "consistency/type-scale" if f.severity != Severity::Error => "Option",
            _ => "Fix",
        };
        line.push_str(&format!(" {label}: {} {}", crate::tools::tool_name(&fix.command), fix.args));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use vangogh_commands::Registry;
    use vangogh_doc::{Actor, IdGen};

    #[test]
    fn configured_scale_suggestions_respect_explicit_severity_and_keep_repairs_first() {
        let mut doc = Doc::new_with_page("Test");
        let mut ids = IdGen::for_session(1, &doc);
        let mark = r##"<Frame layout="vertical" gap=6 w=220 h=38 clip fill="#FFF">
            <Text size=17>First</Text><Text size=17>Second</Text></Frame>"##;
        Registry::standard()
            .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": mark }))
            .unwrap();
        let report = |cfg: vangogh_lint::Config| {
            let result = vangogh_lint::lint_report(&doc, None, &cfg, &LintProvider);
            render(&result)
        };
        // A project's declared scales; without them neither rule has a scale to apply.
        let s =
            report(serde_json::from_value(json!({"spacing":{"base":4}, "typeScale":{"sizes":[12, 16, 20]}})).unwrap());
        let undeclared = report(Default::default());
        assert!(!undeclared.contains("off-scale-spacing") && !undeclared.contains("type-scale"), "{undeclared}");
        let warning = |s: &str, name: &str| {
            s.lines().find(|l| l.contains(name)).unwrap_or_else(|| panic!("{name}: {s}")).to_owned()
        };
        assert!(s.lines().nth(1).unwrap().contains("structure/text-overflow"), "{s}");
        for id in ["consistency/off-scale-spacing", "consistency/type-scale"] {
            let line = warning(&s, id);
            assert!(line.contains("project") && line.contains("Option:"), "{line}");
        }
        let custom = report(
            serde_json::from_value(json!({
                "rules":{"consistency/type-scale":"error"}, "spacing":{"base":6}, "typeScale":{"sizes":[12, 16, 20]}
            }))
            .unwrap(),
        );
        assert!(!custom.contains("consistency/off-scale-spacing"), "{custom}");
        let line = warning(&custom, "consistency/type-scale");
        assert!(line.contains("- error") && line.contains("Fix:"), "{line}");
    }

    /// A phone screen with low-contrast text (1:2) and a default-named rectangle (1:3), and a
    /// second screen (1:4) with its own low-contrast text (1:5).
    fn doc() -> Doc {
        let mut doc = Doc::new_with_page("Page 1");
        let mut ids = IdGen::for_session(1, &doc);
        let markup = "<Screen name=\"A\" device=\"phone\"><Text name=\"Hint\" x=24 y=24 size=14 fill=\"#E5E5E5\">Low contrast</Text><Rect x=24 y=80 w=100 h=40 fill=\"#1473E6\"/></Screen><Screen name=\"B\" device=\"phone\" x=500><Text name=\"Faint\" x=24 y=24 size=14 fill=\"#EEEEEE\">Also faint</Text></Screen>";
        Registry::standard()
            .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": markup }))
            .unwrap();
        doc
    }

    fn id(s: &str) -> NodeId {
        s.parse().unwrap()
    }

    #[test]
    fn findings_come_with_the_tool_call_that_fixes_them() {
        let doc = doc();
        let cfg = RunConfig::new("m");
        let (ok, text) = run(&doc, &cfg, &json!({}));
        assert!(ok, "{text}");
        assert!(text.starts_with("Health "), "{text}");
        let contrast = text.lines().find(|l| l.contains("contrast/text on 1:2")).expect("the hint is flagged");
        assert!(contrast.starts_with("- error") && contrast.contains("Fix: node_setFill {"), "{contrast}");
        // Errors come before notes.
        let lines: Vec<&str> = text.lines().collect();
        let first_note = lines.iter().position(|l| l.starts_with("- note"));
        let last_error = lines.iter().rposition(|l| l.starts_with("- error"));
        assert!(first_note.is_none_or(|n| last_error.is_some_and(|e| e < n)), "{text}");
        // Only some rules.
        let (_, only) = run(&doc, &cfg, &json!({ "rules": ["naming/default-names"] }));
        assert!(only.contains("naming/default-names") && !only.contains("contrast/text"), "{only}");
        let (ok, bad) = run(&doc, &cfg, &json!({ "rules": ["nope"] }));
        assert!(!ok && bad.contains("unknown rule"));
    }

    #[test]
    fn it_checks_the_runs_scope_and_never_reads_past_the_read_policy() {
        let doc = doc();
        let mut cfg = RunConfig::new("m");
        cfg.write_scope = vec![id("1:1")];
        let (_, text) = run(&doc, &cfg, &json!({}));
        assert!(text.contains("on 1:2") && !text.contains("on 1:5"), "the run's scope by default: {text}");
        let (_, other) = run(&doc, &cfg, &json!({ "scope": ["1:4"] }));
        assert!(other.contains("on 1:5") && !other.contains("on 1:2"), "{other}");
        cfg.read_roots = Some(vec![id("1:1")]);
        let (ok, refused) = run(&doc, &cfg, &json!({ "scope": ["1:4"] }));
        assert!(!ok && refused.contains("outside what this project lets the AI read"), "{refused}");
        let (ok, missing) = run(&doc, &cfg, &json!({ "scope": ["9:9"] }));
        assert!(!ok && missing.contains("does not exist"));
    }

    #[test]
    fn findings_never_name_layers_past_the_read_policy() {
        let mut doc = Doc::new_with_page("Page 1");
        let mut ids = IdGen::for_session(1, &doc);
        let markup = "<Screen name=\"S\" device=\"phone\"><Rect name=\"Q3 salary chart\" w=300 h=200 fill=\"#1473E6\" blend=\"multiply\"/><Text name=\"Label\" x=24 y=24 size=14 fill=\"#000000\">Revenue</Text></Screen>";
        Registry::standard()
            .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": markup }))
            .unwrap();
        let mut cfg = RunConfig::new("m");
        let (_, open) = run(&doc, &cfg, &json!({ "rules": ["contrast/text"] }));
        assert!(open.contains("Q3 salary chart"), "readable backdrops are named: {open}");
        // Only the text may be read (readScope "selection"): its backdrop stays anonymous.
        cfg.read_roots = Some(vec![id("1:3")]);
        cfg.write_scope = vec![id("1:3")];
        let (ok, text) = run(&doc, &cfg, &json!({ "rules": ["contrast/text"] }));
        assert!(ok && text.contains("on 1:3") && text.contains("sits on a layer with a blend mode outside"), "{text}");
        assert!(!text.contains("Q3 salary chart") && !text.contains("1:2"), "{text}");
        // An empty rule list filters nothing.
        let (_, all) = run(&doc, &cfg, &json!({ "rules": [] }));
        assert!(all.contains("contrast/text on 1:3"), "{all}");
    }

    #[test]
    fn long_reports_are_capped() {
        let mut doc = Doc::new_with_page("Page 1");
        let mut ids = IdGen::for_session(1, &doc);
        let rects: String =
            (0..MAX_FINDINGS + 10).map(|i| format!("<Rect x={} y=0 w=10 h=10 fill=\"#000000\"/>", i * 20)).collect();
        Registry::standard()
            .exec(
                &mut doc,
                &mut ids,
                Actor::System,
                "markup.apply",
                json!({ "markup": format!("<Screen name=\"S\" device=\"desktop\">{rects}</Screen>") }),
            )
            .unwrap();
        let (_, text) = run(&doc, &RunConfig::new("m"), &json!({ "rules": ["naming/default-names"] }));
        assert_eq!(text.lines().filter(|l| l.starts_with("- ")).count(), MAX_FINDINGS);
        assert!(text.contains(&format!("(first {MAX_FINDINGS} of {}", MAX_FINDINGS + 10)), "{text}");
    }

    #[test]
    fn average_advance_is_measured_from_the_real_font_or_left_to_the_table() {
        // Geist is bundled: measured, close to vangogh-lint's table value (0.465 em, from its hmtx
        // without kerning), and bold runs wider.
        let geist = average_advance("Geist", 400, false).expect("Geist is bundled");
        assert!((geist - 0.465).abs() < 0.465 * 0.05, "Geist measures {geist:.3} em");
        let bold = average_advance("geist", 700, false).unwrap();
        assert!(bold > geist * 1.02, "bold {bold:.3} vs regular {geist:.3}");
        // A family the renderer doesn't have is the table's (or the default's) business.
        assert_eq!(average_advance("No Such Family 9000", 400, false), None);
        // The provider hands it to reading/measure.
        assert_eq!(vangogh_lint::Provider::average_advance(&LintProvider, "Geist", 400, false), Some(geist));
    }

    #[test]
    fn hints_whose_design_sense_rule_is_off_are_silenced() {
        let mut doc = Doc::new_with_page("Page 1");
        let mut ids = IdGen::for_session(1, &doc);
        let body = "Reading is easier when lines are not too long. ".repeat(12);
        let markup = format!(
            "<Screen name=\"A\" device=\"desktop\"><Text name=\"Body\" x=40 y=40 w=1000 size=17 resize=\"autoHeight\" fill=\"#111111\">{body}</Text></Screen>"
        );
        Registry::standard()
            .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": markup }))
            .unwrap();
        let mut cfg = RunConfig::new("m");
        let (_, text) = run(&doc, &cfg, &json!({}));
        let hint = text.lines().find(|l| l.contains("reading/measure on 1:2")).unwrap_or_else(|| panic!("{text}"));
        assert!(hint.starts_with("- note"), "{hint}");
        cfg.rules.off.push(crate::skills::RuleNote { rule: "read-measure".into(), note: "".into(), date: "".into() });
        let (_, quiet) = run(&doc, &cfg, &json!({}));
        assert!(!quiet.contains("reading/measure"), "{quiet}");
    }
}
