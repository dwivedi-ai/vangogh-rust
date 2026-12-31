//! Refused changes: what counts as making one after all, and what a person sees of the rest.
use super::*;
use crate::completion::{Effect, WorkState, decide, unmade};
use crate::{FinishGate, Spent, Step, call_tool};

/// Being asked about a refused change flags no layer: once it is made, nothing is left.
#[tokio::test]
async fn a_change_made_after_finish_asked_for_it_leaves_nothing_to_review() {
    let (live, reg, tools) = setup();
    let finish = ("f", "finish", json!({"summary":"Recoloured."}));
    let fill = |color: &str| ("a", "node_setFill", json!({"ids":["1:1"],"color":color}));
    for made in [true, false] {
        let last = if made { vec![fill("#F7F7F8"), finish.clone()] } else { vec![finish.clone()] };
        let provider = Provider::new(FakeProvider::new(vec![
            tool_turn(&[fill("blurple"), ("b", "node_rename", json!({"id":"1:2","name":"Basket"}))]),
            tool_turn(std::slice::from_ref(&finish)),
            tool_turn(&last),
        ]));
        let mut draft = Draft::new(&live);
        let cfg = RunConfig::new("test");
        let out = Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut draft, &mut IdGen::for_session(50, &live), "Recolour", &cfg, &mut |_| {})
            .await;
        assert_eq!(out.stop, Stop::Finished);
        let report = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        let work = decide(&out.stop, &out.steps, Some(&draft), Some(&report), Some(live.version()));
        let refused: Vec<_> = work.refused.iter().map(|r| (r.step, r.flagged)).collect();
        assert_eq!(refused, if made { vec![] } else { vec![(0, false)] }, "{work:?}");
        assert_eq!(work.may_apply(), made);
    }
}

/// A problem left on purpose passes only when `kept` names its layer, and then a person sees it.
#[test]
fn a_problem_kept_on_purpose_is_never_applied_by_itself() {
    let (live, reg, tools) = setup();
    let cfg = RunConfig::new("test");
    let (mut draft, mut ids) = (Draft::new(&live), IdGen::for_session(50, &live));
    let (mut spent, mut gate) = (Spent::default(), FinishGate::default());
    let faint = json!({"parent":"1:1","markup":"<Text name=\"Hint\" x=24 y=24 size=14 fill=\"#F4F4F4\">Faint</Text>"});
    let made = call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "markup_apply", &faint);
    let plain = json!({"summary":"Added a hint."});
    let refused = gate.check(&live, &draft, &cfg, &[], &plain).expect("held").refusal(&plain);
    let kept = |id: &str| json!({"summary":"Added a hint.","kept":[{"layers":[id],"why":"The original is this pale"}]});
    assert!(gate.check(&live, &draft, &cfg, &[], &kept("1:2")).is_some(), "another layer's reason");
    assert_eq!(gate.check(&live, &draft, &cfg, &[], &kept("50:1")), None);
    let mut done = call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "finish", &kept("50:1"));
    assert!(done.ok, "{}", done.result);
    gate.record(&mut done, &cfg);
    let steps = [made, refused, done].map(|call| call.into_step());
    let report = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
    let work = decide(&Stop::Finished, &steps, Some(&draft), Some(&report), Some(live.version()));
    assert_eq!((work.state, work.kept.len(), work.refused.len()), (WorkState::Checked, 1, 0), "{work:?}");
    assert!(!work.may_apply());

    // Names instead of ids: the agent hears what is wrong with its answer, not the problem again.
    let named = json!({"summary":"Added a hint.","kept":[{"layers":["Hint"],"why":"It is pale"}]});
    assert_eq!(gate.check(&live, &draft, &cfg, &[], &named), None);
    let told = call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "finish", &named);
    assert!(!told.ok && told.result.contains("{layers, why}"), "{}", told.result);
}

