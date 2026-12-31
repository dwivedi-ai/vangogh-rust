use super::*;
use crate::{FinishGate, Spent, call_tool};

const RULE: &str = "structure/hidden-arrowhead";
const PAIR: &str = r##"<Screen name="Network" w=240 h=112 fill="#fff">
    <Rect name="Inbox" x=154 y=18 w=72 h=62 fill="#1460CC"/>
    <Line name="Peer" x1=42 y1=45 x2=190 y2=45 stroke="#1460CC" strokeWeight=3 startCap="arrow" endCap="arrow"/>
</Screen>"##;

/// Pixels cannot tell a head hidden on purpose from a mistake. The agent
/// sees the finding in its write feedback and in run_lint, at any severity
/// a project sets. It never refuses finish, holds an apply or reaches the
/// person's review.
#[test]
fn a_hidden_arrowhead_is_feedback_for_the_author_only() {
    let doc = Doc::new_with_page("Page");
    let reg = Registry::standard();
    let tools = Toolset::new(&reg);
    for level in [None, Some("error")] {
        let mut cfg = RunConfig::new("arrows");
        if let Some(level) = level {
            cfg.lint = vangogh_lint::Config::from_json(&format!(r#"{{"rules":{{"{RULE}":"{level}"}}}}"#)).unwrap();
        }
        let mut draft = Draft::tracked(&doc);
        let mut ids = IdGen::for_session(2, &doc);
        let mut spent = Spent::default();
        let mut call = |draft: &mut Draft, tool: &str, input: Value| {
            call_tool(&reg, &tools, &cfg, draft, &mut ids, &mut spent, tool, &input)
        };
        let created = call(&mut draft, "markup_apply", json!({"markup":PAIR}));
        assert!(created.ok && created.result.contains("end arrowhead"), "{level:?}: {}", created.result);
        assert!(created.result.contains("If it is hidden on purpose, leave it."), "{}", created.result);
        let listed = call(&mut draft, "run_lint", json!({}));
        assert!(listed.result.contains(RULE), "{level:?}: {}", listed.result);
        assert!(FinishGate::default().check(&doc, &draft, &cfg, &[], &json!({})).is_none(), "{level:?}");
        let finish = call(&mut draft, "finish", json!({"summary":"Done."}));
        let report = crate::verify::verify(&doc, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        assert!(!serde_json::to_string(&report).unwrap().contains(RULE), "{level:?}: {report:?}");
        assert_eq!(report.lint.issues, 0, "{level:?}: {report:?}");
        let steps = [created.into_step(), listed.into_step(), finish.into_step()];
        let work = crate::completion::decide(&Stop::Finished, &steps, Some(&draft), Some(&report), Some(doc.version()));
        assert!(work.may_apply(), "{level:?}: {work:?}");
    }
}

/// After a repair, the agent can see whether the head now shows. The
/// rendered check still sees a faded or nearly matching tip; a hairline
/// one it cannot measure gives no finding.
#[test]
fn the_author_sees_whether_a_repaired_head_shows() {
    let doc = Doc::new_with_page("Page");
    let reg = Registry::standard();
    let tools = Toolset::new(&reg);
    let cfg = RunConfig::new("arrows");
    for (patch, still_hidden) in [
        (r##"stroke="#511045""##, false),
        ("x1=42 y1=45 x2=136 y2=45", false),
        (r#"endCap="none""#, false),
        (r#"endCap="none" startCap="triangleArrow""#, false),
        (r##"stroke="#1461CC""##, true),
        (r##"stroke="#FF4F09" strokeWeight=0.001"##, false),
        ("opacity=0.2", true),
    ] {
        let mut draft = Draft::tracked(&doc);
        let mut ids = IdGen::for_session(2, &doc);
        let mut spent = Spent::default();
        let mut call = |draft: &mut Draft, tool: &str, input: Value| {
            let o = call_tool(&reg, &tools, &cfg, draft, &mut ids, &mut spent, tool, &input);
            assert!(o.ok, "{}", o.result);
            o.result
        };
        call(&mut draft, "markup_apply", json!({"markup":PAIR}));
        call(&mut draft, "markup_apply", json!({"markup":format!(r#"<Line id="2:3" {patch}/>"#)}));
        let listed = call(&mut draft, "run_lint", json!({}));
        assert_eq!(listed.contains("end arrowhead"), still_hidden, "{patch}: {listed}");
        assert!(FinishGate::default().check(&doc, &draft, &cfg, &[], &json!({})).is_none(), "{patch}");
    }
}

/// A project's severity setting decides whether a blocking warning holds
/// finish: lowered to info it only informs, raised or kept it holds.
#[test]
fn configured_severity_decides_whether_a_warning_holds_finish() {
    let doc = Doc::new_with_page("Page");
    let reg = Registry::standard();
    let tools = Toolset::new(&reg);
    let clipped =
        r#"<Frame w=120 h=40 clip><Text w=400 resize="fixed" size=14>A heading that does not fit</Text></Frame>"#;
    for (level, holds) in
        [(None, true), (Some("warning"), true), (Some("error"), true), (Some("info"), false), (Some("off"), false)]
    {
        let mut cfg = RunConfig::new("overflow");
        if let Some(level) = level {
            cfg.lint =
                vangogh_lint::Config::from_json(&format!(r#"{{"rules":{{"structure/text-overflow":"{level}"}}}}"#))
                    .unwrap();
        }
        let mut draft = Draft::tracked(&doc);
        let mut ids = IdGen::for_session(2, &doc);
        let mut spent = Spent::default();
        let o =
            call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "markup_apply", &json!({"markup":clipped}));
        // Write feedback lists warnings and errors. Infos stay in lint and review.
        assert_eq!(o.result.contains("structure/text-overflow"), holds, "{level:?}: {}", o.result);
        assert_eq!(FinishGate::default().check(&doc, &draft, &cfg, &[], &json!({})).is_some(), holds, "{level:?}");
        let report = crate::verify::verify(&doc, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        assert_eq!(report.lint.new.iter().any(crate::verify::blocking), holds, "{level:?}");
    }
}

/// The agent's feedback follows the paint that changed. The review never shows it.
#[test]
fn feedback_follows_the_paint_that_changed_and_review_never_shows_it() {
    let line = r##"<Line name="Flow" x1=80 y1=24 x2=80 y2=124 stroke="#1460CC" strokeWeight=3 endCap="arrow"/>"##;
    let card = r##"<Rect x=16 y=112 w=128 h=56 fill="#1460CC"/>"##;
    let light = r##"<Line x1=72 y1=118 x2=90 y2=118 stroke="#fff" strokeWeight=22/>"##;
    let outside = format!(r#"<Frame w=160 h=176>{card}{light}</Frame>{line}"#);
    let inside = format!(r#"<Frame w=160 h=176>{card}{light}{line}</Frame>"#);
    let reg = Registry::standard();
    let tools = Toolset::new(&reg);
    for body in [inside, outside] {
        let mut doc = Doc::new_with_page("Page");
        let mut ids = IdGen::for_session(1, &doc);
        reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup":body})).unwrap();
        for (tool, args) in [
            ("markup_apply", json!({"markup":r#"<Line id="1:3" x1=72 y1=80 x2=90 y2=80/>"#})),
            ("node_delete", json!({"ids":["1:3"]})),
        ] {
            let mut draft = Draft::tracked(&doc);
            let mut spent = Spent::default();
            let cfg = RunConfig::new("paint");
            let edit = call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, tool, &args);
            assert!(edit.ok && edit.result.contains(RULE), "{body}, {tool}: {}", edit.result);
            assert!(FinishGate::default().check(&doc, &draft, &cfg, &[], &json!({})).is_none(), "author feedback");
            let report = crate::verify::verify(&doc, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
            assert!(!serde_json::to_string(&report).unwrap().contains(RULE), "{report:?}");
        }
    }
}
