use super::*;

#[tokio::test]
async fn missing_characters_require_a_choice_without_retrying_or_rewriting_the_copy() {
    let (live, reg, tools) = setup();
    let missing = '\u{10fffe}';
    let markup = format!(
        r##"<Frame w=300 h=138 fill="#fff">
<Text x=12 y=12>A{missing}B</Text>
<Text x=12 y=48>OK<span fill="#00000000">X{missing}</span></Text>
<Text x=12 y=84>Label</Text>
</Frame>"##
    );
    let provider = Provider::new(FakeProvider::new(vec![tool_turn(&[
        ("write", "markup_apply", json!({"parent":"1:1","markup":markup})),
        ("review", "run_lint", json!({"rules":["typography/missing-glyphs"]})),
        ("finish", "finish", json!({"summary":"Set the supplied copy."})),
    ])]));
    let cfg = RunConfig::new("labels");
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Use the supplied labels", &cfg, &mut |_| {})
        .await;
    assert_eq!(out.turns, 1);
    assert_eq!(out.stop, Stop::Finished);
    for step in &out.steps[..2] {
        assert!(step.ok && step.result.contains("U+10FFFE"), "{}", step.result);
    }
    let evidence = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
    let receipt = crate::completion::decide(&out.stop, &out.steps, Some(&draft), Some(&evidence), Some(live.version()));
    assert_eq!(receipt.remaining, ["Missing glyphs for U+10FFFE on 50:2."]);
    assert!(!receipt.may_apply());
    assert_eq!(
        draft.view().get("50:2".parse().unwrap()).unwrap().text.as_ref().unwrap().characters,
        format!("A{missing}B")
    );
}

#[test]
fn clipping_uses_drawn_text_and_the_actual_clipping_ancestor() {
    let reg = Registry::standard();
    let cfg = RunConfig::new("labels");
    let sentence = "Review assigned tasks before publishing to the team.";
    for (text, attrs, clip, cut) in [
        (sentence, "", true, true),
        (sentence, "alignV=\"bottom\"", true, true),
        (sentence, "alignV=\"middle\"", true, true),
        (sentence, "", false, false),
        (sentence, "truncate", true, false),
        (sentence, "opacity=0", true, false),
        (sentence, "fill=\"none\"", true, false),
        ("Confirmed\n\n\n", "", true, false),
    ] {
        let mut doc = Doc::new_with_page("Page");
        let mut ids = IdGen::for_session(2, &doc);
        let markup = format!(
            r##"<Frame name="Card" w=260 h=70 fill="#fff" clip={clip}><Frame name="Content" w=260 h=320 clip>
        <Text name="Review" x=16 y=10 w=210 h=42 size=24 resize="fixed" {attrs}>{text}</Text>
        </Frame></Frame>"##
        );
        reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup":markup})).unwrap();
        let report = vangogh_lint::lint_report(&doc, None, &cfg.lint, &crate::lint::LintProvider);
        let found = report.findings.iter().find(|f| f.rule == "structure/text-overflow");
        assert_eq!(found.is_some(), cut, "{markup}: {found:?}");
        if let Some(f) = found {
            assert_eq!(f.data["measuredGlyphs"], true);
            // Bottom and middle alignment put the first line above the inner frame.
            assert_eq!(f.data["clippedBy"], if attrs.is_empty() { "2:1" } else { "2:2" }, "{markup}");
            assert!(crate::verify::needs_repair(f));
        }
    }
}