/// Only the same change makes a refused one: the same fields of every layer it named, and the same
/// part of them. Doing it for something else, or having such a layer already, does not.
#[test]
fn a_refused_change_is_made_only_by_the_same_change() {
    let (live, reg, tools) = setup();
    let cfg = RunConfig::new("test");
    let broken = crate::messages::INVALID_JSON;
    let fill = |ids: Value, color: &str| ("node_setFill", json!({"ids":ids,"color":color}));
    let both = || fill(json!(["1:1", "1:2"]), "blurple");
    let (one, two) = (|| fill(json!(["1:1"]), "#F7F7F8"), || fill(json!(["1:2"]), "#F7F7F8"));
    let rect = |name: &str, color: &str| {
        ("shape_createRectangle", json!({"parent":"1:1","name":name,"x":0,"y":0,"w":9,"h":9,"fill":color}))
    };
    let picture = |name: Option<&str>, hash: &str| {
        let mut args = json!({"parent":"1:1","x":0,"y":0,"hash":hash,"width":9,"height":9});
        if let Some(name) = name {
            args["name"] = json!(name);
        }
        ("image_place", args)
    };
    let swap = |from: &str| ("node_replaceColor", json!({"ids":["1:1"],"from":from,"to":"#000000"}));
    let markup = |text: &str| ("markup_apply", json!({"parent":"1:1","markup":text}));
    let run = |command: &str, args: Value| ("run_command", json!({"command":command,"args":args}));
    let raw = |tool: &'static str, input: &str| (tool, json!({broken:input}));
    let at = |y: i32, color: &str| {
        ("shape_createRectangle", json!({"parent":"1:1","name":"A","x":0,"y":y,"w":9,"h":9,"fill":color}))
    };
    let hello = || ("text_create", json!({"parent":"1:1","characters":"Hello world","x":0,"y":0}));
    let range =
        |part: &str, weight: Value| ("text_setRangeStyle", json!({"id":"50:1","match":part,"fontWeight":weight}));
    let set = |field: &str| ("node_setProperties", json!({"ids":["1:1"],"properties":{field:8}}));
    let hide = || ("node_setVisible", json!({"ids":["1:1"],"value":false}));
    let row = r#"<Rect name="Row" w=9 h=9 fill="blurple"/>"#;
    let good = |markup: &str| markup.replace("blurple", "#111111");
    for (name, calls, left) in [
        ("half", vec![both(), one()], true),
        ("in two calls", vec![both(), one(), two()], false),
        ("layer gone", vec![both(), one(), ("node_delete", json!({"ids":["1:2"]}))], false),
        ("already so", vec![("node_setRotation", json!({"ids":["1:1"],"degrees":0}))], false),
        ("no such colour", vec![swap("#123456")], true),
        ("another colour", vec![swap("#123456"), swap("#FFFFFF")], true),
        ("another rectangle", vec![rect("A", "blurple"), rect("B", "#111111")], true),
        (
            "a picture by a short code",
            vec![picture(Some("Hero"), "ab12"), picture(Some("Hero"), &"ab".repeat(32))],
            false,
        ),
        ("another picture", vec![picture(Some("Hero"), "ab12"), picture(Some("Map"), &"ab".repeat(32))], true),
        ("a picture without a name", vec![picture(None, "ab12"), picture(None, &"cd".repeat(32))], true),
        ("the same rectangle", vec![rect("A", "blurple"), rect("A", "#111111")], false),
        ("a name the design has", vec![markup(r#"<Frame name="Login" fill="blurple"/>"#), one()], true),
        ("one of three rows", vec![markup(&row.repeat(3)), markup(&good(row))], true),
        ("three rows", vec![markup(&row.repeat(3)), markup(&good(&row.repeat(3)))], false),
        ("another tool's row", vec![markup(row), rect("Row", "#111111")], true),
        ("a row elsewhere", vec![markup(row), ("markup_apply", json!({"parent":"1:2","markup":good(row)}))], true),
        ("one of three calls", vec![rect("A", "blurple"), at(40, "#111111")], true),
        ("another word", vec![hello(), range("Hello", json!("heavy")), range("world", json!(700))], true),
        ("the same word", vec![hello(), range("Hello", json!("heavy")), range("Hello", json!(700))], false),
        ("id for ids", vec![("node_setFill", json!({"id":"1:1","color":"#F7F7F8"})), one()], false),
        (
            "beside args",
            vec![("run_command", json!({"command":"node_setFill","ids":["1:1"],"color":"#F7F7F8"})), one()],
            false,
        ),
        ("a command close to the right one", vec![run("node.hide", json!({"ids":["1:1"]})), hide()], false),
        ("the same value elsewhere", vec![set("opacity"), set("cornerRadius")], true),
        (
            "a value it had anyway",
            vec![
                markup(r##"<Frame id="1:1" layout="vertical" padding=16 itemSpacing=16/>"##),
                markup(r##"<Frame id="1:1" layout="vertical" padding=16/>"##),
            ],
            true,
        ),
        (
            "an attribute without a value",
            vec![markup(r#"<Frame id="1:1" fill="blurple" hidden/>"#), markup(r##"<Frame id="1:1" fill="#111111"/>"##)],
            true,
        ),
        (
            "text in entities and tags",
            vec![
                markup(r#"<Text fill="blurple">Terms & <b>Privacy</b></Text>"#),
                markup(r##"<Text fill="#111111">Terms &amp; <b>Privacy</b></Text>"##),
            ],
            false,
        ),
        ("no such command", vec![run("node.setColour", json!({"ids":["1:1"],"to":"#F7F7F8"})), two()], true),
        ("the right command", vec![run("node.setColour", json!({"ids":["1:1"],"to":"#F7F7F8"})), one()], false),
        ("broken input", vec![raw("node_setFill", r##"{"ids":["1:1"],"color":"#F7F7F8""##), two()], true),
        ("sent again", vec![raw("node_setFill", r##"{"ids":["1:1"],"color":"#F7F7F8",}x"##), one()], false),
        (
            "made and deleted",
            vec![rect("A", "blurple"), rect("A", "#111111"), ("node_delete", json!({"ids":["50:2"]}))],
            true,
        ),
        (
            "made and renamed",
            vec![rect("A", "blurple"), rect("A", "#111111"), ("node_rename", json!({"id":"50:2","name":"B"}))],
            false,
        ),
        (
            "only said at finish",
            vec![both(), ("finish", json!({"summary":"I could not set 1:1 and 1:2 to blurple."}))],
            true,
        ),
        (
            "another property",
            vec![
                ("node_setProperties", json!({"ids":["1:1"],"properties":{"opacity":7}})),
                ("node_setProperties", json!({"ids":["1:1"],"properties":{"cornerRadius":8}})),
            ],
            true,
        ),
        (
            "the same property",
            vec![
                ("node_setProperties", json!({"ids":["1:1"],"properties":{"opacity":7}})),
                ("node_setProperties", json!({"ids":["1:1"],"properties":{"opacity":0.7}})),
            ],
            false,
        ),
        ("a tool that doesn't exist", vec![("node_setColour", json!({"ids":["1:1"],"to":"#F7F7F8"})), two()], true),
        ("a tool that does", vec![("node_setColour", json!({"ids":["1:1"],"to":"#F7F7F8"})), one()], false),
        ("another agent's tool", vec![("TodoWrite", json!({"todos":["Recolour 1:1"]}))], false),
        (
            "three rows cut off",
            vec![raw("markup_apply", &json!({"markup":good(&row.repeat(3))}).to_string()), markup(&good(row))],
            true,
        ),
        (
            "a misspelt attribute",
            vec![markup(r##"<Frame id="1:1" colour="#111111"/>"##), markup(r##"<Frame id="1:1" fill="#111111"/>"##)],
            false,
        ),
        (
            "a misspelt attribute, another change",
            vec![markup(r##"<Frame id="1:1" colour="#111111"/>"##), markup(r##"<Frame id="1:1" opacity=0.5/>"##)],
            true,
        ),
        (
            "so already after a correction",
            vec![
                one(),
                markup(r##"<Frame id="1:1" colour="#F7F7F8"/>"##),
                markup(r##"<Frame id="1:1" fill="#F7F7F8"/>"##),
            ],
            false,
        ),
        ("a layer that isn't there", vec![("node_setFill", json!({"ids":["9:99"],"color":"#F7F7F8"})), one()], true),
        (
            "a clock",
            vec![
                ("text_create", json!({"parent":"1:1","characters":"9:41","x":0,"y":0,"fill":"blurple"})),
                ("text_create", json!({"parent":"1:1","characters":"9:41","x":0,"y":0,"fill":"#111111"})),
            ],
            false,
        ),
    ] {
        let (mut draft, mut ids) = (Draft::new(&live), IdGen::for_session(50, &live));
        let mut spent = Spent::default();
        let steps: Vec<Step> = calls
            .iter()
            .map(|(tool, args)| call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, tool, args).into_step())
            .collect();
        let refused = steps.iter().position(|s| !s.ok).unwrap_or_else(|| panic!("{name}: {}", steps[0].result));
        if !matches!(name, "another colour" | "so already after a correction") {
            assert!(
                steps[refused + 1..].iter().all(|s| s.ok),
                "{name}: {:?}",
                steps[1..].iter().map(|s| &s.result).collect::<Vec<_>>()
            );
        }
        assert_eq!(
            unmade(&steps, draft.view()).iter().map(|r| r.step).any(|i| i == refused),
            left,
            "{name}: {:?}",
            steps[refused].effect
        );
    }
}

/// A declaration nobody can read still holds `finish`, until its work ID is declared.
#[test]
fn a_declaration_that_cannot_be_read_holds_finish_until_it_is_made() {
    let (live, reg, tools) = setup();
    let cfg = RunConfig::new("test");
    let (mut draft, mut ids, mut spent) = (Draft::new(&live), IdGen::for_session(50, &live), Spent::default());
    let mut call =
        |tool: &str, input: Value| call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, tool, &input);
    let declare =
        |count: Value| json!({"id":"screen","expected":"One screen","targets":["1:1"],"check":{"count":count}});
    assert!(!call("track_work", declare(json!("three"))).ok);
    let held = call("finish", json!({"summary":"Done."}));
    assert!(!held.ok && matches!(held.effect, Effect::WorkOpen) && held.result.contains("screen"), "{}", held.result);
    // What vanGogh can't measure is left out, as its answer says.
    let warm = call("track_work", json!({"id":"tone","expected":"Warm","targets":["1:1"],"check":{"color":"warm"}}));
    assert!(!warm.ok && matches!(warm.effect, Effect::WorkUnmeasured(_)), "{:?}", warm.effect);
    assert!(call("track_work", declare(json!(1))).ok);
    assert!(call("finish", json!({"summary":"Done."})).ok);
}

/// The same change refused three times is one change. A refused declaration stays open for whoever
/// goes on with the run.
#[test]
fn what_is_left_is_counted_once_and_outlives_a_lost_connection() {
    let (live, reg, tools) = setup();
    let cfg = RunConfig::new("test");
    let (mut draft, mut ids, mut spent) = (Draft::new(&live), IdGen::for_session(50, &live), Spent::default());
    let fill = json!({"ids":["1:1"],"color":"blurple"});
    let work = json!({"id":"screen","expected":"One screen","targets":["1:1"],"check":{"count":"three"}});
    let calls = [("node_setFill", &fill), ("node_setFill", &fill), ("node_setFill", &fill), ("track_work", &work)];
    let steps: Vec<_> = calls
        .iter()
        .map(|(tool, args)| call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, tool, args).into_step())
        .collect();
    let receipt = decide(&Stop::Interrupted, &steps, Some(&draft), None, Some(live.version()));
    assert_eq!(receipt.refused.iter().map(|r| r.step).collect::<Vec<_>>(), [0], "{receipt:?}");
    assert_eq!(receipt.commitments.iter().map(|c| &*c.expected).collect::<Vec<_>>(), ["One screen"]);
    let (mut spent, _) = Spent::resumed(&receipt.commitments, draft.view(), &cfg);
    let mut finish = || {
        let done = json!({"summary":"Done."});
        call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "finish", &done).ok
    };
    assert!(!finish(), "it was never declared again");
}
