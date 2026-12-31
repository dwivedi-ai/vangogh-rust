use super::*;
use crate::completion::{WorkReceipt, WorkState};

fn rows(x: f64, gap: f64) -> Value {
    let markup = format!(
        r##"<Screen name="List" x=-40 y=10 w=400 h=300 fill="#fff">
        <Rect name="A" x=20 y=20 w=300 h=20 fill="#1f4266"/>
        <Rect name="B" x={x} y=48 w=300 h=20 fill="#1f4266"/>
        <Rect name="C" x=20 y={} w=300 h=20 fill="#1f4266"/>
        </Screen>"##,
        68.0 + gap
    );
    json!({"parent":"0:1","markup":markup})
}

const REQUEST: &str = "Create three rows with the same left edge and 8 px gaps.";

fn receipt(calls: &[(&str, Value)]) -> (Vec<crate::Step>, WorkReceipt) {
    run_calls(calls, &[])
}

fn run_calls(calls: &[(&str, Value)], refused: &[usize]) -> (Vec<crate::Step>, WorkReceipt) {
    let live = Doc::new_with_page("Page");
    let registry = Registry::standard();
    let tools = Toolset::new(&registry);
    let cfg = RunConfig::new("list");
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(2, &live);
    let mut spent = crate::Spent::default();
    let steps = calls
        .iter()
        .chain([&("finish", json!({"summary":"Rows."}))])
        .enumerate()
        .map(|(index, (tool, args))| {
            let call = crate::call_tool(&registry, &tools, &cfg, &mut draft, &mut ids, &mut spent, tool, args);
            if index == calls.len() && !call.ok {
                // Finish waits for each declared deliverable the agent can still settle.
                assert!(matches!(call.effect, crate::completion::Effect::WorkOpen), "{}", call.result);
            } else {
                assert_eq!(call.ok, !refused.contains(&index), "{tool} {args}: {}", call.result);
            }
            call.into_step()
        })
        .collect::<Vec<_>>();
    // An agent that stops after a refused finish ends its turn without one.
    let stop = if steps.last().is_some_and(|s| s.ok) { Stop::Finished } else { Stop::EndTurn };
    let report = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
    let receipt = crate::completion::decide(&stop, &steps, Some(&draft), Some(&report), Some(live.version()));
    (steps, receipt)
}

#[test]
fn outcomes_are_independent_of_lint_and_intentional_asymmetry() {
    for (x, gap, failures) in
        [(20., 8., 0), (21., 8., 1), (28., 8., 1), (20., 24., 1), (28., 24., 2), (20., 9., 1), (20.25, 8.5, 2)]
    {
        for children in [false, true] {
            let targets = if children { json!(["2:1"]) } else { json!(["2:2", "2:3", "2:4"]) };
            let (steps, work) = receipt(&[
                ("markup_apply", rows(x, gap)),
                (
                    "track_work",
                    json!({"id":"list","expected":REQUEST,"targets":targets,
                    "check":{"children":children,"count":3,"align":"left","gapY":8}}),
                ),
            ]);
            let item = &json!(work)["commitments"][0];
            assert_eq!(work.may_apply(), failures == 0, "{work:?}");
            assert_eq!(item["result"]["subjects"], 3, "{item}");
            if failures == 0 {
                assert_eq!(item["result"]["state"], "passed");
            } else {
                assert_eq!(work.state, WorkState::Partial);
                assert_eq!(item["result"]["state"], "failed");
                assert_eq!(item["result"]["failures"], failures);
                assert!(steps[1].result.contains("2:3"), "{}", steps[1].result);
                for ex in item["result"]["examples"].as_array().unwrap() {
                    assert_ne!(ex["expected"], ex["actual"]);
                }
            }
        }
    }
    // An intentional stagger is measured by what was asked: here, only the count.
    let stagger =
        json!({"id":"list","expected":"Stagger the rows.","targets":["2:1"],"check":{"children":true,"count":3}});
    let (_, work) = receipt(&[("markup_apply", rows(28., 24.)), ("track_work", stagger)]);
    assert!(work.may_apply(), "{work:?}");
    assert_eq!(json!(work)["commitments"][0]["result"]["state"], "passed");
}

/// Nothing to measure is refused at once, with what to add, and never
/// recorded as unverified work. Removing a recorded check is refused too.
#[test]
fn a_declaration_without_a_check_is_refused_with_what_to_add() {
    let prose = json!({"id":"list","expected":"Stagger the rows.","targets":["2:1"]});
    let measured = json!({"id":"list","expected":REQUEST,"targets":["2:1"],"check":{"children":true,"count":3}});
    let (steps, work) = run_calls(
        &[
            ("markup_apply", rows(20., 8.)),
            ("track_work", prose),
            ("track_work", measured),
            ("track_work", json!({"id":"list","check":null})),
        ],
        &[1, 3],
    );
    for (step, kept) in [(&steps[1], false), (&steps[3], true)] {
        let text = &step.result;
        assert!(text.contains("Add a check") && text.contains("gapY") && text.contains("Leave out"), "{text}");
        assert_eq!(text.contains("The recorded list keeps its check."), kept, "{text}");
    }
    assert_eq!(work.commitments[0].check.unwrap().count, Some(3));
    assert!(work.may_apply(), "{work:#?}");
}

#[test]
fn outcome_declarations_survive_updates_and_follow_actual_edits() {
    let declare = ("track_work", json!({"id":"stack","expected":REQUEST,"check":{"gapY":8,"align":"left"}}));
    let link = ("track_work", json!({"id":"stack","targets":["2:2","2:3","2:4"]}));
    let edit = ("node_setPosition", json!({"id":"2:3","x":21,"y":48}));
    let (steps, mut work) = receipt(&[
        declare,
        ("markup_apply", rows(20., 8.)),
        link,
        edit,
        ("track_work", json!({"id":"stack","expected":"Three labels"})),
    ]);
    assert!(steps[2].result.contains("passed"));
    assert!(steps[3].result.contains("2:3 left vs 2:2 is -19 px, expected -20 px (+1 px)"), "{}", steps[3].result);
    assert_eq!(work.state, WorkState::Partial);
    assert_eq!(work.commitments[0].expected, "Three labels");
    assert!(work.commitments[0].open());
    work.invalidate();
    assert_eq!(json!(work)["commitments"][0]["result"]["state"], "unverified");
    assert!(work.commitments[0].targets.is_empty());

    let (steps, work) = receipt(&[
        ("markup_apply", rows(21., 8.)),
        (
            "track_work",
            json!({"id":"stack","expected":REQUEST,"targets":["2:1"],
            "check":{"children":true,"count":3,"gapY":8,"align":"left"}}),
        ),
        ("node_setPosition", json!({"id":"2:3","x":20,"y":48})),
    ]);
    assert!(steps[2].result.contains("Layout passed"));
    assert!(work.may_apply(), "{work:?}");
}