#[test]
fn scoped_creation_uses_only_the_font_default_available_to_discovery() {
    let (mut doc, reg, tools) = setup();
    let private = "Unshared Document Alias";
    let mut ids = IdGen::for_session(50, &doc);
    reg.exec(&mut doc, &mut ids, Actor::System, "document.setDefaultFont", json!({"family":private})).unwrap();
    let root = "1:1".parse().unwrap();
    for read_roots in [Some(vec![root]), Some(doc.pages()), None] {
        let restricted = read_roots.is_some();
        let mut cfg = RunConfig::new("labels");
        cfg.read_roots = read_roots;
        cfg.write_scope = vec![root];
        let mut draft = Draft::new(&doc);
        let mut spent = crate::Spent::default();
        for (tool, args) in [
            ("find_fonts", json!({"query":"writing"})),
            ("text_create", json!({"parent":root,"characters":"Title","x":20,"y":24})),
            ("markup_apply", json!({"parent":root,"markup":r#"<Text x=20 y=56>Body</Text>"#})),
            ("markup_apply", json!({"parent":root,"markup":r#"<Text x=20 y=86 font="Explicit">Note</Text>"#})),
        ] {
            let reply = crate::call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, tool, &args);
            assert!(reply.ok, "{}", reply.result);
            if restricted {
                assert!(!reply.result.contains(private), "{tool}: {}", reply.result);
            }
        }
        let view = draft.view();
        let family = |id| view.get(id).unwrap().text.as_ref().unwrap().font_family.as_str();
        let actual = view.children(root).iter().copied().map(family).collect::<Vec<_>>();
        let default = if restricted { vangogh_render::fonts::BUNDLED_FAMILY } else { private };
        assert_eq!(actual, [default, default, "Explicit"]);
        assert_eq!(view.document().default_font_family(), Some(private));
    }
}

#[test]
fn find_fonts_reports_drawn_faces_and_bounds_discovery_without_writes() {
    let (live, reg, tools) = setup();
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let mut spent = crate::Spent::default();
    let cfg = RunConfig::new("sonnet");
    let mut find = |args, ok| {
        let result = crate::call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "find_fonts", &args);
        assert_eq!(result.ok, ok, "{}", result.result);
        if ok { serde_json::from_str::<Value>(&result.result).unwrap() } else { json!(result.result) }
    };
    let bundled = vangogh_render::fonts::BUNDLED_FAMILY;
    let exact = find(json!({"family":bundled, "weight":537, "sample":"Test"}), true);
    assert_eq!(exact["available"], true, "{exact}");
    assert_eq!(exact["resolved"]["family"], bundled);
    assert_eq!(exact["resolved"]["weight"], 537, "{exact}");
    assert!(exact["axes"].as_array().unwrap().iter().any(|a| a["tag"] == "wght"));
    assert_eq!(exact["drawn"][0]["family"], bundled, "{exact}");
    assert!(exact.get("substitution").is_none(), "{exact}");
    let missing = find(json!({"family":"No such VG 87834","sample":"Hi\u{10ffff}"}), true);
    assert_eq!(missing["available"], false);
    assert_eq!(missing["downloadable"], false);
    assert_eq!(missing["substitution"], bundled, "{missing}");
    assert_eq!(missing["drawn"][0]["family"], bundled);
    assert_eq!(missing["missing"], json!(["U+10FFFF"]), "{missing}");
    assert_eq!(missing, find(json!({"family":"No such VG 87834","sample":"Hi\u{10ffff}"}), true));
    let ranges = find(
        json!({"family":bundled.to_ascii_lowercase(),"weight":955,"italic":true,"variations":{"wdth":123},"sample":"Aa\n\u{10ffff}B"}),
        true,
    );
    assert_eq!(ranges["available"], true, "{ranges}");
    assert_eq!(ranges["unsupportedAxes"], json!(["wdth"]));
    assert_eq!(ranges["drawn"][0]["syntheticItalic"], true, "{ranges}");
    assert_eq!(ranges["missing"], json!(["U+10FFFF"]), "{ranges}");
    let plex = find(json!({"family":"ibm plex mono"}), true);
    assert_eq!(plex["downloadable"], true, "{plex}");
    let query = find(json!({"query":"pleX moNO"}), true);
    assert!(query.to_string().contains("IBM Plex Mono"), "{query}");
    let first = find(json!({"query":"a"}), true);
    assert_eq!(first["nextOffset"], 20);
    let second = find(json!({"query":"a","offset":20,"generation":first["generation"]}), true);
    assert_eq!(first["total"], second["total"]);
    assert_ne!(
        (first["available"].clone(), first["downloadable"].clone()),
        (second["available"].clone(), second["downloadable"].clone())
    );
    for args in [
        json!({"family":"A","query":"x"}),
        json!({"weight":400}),
        json!({"family":bundled,"weight":0}),
        json!({"family":bundled,"sample":"x".repeat(257)}),
        json!({"family":bundled,"variations":{"wght":100}}),
        json!({"family":"A","italics":true}),
        json!({"offset":20,"generation":u32::MAX}),
    ] {
        assert!(find(args, false).as_str().is_some_and(|s| !s.is_empty()));
    }
    assert!(draft.staged_ops().is_empty());
}

#[tokio::test]
async fn missing_fonts_preserve_the_brief_and_are_reported_once_per_layer_through_review() {
    let (live, reg, tools) = setup();
    let bundled = vangogh_render::fonts::BUNDLED_FAMILY;
    let absent = "VG Missing Label 123";
    let markup = format!(
        r##"<Frame name="Legend" w=320 h=186 fill="#fff">
<Text y=12 font="{absent}">Example</Text>
<Text y=48 font="{bundled}">AA<span font="{absent}">BB</span>CC<span font="{absent}">DD</span></Text>
<Text y=84 font="{absent}"><span font="{bundled}">Available</span></Text>
<Text y=120 font="{bundled}">Regular</Text>
</Frame>"##
    );
    let provider = Provider::new(FakeProvider::new(vec![tool_turn(&[
        ("t1", "markup_apply", json!({"parent":"1:1","markup":markup})),
        ("t2", "get_snapshot", json!({"node":"50:1"})),
        ("t3", "get_snapshot", json!({"node":"50:1","crop":"50:5"})),
        ("t4", "run_lint", json!({"rules":["typography/missing-font"]})),
        ("t5", "finish", json!({"summary":"Created the labels."})),
    ])]));
    let cfg = RunConfig::new("test");
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Use the requested font", &cfg, &mut |_| {})
        .await;
    for step in &out.steps {
        assert!(step.ok, "{}: {}", step.tool, step.result)
    }
    assert_eq!(out.stop, Stop::Finished);
    assert_eq!(out.turns, 1);
    let write = &out.steps[0].result;
    assert!(write.contains("Missing font") && write.contains("50:2, 50:3"), "{write}");
    let snap = &out.steps[1].result;
    assert!(
        snap.contains(absent) && snap.contains(bundled) && snap.contains("50:2") && snap.contains("50:3"),
        "{snap}"
    );
    assert!(!out.steps[2].result.contains(absent), "unrelated crop");
    let lint = &out.steps[3].result;
    assert!(lint.contains("50:2") && lint.contains("50:3") && !lint.contains("50:4"), "{lint}");
    let evidence = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
    assert_eq!(evidence.lint.new.iter().filter(|f| f.rule == "typography/missing-font").count(), 2);
    let receipt = crate::completion::decide(&out.stop, &out.steps, Some(&draft), Some(&evidence), Some(live.version()));
    assert!(!receipt.may_apply());
    assert!(receipt.remaining.iter().any(|s| s.contains(absent) && s.contains("50:2, 50:3")), "{receipt:?}");
    assert_eq!(draft.view().get("50:2".parse().unwrap()).unwrap().text.as_ref().unwrap().font_family, absent);
}

#[test]
fn measured_clipping_distinguishes_empty_space_and_ink_outside_the_box() {
    let reg = Registry::standard();
    let cfg = RunConfig::new("labels");
    for (text, attrs, cut, hidden) in [
        ("OK", "x=16 w=350", false, false),
        ("OK", r#"x=16 w=350 align="right""#, true, true),
        ("A long label that will go off the end", r#"x=16 fill="none""#, false, false),
        (r##"Present <span fill="#00000000">Transparent suffix</span>"##, "x=16", false, false),
        ("café", "x=16 lineHeight=8", true, false),
        ("no", "x=240 w=19", false, false),
    ] {
        let mut doc = Doc::new_with_page("Page");
        let mut ids = IdGen::for_session(2, &doc);
        let markup = format!(
            r##"<Frame name="Card" w=260 h=70 clip>
        <Text name="Review" y=1 size=24 {attrs}>{text}</Text>
        </Frame>"##
        );
        reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup":markup})).unwrap();
        let report = vangogh_lint::lint_report(&doc, None, &cfg.lint, &crate::lint::LintProvider);
        let found = report.findings.iter().find(|f| f.rule == "structure/text-overflow");
        assert_eq!(found.is_some(), cut, "{markup}: {found:?}");
        if let Some(f) = found {
            assert_eq!(f.data["measuredGlyphs"], true);
            assert_eq!(f.data["hidden"], hidden, "{markup}");
        }
    }
}

#[test]
fn clipping_rechecks_after_a_clear_container_moves_and_hides_its_private_name() {
    let reg = Registry::standard();
    let mut cfg = RunConfig::new("labels");
    let mut live = Doc::new_with_page("Page");
    let mut ids = IdGen::for_session(2, &live);
    let markup = r#"<Frame name="Private card" w=260 h=70 clip>
        <Frame w=250 h=70 fill="none"><Text x=16 y=4 size=24>Ready</Text></Frame>
    </Frame>"#;
    reg.exec(&mut live, &mut ids, Actor::System, "markup.apply", json!({"markup":markup})).unwrap();
    let mut draft = Draft::new(&live);
    let mut spent = crate::Spent::default();
    let tools = Toolset::new(&reg);
    let id: NodeId = "2:2".parse().unwrap();
    cfg.read_roots = Some(vec![id]);
    cfg.write_scope = vec![id];
    let mut call = |name, args| {
        let result = crate::call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, name, &args);
        assert!(result.ok, "{}", result.result);
        result.result
    };
    let patch = call("markup_apply", json!({"markup":r#"<Frame id="2:2" y=60/>"#}));
    let check = call("run_lint", json!({"rules":["structure/text-overflow"]}));
    let report = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
    assert!(report.lint.new.iter().any(|f| f.rule == "structure/text-overflow"));
    for result in [patch, check] {
        assert!(result.contains("structure/text-overflow"), "{result}");
        assert!(!result.contains("Private card") && !result.contains("2:1"), "{result}");
    }
}
