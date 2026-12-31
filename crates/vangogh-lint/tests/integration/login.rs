//! A realistic login screen with the classic mistakes: a light-gray placeholder on white, a tiny
//! close button, an off-scale 13 px gap and default layer names. The lint must report exactly
//! these, with fixes that clear them.

use crate::common;

use common::{apply_fix, assert_fixes_valid, run};
use vangogh_doc::Doc;
use vangogh_lint::{Category, Config, Severity, lint_report};
use vangogh_schema::{Document, NodeId};

fn login() -> Doc {
    let text = include_str!("../fixtures/login-screen.json");
    Doc::from_document(serde_json::from_str::<Document>(text).unwrap()).unwrap()
}

fn id(s: &str) -> NodeId {
    s.parse().unwrap()
}

#[test]
fn reports_exactly_the_planted_problems() {
    let doc = login();
    let findings = run(&doc);
    let got: Vec<(&str, String, Severity)> =
        findings.iter().map(|f| (f.rule.as_str(), f.node_id.to_string(), f.severity)).collect();
    assert_eq!(
        got,
        vec![
            ("accessibility/tap-target", "1:2".into(), Severity::Warning),
            ("contrast/text", "1:7".into(), Severity::Error),
            ("consistency/off-scale-spacing", "1:8".into(), Severity::Warning),
            ("naming/default-names", "1:10".into(), Severity::Info),
            ("naming/default-names", "1:12".into(), Severity::Info),
        ],
        "{findings:#?}"
    );
    for f in &findings {
        assert_eq!(f.page_id, id("0:1"));
        assert_eq!(f.screen_id, Some(id("1:1")));
    }

    let tap = &findings[0];
    assert_eq!(tap.category, Category::Accessibility);
    assert_eq!(tap.data["width"], 24.0);
    assert_eq!(tap.data["device"], "phone");
    assert_eq!(tap.data["detectedBy"], "name");
    assert!(tap.message.contains("24×24") && tap.message.contains("44×44"), "{}", tap.message);
    assert_eq!(tap.fix.as_ref().unwrap().command, "node.setGeometry");

    let contrast = &findings[1];
    assert_eq!(contrast.data["ratio"], 1.47);
    assert_eq!(contrast.data["required"], 4.5);
    assert_eq!(contrast.data["background"], "#FFFFFF");
    assert_eq!(contrast.data["textColor"], "#D1D5DB");
    assert_eq!(contrast.data["backgroundLayers"], serde_json::json!(["1:6"]));
    let fix = contrast.fix.as_ref().unwrap();
    assert_eq!(fix.command, "node.setFill");
    assert_eq!(fix.args["color"], contrast.data["suggestedColor"]);
    assert!(contrast.message.contains("1.47:1") && contrast.message.contains("4.5:1"), "{}", contrast.message);

    let gap = &findings[2];
    assert_eq!(gap.data["gap"], 13.0);
    assert_eq!(gap.data["suggested"], 12.0);
    assert_eq!(gap.data["previous"], "1:6");
    let fix = gap.fix.as_ref().unwrap();
    assert_eq!(fix.command, "node.setStackGaps");
    assert_eq!(
        fix.args,
        serde_json::json!({
            "start": "1:6", "order": "d274e8b9401a3cdf",
            "gaps": [{ "before": "1:6", "after": "1:8", "from": 13.0, "to": 12.0 }]
        })
    );

    assert_eq!(findings[3].fix.as_ref().unwrap().args, serde_json::json!({ "id": "1:10", "name": "Sign in button" }));
    assert_eq!(findings[4].fix.as_ref().unwrap().args, serde_json::json!({ "id": "1:12", "name": "Divider" }));
}

#[test]
fn every_fix_dry_runs_and_applying_them_all_clears_the_screen() {
    let mut doc = login();
    let findings = run(&doc);
    assert_fixes_valid(&doc, &findings);
    // Fixes are independent: apply them one after another against the evolving document.
    for f in &findings {
        apply_fix(&mut doc, f);
    }
    doc.check_invariants().unwrap();
    let after = run(&doc);
    assert!(after.is_empty(), "{after:#?}");
    // The close button grew around its center and its glyph stayed where it was.
    let close = doc.get(id("1:2")).unwrap();
    assert_eq!(doc.get(id("1:8")).unwrap().transform.f, 60.);
    assert_eq!(doc.get(id("1:10")).unwrap().transform.f, 124.);
    assert_eq!((close.transform.e, close.transform.f, close.size.w, close.size.h), (324.0, 46.0, 44.0, 44.0));
    assert_eq!(doc.world_bounds(id("1:3")).unwrap().x, 338.0);
}

#[test]
fn summary_counts_and_health_score() {
    let doc = login();
    let r = lint_report(&doc, None, &crate::common::scales(), &());
    let s = &r.summary;
    assert_eq!((s.total, s.errors, s.warnings, s.infos, s.fixable), (5, 1, 2, 2, 5));
    assert_eq!(s.by_category[&Category::Accessibility], 2);
    assert_eq!(s.by_category[&Category::Consistency], 1);
    assert_eq!(s.by_category[&Category::Naming], 2);
    assert_eq!(s.by_category[&Category::Layout], 0);
    assert_eq!(s.by_rule["naming/default-names"], 2);
    assert_eq!(s.nodes_checked, 13);
    assert!(s.score > 40 && s.score < 80, "{}", s.score);
    // Serializes camelCase for the web and the AI tool.
    let v = serde_json::to_value(&r).unwrap();
    assert_eq!(v["findings"][0]["nodeId"], "1:2");
    assert_eq!(v["summary"]["byCategory"]["accessibility"], 2);
}

#[test]
fn scope_limits_findings_to_a_subtree() {
    let doc = login();
    let form = [id("1:5")];
    let r = lint_report(&doc, Some(&form), &crate::common::scales(), &());
    let got: Vec<String> = r.findings.iter().map(|f| f.node_id.to_string()).collect();
    assert_eq!(got, ["1:7", "1:8", "1:10"]);
    assert_eq!(r.summary.nodes_checked, 7);
    // Unknown ids are ignored; the root means everything.
    assert!(lint_report(&doc, Some(&[id("9:9")]), &crate::common::scales(), &()).findings.is_empty());
    assert_eq!(lint_report(&doc, Some(&[id("0:0")]), &crate::common::scales(), &()).findings.len(), 5);
}

#[test]
fn config_turns_rules_off_and_changes_severity() {
    let doc = login();
    let config = Config::from_json(
        r#"{"rules": {"naming/default-names": "off", "contrast/text": "warning"}, "tapTarget": {"minSize": 24}, "spacing": {"base": 4}}"#,
    )
    .unwrap();
    let r = lint_report(&doc, None, &config, &());
    let got: Vec<(&str, Severity)> = r.findings.iter().map(|f| (f.rule.as_str(), f.severity)).collect();
    assert_eq!(got, [("contrast/text", Severity::Warning), ("consistency/off-scale-spacing", Severity::Warning)]);
}