/// An edit that never touches the rows can still change what they show.
/// The result the agent reads after each edit, and the refusal of a
/// `finish` in the same response, must follow it.
#[test]
fn an_edit_composed_with_linked_rows_remeasures_them() {
    let cover = |parent: &str, x: i32| {
        let markup = format!(r##"<Rect x={x} y=0 w=400 h=300 fill="#FFFFFF"/>"##);
        ("markup_apply", json!({"parent":parent,"markup":markup}))
    };
    let (steps, work) = receipt(&[
        ("markup_apply", rows(20., 8.)),
        (
            "track_work",
            json!({"id":"stack","expected":REQUEST,"targets":["2:2","2:3","2:4"],"check":{"gapY":8,"align":"left"}}),
        ),
        cover("0:1", 600),
        cover("2:1", 0),
        ("node_setPosition", json!({"id":"2:6","x":0,"y":70})),
        ("node_delete", json!({"ids":["2:6"]})),
    ]);
    assert!(steps[1].result.contains("Layout passed"), "{}", steps[1].result);
    assert!(!steps[2].result.contains("stack"), "a separate layer on the page: {}", steps[2].result);
    assert!(steps[3].result.contains("stack · Unverified. 2:2 adds no visible pixels"), "{}", steps[3].result);
    assert!(steps[4].result.contains("stack · Unverified. 2:4 adds no visible pixels"), "{}", steps[4].result);
    assert!(steps[5].result.contains("stack · Layout passed"), "{}", steps[5].result);
    assert!(work.may_apply(), "{work:?}");
}

/// Rows placed on the page compose with every screen under them, so an
/// edit inside a screen can hide them.
#[test]
fn an_edit_inside_a_screen_remeasures_rows_drawn_over_it() {
    let rows: String =
        (0..3).map(|i| format!(r##"<Rect x=20 y={} w=300 h=20 fill="#285097"/>"##, 20 + 28 * i)).collect();
    let markup = format!(
        r##"<Screen name="S" w=400 h=300 fill="#fff"><Rect name="Panel" w=400 h=300 fill="#FFFFFF"/></Screen>{rows}"##
    );
    let (steps, work) = receipt(&[
        ("markup_apply", json!({"parent":"0:1","markup":markup})),
        (
            "track_work",
            json!({"id":"rows","expected":REQUEST,"targets":["2:3","2:4","2:5"],"check":{"gapY":8,"align":"left"}}),
        ),
        ("node_setFill", json!({"ids":["2:2"],"color":"#285097"})),
    ]);
    assert!(steps[1].result.contains("Layout passed"), "{}", steps[1].result);
    assert!(steps[2].result.contains("rows · Unverified. 2:3 adds no visible pixels"), "{}", steps[2].result);
    assert!(!work.may_apply(), "{work:?}");
}

/// Wrapping places the same children in rows the layout decides. A linked
/// row follows the solved positions when a container edit reflows it.
#[test]
fn a_wrapped_row_is_measured_where_the_layout_places_it() {
    let tiles = r##"<Rect w=60 h=24 fill="#285097"/>"##.repeat(5);
    let grid = format!(
        r##"<Screen name="Tiles" w=400 h=300 fill="#fff"><Frame x=10 y=10 w=220 h=80 layout="horizontal" wrap gap=8 fill="none">{tiles}</Frame></Screen>"##
    );
    let row = json!({"id":"row","expected":"Three tiles per row, 8 px apart","targets":["2:3","2:4","2:5"],
        "check":{"align":"top","gapX":8}});
    let column =
        json!({"id":"column","expected":"Rows start at one edge","targets":["2:3","2:6"],"check":{"align":"left"}});
    let (steps, work) = receipt(&[
        ("markup_apply", json!({"parent":"0:1","markup":grid})),
        ("track_work", row),
        ("track_work", column),
        ("markup_apply", json!({"markup":r#"<Frame id="2:2" w=150/>"#})),
    ]);
    assert!(steps[1].result.contains("Layout passed (3 layers)"), "{}", steps[1].result);
    assert!(steps[2].result.contains("Layout passed (2 layers)"), "{}", steps[2].result);
    // Two tiles fit in 150 px. The third wraps to the next row and pushes
    // the linked fourth tile into the second column.
    for line in [
        "row · Layout failed (2).",
        "2:5 top vs 2:3 is 34 px, expected 10 px (+24 px).",
        "2:5 gapX vs 2:4 is -128 px, expected 8 px (-136 px).",
        "column · Layout failed (1).",
        "2:6 left vs 2:3 is 78 px, expected 10 px (+68 px).",
    ] {
        assert!(steps[3].result.contains(line), "{line}: {}", steps[3].result);
    }
    assert!(!work.may_apply(), "{work:?}");
}

#[test]
fn updating_one_measurement_keeps_the_group_and_all_other_requirements() {
    let check = json!({"children":true,"count":3,"align":"left","gapY":8});
    let declaration = ("track_work", json!({"id":"rows","expected":REQUEST,"targets":["2:1"],"check":check}));
    let (steps, work) = receipt(&[
        ("markup_apply", rows(28., 24.)),
        declaration.clone(),
        ("track_work", json!({"id":"rows","check":{"count":3}})),
    ]);
    assert!(!work.may_apply());
    assert_eq!(work.commitments[0].check, Some(serde_json::from_value(check).unwrap()));
    assert!(steps[2].result.contains("failed (2)"), "{}", steps[2].result);
    let (_, work) = receipt(&[
        ("markup_apply", rows(20., 8.)),
        declaration,
        ("track_work", json!({"id":"rows","targets":["2:2","2:3","2:4"],"check":{"children":false,"gapY":8}})),
    ]);
    assert!(work.may_apply(), "{work:?}");
    assert_eq!(json!(work.commitments[0].check)["align"], "left");
}

#[test]
fn corrected_declarations_need_the_same_subjects_and_a_verified_result() {
    let valid = json!({"id":"list","expected":REQUEST,"targets":["2:1"],
        "check":{"children":true,"count":3,"align":"left","gapY":8}});
    for (name, recovered) in [
        ("repeated", true),
        ("typo", true),
        ("numeric", true),
        ("other", false),
        ("target", false),
        ("scope", false),
        ("altered", false),
        ("wrong", false),
    ] {
        let mut failed = valid.clone();
        let mut retry = valid.clone();
        match name {
            "repeated" => failed["targets"] = json!(["2:1", "2:1"]),
            "target" => failed["targets"] = json!(["2:2", "2:2"]),
            "scope" => failed["targets"] = json!(["5:128"]),
            "numeric" => failed["check"]["count"] = json!("3"),
            _ => {
                failed["check"].as_object_mut().unwrap().remove("align");
                failed["check"]["algin"] = json!("left");
                if name == "other" {
                    retry["id"] = json!("other");
                }
                if name == "altered" {
                    retry["check"]["align"] = json!("right");
                }
            }
        }
        let (_, work) = run_calls(
            &[
                ("markup_apply", rows(if name == "wrong" { 28. } else { 20. }, 8.)),
                ("track_work", failed),
                ("track_work", retry),
            ],
            &[1],
        );
        assert_eq!(work.may_apply(), recovered, "{name}: {work:?}");
    }
}

#[test]
fn a_measured_row_must_have_visible_content_within_its_box() {
    for (row, visible) in [
        (r#"<Rect fill="none"/>"#, false),
        (r##"<Ellipse fill="#13345700"/>"##, false),
        (r#"<Rect mask/>"#, false),
        (r##"<Rect fill="none" stroke="#223344" strokeWeight=2/>"##, true),
        (r#"<Frame fill="none"><Rect w=5 h=5 hidden/></Frame>"#, false),
        (r#"<Frame fill="none"><Rect y=24 w=5 h=5/></Frame>"#, false),
        (r#"<Frame fill="none"><Rect w=5 h=5/></Frame>"#, true),
        (
            r##"<Frame fill="none" clip><Rect x=-10 y=-10 w=270 h=50 fill="none" stroke="#123456" strokeWeight=2/></Frame>"##,
            false,
        ),
        (r##"<Frame fill="none" clip><Ellipse x=239 y=19 w=40 h=40 fill="#123456"/></Frame>"##, false),
        (r##"<Frame fill="none" clip><Ellipse x=225 y=4 w=40 h=40 fill="#123456"/></Frame>"##, true),
        (r#"<Frame fill="none" clip><Rect x=60 w=24 h=12 mask/><Rect x=0 w=12 h=12/></Frame>"#, false),
        (r#"<Frame fill="none" clip><Rect x=10 w=24 h=12 mask/><Rect x=0 w=12 h=12/></Frame>"#, true),
    ] {
        let markup = row.replacen(' ', " x=0 y=28 w=240 h=20 ", 1);
        let markup = format!(r#"<Frame w=260 h=100><Rect w=240 h=20/>{markup}</Frame>"#);
        let (steps, work) = receipt(&[
            ("markup_apply", json!({"parent":"0:1","markup":markup})),
            (
                "track_work",
                json!({"id":"a","expected":"Two visible rows","targets":["2:1"],"check":{"children":true,"count":2,"gapY":8}}),
            ),
        ]);
        assert_eq!(
            matches!(work.commitments[0].result, crate::completion::WorkResult::Passed { .. }),
            visible,
            "{row}: {work:?}"
        );
        assert_eq!(work.may_apply(), visible, "{row}: {work:?}\n{}", steps[0].result);
    }
}

/// Isolated paint is not presence. The backdrop and anything drawn later
/// decide what the person sees, and a blank group passes no equation.
#[test]
fn a_measured_row_must_show_in_the_final_composition() {
    let row =
        |i: usize, body: &str| format!(r#"<Frame x=12 y={} w=240 h=20 fill="none" clip>{body}</Frame>"#, 10 + 28 * i);
    let blue = r##"<Rect w=240 h=20 fill="#285097"/>"##;
    let cover = r##"<Rect x=0 y=0 w=300 h=96 fill="#FFFFFF"/>"##;
    for (name, body, after, visible) in [
        ("painted", blue.to_owned(), "", true),
        ("backdrop colour", blue.replace("#285097", "#FFFFFF"), "", false),
        ("covered inside the row", format!(r##"{blue}<Rect w=240 h=20 fill="#FFFFFF"/>"##), "", false),
        ("covered after the group", blue.to_owned(), cover, false),
        ("half covered", blue.to_owned(), cover.replace("w=300", "w=130").as_str(), true),
        ("seen through a veil", blue.to_owned(), cover.replace("/>", " opacity=0.6/>").as_str(), true),
        (
            "ring",
            r##"<Ellipse x=-60 y=-100 w=360 h=220 fill="none" stroke="#285097" strokeWeight=1/>"##.into(),
            "",
            false,
        ),
        ("empty", String::new(), "", false),
    ] {
        let cells: String = (0..3).map(|i| row(i, &body)).collect();
        let markup = format!(
            r##"<Screen name="Main" w=300 h=96 fill="#fff"><Frame w=296 h=94 fill="none">{cells}</Frame>{after}</Screen>"##
        );
        let (steps, work) = receipt(&[
            ("markup_apply", json!({"parent":"0:1","markup":markup})),
            (
                "track_work",
                json!({"id":"rows","expected":"Three visible rows","targets":["2:2"],
                "check":{"children":true,"count":3,"align":"left","gapY":8}}),
            ),
        ]);
        let passed = matches!(work.commitments[0].result, crate::completion::WorkResult::Passed { .. });
        assert_eq!(passed, visible, "{name}: {}", steps[1].result);
        assert_eq!(work.may_apply(), visible, "{name}: {work:?}");
        if !visible {
            assert!(steps[1].result.contains("adds no visible pixels"), "{name}: {}", steps[1].result);
        }
    }
}

/// A row's images are part of what it shows. Measuring reads them from the
/// run's own image store, as a snapshot does, without spending its budget.
/// When they cannot be loaded the result is unverified, never passed.
#[test]
fn rows_with_images_are_measured_with_the_runs_images() {
    let mut tile = Doc::new_with_page("Tile");
    let mut tile_ids = IdGen::for_session(9, &tile);
    let markup = json!({"markup": r##"<Rect w=24 h=20 fill="#285097"/>"##});
    let tile_id =
        Registry::standard().exec(&mut tile, &mut tile_ids, Actor::System, "markup.apply", markup).unwrap().1.unwrap()
            [0];
    let png = vangogh_render::render(&tile, &[tile_id], 1., vangogh_render::ImageFormat::Png).unwrap();
    let hash = vangogh_io::sha256_hex(&png);
    let blobs = tempfile::tempdir().unwrap();
    std::fs::write(blobs.path().join(&hash), &png).unwrap();
    let rows: String = (0..3)
        .map(|i| format!(r#"<Rect name="Row {i}" x=12 y={} w=240 h=20 fill="image({hash} 24x20 fill)"/>"#, 10 + 28 * i))
        .collect();
    let markup = format!(
        r##"<Screen name="Main" w=300 h=96 fill="#fff"><Frame w=296 h=94 fill="none">{rows}</Frame></Screen>"##
    );
    for loaded in [true, false] {
        let live = Doc::new_with_page("Page");
        let registry = Registry::standard();
        let tools = Toolset::new(&registry);
        let mut cfg = RunConfig::new("images");
        cfg.blobs = loaded.then(|| blobs.path().to_owned());
        let mut draft = Draft::new(&live);
        let mut ids = IdGen::for_session(2, &live);
        let mut spent = crate::Spent::default();
        let steps: Vec<_> = [
            ("markup_apply", json!({"parent":"0:1","markup":markup})),
            (
                "track_work",
                json!({"id":"rows","expected":"Three image rows","targets":["2:2"],
                "check":{"children":true,"count":3,"align":"left","gapY":8}}),
            ),
            ("finish", json!({"summary":"Rows."})),
        ]
        .iter()
        .map(|(tool, args)| {
            crate::call_tool(&registry, &tools, &cfg, &mut draft, &mut ids, &mut spent, tool, args).into_step()
        })
        .collect();
        let report = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        let images = cfg.images();
        let work = crate::completion::decide_scoped(
            &Stop::Finished,
            &steps,
            Some(&draft),
            Some(&report),
            Some(live.version()),
            None,
            &images,
        );
        let passed = matches!(work.commitments[0].result, crate::completion::WorkResult::Passed { .. });
        assert_eq!((passed, work.may_apply()), (loaded, loaded), "loaded {loaded}: {}", steps[1].result);
        if !loaded {
            // Only a person can confirm what an unloaded image shows: finish does not wait for it.
            assert!(steps[1].result.contains("Left for a person") && steps[1].result.contains("could not be loaded"));
            assert!(matches!(
                work.commitments[0].result,
                crate::completion::WorkResult::Unseen { cause: crate::completion::MissingEvidence::Image, .. }
            ));
            assert!(steps[2].ok, "{}", steps[2].result);
            assert_eq!(work.state, WorkState::Unverified, "{work:?}");
        }
        assert_eq!((spent.snapshots, spent.snapshot_pixels), (0, 0), "measuring spends no snapshot budget");
    }
}

#[test]
fn measured_text_needs_ink_and_completion_also_checks_its_contrast() {
    for (width, paper, painted, applies) in
        [(370, "#ffffff", false, false), (240, "#ffffff", true, true), (240, "#1e1e1e", true, false)]
    {
        let markup = format!(
            r##"<Frame w=260 h=100 fill="{paper}"><Rect w=240 h=20/>
            <Frame x=0 y=28 w=240 h=20 fill="none" clip>
                <Text w={width} h=20 resize="fixed" size=14 fill="#111111" align="right">Hi</Text>
            </Frame></Frame>"##
        );
        let (steps, work) = receipt(&[
            ("markup_apply", json!({"parent":"0:1","markup":markup})),
            (
                "track_work",
                json!({"id":"a","expected":"Two visible rows","targets":["2:1"],
                "check":{"children":true,"count":2,"gapY":8}}),
            ),
        ]);
        assert_eq!(steps[1].result.contains("Layout passed"), painted, "{}", steps[1].result);
        assert_eq!(work.may_apply(), applies, "{work:?} {}", steps[0].result);
        if painted && !applies {
            assert!(steps[0].result.contains("contrast/text"));
        }
    }
}

#[test]
fn outcome_errors_reject_bad_links_or_forged_results_without_overwriting_work() {
    let (doc, reg, tools) = setup();
    let mut draft = Draft::new(&doc);
    let mut ids = IdGen::for_session(5, &doc);
    let mut cfg = RunConfig::new("selected");
    let mut spent = crate::Spent::default();
    cfg.write_scope.push("1:1".parse().unwrap());
    let mut record = |cfg: &RunConfig, input: Value, ok| {
        let call = crate::call_tool(&reg, &tools, cfg, &mut draft, &mut ids, &mut spent, "track_work", &input);
        assert_eq!(call.ok, ok, "{input}: {}", call.result);
        call.result
    };
    record(&cfg, json!({"id":"home","expected":"One frame", "check":{"count":1},"targets":["1:1"]}), true);
    for input in [
        json!({"id":"new"}),
        json!(["home", "Wrong shape", ["1:1"], null]),
        json!({"id":"home","check":[false,null,"left"]}),
        json!({"id":"home","expected":" "}),
        json!({"id":"home","targets":null}),
        json!({"id":"home","targets":["11:1"]}),
        json!({"id":"home","targets":["1:1","1:1"]}),
        json!({"id":"home","targets":["1:01"]}),
        json!({"id":"home","check":{}}),
        json!({"id":"new","expected":"Groups","check":{"children":true}}),
        json!({"id":"home","check":{"count":1,"align":"right"}}),
        json!({"id":"home","check":{"count":-1}}),
        json!({"id":"home","check":{"algin":null}}),
        json!({"id":"home","check":{"align":"profile"}}),
        json!({"id":"home","check":{"align":"top","spacing":8}}),
        json!({"id":"home","check":{"gapX":"1"}}),
        json!({"id":"home","expected":"Forged","result":{"state":"passed"}}),
    ] {
        record(&cfg, input, false);
    }
    assert!(record(&cfg, json!({"id":"home"}), true).contains("Layout passed (1 layer)"));
    // Measuring is a read: a readable layer outside the write scope can be linked.
    let other = json!({"id":"other","expected":"One frame","targets":["1:2"],"check":{"count":1}});
    assert!(record(&cfg, other.clone(), true).contains("Layout passed (1 layer)"));
    cfg.read_roots = Some(vec!["1:2".parse().unwrap()]);
    let denied = record(&cfg, json!({"id":"home"}), false);
    assert!(!denied.contains("Login") && !denied.contains(" px"));
    assert!(record(&cfg, other, true).contains("passed"));
    cfg.read_roots = Some(vec!["1:1".parse().unwrap()]);
    assert!(record(&cfg, json!({"id":"other"}), false).starts_with("Cannot link 1:2"));
    assert!(draft.is_empty());
}

/// Native loop: finish is refused while a declared deliverable is unmet, as
/// often as it is called. The agent meets it, or lists it in remaining.
#[tokio::test]
async fn finish_waits_only_for_what_the_agent_can_settle() {
    for ending in ["fix", "remaining", "again", "unlinked"] {
        let reg = Registry::standard();
        let tools = Toolset::new(&reg);
        let live = Doc::new_with_page("Page");
        let cfg = RunConfig::new("test");
        let mut ids = IdGen::for_session(2, &live);
        let mut draft = Draft::new(&live);
        let finish = |extra: Value| {
            let mut input = json!({"summary":"Checked the gaps."});
            input.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            ("finish", "finish", input)
        };
        let targets = if ending == "unlinked" { json!([]) } else { json!(["2:1"]) };
        let first = tool_turn(&[
            ("create", "markup_apply", rows(20., 24.)),
            (
                "check",
                "track_work",
                json!({"id":"list","expected":REQUEST,"targets":targets,"check":{"children":true,"gapY":8,"align":"left"}}),
            ),
            finish(json!({})),
        ]);
        let mut turns = vec![first];
        match ending {
            "fix" => turns
                .push(tool_turn(&[("fix", "node_setPosition", json!({"id":"2:4","x":20,"y":76})), finish(json!({}))])),
            "remaining" => turns.push(tool_turn(&[finish(json!({"remaining":["The last row's gap."]}))])),
            _ => turns.extend([tool_turn(&[finish(json!({}))]), end_turn("I could not meet it.")]),
        }
        let provider = Provider::new(FakeProvider::new(turns));
        let out = Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut draft, &mut ids, REQUEST, &cfg, &mut |_| {})
            .await;
        let refusals: Vec<_> = out.steps.iter().filter(|s| s.tool == "finish" && !s.ok).collect();
        let expected = if ending == "unlinked" { "Link the resulting layers." } else { "list · Layout failed" };
        assert!(refusals[0].result.contains("is not met") && refusals[0].result.contains(expected), "{ending}");
        assert_eq!(refusals.len(), if matches!(ending, "again" | "unlinked") { 2 } else { 1 }, "{ending}");
        let report = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        let work = crate::completion::decide(&out.stop, &out.steps, Some(&draft), Some(&report), Some(live.version()));
        let (stop, state) = match ending {
            "fix" => (Stop::Finished, WorkState::Checked),
            "remaining" => (Stop::Finished, WorkState::Partial),
            _ => (Stop::EndTurn, WorkState::Partial),
        };
        assert_eq!((&out.stop, work.state), (&stop, state), "{ending}: {work:#?}");
        assert_eq!(work.may_apply(), ending == "fix", "{ending}: {work:#?}");
    }
}

#[test]
fn measurements_preserve_order_subpixels_and_explicit_coverage_limits() {
    let rects = r#"<Rect w=80 h=20 x=0 y=0/><Rect w=80 h=20 x=76 y=0/>"#;
    let text = |size| format!(r#"<Text x=10 y=12 size=16>Today</Text><Text x=90 y=12 size={size}>Next</Text>"#);
    let cases = [
        (text(16), json!({"align":"firstBaseline"}), "passed"),
        (text(20), json!({"align":"firstBaseline"}), "failed"),
        (rects.into(), json!({"align":"firstBaseline"}), "unverified"),
        (rects.into(), json!({"align":"centerY","gapX":-4}), "passed"),
        (rects.into(), json!({"count":3}), "failed"),
        (r#"<Rect w=80 h=20 x=20 y=10/><Rect w=80 h=20 x=20 y=70/>"#.into(), json!({"align":"left"}), "unverified"),
        (r#"<Rect w=80 h=20 x=20 y=10/><Rect w=80 h=20 x=20 y=69/>"#.into(), json!({"align":"left"}), "passed"),
        (
            r#"<Rect w=80 h=20 x=20 y=10/><Rect w=80 h=20 x=20 y=38 opacity=0/>"#.into(),
            json!({"align":"left"}),
            "unverified",
        ),
    ];
    for (content, check, expected) in cases {
        let markup = format!(r#"<Frame w=180 h=70 clip>{content}</Frame>"#);
        let (_, work) = receipt(&[
            ("markup_apply", json!({"parent":"0:1","markup":markup})),
            ("track_work", json!({"id":"a","expected":"Compare","targets":["2:2","2:3"],"check":check})),
        ]);
        assert_eq!(json!(work)["commitments"][0]["result"]["state"], expected, "{markup}");
    }
    let (_, work) = receipt(&[
        ("markup_apply", rows(20., 8.)),
        ("track_work", json!({"id":"a","expected":"Reverse","targets":["2:4","2:3","2:2"],"check":{"gapY":8}})),
    ]);
    let issue = &json!(work)["commitments"][0]["result"];
    assert_eq!(issue["examples"][0]["actual"], -48.0);
    assert_eq!(issue["failures"], 2);
}

#[test]
fn work_counts_all_violations_but_limits_examples_and_checks_selected_edits() {
    let rows = (0..20).map(|i| format!(r#"<Rect x={i} y={} w=50 h=20/>"#, 25 * i)).collect::<String>();
    let markup = format!(r#"<Frame w=180 h=700>{rows}</Frame>"#);
    let (_, work) = receipt(&[
        ("markup_apply", json!({"parent":"0:1","markup":markup})),
        (
            "track_work",
            json!({"id":"a","expected":"All rows","targets":["2:1"],"check":{"children":true,"count":21,"align":"left","gapY":8}}),
        ),
    ]);
    let result = &json!(work)["commitments"][0]["result"];
    assert_eq!(result["failures"], 39);
    assert_eq!(result["examples"].as_array().unwrap().len(), 4);
    let (_, work) = receipt(&[
        ("markup_apply", self::rows(20., 8.)),
        (
            "track_work",
            json!({"id":"a","expected":REQUEST,"targets":["2:1"],"check":{"children":true,"count":3,"align":"left","gapY":8}}),
        ),
    ]);
    assert!(work.may_apply());
    let mut selected = Doc::new_with_page("Page");
    let mut ids = IdGen::for_session(2, &selected);
    Registry::standard().exec(&mut selected, &mut ids, Actor::System, "markup.apply", self::rows(20., 24.)).unwrap();
    assert!(!work.commitments[0].satisfied_by(&selected, &vangogh_render::NoImages));
    let old: WorkReceipt =
        serde_json::from_value(json!({"state":"checked","base":7,"remaining":[],"resolved":[],"execution":"finished",
        "commitments":[{"id":"a","expected":"Three rows","targets":["2:1"]}]}))
        .unwrap();
    assert!(old.may_apply());
    assert_eq!(json!(old)["commitments"][0]["result"]["state"], "unverified");
}

/// A refused declaration holds every finish until it is made again as intended (or the work is
/// listed in remaining), whether or not the refusal came in the submitting response.
#[tokio::test]
async fn a_rejected_declaration_holds_finish_until_it_is_made_again() {
    for (same_turn, align, expected) in
        [(false, "left", true), (true, "left", true), (false, "right", false), (false, "", false)]
    {
        let reg = Registry::standard();
        let tools = Toolset::new(&reg);
        let live = Doc::new_with_page("Page");
        let cfg = RunConfig::new("test");
        let mut ids = IdGen::for_session(2, &live);
        let mut draft = Draft::new(&live);
        let mut first = vec![
            ("create", "markup_apply", rows(20., 8.)),
            (
                "bad",
                "track_work",
                json!({"id":"rows","expected":REQUEST,"targets":["2:1"],
               "check":{"children":true,"gapY":8,"algin":"left"}}),
            ),
        ];
        let mut retry = vec![];
        if !align.is_empty() {
            retry.push((
                "check",
                "track_work",
                json!({"id":"rows","expected":REQUEST,"targets":["2:1"],
               "check":{"children":true,"gapY":8,"align":align}}),
            ));
        }
        if same_turn {
            first.append(&mut retry);
        }
        first.push(("finish", "finish", json!({"summary":"Checked rows."})));
        retry.push(("again", "finish", json!({"summary":"Submitted rows."})));
        let mut turns = vec![tool_turn(&first), tool_turn(&retry)];
        if !expected {
            // Never made again as intended: only handing it over ends the run.
            turns.push(tool_turn(&[(
                "over",
                "finish",
                json!({"summary":"Rows.","remaining":["The rows' alignment is unchecked."]}),
            )]));
        }
        let provider = Provider::new(FakeProvider::new(turns));
        let out = Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut draft, &mut ids, REQUEST, &cfg, &mut |_| {})
            .await;
        assert_eq!(out.stop, Stop::Finished);
        // (requests, refused finishes): a refusal costs a response unless the retry came with it.
        let counts = match (same_turn, expected) {
            (true, _) => (1, 0),
            (false, true) => (2, 1),
            (false, false) => (3, 2),
        };
        let refused: Vec<usize> =
            out.steps.iter().enumerate().filter(|(_, s)| s.tool == "finish" && !s.ok).map(|(i, _)| i).collect();
        assert_eq!((fake_requests(&provider), refused.len()), counts, "{:#?}", out.steps);
        assert!(!out.steps[1].ok);
        if !same_turn {
            assert!(!out.steps[2].ok && out.steps[2].result.contains("rows · Your declaration was refused"));
        }
        let report = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        let work = crate::completion::decide(&out.stop, &out.steps, Some(&draft), Some(&report), Some(live.version()));
        assert_eq!(work.may_apply(), expected, "{work:?}");
    }
}

/// A row that differs from its backdrop by less than renderers can disagree
/// on is too faint: it goes back to the agent and never passes.
#[test]
fn a_row_within_the_renderer_margin_is_too_faint_to_pass() {
    for (fill, passes) in [("#F5F5F5", true), ("#F7F7F7", false)] {
        let markup = format!(
            r##"<Screen name="List" w=400 h=300 fill="#fff"><Rect x=20 y=20 w=300 h=20 fill="#1f4266"/>
            <Rect x=20 y=48 w=300 h=20 fill="{fill}"/><Rect x=20 y=76 w=300 h=20 fill="#1f4266"/></Screen>"##
        );
        let check = json!({"children":true,"count":3,"align":"left","gapY":8});
        let (steps, work) = receipt(&[
            ("markup_apply", json!({"parent":"0:1","markup":markup})),
            ("track_work", json!({"id":"rows","expected":REQUEST,"targets":["2:1"],"check":check})),
        ]);
        assert_eq!(work.may_apply(), passes, "{fill}: {work:#?}");
        assert_eq!(steps[1].result.contains("2:3 is too faint"), !passes, "{fill}: {}", steps[1].result);
    }
}

/// The agent repairs a declaration with nothing to measure, or leaves the
/// deliverable out. Either way the run is never held for a person.
#[tokio::test]
async fn a_declaration_without_a_check_goes_back_to_the_agent_and_never_holds_the_run() {
    for (fix, same_turn) in [(true, true), (true, false), (false, false)] {
        let reg = Registry::standard();
        let tools = Toolset::new(&reg);
        let live = Doc::new_with_page("Page");
        let cfg = RunConfig::new("test");
        let mut ids = IdGen::for_session(2, &live);
        let mut draft = Draft::new(&live);
        let mut first = vec![
            ("create", "markup_apply", rows(20., 8.)),
            ("prose", "track_work", json!({"id":"rows","expected":REQUEST,"targets":["2:1"]})),
        ];
        let mut retry = vec![];
        if fix {
            retry.push((
                "check",
                "track_work",
                json!({"id":"rows","expected":REQUEST,"targets":["2:1"],
                "check":{"children":true,"count":3,"align":"left","gapY":8}}),
            ));
        }
        if same_turn {
            first.append(&mut retry);
        }
        first.push(("finish", "finish", json!({"summary":"Rows."})));
        retry.push(("again", "finish", json!({"summary":"Rows."})));
        let provider = Provider::new(FakeProvider::new(vec![tool_turn(&first), tool_turn(&retry)]));
        let out = Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut draft, &mut ids, REQUEST, &cfg, &mut |_| {})
            .await;
        assert_eq!(out.stop, Stop::Finished);
        assert_eq!(fake_requests(&provider), if same_turn { 1 } else { 2 }, "{:#?}", out.steps);
        assert!(!out.steps[1].ok && out.steps[1].result.contains("Add a check"), "{}", out.steps[1].result);
        let report = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        let work = crate::completion::decide(&out.stop, &out.steps, Some(&draft), Some(&report), Some(live.version()));
        assert!(work.may_apply(), "{work:#?}");
        assert_eq!(work.commitments.len(), usize::from(fix));
    }
}

/// Desktop (2:1, rows 2:2–2:4) and tablet (2:5, rows 2:6–2:8), three 20 px rows each.
fn boards(desktop: f64, tablet: f64) -> Value {
    let rows = |gap: f64| {
        (0..3)
            .map(|i| {
                format!(
                    r##"<Rect name="Row {i}" x=12 y={} w=60 h=20 fill="#285097"/>"##,
                    10. + (20. + gap) * f64::from(i)
                )
            })
            .collect::<String>()
    };
    let markup = format!(
        r##"<Screen name="Desktop" w=90 h=140 fill="#fff">{}</Screen><Screen name="Tablet" x=200 w=90 h=140 fill="#fff">{}</Screen>"##,
        rows(desktop),
        rows(tablet)
    );
    json!({"parent":"0:1","markup":markup})
}

const BOTH: &str = "Three rows on both desktop and tablet with 8 px gaps.";

/// A declaration cannot discharge an unmet requirement: only the design or a
/// person can. Only a restatement of the intended requirement that the final
/// document still meets settles a refused declaration.
#[test]
fn declaration_changes_cannot_discharge_failures_and_equivalent_restatements_keep_credit() {
    let full = json!({"id":"rows","expected":BOTH,"targets":["2:1","2:5"],
        "check":{"children":true,"count":3,"align":"left","gapY":8}});
    let mut typo = full.clone();
    let check = typo["check"].as_object_mut().unwrap();
    let align = check.remove("align").unwrap();
    check.insert("algin".into(), align);
    let update = |v: Value| {
        let mut v = v;
        v["id"] = json!("rows");
        ("track_work", v)
    };
    let edit = |m: &str| ("markup_apply", json!({"markup": m}));
    let gap16 = r#"<Rect id="2:7" y=46/><Rect id="2:8" y=82/>"#;
    let rows8 =
        (0..3).map(|i| format!(r##"<Rect x=12 y={} w=60 h=20 fill="#285097"/>"##, 10 + 28 * i)).collect::<String>();
    let phone = (
        "markup_apply",
        json!({"parent":"0:1","markup":format!(r##"<Screen name="Phone" x=400 w=90 h=140 fill="#fff">{rows8}</Screen>"##)}),
    );
    let three = json!({"id":"rows","expected":BOTH,"targets":["2:1","2:5","2:9"],
        "check":{"children":true,"count":3,"align":"left","gapY":8}});
    let mut unexplained = full.clone();
    unexplained.as_object_mut().unwrap().remove("expected");
    let mut reordered = full.clone();
    reordered["targets"] = json!(["2:5", "2:1"]);
    // (name, desktop gap, tablet gap, calls after creation, refused, applies, standing)
    type Case<'a> = (&'a str, f64, f64, Vec<(&'a str, Value)>, Vec<usize>, bool, usize);
    let cases: Vec<Case> = vec![
        ("exact repair", 8., 8., vec![update(typo.clone()), update(full.clone())], vec![1], true, 0),
        (
            "id-only recheck",
            8.,
            8.,
            vec![update(typo.clone()), update(full.clone()), update(json!({}))],
            vec![1],
            true,
            0,
        ),
        (
            "unchanged count",
            8.,
            8.,
            vec![update(typo.clone()), update(full.clone()), update(json!({"check":{"count":3}}))],
            vec![1],
            true,
            0,
        ),
        (
            "same targets and new prose",
            8.,
            8.,
            vec![
                update(typo.clone()),
                update(full.clone()),
                update(json!({"targets":["2:1","2:5"],"expected":"Rows on both boards."})),
            ],
            vec![1],
            true,
            0,
        ),
        (
            "partial retry after narrowing",
            8.,
            16.,
            vec![
                update(full.clone()),
                update(json!({"check":{"algin":"left"}})),
                update(json!({"targets":["2:1"]})),
                update(json!({"check":{"align":"left"}})),
            ],
            vec![2],
            false,
            1,
        ),
        (
            "partial retry after an inherited gap changed",
            16.,
            16.,
            vec![
                update(full.clone()),
                update(json!({"check":{"algin":"left"}})),
                update(json!({"check":{"gapY":16}})),
                update(json!({"check":{"align":"left"}})),
            ],
            vec![2],
            false,
            1,
        ),
        (
            "narrowing a failure",
            8.,
            16.,
            vec![update(full.clone()), update(json!({"targets":["2:1"]}))],
            vec![],
            false,
            1,
        ),
        (
            "restating a failure",
            16.,
            16.,
            vec![update(full.clone()), update(json!({"check":{"gapY":16}}))],
            vec![],
            false,
            1,
        ),
        (
            "removing a failing gap",
            8.,
            16.,
            vec![update(full.clone()), update(json!({"check":{"gapY":null}}))],
            vec![],
            false,
            1,
        ),
        (
            "removing a failing check",
            8.,
            16.,
            vec![update(full.clone()), update(json!({"check":null}))],
            vec![2],
            false,
            0,
        ),
        (
            "hiding a failing board before narrowing",
            8.,
            16.,
            vec![update(full.clone()), edit(r#"<Screen id="2:5" hidden/>"#), update(json!({"targets":["2:1"]}))],
            vec![],
            false,
            1,
        ),
        (
            "a mistaken link is revised for review",
            8.,
            8.,
            vec![
                update(json!({"expected":"Desktop rows","targets":["2:2","2:3","2:5"],"check":{"count":3,"gapY":8}})),
                update(json!({"targets":["2:2","2:3","2:4"]})),
            ],
            vec![],
            false,
            1,
        ),
        (
            "linking before creating, then restating",
            8.,
            8.,
            vec![update(three.clone()), phone.clone(), update(three.clone())],
            vec![1],
            true,
            0,
        ),
        ("missing prose, then restated", 8., 8., vec![update(unexplained), update(full.clone())], vec![1], true, 0),
        (
            "independent groups in another order",
            8.,
            8.,
            vec![update(typo.clone()), update(reordered)],
            vec![1],
            true,
            0,
        ),
        (
            "the design then meets the standing requirement",
            8.,
            16.,
            vec![
                update(full.clone()),
                update(json!({"targets":["2:1"]})),
                edit(r#"<Rect id="2:7" y=38/><Rect id="2:8" y=66/>"#),
            ],
            vec![],
            true,
            1,
        ),
        (
            "a revision made while passing is free",
            8.,
            8.,
            vec![
                update(full.clone()),
                update(json!({"check":{"gapY":16}})),
                edit(&format!(r#"<Rect id="2:3" y=46/><Rect id="2:4" y=82/>{gap16}"#)),
            ],
            vec![],
            true,
            0,
        ),
        (
            "the corrected intent no longer holds",
            8.,
            8.,
            vec![update(typo.clone()), update(full.clone()), update(json!({"targets":["2:1"]})), edit(gap16)],
            vec![1],
            false,
            0,
        ),
        (
            "target-only duplicate repair",
            8.,
            8.,
            vec![
                update(json!({"expected":"Desktop rows","check":{"count":3,"gapY":8}})),
                update(json!({"targets":["2:2","2:2","2:3","2:4"]})),
                update(json!({"targets":["2:2","2:3","2:4"]})),
            ],
            vec![2],
            true,
            0,
        ),
        (
            "a partial update is validated after merging",
            8.,
            8.,
            vec![update(full.clone()), update(json!({"targets":["2:2","2:3","2:4"],"check":{"children":false}}))],
            vec![],
            true,
            0,
        ),
        (
            "an unmeasured inherited field can be removed",
            8.,
            8.,
            vec![
                update(json!({"expected":"Staggered rows","check":{"count":3,"gapY":8,"align":"left"}})),
                update(json!({"targets":["2:2","2:3","2:4"],"check":{"align":null}})),
            ],
            vec![],
            true,
            0,
        ),
    ];
    for (name, desktop, tablet, calls, refused, applies, standing) in cases {
        let mut all = vec![("markup_apply", boards(desktop, tablet))];
        all.extend(calls);
        let (steps, work) = run_calls(&all, &refused);
        assert!(steps[0].result.contains("2:5") && steps[0].result.contains("2:8"), "{}", steps[0].result);
        assert_eq!(work.may_apply(), applies, "{name}: {work:#?}");
        // Finish is refused while a deliverable is unmet, or a refused declaration's intent is
        // unsettled, and that refusal stays unresolved.
        let refused_finish = !steps.last().unwrap().ok;
        if work.commitments.iter().any(|c| c.unmet()) {
            assert!(refused_finish, "{name}: {work:#?}");
        }
        if refused_finish {
            assert!(steps.last().unwrap().result.contains("is not met"), "{name}");
        }
        let item = &work.commitments[0];
        assert_eq!(item.standing.len(), standing, "{name}: {item:#?}");
        let last = steps.iter().rev().find(|s| s.ok && s.tool == "track_work").unwrap();
        if standing > 0 && !applies {
            // The agent sees the earlier requirement and any measured differences,
            // and lists a mistaken one in remaining, never changing the design for it.
            assert!(
                last.result.contains("Still required") && last.result.contains("in remaining with why"),
                "{name}: {}",
                last.result
            );
            assert!(
                !last.result.contains("Layout failed") || last.result.contains("expected 8 px"),
                "{name}: {}",
                last.result
            );
        }
        if applies && standing > 0 {
            // Met requirements need no further action.
            let edit = steps.iter().rev().find(|s| s.ok && s.tool == "markup_apply").unwrap();
            assert!(
                edit.result.contains("Layout passed") && !edit.result.contains("Still required"),
                "{name}: {}",
                edit.result
            );
        }
    }
    let (_, work) = run_calls(
        &[
            ("markup_apply", boards(8., 8.)),
            ("track_work", json!({"id":"rows","expected":"Staggered","check":{"count":3,"gapY":8,"align":"left"}})),
            ("track_work", json!({"id":"rows","targets":["2:2","2:3","2:4"],"check":{"align":null}})),
        ],
        &[],
    );
    assert_eq!(work.commitments[0].check.unwrap().align, None);
}

/// A group that cannot be measured never hides differences found in others.
/// Hidden layers take no part in the rendered sequence.
#[test]
fn known_differences_survive_missing_evidence_and_hidden_children_are_not_rows() {
    let markup = r##"<Screen name="A" w=90 h=140 fill="#fff"><Rect x=12 y=10 w=60 h=20 fill="#285097"/><Rect x=12 y=46 w=60 h=20 fill="#285097"/><Rect x=12 y=82 w=60 h=20 fill="#285097"/></Screen>
        <Screen name="B" x=200 w=90 h=140 fill="#fff"><Rect x=12 y=10 w=60 h=20 fill="#285097"/><Rect x=12 y=38 w=60 h=20 fill="none"/><Rect x=12 y=66 w=60 h=20 fill="#285097"/></Screen>
        <Screen name="C" x=400 w=90 h=140 fill="#fff"><Rect x=12 y=10 w=60 h=20 fill="#285097"/><Rect x=40 y=20 w=60 h=20 fill="#285097" hidden/><Rect x=12 y=38 w=60 h=20 fill="#285097"/><Rect x=12 y=66 w=60 h=20 fill="#285097"/><Rect x=40 y=100 w=60 h=20 fill="#285097" opacity=0/></Screen>"##;
    let check = json!({"children":true,"count":3,"align":"left","gapY":8});
    let (steps, work) = receipt(&[
        ("markup_apply", json!({"parent":"0:1","markup":markup})),
        ("track_work", json!({"id":"rows","expected":"Rows","targets":["2:1","2:5","2:9"],"check":check})),
    ]);
    let crate::completion::WorkResult::Failed { failures, examples, unverified, .. } = &work.commitments[0].result
    else {
        panic!("{work:#?}")
    };
    assert_eq!((*failures, examples[0].actual), (2, 16.), "{work:#?}");
    assert!(unverified.as_deref().is_some_and(|r| r.contains("2:7")), "{unverified:?}");
    assert!(steps[1].result.contains("Also unverified"), "{}", steps[1].result);
    // C alone: hidden and transparent layers are not rows and the visible three pass.
    let (_, work) = receipt(&[
        ("markup_apply", json!({"parent":"0:1","markup":markup})),
        ("track_work", json!({"id":"rows","expected":"Rows","targets":["2:9"],"check":check})),
    ]);
    assert!(work.may_apply(), "{work:#?}");
}

/// A source edit within the write scope changes readable instances. Their
/// result is measurable without widening what the run may change.
#[test]
fn readable_instances_affected_by_a_source_edit_can_be_measured() {
    let reg = Registry::standard();
    let tools = Toolset::new(&reg);
    let mut live = Doc::new_with_page("Page");
    let mut seed = IdGen::for_session(1, &live);
    let rows = r##"<Rect w=80 h=20 fill="#285097"/>"##.repeat(3);
    let markup = format!(r#"<Component name="List" x=0 y=0 w=240 h=180 layout="vertical" gap=16>{rows}</Component>"#);
    reg.exec(&mut live, &mut seed, Actor::System, "markup.apply", json!({"parent":"0:1","markup":markup})).unwrap();
    let instances = r#"<Instance component="List" x=300 y=0/><Instance component="List" x=600 y=0/>"#;
    reg.exec(&mut live, &mut seed, Actor::System, "markup.apply", json!({"parent":"0:1","markup":instances})).unwrap();
    let hidden = live.children("1:6".parse().unwrap())[1];
    let hide = format!(r#"<Rect id="{hidden}" hidden/>"#);
    for (overridden, readable, applies) in [(false, true, true), (true, true, false), (false, false, false)] {
        let mut doc = live.clone();
        if overridden {
            reg.exec(&mut doc, &mut seed.clone(), Actor::System, "markup.apply", json!({"markup":hide})).unwrap();
        }
        let mut cfg = RunConfig::new("source");
        cfg.write_scope = vec!["1:1".parse().unwrap()];
        if !readable {
            cfg.read_roots = Some(cfg.write_scope.clone());
        }
        let mut draft = Draft::new(&doc);
        let mut ids = IdGen::for_session(2, &doc);
        let mut spent = crate::Spent::default();
        let mut call = |tool: &str, input: Value| {
            crate::call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, tool, &input).into_step()
        };
        let mut steps = vec![call("markup_apply", json!({"markup":r#"<Component id="1:1" gap=8/>"#}))];
        steps.push(call(
            "track_work",
            json!({"id":"lists","expected":"8 px gaps on all three lists","targets":["1:1","1:5","1:6"],
                "check":{"children":true,"count":3,"align":"left","gapY":8}}),
        ));
        steps.push(call("finish", json!({"summary":"Fixed the source gap."})));
        assert!(steps[0].ok, "{}", steps[0].result);
        assert_eq!(steps[1].ok, readable, "{}", steps[1].result);
        let report = crate::verify::verify(&doc, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        let work = crate::completion::decide(&Stop::Finished, &steps, Some(&draft), Some(&report), Some(doc.version()));
        assert_eq!(work.may_apply(), applies, "{work:#?}");
        if overridden {
            assert!(steps[1].result.contains("count is 2, expected 3"), "{}", steps[1].result);
        }
    }
}

/// Native loop: narrowing a failing declaration leaves its unmet requirement
/// standing, so finish is refused until it is met or listed in remaining.
#[tokio::test]
async fn narrowing_a_failure_cannot_finish_until_the_standing_requirement_is_settled() {
    for fix in [false, true] {
        let reg = Registry::standard();
        let tools = Toolset::new(&reg);
        let live = Doc::new_with_page("Page");
        let cfg = RunConfig::new("test");
        let mut ids = IdGen::for_session(2, &live);
        let mut draft = Draft::new(&live);
        let full = json!({"id":"rows","expected":BOTH,"targets":["2:1","2:5"],
            "check":{"children":true,"count":3,"align":"left","gapY":8}});
        let first = tool_turn(&[
            ("create", "markup_apply", boards(8., 16.)),
            ("declare", "track_work", full),
            ("narrow", "track_work", json!({"id":"rows","targets":["2:1"]})),
            ("finish", "finish", json!({"summary":"Rows."})),
        ]);
        let mut second = vec![];
        if fix {
            second.push(("fix", "markup_apply", json!({"markup":r#"<Rect id="2:7" y=38/><Rect id="2:8" y=66/>"#})));
            second.push(("again", "finish", json!({"summary":"Rows on both boards."})));
        } else {
            second.push(("again", "finish", json!({"summary":"Rows.","remaining":["The tablet board's gaps."]})));
        }
        let provider = Provider::new(FakeProvider::new(vec![first, tool_turn(&second)]));
        let out = Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut draft, &mut ids, BOTH, &cfg, &mut |_| {})
            .await;
        assert_eq!(fake_requests(&provider), 2, "{:#?}", out.steps);
        assert!(out.steps[2].result.contains("Still required"), "{}", out.steps[2].result);
        assert!(!out.steps[3].ok && out.steps[3].result.contains("\nrows · Layout failed"), "{}", out.steps[3].result);
        let report = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        let work = crate::completion::decide(&out.stop, &out.steps, Some(&draft), Some(&report), Some(live.version()));
        assert_eq!(work.may_apply(), fix, "{work:#?}");
    }
}
