use crate::messages::Turn;
mod arrows;
#[cfg(unix)]
mod continuation;
mod design_workflow;
mod outcomes;
mod pictures;
mod refused;
mod snapshots;
mod typography;
use crate::driver::Driver;
use crate::messages::Message;
use crate::{Agent, Provider, RunConfig, RunEvent, Stop, Toolset};
use serde_json::{Value, json};
use vangogh_adapters::FakeProvider;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, Draft, IdGen};
use vangogh_schema::NodeId;

fn tool_turn(calls: &[(&str, &str, Value)]) -> Turn {
    Turn {
        content: calls
            .iter()
            .map(|(id, name, input)| json!({"type":"tool_use","id":id,"name":name,"input":input}))
            .collect(),
        kind: crate::messages::TurnKind::Tools,
        ..Default::default()
    }
}

fn end_turn(text: &str) -> Turn {
    Turn {
        content: vec![json!({"type":"text","text":text})],
        kind: crate::messages::TurnKind::Answer,
        ..Default::default()
    }
}

fn fake_requests(p: &Provider) -> usize {
    let fake = p.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    fake.requests.lock().unwrap().len()
}

fn setup() -> (Doc, Registry, Toolset) {
    let mut doc = Doc::new_with_page("Page 1");
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(1, &doc);
    reg.exec(&mut doc, &mut ids, Actor::System, "frame.create", json!({"device": "phone", "name": "Login"})).unwrap();
    reg.exec(&mut doc, &mut ids, Actor::System, "frame.create", json!({"device": "desktop", "name": "Cart", "x": 600}))
        .unwrap();
    let tools = Toolset::new(&reg);
    (doc, reg, tools)
}

#[test]
fn tools_cover_every_command_with_valid_names() {
    let (_, reg, tools) = setup();
    // + get_outline, get_node, get_guidance, get_snapshot, find_layers, run_lint, generate_code, track_work, finish,
    //   find_commands, find_fonts, run_command (and no tool for commands vanGogh runs itself)
    assert_eq!(tools.defs.len(), reg.list().iter().filter(|c| !c.system).count() + 12);
    let re_ok = |n: &str| {
        !n.is_empty() && n.len() <= 64 && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    for t in &tools.defs {
        assert!(re_ok(&t.name), "{}", t.name);
        assert_eq!(t.input_schema["type"], "object");
        assert!(t.input_schema.get("$schema").is_none());
    }
}

#[tokio::test]
async fn agent_stages_changes_in_a_draft_and_feeds_back_results() {
    let (live, reg, tools) = setup();
    let login: NodeId = "1:1".parse().unwrap();
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[("t1", "get_outline", json!({"root": "1:1"}))]),
        tool_turn(&[
            (
                "t2",
                "text_create",
                json!({"parent": "1:1", "characters": "Welcome back", "x": 24, "y": 64, "fontSize": 28}),
            ),
            ("t3", "node_setFill", json!({"ids": ["1:1"], "color": "nope"})),
        ]),
        tool_turn(&[("t4", "node_setFill", json!({"ids": ["1:1"], "color": "#F7F7F8"}))]),
        tool_turn(&[("t5", "finish", json!({"summary": "Added a heading and a softer background."}))]),
        end_turn("Done."),
    ]));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let mut cfg = RunConfig::new("sonnet");
    cfg.write_scope = vec![login];
    let mut events = vec![];
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Add a welcome heading", &cfg, &mut |e| events.push(e))
        .await;

    assert_eq!(out.stop, Stop::Finished);
    assert_eq!(out.summary.as_deref(), Some("Added a heading and a softer background."));
    assert_eq!(out.steps.iter().map(|s| s.ok).collect::<Vec<_>>(), vec![true, true, false, true, true]);
    assert!(out.steps[0].result.contains("<Screen id=\"1:1\" name=\"Login\" device=\"phone\""));
    assert!(out.steps[2].result.starts_with("invalid_args"));
    // Every model request is measured; the first change is timed.
    assert_eq!(out.requests.len(), 4);
    assert!(out.requests.iter().all(|r| !r.closing));
    assert!(out.first_change_ms.is_some());
    // The run ended at finish; its conversation is closed afterwards, by the caller.
    let closing = out.closing.clone().expect("a provider that keeps conversations gets a closing request");
    assert_eq!(closing.tag, format!("vangogh-run:{}", cfg.run_id));
    assert_eq!(closing.request.max_tokens, 200);
    assert_eq!(fake_requests(&provider), 4, "no closing turn inside the run");
    let stat = closing.send(&provider).await.unwrap();
    assert!(stat.closing);
    assert_eq!(fake_requests(&provider), 5);
    // Live document untouched; the draft has the heading.
    assert!(live.get("50:1".parse().unwrap()).is_none());
    let heading = draft.view().get("50:1".parse().unwrap()).unwrap();
    assert_eq!(heading.text.as_ref().unwrap().characters, "Welcome back");
    assert!(draft.changes().created.contains(&heading.id));
    assert!(
        events.iter().any(|e| matches!(e, RunEvent::ToolFinished { name, ok: false, .. } if name == "node_setFill"))
    );

    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let reqs = fake.requests.lock().unwrap();
    let first = reqs[0]["messages"][0]["content"][0]["text"].as_str().unwrap();
    assert!(first.contains("<design>") && first.contains("Task: Add a welcome heading"));
    assert!(first.contains("You may only change these layers and their contents: 1:1."));
    // Second request carries the assistant tool_use and the matching tool_result, in order.
    let msgs = reqs[2]["messages"].as_array().unwrap();
    assert_eq!(msgs.len(), 5);
    assert_eq!(msgs[3]["role"], "assistant");
    let results = msgs[4]["content"].as_array().unwrap();
    assert_eq!(results.iter().map(|r| r["tool_use_id"].clone()).collect::<Vec<_>>(), vec![json!("t2"), json!("t3")]);
    assert_eq!(results[1]["is_error"], true);
}

#[tokio::test]
async fn writes_outside_the_scope_are_refused() {
    let (live, reg, tools) = setup();
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[
            ("a", "node_rename", json!({"id": "1:2", "name": "Hacked"})),
            ("b", "shape_createRectangle", json!({"parent": "1:2"})),
            ("c", "node_move", json!({"ids": ["1:1"], "parent": "1:2"})),
            ("d", "shape_createRectangle", json!({"parent": "1:1", "w": 10, "h": 10})),
        ]),
        end_turn("ok"),
    ]));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let mut cfg = RunConfig::new("sonnet");
    cfg.write_scope = vec!["1:1".parse().unwrap()];
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "x", &cfg, &mut |_| {})
        .await;
    let oks: Vec<bool> = out.steps.iter().map(|s| s.ok).collect();
    assert_eq!(oks, vec![false, false, false, true]);
    assert!(out.steps[0].result.starts_with("out_of_scope"));
    assert_eq!(out.stop, Stop::EndTurn);
    assert_eq!(draft.view().get("1:2".parse().unwrap()).unwrap().name, "Cart");
}

/// Commands that replace a layer in place (same id, same parent: outline stroke, flatten) are
/// edits of that layer, so a run scoped to it may make them; anything else still may not.
#[tokio::test]
async fn in_place_replacements_stay_inside_the_scope() {
    let (mut live, reg, tools) = setup();
    let mut seed = IdGen::for_session(1, &live);
    for y in [200, 300] {
        let line =
            json!({"parent": "1:1", "x1": 24, "y1": y, "x2": 369, "y2": y, "stroke": "#D0D5DD", "strokeWeight": 2});
        reg.exec(&mut live, &mut seed, Actor::System, "shape.createLine", line).unwrap();
    }
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[
            ("a", "node_outlineStroke", json!({"ids": ["1:3"]})),
            ("b", "node_outlineStroke", json!({"ids": ["1:4"]})),
            ("c", "node_move", json!({"ids": ["1:3"], "parent": "1:2"})),
        ]),
        end_turn("ok"),
    ]));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let mut cfg = RunConfig::new("sonnet");
    cfg.write_scope = vec!["1:3".parse().unwrap()];
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "x", &cfg, &mut |_| {})
        .await;
    let oks: Vec<bool> = out.steps.iter().map(|s| s.ok).collect();
    assert_eq!(oks, vec![true, false, false], "{:?}", out.steps);
    let outlined = draft.view().get("1:3".parse().unwrap()).unwrap();
    assert_eq!((outlined.kind, outlined.parent), (vangogh_schema::NodeKind::Vector, Some("1:1".parse().unwrap())));
    assert_eq!(draft.view().get("1:4".parse().unwrap()).unwrap().kind, vangogh_schema::NodeKind::Line);
}

/// A tool call whose streamed input wasn't valid JSON fails with a reason the model can act on.
#[tokio::test]
async fn invalid_tool_input_is_refused_so_the_model_retries() {
    let (live, reg, tools) = setup();
    let raw = r#"{"ids": ["1:1"], "name": "#;
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[("a", "node_rename", json!({ crate::messages::INVALID_JSON: raw }))]),
        tool_turn(&[("b", "node_rename", json!({"id": "1:1", "name": "Sign in"}))]),
        end_turn("ok"),
    ]));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "x", &RunConfig::new("sonnet"), &mut |_| {})
        .await;
    assert!(!out.steps[0].ok && out.steps[0].result.starts_with("invalid_args: the input isn't valid JSON"));
    assert!(out.steps[1].ok);
    assert_eq!(draft.view().get("1:1".parse().unwrap()).unwrap().name, "Sign in");
}

#[tokio::test]
async fn a_run_continues_the_conversation_it_is_given_and_returns_its_own_complete() {
    // P2.1.2: for a provider without memory, a session's earlier messages come first (the end
    // of them marked for the prompt cache), and the run hands back its own part with every tool
    // call answered — also when a person stops it mid-turn.
    let (live, reg, tools) = setup();
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[("t1", "get_outline", json!({"depth": 0})), ("t2", "get_outline", json!({"depth": 0}))]),
        end_turn("unused"),
    ]));
    let mut cfg = RunConfig::new("sonnet");
    cfg.history = vec![
        crate::messages::Message::user_text("Earlier: make it blue"),
        crate::messages::Message {
            role: crate::messages::Role::Assistant,
            content: vec![json!({"type":"text","text":"Made it blue."})],
        },
    ];
    let mut draft = Draft::new(&live);
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut IdGen::for_session(50, &live), "Now make it bigger", &cfg, &mut |e| {
            if matches!(e, RunEvent::ToolFinished { .. }) {
                cfg.stop.request();
            }
        })
        .await;
    let f = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let sent = f.requests.lock().unwrap()[0]["messages"].clone();
    assert_eq!(sent[0]["content"][0]["text"], "Earlier: make it blue");
    assert_eq!(sent[1]["content"][0]["cache_control"], json!({"type": "ephemeral"}), "the history's end is cached");
    assert!(sent[2]["content"][0]["text"].as_str().unwrap().contains("Now make it bigger"));
    assert_eq!(out.stop, Stop::Interrupted);
    // Its own messages: the first message, the model's turn, and a result for both calls.
    assert_eq!(out.messages.len(), 3);
    let results = &out.messages[2].content;
    assert_eq!(results.len(), 2);
    assert_eq!((results[0]["tool_use_id"].as_str(), results[1]["tool_use_id"].as_str()), (Some("t1"), Some("t2")));
    assert!(results[1]["content"][0]["text"].as_str().unwrap().starts_with("not run"));
}

/// A runtime that holds its turn open remembers the run, so each answer goes alone instead of the
/// whole conversation again. What the run saves is complete either way.
#[tokio::test]
async fn a_runtime_that_holds_its_turn_gets_only_what_is_new() {
    for holds_turn in [true, false] {
        let (live, reg, tools) = setup();
        let read = |id: &str| tool_turn(&[(id, "get_outline", json!({"depth": 0}))]);
        let mut script = FakeProvider::new(vec![read("a"), read("b"), end_turn("Looked.")]);
        script.holds_turn = holds_turn;
        let provider = Provider::new(script);
        let mut cfg = RunConfig::new("sonnet");
        cfg.history = vec![
            Message::user_text("Earlier: make it blue"),
            Message { role: crate::messages::Role::Assistant, content: vec![json!({"type":"text","text":"Done."})] },
        ];
        let out = Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut Draft::new(&live), &mut IdGen::for_session(50, &live), "Look", &cfg, &mut |_| {})
            .await;
        assert_eq!(out.stop, Stop::EndTurn);
        let fake = provider.implementation::<FakeProvider>().unwrap();
        let requests = fake.requests.lock().unwrap();
        let sent: Vec<usize> = requests.iter().map(|r| r["messages"].as_array().unwrap().len()).collect();
        assert_eq!(sent, if holds_turn { [3, 1, 1] } else { [3, 5, 7] });
        let newest = requests[2]["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(newest["content"][0]["tool_use_id"], "b");
        assert_eq!(out.messages.len(), 6, "the saved conversation is whole");
    }
}

/// A picture goes out once, with its result, to a runtime that keeps pictures: a long run would
/// otherwise send all of them every turn. The words around it, and what the run saves, stay whole.
#[tokio::test]
async fn a_runtime_that_holds_pictures_gets_each_once() {
    for holds_pictures in [true, false] {
        let (live, reg, tools) = setup();
        let look = |id: &str, node: &str| tool_turn(&[(id, "get_snapshot", json!({"node": node}))]);
        let mut script = FakeProvider::new(vec![look("a", "1:1"), look("b", "1:2"), end_turn("Looked.")]);
        script.holds_pictures = holds_pictures;
        let provider = Provider::new(script);
        let out = Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(
                &mut Draft::new(&live),
                &mut IdGen::for_session(50, &live),
                "Look",
                &RunConfig::new("sonnet"),
                &mut |_| {},
            )
            .await;
        assert_eq!((out.stop, out.snapshots), (Stop::EndTurn, 2));
        // The kinds of content in each tool result, oldest first.
        let results = |messages: &Value| -> Vec<Vec<String>> {
            let blocks = messages.as_array().unwrap().iter().flat_map(|m| m["content"].as_array().unwrap());
            blocks
                .filter(|b| b["type"] == "tool_result")
                .map(|b| {
                    let items = b["content"].as_array().unwrap();
                    items.iter().map(|i| i["type"].as_str().unwrap().to_string()).collect()
                })
                .collect()
        };
        let (words, picture) = (vec!["text".to_string()], vec!["image".to_string(), "text".to_string()]);
        let fake = provider.implementation::<FakeProvider>().unwrap();
        let sent: Vec<_> = fake.requests.lock().unwrap().iter().map(|r| results(&r["messages"])).collect();
        let earlier = if holds_pictures { &words } else { &picture };
        assert_eq!(sent, [vec![], vec![picture.clone()], vec![earlier.clone(), picture.clone()]]);
        assert_eq!(results(&json!(out.messages)), [picture.clone(), picture.clone()]);
    }
}

fn research(minutes: u32) -> crate::research::Research {
    crate::research::Research {
        phase: crate::research::Phase::Research,
        project_dir: None,
        notes_dir: std::path::PathBuf::new(),
        session_id: "S1".into(),
        today: "2026-12-20".into(),
        web: true,
        budget: crate::research::ResearchBudget { minutes, ..crate::research::ResearchBudget::for_questions(1) },
    }
}

/// A person approves how long a research run may take. Near the end it is told once to wrap up;
/// at the end no further turn starts. Any other run has no time limit, however old it is.
#[tokio::test]
async fn only_approved_research_has_a_time_limit() {
    use std::time::{Duration, Instant};
    let provider = Provider::new(FakeProvider::new(vec![end_turn("Done."), end_turn("Done.")]));
    let mut cfg = RunConfig::new("sonnet");
    cfg.research = Some(research(9)); // and a minute to save: ten
    let after = |cfg, minutes: u64| {
        let first = Message::user_text("Look");
        let mut d = Driver::new(&provider, cfg, "t".into(), false, String::new(), vec![], first, String::new());
        d.started = Instant::now() - Duration::from_secs(minutes * 60);
        d
    };
    let notes = |d: &mut Driver| {
        let mut results = vec![];
        d.wrap_up(&mut results);
        results.len()
    };
    assert_eq!(notes(&mut after(&cfg, 7)), 0);
    let mut near = after(&cfg, 8);
    assert_eq!((notes(&mut near), notes(&mut near)), (1, 0), "told once");
    assert!(near.next(&mut |_| {}).await.is_none());
    assert_eq!(near.out.stop, Stop::EndTurn);
    let mut late = after(&cfg, 10);
    assert!(late.next(&mut |_| {}).await.is_none());
    assert!(matches!(&late.out.stop, Stop::Budget(why) if why == "ran for its time limit of 10 minutes"));
    assert_eq!(late.out.turns, 0);
    let design = RunConfig::new("sonnet");
    let mut old = after(&design, 31 * 24 * 60);
    assert_eq!(notes(&mut old), 0);
    assert!(old.next(&mut |_| {}).await.is_none());
    assert_eq!(old.out.stop, Stop::EndTurn);
}

#[test]
fn time_limits_read_as_people_say_them() {
    use std::time::Duration;
    assert_eq!(crate::driver::duration_words(Duration::from_secs(20 * 60)), "20 minutes");
    assert_eq!(crate::driver::duration_words(Duration::from_secs(60)), "1 minute");
    assert_eq!(crate::driver::duration_words(Duration::from_secs(45)), "45 seconds");
}

#[tokio::test]
async fn snapshots_reach_the_model_as_images() {
    // P2.1.3 / P2.1.4: get_snapshot answers with a PNG image block (and the marks' legend), as
    // often as the run asks, and the run reports how many it took.
    let (live, reg, tools) = setup();
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[("s1", "get_snapshot", json!({"node": "1:1", "marks": true}))]),
        tool_turn(&[("s2", "get_snapshot", json!({"node": "1:2"}))]),
        end_turn("Seen."),
    ]));
    let cfg = RunConfig::new("sonnet");
    let mut draft = Draft::new(&live);
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut IdGen::for_session(50, &live), "Look", &cfg, &mut |_| {})
        .await;
    let f = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let requests = f.requests.lock().unwrap();
    let first = &requests[1]["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_eq!(first["type"], "tool_result");
    assert_eq!(first["content"][0]["type"], "image");
    assert_eq!(first["content"][0]["source"]["media_type"], "image/png");
    assert!(first["content"][1]["text"].as_str().unwrap().starts_with("snapshot of 1:1"));
    let second = &requests[2]["messages"].as_array().unwrap().last().unwrap()["content"][0];
    assert_eq!(second["content"][0]["type"], "image");
    assert_eq!((out.snapshots, out.snapshot_pixels > 0), (2, true));
}

/// An attached picture comes with its colours next to it, numbered if there are several. A request
/// without a picture, and one with a photo, is what it was.
#[tokio::test]
async fn an_attached_picture_brings_its_colours() {
    let (live, reg, tools) = setup();
    let png = |colour: &dyn Fn(i32, i32) -> u32| {
        use vangogh_render::skia_safe::{Color, EncodedImageFormat, Paint, Rect};
        let mut surface = vangogh_render::raster_surface((320, 200)).unwrap();
        for (x, y) in (0..320).flat_map(|x| (0..200).map(move |y| (x, y))) {
            let mut paint = Paint::default();
            paint.set_color(Color::new(0xFF00_0000 | colour(x, y))).set_anti_alias(false);
            surface.canvas().draw_rect(Rect::from_xywh(x as f32, y as f32, 1.0, 1.0), &paint);
        }
        surface.image_snapshot().encode(None, EncodedImageFormat::PNG, 100).unwrap().as_bytes().to_vec()
    };
    let first = async |images: Vec<Vec<u8>>| {
        let provider = Provider::new(FakeProvider::new(vec![end_turn("Seen.")]));
        let mut cfg = RunConfig::new("sonnet");
        cfg.images = images.into_iter().map(|data| crate::Attachment::from_bytes(data).unwrap()).collect();
        Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut Draft::new(&live), &mut IdGen::for_session(50, &live), "Match it", &cfg, &mut |_| {})
            .await;
        let requests = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap().requests.lock().unwrap();
        requests[0]["messages"][0]["content"].as_array().unwrap().clone()
    };
    let plain = first(vec![]).await;
    assert!(plain.iter().all(|b| b["type"] == "text" && !b["text"].as_str().unwrap().contains("Colours read from")));
    let page = png(&|x, _| if x < 100 { 0x123456 } else { 0xFCF9EF });
    let flat = first(vec![page.clone()]).await;
    assert_eq!(flat[0]["type"], "image");
    let colours = flat[1]["text"].as_str().unwrap();
    assert!(colours.contains("of this picture (320 × 200)"), "{colours}");
    assert!(colours.contains(" #123456 ") && colours.contains(" #FCF9EF "), "{colours}");
    assert_eq!(flat[2..], plain[..], "the rest is unchanged");
    let soft = png(&|x, y| ((120 + x / 16) << 16 | (90 + y / 14) << 8 | (200 - (x + y) / 40)) as u32);
    let photo = first(vec![soft.clone()]).await;
    assert_eq!(photo[1..], plain[..], "a photo adds nothing");
    let three = first(vec![page.clone(), soft, page]).await;
    let texts: Vec<&str> = three.iter().filter_map(|b| b["text"].as_str()).collect();
    assert!(texts[0].contains("of picture 1 of 3 (") && texts[1].contains("of picture 3 of 3 ("), "{texts:?}");
}

/// H1 S7: a provider that accepts the request and then goes silent can't keep a run "running":
/// the stream's stall limit ends it, and the run says the provider stalled.
#[tokio::test]
async fn a_stalled_provider_ends_the_run() {
    let (live, reg, tools) = setup();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut held = vec![];
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            // The adapter's status check is answered; the model request never is.
            if buf[..n].starts_with(b"GET /v1/adapter/status ") {
                let body = r#"{"finish_receipt":true,"auth":{"loggedIn":true,"programmatic":true,"authMethod":"api_key","apiProvider":"anthropic"}}"#;
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(head.as_bytes()).await;
            }
            held.push(sock);
        }
    });
    let provider = vangogh_adapters::claude::with_stream_idle(
        vangogh_adapters::claude::claude_adapter(format!("http://{addr}"), None),
        std::time::Duration::from_millis(300),
    );
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let cfg = RunConfig::new("sonnet");
    let started = std::time::Instant::now();
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "hello", &cfg, &mut |_| {})
        .await;
    assert!(matches!(&out.stop, Stop::Failed(m) if m.contains("sent nothing")), "{:?}", out.stop);
    // Far from the default wait (minutes), however crowded the machine.
    assert!(started.elapsed() < std::time::Duration::from_secs(30), "took {:?}", started.elapsed());
}

#[tokio::test]
async fn demo_provider_runs_the_real_tool_loop() {
    let (live, reg, tools) = setup();
    let provider = Provider::new(vangogh_adapters::demo::DemoProvider { delay: std::time::Duration::ZERO });
    let agent = Agent { provider: &provider, registry: &reg, tools: &tools };
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(9, &live);
    let mut cfg = RunConfig::new("demo");
    cfg.write_scope = vec!["1:1".parse().unwrap()];
    let mut summaries = vec![];
    let out = agent
        .run(&mut draft, &mut ids, "Add a note #1473E6", &cfg, &mut |e| {
            if let RunEvent::ToolFinished { name, summary, ok, .. } = e {
                assert!(ok, "{name}: {summary}");
                summaries.push(format!("{name}: {summary}"));
            }
        })
        .await;
    assert_eq!(out.stop, Stop::Finished);
    assert!(out.summary.unwrap().starts_with("Demo AI"));
    // Reads get a human summary, not the raw outline.
    assert!(summaries[0].starts_with("get_outline: read "), "{summaries:?}");
    // One note was staged inside the screen; the live document is untouched.
    let created: Vec<_> = draft.view().document().nodes.values().filter(|n| live.get(n.id).is_none()).collect();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].parent, Some("1:1".parse().unwrap()));
    assert!(out.session_id.unwrap().starts_with("demo-"));
}

#[tokio::test]
async fn find_layers_searches_the_draft() {
    let (live, reg, tools) = setup();
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[
            ("t1", "find_layers", json!({"kind": "screen"})),
            ("t2", "find_layers", json!({"name": "cart", "visible": false})),
            ("t3", "find_layers", json!({"kind": "button"})),
            ("t3s", "find_layers", json!({"selector": "Page > Frame[name^=C]"})),
            ("t3e", "find_layers", json!({"selector": "Frame >"})),
        ]),
        tool_turn(&[("t4", "finish", json!({"summary": "Looked around."}))]),
        end_turn("Done."),
    ]));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let mut events = vec![];
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Look", &RunConfig::new("sonnet"), &mut |e| events.push(e))
        .await;
    assert_eq!(out.steps[0].result, "1:1 screen “Login” in “Page 1” (0:1)\n1:2 screen “Cart” in “Page 1” (0:1)");
    assert_eq!(out.steps[1].result, "no layers match");
    assert!(!out.steps[2].ok && out.steps[2].result.starts_with("invalid_args"), "{}", out.steps[2].result);
    assert_eq!(out.steps[3].result, "1:2 screen “Cart” in “Page 1” (0:1)");
    let bad = &out.steps[4];
    assert!(!bad.ok && bad.result.starts_with("invalid_selector: invalid selector at 7: expected"), "{}", bad.result);
    assert!(events.iter().any(|e| matches!(e, RunEvent::ToolFinished { summary, .. } if summary == "found 2 layers")));
}

#[tokio::test]
async fn a_read_scope_limits_what_the_tools_can_read() {
    let (live, reg, tools) = setup();
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[
            ("t1", "get_outline", json!({})),
            ("t2", "get_outline", json!({"root": "1:2"})),
            ("t3", "get_node", json!({"id": "1:2"})),
            ("t4", "find_layers", json!({"kind": "screen"})),
            ("t5", "find_layers", json!({"within": "0:1"})),
            ("t5s", "find_layers", json!({"selector": "Screen, Page"})),
        ]),
        tool_turn(&[("t6", "finish", json!({"summary": "Looked."}))]),
        end_turn("Done."),
    ]));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let mut cfg = RunConfig::new("sonnet");
    let login: NodeId = "1:1".parse().unwrap();
    cfg.write_scope = vec![login];
    cfg.read_roots = Some(vec![login]);
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Look", &cfg, &mut |_| {})
        .await;
    let oks: Vec<bool> = out.steps.iter().map(|s| s.ok).collect();
    assert_eq!(oks, [true, false, false, true, false, true, true]);
    assert_eq!(out.steps[5].result, "1:1 screen “Login”", "a selector doesn't reach outside the read scope either");
    assert!(out.steps[0].result.contains("name=\"Login\"") && !out.steps[0].result.contains("Cart"));
    assert!(out.steps[1].result.contains("you can read only 1:1"), "{}", out.steps[1].result);
    assert_eq!(out.steps[3].result, "1:1 screen “Login”", "no Cart, and the page isn't named");
}

#[tokio::test]
async fn a_skill_adds_instructions_and_limits_the_tools() {
    let (live, reg, tools) = setup();
    let skill = crate::skills::builtin_skills().into_iter().find(|(s, _)| s.name == "rename-layers").unwrap().0;
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[
            ("t1", "node_rename", json!({"id": "1:1", "name": "Sign in"})),
            ("t2", "node_delete", json!({"ids": ["1:2"]})),
        ]),
        tool_turn(&[("t3", "finish", json!({"summary": "Renamed the login screen."}))]),
        tool_turn(&[("t4", "finish", json!({"summary": "Renamed the login screen."}))]),
        end_turn("Done."),
    ]));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let mut cfg = RunConfig::new("sonnet");
    cfg.skill = Some(skill);
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Run the skill", &cfg, &mut |_| {})
        .await;
    assert_eq!(out.steps.iter().map(|s| s.ok).collect::<Vec<_>>(), vec![true, false, false, true]);
    assert!(out.steps[1].result.contains("doesn't allow node_delete"), "{}", out.steps[1].result);
    assert!(draft.view().get("1:2".parse().unwrap()).is_some(), "the disallowed delete did nothing");
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let first = &fake.requests.lock().unwrap()[0];
    assert!(first["system"].as_str().unwrap().contains("## Skill: rename-layers"));
    let names: Vec<&str> = first["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "get_outline",
            "get_node",
            "get_snapshot",
            "find_layers",
            "find_fonts",
            "run_lint",
            "generate_code",
            "track_work",
            "finish",
            "node_rename"
        ]
    );
}

#[test]
fn outline_shows_vectors_as_path_data_fitted_to_their_size() {
    let mut doc = Doc::new_with_page("Page 1");
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(1, &doc);
    let (_, sel) = reg
        .exec(
            &mut doc,
            &mut ids,
            Actor::System,
            "shape.createVector",
            json!({"path": "M0 0 L10 0 L10 10 Z", "fill": "#FF0000"}),
        )
        .unwrap();
    let id = sel.unwrap()[0];
    reg.exec(&mut doc, &mut ids, Actor::System, "node.resize", json!({"ids": [id.to_string()], "w": 20})).unwrap();
    let page = doc.pages()[0];
    let text = crate::outline::outline(&doc, page, None);
    assert!(text.contains("<Vector id=\"1:"), "{text}");
    assert!(text.contains("w=20 h=10"), "{text}");
    assert!(text.contains("d=\"M0 0 L20 0 L20 10 Z\""), "stretched to the layer's size: {text}");
    // The outline reads back through markup.apply unchanged.
    let markup = text.lines().find(|l| l.contains("<Vector")).unwrap().trim().to_string();
    let before = doc.get(id).unwrap().clone();
    let r = reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup": markup}));
    match r {
        Err(e) => assert_eq!(e.code, "no_op", "{e}"),
        Ok(_) => {
            let after = doc.get(id).unwrap();
            assert_eq!(after.size, before.size);
            assert_eq!(after.transform, before.transform);
        }
    }
}

#[test]
fn outline_shows_rich_text_that_reads_back_unchanged() {
    let mut doc = Doc::new_with_page("Page 1");
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(1, &doc);
    let src = "<Text size=16 w=300 italic paragraphSpacing=6>Get <b>50% off</b> <a href=\"https://x.dev\" decoration=\"underline\">today</a> &lt;3\n<li>Fast</li>\n<li ordered indent=1>Free</li></Text>";
    let (_, sel) = reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup": src})).unwrap();
    let id = sel.unwrap()[0];
    let text = crate::outline::outline(&doc, doc.pages()[0], None);
    assert!(text.contains(" resize=\"autoHeight\" italic paragraphSpacing=6>Get <b>50% off</b> <a href=\"https://x.dev\" decoration=\"underline\">today</a> &lt;3\n<li>Fast</li>\n<li ordered indent=1>Free</li></Text>"), "{text}");
    // Applying the outline back changes nothing.
    let start = text.find("<Text").unwrap();
    let end = text.find("</Text>").unwrap() + "</Text>".len();
    let line = &text[start..end];
    let before = doc.get(id).unwrap().clone();
    match reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup": line.trim()})) {
        Err(e) => assert_eq!(e.code, "no_op", "{e}"),
        Ok(_) => assert_eq!(doc.get(id).unwrap().text, before.text),
    }
}

#[test]
fn outline_shows_percent_text_lengths_that_read_back_unchanged() {
    // UF2.8: line height and letter spacing in % of the font size (and Auto, and px) round-trip.
    let mut doc = Doc::new_with_page("Page 1");
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(1, &doc);
    let src = "<Text size=20 lineHeight=\"150%\" letterSpacing=\"-2%\">Big <span size=40 letterSpacing=\"5%\">news</span> \
               <span letterSpacing=1.5>today</span></Text><Text size=12 lineHeight=18 letterSpacing=0.5>px</Text>\
               <Text lineHeight=\"auto\">auto</Text>";
    let (_, sel) = reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup": src})).unwrap();
    let sel = sel.unwrap();
    let t = doc.get(sel[0]).unwrap().text.clone().unwrap();
    assert_eq!(t.line_height, Some(vangogh_schema::TextLength::Percent(150.0)));
    assert_eq!(t.letter_spacing, vangogh_schema::TextLength::Percent(-2.0));
    assert_eq!(t.runs[0].style.letter_spacing, Some(vangogh_schema::TextLength::Percent(5.0)));
    assert_eq!(t.runs[1].style.letter_spacing, Some(vangogh_schema::TextLength::Px(1.5)));
    // 150% of the 40 px run = 60 px: the box is one 60 px line.
    assert_eq!(doc.get(sel[0]).unwrap().size.h, 60.0);
    assert_eq!(doc.get(sel[2]).unwrap().text.as_ref().unwrap().line_height, None);
    let text = crate::outline::outline(&doc, doc.pages()[0], None);
    for want in [
        "lineHeight=\"150%\" letterSpacing=\"-2%\">Big <span size=40 letterSpacing=\"5%\">news</span> <span letterSpacing=1.5>today</span>",
        "lineHeight=18 letterSpacing=0.5>px",
    ] {
        assert!(text.contains(want), "missing {want:?} in\n{text}");
    }
    let page = doc.pages()[0];
    let body = text.lines().skip(1).take_while(|l| !l.starts_with("</Page")).collect::<Vec<_>>().join("\n");
    match reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup": body})) {
        Err(e) => assert_eq!(e.code, "no_op", "{e}"),
        Ok((applied, _)) => panic!("outline read back changed {page}: {:?}", applied.tx.ops),
    }
}

#[test]
fn outline_shows_auto_layout_that_reads_back_unchanged() {
    let mut doc = Doc::new_with_page("Page 1");
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(1, &doc);
    let src = r##"<Screen device="phone" layout="vertical" padding="64 24" gap=16>
  <Text size=28 weight=700>Sign in</Text>
  <Frame layout="vertical" gap=8 sizingH="fill"><Text w="fill">Email</Text><Rect w="fill" h=44 minW=100/></Frame>
  <Frame layout="horizontal" wrap gap="auto" crossGap=4 padding="12 16 8" crossAlign="center" w="fill" reverseZ><Rect w=10 h=10/><Rect w=10 h=10 alignSelf="end"/></Frame>
  <Frame layout="grid" columns="1fr 2fr" rows="hug" columnGap=8 rowGap=4 w=200><Rect gridColumn="1 / span 2" w="fill" h=10/></Frame>
  <Rect absolute x=300 y=10 w=20 h=20 constraints="right top"/>
</Screen>"##;
    reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup": src})).unwrap();
    let page = doc.pages()[0];
    let text = crate::outline::outline(&doc, page, None);
    for want in [
        "layout=\"vertical\" gap=16 padding=\"64 24\"",
        "sizingH=\"fill\"",
        "minW=100",
        "layout=\"horizontal\" wrap gap=\"auto\" crossGap=4 padding=\"12 16 8\" crossAlign=\"center\" reverseZ",
        "alignSelf=\"end\"",
        "layout=\"grid\" columns=\"1fr 2fr\" rows=\"hug\" columnGap=8 rowGap=4",
        "gridColumn=\"1 / span 2\"",
        "absolute constraints=\"right top\"",
        "resize=\"autoHeight\"",
    ] {
        assert!(text.contains(want), "missing {want:?} in\n{text}");
    }
    // Applying the outline back changes nothing.
    let screen = doc.children(page)[0];
    let before = doc.document().clone();
    let body = text.lines().skip(1).take_while(|l| !l.starts_with("</Page")).collect::<Vec<_>>().join("\n");
    match reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup": body})) {
        Err(e) => assert_eq!(e.code, "no_op", "{e}"),
        Ok((applied, _)) => panic!("outline read back changed {screen}: {:?}", applied.tx.ops),
    }
    assert_eq!(doc.document(), &before);
}

#[test]
fn outline_marks_layout_grids_as_guides_and_reads_back_unchanged() {
    // A run once drew a "blueprint grid" as a layout grid (a guide: never exported), and later
    // runs recoloured it as if it were artwork. The outline says what a layout grid is.
    let mut doc = Doc::new_with_page("Page 1");
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(1, &doc);
    let src = r##"<Frame name="Card" w=400 h=300 fill="#0F1412" layoutGrid="grid 24 #8CD9B312"><Text>Hi</Text></Frame>
<Frame name="Empty" x=500 w=100 h=100 layoutGrid="columns 4 stretch gutter 8 margin 8"/>
<Frame name="Plain" x=700 w=100 h=100/>"##;
    reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup": src})).unwrap();
    let page = doc.pages()[0];
    let text = crate::outline::outline(&doc, page, None);
    let note = crate::outline::LAYOUT_GRID_NOTE;
    assert!(note.contains("editor guide") && note.contains("not drawn in exports") && note.contains("as layers"));
    assert!(
        text.contains(&format!("layoutGrid=\"grid 24 #8CD9B312\" fill=\"#0F1412\">\n    {note}\n    <Text")),
        "{text}"
    );
    assert!(text.contains(&format!("margin 8\">{note}</Frame>")), "{text}");
    assert!(text.contains("name=\"Plain\" x=700 y=0 w=100 h=100/>"), "{text}");
    assert_eq!(text.matches("editor guide").count(), 2, "{text}");
    // Cut off by depth, the note stays.
    let short = crate::outline::outline(&doc, page, Some(1));
    assert!(short.contains(&format!("{note}{{/* … 1 more layers */}}</Frame>")), "{short}");
    // The note is a markup comment: the outline reads back unchanged.
    let before = doc.document().clone();
    let body = text.lines().skip(1).take_while(|l| !l.starts_with("</Page")).collect::<Vec<_>>().join("\n");
    match reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup": body})) {
        Err(e) => assert_eq!(e.code, "no_op", "{e}"),
        Ok((applied, _)) => panic!("outline read back changed the page: {:?}", applied.tx.ops),
    }
    assert_eq!(doc.document(), &before);
}

#[test]
fn outline_depth_passes_through_single_child_wrappers() {
    // 2026-12-15: an imported page nests its content in html › body › div wrappers, and each
    // wrapper used a level of `depth`, so the model read one level per call. A single child
    // costs no level: depth 1 reaches the wrapped content's own children.
    let mut doc = Doc::new_with_page("Page 1");
    let reg = Registry::standard();
    let mut ids = IdGen::for_session(1, &doc);
    let src = r##"<Frame name="Screen" w=400 h=300><Frame name="html" w=400 h=300><Frame name="body" w=400 h=300><Frame name="Main" w=400 h=300><Text name="Title">Hi</Text><Frame name="Card" w=100 h=100><Text name="Deep">x</Text></Frame></Frame></Frame></Frame></Frame>
<Frame name="Other" x=500 w=100 h=100/>"##;
    reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup": src})).unwrap();
    let screen = doc.children(doc.pages()[0])[0];
    let one = crate::outline::outline(&doc, screen, Some(1));
    assert!(one.contains("name=\"Main\"") && one.contains(">Hi</Text>"), "{one}");
    assert!(one.contains("name=\"Card\"") && !one.contains(">x</Text>"), "branching still costs a level: {one}");
    // Depth 0 still means the root alone.
    let zero = crate::outline::outline(&doc, screen, Some(0));
    assert!(!zero.contains("name=\"html\""), "{zero}");
}

#[test]
fn the_model_reads_that_layout_grids_are_guides_not_artwork() {
    // Every place the model learns about layout grids says they aren't drawn and that a visible
    // grid is drawn as layers.
    let reg = Registry::standard();
    let tools = Toolset::new(&reg);
    let desc = |name: &str| tools.defs.iter().find(|d| d.name == name).unwrap().description.clone();
    let grids = desc("node_setLayoutGrids");
    assert!(
        grids.contains("never drawn in exports, previews or code") && grids.contains("draw it as layers"),
        "{grids}"
    );
    let markup = desc("markup_apply");
    assert!(
        markup.contains("layoutGrid (alignment guides shown only in the editor, never in exports, previews or code")
            && markup.contains("A grid or pattern that should be seen")
            && markup.contains("a Group of thin Lines or one Vector"),
        "{markup}"
    );
    let system = crate::agent::SYSTEM;
    assert!(
        system.contains("Layout grids (layoutGrid) and guides are invisible editor aids")
            && system.contains("never appear in exports, previews or code")
            && system.contains("draw it with layers inside the frame"),
        "{system}"
    );
}

#[tokio::test]
async fn every_request_of_a_run_carries_its_tag_and_the_latest_usage_is_kept() {
    let (live, reg, tools) = setup();
    let windows = |five: f64| vec![("five_hour".to_string(), five), ("seven_day".to_string(), 0.18)];
    let provider = Provider::new(FakeProvider::new(vec![
        Turn { usage_windows: windows(0.41), ..tool_turn(&[("t1", "get_outline", json!({"root": "1:1"}))]) },
        // A turn without the header doesn't erase what was reported before.
        tool_turn(&[("t2", "finish", json!({"summary": "Looked around."}))]),
        Turn { usage_windows: windows(0.42), ..end_turn("Done.") },
    ]));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let cfg = RunConfig::new("sonnet");
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Look around", &cfg, &mut |_| {})
        .await;
    assert_eq!(out.stop, Stop::Finished);
    assert_eq!(out.usage_windows, windows(0.41), "the latest report of the run's own turns");
    // The closing request (sent after the run) carries the tag too.
    out.closing.unwrap().send(&provider).await.unwrap();
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let tag = format!("vangogh-run:{}", cfg.run_id);
    assert_eq!(*fake.tags.lock().unwrap(), vec![Some(tag.clone()), Some(tag.clone()), Some(tag)]);
}

/// P2.2.4b: a run measures its conversation's context use from its last reply — that request's
/// whole prompt (input + cache writes + cache reads) plus the reply — against the window the
/// provider reports, or vanGogh's table when it reports none.
#[tokio::test]
async fn a_run_measures_context_use_from_its_last_reply() {
    use crate::WindowSource;
    use crate::messages::Usage;
    let (live, reg, tools) = setup();
    let usage = |input, cache_write, cache_read, output| Usage {
        input_tokens: input,
        cache_creation_input_tokens: cache_write,
        cache_read_input_tokens: cache_read,
        output_tokens: output,
    };
    let turns = || {
        vec![
            Turn {
                usage: usage(3, 30_000, 0, 200),
                model: Some("claude-sonnet-5".into()),
                ..tool_turn(&[("t1", "get_outline", json!({}))])
            },
            // The run's last reply (it ends at finish): the whole conversation is in its prompt.
            Turn {
                usage: usage(5, 400, 30_200, 12),
                model: Some("claude-sonnet-5".into()),
                ..tool_turn(&[("t2", "finish", json!({"summary": "Done."}))])
            },
        ]
    };
    let run = |provider: Provider| {
        let (live, reg, tools) = (live.clone(), &reg, &tools);
        async move {
            let mut draft = Draft::new(&live);
            let mut ids = IdGen::for_session(51, &live);
            Agent { provider: &provider, registry: reg, tools }
                .run(&mut draft, &mut ids, "Tidy up", &RunConfig::new("sonnet"), &mut |_| {})
                .await
                .context_use
        }
    };
    // The provider reports the window.
    let mut reported = FakeProvider::new(turns());
    reported.context_window = Some(1_000_000);
    let ctx = run(Provider::new(reported)).await.expect("measured");
    assert_eq!(ctx.tokens, 5 + 400 + 30_200 + 12, "the last reply, not the run's total");
    assert_eq!((ctx.window, ctx.window_source), (1_000_000, WindowSource::Provider));
    assert_eq!(ctx.model.as_deref(), Some("claude-sonnet-5"));
    // It doesn't: the table (claude-sonnet-5 has 1M); a model the table doesn't know gets 200k.
    let ctx = run(Provider::new(FakeProvider::new(turns()))).await.unwrap();
    assert_eq!((ctx.window, ctx.window_source), (1_000_000, WindowSource::Table));
    let mut old = turns();
    old.iter_mut().for_each(|t| t.model = Some("claude-3-7-sonnet-latest".into()));
    let ctx = run(Provider::new(FakeProvider::new(old))).await.unwrap();
    assert_eq!((ctx.tokens, ctx.window), (30_617, 200_000));
    // No usage reported at all (and no model named): nothing measured.
    let bare = vec![tool_turn(&[("t1", "finish", json!({"summary": "Done."}))])];
    assert_eq!(run(Provider::new(FakeProvider::new(bare))).await, None);
    // The demo reports usage and a window, so the UI has something to show offline.
    let ctx =
        run(Provider::new(vangogh_adapters::demo::DemoProvider { delay: std::time::Duration::ZERO })).await.unwrap();
    assert_eq!(
        (ctx.window, ctx.window_source, ctx.model.as_deref()),
        (200_000, WindowSource::Provider, Some("vangogh-demo"))
    );
    assert!(ctx.tokens > 10_000, "{ctx:?}");
}

/// Commands vanGogh runs itself (vanGogh Lens adding captured screens) are no tool of the AI's: not
/// listed, not found, not reachable through run_command.
#[test]
fn system_commands_are_not_ai_tools() {
    let (_, reg, tools) = setup();
    assert!(reg.list().iter().any(|c| c.name == "screen.addCaptured" && c.system));
    assert!(tools.target("screen_addCaptured").is_none());
    assert!(!tools.defs.iter().any(|d| d.name == "screen_addCaptured"));
    let (_, found) = tools.find_commands(&json!({ "query": "screen.addCaptured" }));
    assert!(!found.contains("screen_addCaptured"), "{found}");
}

/// Research fix #5: the model sees a small core set; every other command is one find_commands /
/// run_command away, with the same checks.
#[test]
fn the_model_sees_a_small_core_set_and_finds_the_rest() {
    let (_, reg, tools) = setup();
    let names = |defs: &[crate::messages::ToolDef]| defs.iter().map(|d| d.name.clone()).collect::<Vec<_>>();
    let core = tools.model_defs(None);
    let listed = names(&core);
    for name in [
        "get_outline",
        "get_guidance",
        "find_layers",
        "find_fonts",
        "get_snapshot",
        "run_lint",
        "finish",
        "markup_apply",
        "node_setFill",
    ] {
        assert!(listed.contains(&name.to_string()), "{name} is core: {listed:?}");
    }
    assert!(listed.contains(&"find_commands".into()) && listed.contains(&"run_command".into()));
    assert!(!listed.contains(&"node_paste".into()) && !listed.contains(&"text_setContent".into()));
    assert!(core.len() <= 18, "{listed:?}");
    // The schemas re-read on every request shrink by far (all of them: ≈200k characters).
    let size = |defs: &[crate::messages::ToolDef]| serde_json::to_string(defs).unwrap().len();
    assert!(size(&core) * 5 < size(&tools.defs), "core {} of {}", size(&core), size(&tools.defs));
    // find_commands names every other command in its description.
    let find = core.iter().find(|d| d.name == "find_commands").unwrap();
    for c in reg.list().iter().filter(|c| !c.system && !crate::tools::CORE_COMMANDS.contains(&c.name.as_str())) {
        assert!(find.description.contains(&crate::tools::tool_name(&c.name)), "{}", c.name);
    }
    // A skill with a tool list gets its tools listed directly, and no search.
    let skill = crate::skills::builtin_skills().into_iter().find(|(s, _)| s.name == "rename-layers").unwrap().0;
    let with_skill = names(&tools.model_defs(Some(&skill)));
    assert!(with_skill.contains(&"node_rename".into()) && !with_skill.contains(&"run_command".into()));

    // Searching.
    let (ok, found) = tools.find_commands(&json!({ "query": "stroke dash" }));
    let top3: Vec<&str> = found.split("\n\n").skip(1).take(3).collect();
    assert!(ok && top3.iter().any(|m| m.starts_with("node_setStrokeStyle") && m.contains("\nargs: {")), "{found}");
    assert!(!found.contains("markup_apply"), "listed tools aren't search results: {found}");
    let (_, exact) = tools.find_commands(&json!({ "query": "node.paste" }));
    assert!(exact.starts_with("node_paste — ") && exact.contains("args: {"), "an exact name: the full schema");
    let (_, none) = tools.find_commands(&json!({ "query": "zzqx" }));
    assert!(none.starts_with("No command matches"), "{none}");
    let (ok, _) = tools.find_commands(&json!({}));
    assert!(!ok);
}

#[tokio::test]
async fn run_command_runs_any_command_with_the_same_checks() {
    let (live, reg, tools) = setup();
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[
            ("t1", "find_commands", json!({ "query": "stroke" })),
            (
                "t2",
                "run_command",
                json!({ "command": "node_setStroke", "args": { "ids": ["1:1"], "color": "#1473E6", "weight": 2 } }),
            ),
            // Outside the scope: refused like a direct call.
            (
                "t3",
                "run_command",
                json!({ "command": "node.setStroke", "args": { "ids": ["1:2"], "color": "#000000" } }),
            ),
            ("t4", "run_command", json!({ "command": "node_fly", "args": {} })),
            ("t5", "run_command", json!({ "command": "get_outline", "args": {} })),
            ("t6", "run_command", json!({ "command": "node_setStroke", "args": { "nope": 1 } })),
        ]),
        tool_turn(&[("t7", "finish", json!({ "summary": "Blue outline." }))]),
        tool_turn(&[("t8", "finish", json!({ "summary": "Blue outline." }))]),
    ]));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let mut cfg = RunConfig::new("sonnet");
    cfg.write_scope = vec!["1:1".parse().unwrap()];
    let mut events = vec![];
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Outline it", &cfg, &mut |e| events.push(e))
        .await;
    let steps: Vec<(&str, bool)> = out.steps.iter().map(|s| (s.tool.as_str(), s.ok)).collect();
    assert_eq!(
        steps,
        [
            ("find_commands", true),
            ("node_setStroke", true),
            ("node_setStroke", false),
            ("run_command", false),
            ("run_command", false),
            ("node_setStroke", false),
            ("finish", false),
            ("finish", true)
        ],
        "a run_command step is recorded as the command it ran"
    );
    assert_eq!(out.steps[1].input["color"], "#1473E6", "with the command's own arguments");
    assert!(out.steps[2].result.starts_with("out_of_scope"), "{}", out.steps[2].result);
    assert!(out.steps[3].result.contains("unknown command"), "{}", out.steps[3].result);
    assert!(out.steps[4].result.contains("call it directly"), "{}", out.steps[4].result);
    assert!(
        out.steps[5].result.starts_with("invalid_args") && out.steps[5].result.contains("node_setStroke args: {"),
        "a wrong call learns the arguments: {}",
        out.steps[5].result
    );
    let login = draft.view().get("1:1".parse().unwrap()).unwrap();
    assert_eq!(login.strokes.len(), 1);
    assert!(
        events.iter().any(|e| matches!(e, RunEvent::ToolFinished { name, ok: true, .. } if name == "node_setStroke"))
    );
    // The skill rules still hold through run_command.
    let skill = crate::skills::builtin_skills().into_iter().find(|(s, _)| s.name == "rename-layers").unwrap().0;
    cfg.skill = Some(skill);
    let mut spent = crate::Spent::default();
    let done = crate::call_tool(
        &reg,
        &tools,
        &cfg,
        &mut draft,
        &mut ids,
        &mut spent,
        "run_command",
        &json!({ "command": "node_delete", "args": { "ids": ["1:1"] } }),
    );
    assert!(!done.ok && done.result.contains("doesn't allow node_delete"), "{}", done.result);
}

/// Research fix #2: a write's result carries its own check, so the model can finish in the same
/// response; a finish after a change that failed (or added lint errors) is refused.
#[tokio::test]
async fn writes_check_themselves_and_finish_comes_with_the_last_change() {
    let (live, reg, tools) = setup();
    let provider = Provider::new(FakeProvider::new(vec![tool_turn(&[
        (
            "t1",
            "markup_apply",
            json!({ "markup": "<Text name=\"Title\" x=24 y=64 size=28 fill=\"#111111\">Welcome back</Text>", "parent": "1:1" }),
        ),
        ("t2", "finish", json!({ "summary": "Added a title." })),
    ])]));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let mut cfg = RunConfig::new("sonnet");
    cfg.write_scope = vec!["1:1".parse().unwrap()];
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Add a title", &cfg, &mut |_| {})
        .await;
    assert_eq!((out.stop.clone(), out.turns), (Stop::Finished, 1), "one model turn: the change and finish");
    let result = &out.steps[0].result;
    assert!(result.contains("\nNow:\n<Text id=\"50:1\" name=\"Title\""), "the created layer as it is now: {result}");
    assert!(result.contains("\nLint: "), "{result}");

    // A finish after a failed change in the same response is refused; the run goes on.
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[
            ("t1", "node_setFill", json!({ "ids": ["1:1"], "color": "nope" })),
            ("t2", "finish", json!({ "summary": "Recoloured." })),
        ]),
        tool_turn(&[
            ("t3", "node_setFill", json!({ "ids": ["1:1"], "color": "#F7F7F8" })),
            ("t4", "finish", json!({ "summary": "Recoloured." })),
        ]),
    ]));
    let mut draft = Draft::new(&live);
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Recolour", &cfg, &mut |_| {})
        .await;
    assert_eq!(out.steps.iter().map(|s| s.ok).collect::<Vec<_>>(), [false, false, true, true]);
    assert!(out.steps[1].result.starts_with("not finished: node_setFill failed"), "{}", out.steps[1].result);
    assert_eq!((out.stop, out.turns), (Stop::Finished, 2));

    // A change that adds a lint error (unreadable text) holds the finish too.
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[
            (
                "t1",
                "markup_apply",
                json!({ "markup": "<Text name=\"Hint\" x=24 y=24 size=14 fill=\"#F4F4F4\">Faint</Text>", "parent": "1:1" }),
            ),
            ("t2", "finish", json!({ "summary": "Added a hint." })),
        ]),
        tool_turn(&[(
            "t3",
            "finish",
            json!({ "summary": "Added a hint.", "remaining": ["The hint is faint on purpose: a placeholder."] }),
        )]),
    ]));
    let mut draft = Draft::new(&live);
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Add a hint", &cfg, &mut |_| {})
        .await;
    assert!(out.steps[0].result.contains("contrast/text"), "the new problem is named: {}", out.steps[0].result);
    assert!(out.steps[1].result.contains("added 1 lint error"), "{}", out.steps[1].result);
    assert_eq!((out.stop, out.turns), (Stop::Finished, 2), "a later finish handing it over is accepted");
}

/// S4.6c: a research run is read-only by construction — no commands listed, a command call
/// refused — turns the provider's web tools on only past planning, records the web searches the
/// provider ran as steps, and saves notes that cite what it opened.
#[tokio::test]
async fn a_research_run_reads_searches_and_saves_notes_but_changes_nothing() {
    use crate::research::{Phase, Research, ResearchBudget};
    let (live, reg, tools) = setup();
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("README.md"), "A minimalist, content-first personal site.").unwrap();
    let url = "https://practicaltypography.com/line-length.html";
    let web_turn = Turn {
        content: vec![
            json!({"type":"server_tool_use","id":"s1","name":"web_search","input":{"query":"line length readability"}}),
            json!({"type":"web_search_tool_result","tool_use_id":"s1","content":[{"type":"web_search_result","url":url,"title":"Line length"}]}),
            json!({"type":"server_tool_use","id":"s2","name":"web_fetch","input":{"url":url}}),
            json!({"type":"web_fetch_tool_result","tool_use_id":"s2","content":{"type":"web_fetch_result","url":url}}),
            json!({"type":"tool_use","id":"t1","name":"read_project_file","input":{"path":"README.md"}}),
            json!({"type":"tool_use","id":"t2","name":"node_setFill","input":{"ids":["1:1"],"color":"#FF0000"}}),
            json!({"type":"tool_use","id":"t3","name":"run_command","input":{"command":"node_delete","args":{"ids":["1:1"]}}}),
        ],
        kind: crate::messages::TurnKind::Tools,
        ..Default::default()
    };
    let note = json!({"title":"Reading measure","question":"What measure?","answer":"About 70 characters.","confidence":"moderate",
        "findings":[{"finding":"45–90 cpl","grade":"D","source":"Butterick","url":url,"soWhat":"82 is inside"}]});
    let provider = Provider::new(FakeProvider::new(vec![
        web_turn,
        tool_turn(&[("t4", "save_note", note), ("t5", "finish", json!({"summary": "1 note."}))]),
    ]));
    let mut cfg = RunConfig::new("sonnet");
    cfg.research = Some(Research {
        phase: Phase::Research,
        project_dir: Some(dir.path().to_path_buf()),
        notes_dir: dir.path().join(".vangogh/research"),
        session_id: "S1".into(),
        today: "2026-10-15".into(),
        web: true,
        budget: ResearchBudget::for_questions(1),
    });
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Approved plan: R1. What measure?", &cfg, &mut |_| {})
        .await;
    assert_eq!(out.stop, Stop::Finished);
    assert!(draft.is_empty(), "nothing staged");
    let step = |t: &str| out.steps.iter().find(|s| s.tool == t).unwrap_or_else(|| panic!("no {t} step"));
    assert_eq!(step("web_search").summary, "Web search · 1 source");
    assert_eq!(step("web_search").result, url);
    let web = crate::messages::NativeAction::new(crate::messages::NativeEffect::Web, "Web");
    assert_eq!(step("web_search").effect.native(), Some(web), "the adapter's action, not the name");
    assert_eq!(step("read_project_file").effect.native(), None);
    assert!(!format!("{:?}{:?}", out.steps, out.messages).contains("line length readability"));
    assert_eq!(step("web_fetch").summary, format!("read {url}"));
    assert!(step("read_project_file").ok && step("read_project_file").result.contains("content-first"));
    assert!(!step("node_setFill").ok && step("node_setFill").result.contains("read-only"));
    assert!(!step("node_delete").ok, "run_command can't reach a command either");
    let saved = step("save_note");
    assert!(saved.ok && saved.result.starts_with("Saved R-001") && !saved.result.contains("[S]"), "{}", saved.result);
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    assert_eq!(*fake.webs.lock().unwrap(), vec![true, true]);
    assert!(
        fake.requests.lock().unwrap()[1].to_string().contains("line length readability"),
        "the active adapter conversation retains its signed history"
    );
    let req = fake.requests.lock().unwrap()[0].clone();
    let names: Vec<&str> = req["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(names.contains(&"save_note") && names.contains(&"fetch_page") && names.contains(&"get_snapshot"));
    assert!(
        !names
            .iter()
            .any(|n| n.starts_with("node_") || *n == "run_command" || *n == "markup_apply" || *n == "propose_plan"),
        "{names:?}"
    );
    assert!(req["system"].as_str().unwrap().starts_with("You are vanGogh's research assistant"));
    assert!(out.context.contains("This run is read-only") && !out.context.contains("You may change"));
    // A design run of the project then sees the note in its index, and may read it.
    let provider = Provider::new(FakeProvider::new(vec![tool_turn(&[
        ("r1", "read_research_note", json!({"id": "R-001"})),
        ("r2", "finish", json!({"summary": "Read R-001."})),
    ])]));
    let mut cfg = RunConfig::new("sonnet");
    let notes_dir = dir.path().join(".vangogh/research");
    cfg.library = Some(crate::research::Library {
        notes: crate::research::try_list_notes(&notes_dir).unwrap(),
        dir: notes_dir,
        ..Default::default()
    });
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut Draft::new(&live), &mut IdGen::for_session(51, &live), "Calmer posts", &cfg, &mut |_| {})
        .await;
    assert!(
        out.context.starts_with("<research-notes>")
            && out.context.contains("R-001 Reading measure — About 70 characters.")
    );
    assert!(out.steps[0].ok && out.steps[0].result.contains("title: Reading measure"));
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    assert_eq!(*fake.webs.lock().unwrap(), vec![false], "ordinary runs without web permission stay offline");
}

/// 5.11: the design system reaches the model through the system prompt (cached with it) and
/// the small core tool set stays as it was: a file without a system pays nothing, the reference
/// system's digest is the only addition.
#[test]
fn the_design_system_adds_its_digest_and_no_tools() {
    let (_, _, tools) = setup();
    let size = |defs: &[crate::messages::ToolDef]| serde_json::to_string(defs).unwrap().len();
    let mut cfg = RunConfig::new("m");
    let plain = crate::agent::system_prompt(&cfg);
    let core = size(&tools.model_defs(None));
    let doc = crate::reference_ds::reference_ds().unwrap();
    cfg.design_system = crate::ds::digest(&doc, None);
    let with = crate::agent::system_prompt(&cfg);
    let digest = cfg.design_system.as_deref().unwrap();
    assert_eq!(with, format!("{plain}{digest}"));
    assert_eq!(size(&tools.model_defs(None)), core, "no new tools");
    eprintln!(
        "prefix: tools {core} B ≈ {} tokens; system {} B ≈ {} tokens; reference digest {} B ≈ {} tokens",
        crate::ds::approx_tokens(&"x".repeat(core)),
        plain.len(),
        crate::ds::approx_tokens(&plain),
        digest.len(),
        crate::ds::approx_tokens(digest)
    );
}

#[tokio::test]
async fn the_effort_setting_goes_with_each_model_request_and_is_left_out_by_default() {
    let (live, reg, tools) = setup();
    for effort in [Some("max"), None] {
        let provider = Provider::new(FakeProvider::new(vec![
            tool_turn(&[("t1", "get_outline", json!({"root": "1:1"}))]),
            tool_turn(&[("t2", "finish", json!({"summary": "Looked."}))]),
            end_turn("Done."),
        ]));
        let mut draft = Draft::new(&live);
        let mut ids = IdGen::for_session(50, &live);
        let mut cfg = RunConfig::new("opus");
        cfg.effort = effort.map(String::from);
        Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut draft, &mut ids, "Look at the login screen", &cfg, &mut |_| {})
            .await;
        let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
        let reqs = fake.requests.lock().unwrap();
        assert_eq!(reqs.len(), 2);
        for r in reqs.iter() {
            match effort {
                Some(e) => assert_eq!(r["output_config"], json!({ "effort": e })),
                None => assert!(r.get("output_config").is_none(), "{r}"),
            }
        }
    }
}

/// Runs used to end at 60 turns and 200 tool calls.
#[tokio::test]
async fn a_run_works_until_it_is_done() {
    let (live, reg, tools) = setup();
    let mut turns: Vec<Turn> =
        (0..250).map(|i| tool_turn(&[(&format!("t{i}"), "get_outline", json!({"root": "1:1", "depth": 0}))])).collect();
    turns.push(tool_turn(&[("done", "finish", json!({"summary": "Looked closely."}))]));
    let provider = Provider::new(FakeProvider::new(turns));
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(
            &mut Draft::new(&live),
            &mut IdGen::for_session(50, &live),
            "Study the login screen",
            &RunConfig::new("opus"),
            &mut |_| {},
        )
        .await;
    assert_eq!((out.stop, out.steps.len()), (Stop::Finished, 251));
}

#[tokio::test]
async fn native_search_limits_apply_even_on_an_end_turn() {
    use crate::research::{Phase, Research, ResearchBudget};
    let (live, reg, tools) = setup();
    let dir = tempfile::tempdir().unwrap();
    let provider = Provider::new(FakeProvider::new(vec![Turn {
        content: vec![
            json!({"type":"server_tool_use","id":"s","name":"web_search","input":{"query":"private"}}),
            json!({"type":"web_search_tool_result","tool_use_id":"s","content":[]}),
        ],
        kind: crate::messages::TurnKind::Answer,
        usage: crate::messages::Usage { input_tokens: 17, ..Default::default() },
        ..Default::default()
    }]));
    let mut cfg = RunConfig::new("sonnet");
    cfg.research = Some(Research {
        phase: Phase::Research,
        project_dir: None,
        notes_dir: dir.path().into(),
        session_id: "S1".into(),
        today: "2026-10-15".into(),
        web: true,
        budget: ResearchBudget { searches: 0, ..ResearchBudget::for_questions(1) },
    });
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut Draft::new(&live), &mut IdGen::for_session(50, &live), "Check sources", &cfg, &mut |_| {})
        .await;
    assert!(matches!(out.stop, Stop::Budget(ref why) if why.contains("web searches")));
    assert_eq!(out.usage.input_tokens, 17);
    assert_eq!(out.steps.len(), 1);
    assert!(!format!("{:?}{:?}", out.steps, out.messages).contains("private"));
}

#[tokio::test]
async fn design_runs_use_web_only_when_allowed_and_record_sources() {
    for allowed in [false, true] {
        let (live, reg, tools) = setup();
        let mut first = tool_turn(&[("outline", "get_outline", json!({}))]);
        if allowed {
            first.content.insert(0, json!({"type":"server_tool_use","id":"search","name":"web_search","input":{"query":"accessible form design"}}));
            first.content.insert(1, json!({"type":"web_search_tool_result","tool_use_id":"search","content":[{"type":"web_search_result","url":"https://example.org/design?secret=private"}]}));
        }
        let provider = Provider::new(FakeProvider::new(vec![
            first,
            tool_turn(&[("done", "finish", json!({"summary":"Checked the design."}))]),
        ]));
        let mut cfg = RunConfig::new("sonnet");
        cfg.web = allowed;
        let mut events = vec![];
        let out = Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut Draft::new(&live), &mut IdGen::for_session(50, &live), "Check the design", &cfg, &mut |e| {
                events.push(e)
            })
            .await;
        assert_eq!(out.stop, Stop::Finished);
        let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
        assert_eq!(*fake.webs.lock().unwrap(), vec![allowed, allowed]);
        assert_eq!(out.closing.as_ref().unwrap().web, allowed);
        assert_eq!(
            out.steps.iter().any(|s| s.tool == "web_search" && s.ok && s.result == "https://example.org/design"),
            allowed
        );
        let receipt = format!("{:?}{:?}{events:?}", out.steps, out.messages);
        assert!(!receipt.contains("accessible form design") && !receipt.contains("secret=private"));
        assert_eq!(
            events
                .iter()
                .any(|e| matches!(e, RunEvent::ToolFinished { name, native: Some(_), .. } if name == "web_search")),
            allowed
        );
        assert_eq!(
            fake.requests.lock().unwrap()[0]["system"].as_str().unwrap().contains("Use available native web tools"),
            allowed
        );
    }
}

/// A response cut at the output limit continues. Resume support alone says
/// nothing about whether a tool result is expected, and no cut call may execute.
#[tokio::test]
async fn output_ceiling_continues_without_executing_truncated_edits() {
    for stateless in [false, true] {
        let (live, reg, tools) = setup();
        let mut truncated = tool_turn(&[
            ("partial", "node_delete", json!({"ids": ["1:1"]})),
            ("also-cut", "finish", json!({"summary": "Must not finish."})),
        ]);
        truncated.kind = crate::messages::TurnKind::Truncated;
        let mut turns = vec![
            Turn {
                content: vec![json!({"type": "thinking", "thinking": "", "signature": "test"})],
                kind: crate::messages::TurnKind::Truncated,
                ..Default::default()
            };
            25
        ];
        turns.push(truncated);
        turns.push(tool_turn(&[("done", "finish", json!({"summary": "Finished after continuing."}))]));
        let mut fake = FakeProvider::new(turns);
        fake.stateless = stateless;
        let provider = Provider::new(fake);
        let cfg = RunConfig::new("opus");
        let mut draft = Draft::new(&live);
        let mut ids = IdGen::for_session(50, &live);
        let out = Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut draft, &mut ids, "Edit the collage", &cfg, &mut |_| {})
            .await;
        assert_eq!(out.stop, Stop::Finished);
        assert_eq!(out.turns, 27, "continues beyond the former 24-turn limit");
        assert_eq!(out.steps.len(), 1, "the truncated deletion never executes");
        assert!(draft.is_empty());
        let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
        let requests = fake.requests.lock().unwrap();
        assert_eq!(requests[0]["max_tokens"], crate::agent::DEFAULT_OUTPUT_TOKENS);
        let last = requests.last().unwrap()["messages"].as_array().unwrap().last().unwrap().clone();
        let results: Vec<&Value> =
            last["content"].as_array().unwrap().iter().filter(|b| b["type"] == "tool_result").collect();
        let text = last["content"].as_array().unwrap().last().unwrap()["text"].as_str().unwrap().to_string();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["tool_use_id"], "partial");
        assert_eq!(results[1]["tool_use_id"], "also-cut");
        assert!(results.iter().all(|r| r["is_error"] == true));
        let saved = &out.messages[out.messages.len() - 3];
        assert_eq!(saved.content[0], *results[0]);
        assert_eq!(saved.content[1], *results[1]);
        assert!(text.starts_with("Continue the unfinished task"));
    }
}

#[tokio::test]
async fn truncated_calls_with_missing_or_duplicate_ids_never_emit_ambiguous_results() {
    for id in [Value::Null, json!(""), json!("a")] {
        let (live, reg, tools) = setup();
        let mut cut = tool_turn(&[("a", "node_delete", json!({"ids": ["1:1"]})), ("b", "finish", json!({}))]);
        cut.kind = crate::messages::TurnKind::Truncated;
        cut.content[1]["id"] = id;
        let provider = Provider::new(FakeProvider::new(vec![cut]));
        let mut draft = Draft::new(&live);
        let mut ids = IdGen::for_session(50, &live);
        let out = Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut draft, &mut ids, "Inspect", &RunConfig::new("test"), &mut |_| {})
            .await;
        assert!(matches!(out.stop, Stop::Failed(_)));
        assert!(draft.is_empty() && out.steps.is_empty());
        assert_eq!(fake_requests(&provider), 1);
        assert!(
            !out.messages
                .iter()
                .flat_map(|m| &m.content)
                .any(|b| matches!(b["type"].as_str(), Some("tool_use" | "tool_result")))
        );
    }
}

/// Plan § 2: a provider that fails mid-run ends it with `Stop::Failed`, and what the run staged
/// stays in the draft (it used to be dropped with the error), with the provider told to stop.
#[tokio::test]
async fn a_provider_failure_mid_run_keeps_the_staged_work() {
    let (live, reg, tools) = setup();
    // One change, then the script runs out: the provider's next request fails.
    let provider = Provider::new(FakeProvider::new(vec![tool_turn(&[(
        "t1",
        "node_setFill",
        json!({ "ids": ["1:1"], "color": "#F7F7F8" }),
    )])]));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let cfg = RunConfig::new("sonnet");
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Recolour", &cfg, &mut |_| {})
        .await;
    assert!(matches!(&out.stop, Stop::Failed(why) if why.contains("script exhausted")), "{:?}", out.stop);
    assert_eq!(out.stop.early(), Some("bad response from the AI provider: fake provider: script exhausted"));
    assert!(!draft.is_empty(), "the change it made is kept for review");
    assert_eq!((out.turns, out.steps.len(), out.requests.len()), (1, 1, 1));
    // The conversation stays complete: the change's result is in it.
    assert_eq!(out.messages.last().unwrap().content[0]["tool_use_id"], "t1");
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    assert_eq!(*fake.cancels.lock().unwrap(), vec![crate::run_tag(&cfg.run_id)], "the provider is told to stop");
}

/// Plan § 2: Codex hands back one tool call at a time inside one turn; those round trips are
/// requests, not model turns.
#[tokio::test]
async fn continued_responses_are_requests_not_turns() {
    let (live, reg, tools) = setup();
    let read = |id: &str| tool_turn(&[(id, "get_outline", json!({ "depth": 0 }))]);
    let continued = |mut t: Turn| {
        t.continued = true;
        t
    };
    let mut turns = vec![read("t0")];
    turns.extend((1..6).map(|i| continued(read(&format!("t{i}")))));
    turns.push(continued(tool_turn(&[("t9", "finish", json!({ "summary": "Looked." }))])));
    let provider = Provider::new(FakeProvider::new(turns));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let cfg = RunConfig::new("sonnet");
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Look", &cfg, &mut |_| {})
        .await;
    assert_eq!(out.stop, Stop::Finished, "{:?}", out.stop);
    assert_eq!((out.turns, out.requests.len(), out.steps.len()), (1, 7, 7));
}

/// Plan § 3: at finish the whole draft is checked against the run's base. A finish is refused
/// while the draft adds a lint error (even one made in an earlier response), listing it, until
/// the agent fixes it or hands it to a person in remaining.
#[tokio::test]
async fn finish_is_checked_against_the_whole_draft_until_fixed_or_handed_over() {
    let (live, reg, tools) = setup();
    let faint =
        json!({ "markup": "<Text name=\"Hint\" x=24 y=24 size=14 fill=\"#F4F4F4\">Faint</Text>", "parent": "1:1" });
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[("t1", "markup_apply", faint.clone())]),
        tool_turn(&[("t2", "finish", json!({ "summary": "Added a hint." }))]),
        tool_turn(&[("t3", "finish", json!({ "summary": "Added a hint (deliberately faint)." }))]),
        tool_turn(&[(
            "t4",
            "finish",
            json!({ "summary": "Added a hint.", "remaining": ["The hint is faint on purpose: a placeholder."] }),
        )]),
    ]));
    let mut draft = Draft::new(&live);
    let mut ids = IdGen::for_session(50, &live);
    let mut cfg = RunConfig::new("sonnet");
    cfg.write_scope = vec!["1:1".parse().unwrap()];
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Add a hint", &cfg, &mut |_| {})
        .await;
    assert_eq!(out.steps.iter().map(|s| s.ok).collect::<Vec<_>>(), [true, false, false, true]);
    let refused = &out.steps[1].result;
    assert!(
        refused.starts_with("not finished yet") && refused.contains("list its layers in kept with why"),
        "{refused}"
    );
    assert_eq!(out.steps[2].result, *refused, "a resubmission is refused the same way");
    assert!(refused.contains("[contrast/text]") && refused.contains("50:1"), "names the layer and rule: {refused}");
    let evidence = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
    assert!(
        !crate::completion::decide(&out.stop, &out.steps, Some(&draft), Some(&evidence), Some(live.version()))
            .may_apply()
    );
    assert_eq!((out.stop, out.turns), (Stop::Finished, 4));

    // A clean draft finishes at once; so does a run that changed nothing.
    let provider = Provider::new(FakeProvider::new(vec![tool_turn(&[
        ("t1", "node_setFill", json!({ "ids": ["1:1"], "color": "#F7F7F8" })),
        ("t2", "finish", json!({ "summary": "Recoloured." })),
    ])]));
    let mut draft = Draft::new(&live);
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut ids, "Recolour", &RunConfig::new("sonnet"), &mut |_| {})
        .await;
    assert_eq!((out.stop, out.turns), (Stop::Finished, 1));

    // The gate on its own: research runs and empty drafts pass; a draft with a problem is
    // refused as often as it is submitted, until a resubmission hands it over in remaining.
    let mut gate = crate::FinishGate::default();
    assert_eq!(gate.check(&live, &Draft::new(&live), &cfg, &[], &json!({})), None);
    let mut draft = Draft::new(&live);
    let mut spent = crate::Spent::default();
    let done = crate::call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "markup_apply", &faint);
    assert!(done.ok, "{}", done.result);
    assert!(
        gate.check(&live, &draft, &cfg, &[], &json!({"remaining":["x"]})).is_some(),
        "seen once even when handed over"
    );
    assert!(gate.check(&live, &draft, &cfg, &[], &json!({})).is_some(), "again");
    assert_eq!(gate.check(&live, &draft, &cfg, &[], &json!({"remaining":["x"]})), None, "handed over to a person");
}

/// Plan § 4: reads are capped, with a note saying how to read less.
#[test]
fn big_reads_are_capped_with_a_way_to_narrow() {
    let (mut live, reg, tools) = setup();
    let mut ids = IdGen::for_session(9, &live);
    let rows: String =
        (0..400).map(|i| format!("<Text name=\"Row {i}\" y={} size=12>Row number {i}</Text>", i * 20)).collect();
    reg.exec(&mut live, &mut ids, Actor::System, "markup.apply", json!({ "markup": rows, "parent": "1:1" })).unwrap();
    let mut draft = Draft::new(&live);
    let mut spent = crate::Spent::default();
    let cfg = RunConfig::new("sonnet");
    let done = crate::call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "get_outline", &json!({}));
    assert!(done.ok);
    assert!(done.result.len() <= crate::agent::MAX_OUTLINE_CHARS + 300, "{}", done.result.len());
    assert!(
        done.result.contains("more lines not shown: the outline is longer"),
        "{}",
        &done.result[done.result.len() - 300..]
    );
    // A narrow read is whole.
    let done = crate::call_tool(
        &reg,
        &tools,
        &cfg,
        &mut draft,
        &mut ids,
        &mut spent,
        "get_outline",
        &json!({ "root": "1:1", "depth": 0 }),
    );
    assert!(!done.result.contains("not shown"), "{}", done.result);
}

#[test]
fn wide_initial_context_keeps_a_late_selection_and_pages_every_sibling() {
    let (mut live, reg, tools) = setup();
    let mut ids = IdGen::for_session(9, &live);
    let rows: String = (0..400).map(|i| format!(r#"<Text name="Row {i}" y={}>Total €{i}</Text>"#, i * 20)).collect();
    reg.exec(&mut live, &mut ids, Actor::System, "markup.apply", json!({"parent":"1:1","markup":rows})).unwrap();
    let root = "1:1".parse().unwrap();
    let last = *live.children(root).last().unwrap();
    let context = |scope: &[NodeId]| crate::context::build_first_message(&live, scope, &[], None, "Check the total");
    for text in [context(&[]), context(&[root]), context(&[last])] {
        assert!(text.len() < 20_000, "{} bytes", text.len());
        assert!(text.contains("get_outline") && text.ends_with("Task: Check the total"));
    }
    assert!(context(&[last]).contains("Total €399"));
    let mut cfg = RunConfig::new("test");
    cfg.read_roots = Some(vec![root]);
    let mut draft = Draft::new(&live);
    let mut spent = crate::Spent::default();
    let mut read = |args| crate::call_tool(&reg, &tools, &cfg, &mut draft, &mut ids, &mut spent, "get_outline", &args);
    let mut offset = 0;
    while offset < 400 {
        let done = read(json!({"root":root,"offset":offset}));
        assert!(done.ok && done.result.len() <= crate::agent::MAX_OUTLINE_CHARS);
        assert!(done.result.ends_with("</Screen>\n"));
        let start = offset;
        for row in done.result.lines().filter(|line| line.contains("<Text ")) {
            assert!(row.contains(&format!("Total €{offset}</Text>")), "{row}");
            offset += 1;
        }
        assert!(offset > start);
        if offset < 400 {
            assert!(done.result.contains(&format!(r#""offset":{offset}"#)));
        }
    }
    assert!(!read(json!({"root":"1:2","offset":1})).ok);
    assert!(!read(json!({"root":root,"offset":-1})).ok);
    assert!(!read(json!({"root":root,"offset":401})).ok);
}

#[test]
fn a_long_root_header_never_hides_its_direct_children() {
    use vangogh_schema::{MAX_GRADIENT_STOPS, MAX_PAINTS};

    let (mut doc, reg, _) = setup();
    let mut ids = IdGen::for_session(9, &doc);
    let stops = ["#12345699"; MAX_GRADIENT_STOPS].join(", ");
    let paints = vec![format!("linear-gradient(90deg, {stops})"); MAX_PAINTS].join(" ");
    let markup = format!(
        r#"<Frame w=360 h=300 fill="{paints}" stroke="{paints}" strokeWeight=1><Text>Test A</Text><Text>Test B</Text></Frame>"#
    );
    reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"parent":"1:1","markup":markup})).unwrap();
    let frame = doc.children("1:1".parse().unwrap())[0];
    let children = doc.children(frame);
    assert_eq!(children.len(), 2);
    assert!(crate::outline::attrs(&doc, doc.get(frame).unwrap()).len() > crate::agent::MAX_OUTLINE_CHARS);
    for offset in 0..2 {
        let page = crate::outline::read(&doc, frame, &json!({"offset":offset})).unwrap();
        assert!(page.len() <= crate::agent::MAX_OUTLINE_CHARS);
        assert!(page.contains(&format!(r#"<Frame id="{frame}""#)) && page.contains("get_node"));
        assert!(page.ends_with("</Frame>\n"));
        for (i, id) in children.iter().enumerate() {
            assert_eq!(page.contains(&format!(r#"id="{id}""#)), i >= offset);
        }
    }
}

#[tokio::test]
async fn only_available_image_revisions_can_be_staged_and_the_standalone_snapshot_uses_its_own_pixels() {
    use vangogh_render::skia_safe::{Color, EncodedImageFormat};
    let (live, reg, tools) = setup();
    let mut surface = vangogh_render::raster_surface((2, 1)).unwrap();
    surface.canvas().clear(Color::RED);
    let bytes = surface.image_snapshot().encode(None, EncodedImageFormat::PNG, 100).unwrap().as_bytes().to_vec();
    let hash = vangogh_io::sha256_hex(&bytes);
    let provider = Provider::new(FakeProvider::new(vec![
        tool_turn(&[
            ("missing", "image_place", json!({"hash":"a".repeat(64), "width":2, "height":1,"parent":"1:1"})),
            ("good", "image_place", json!({"hash":hash, "width":2, "height":1,"parent":"1:1"})),
            ("look", "get_snapshot", json!({"node":"1:1"})),
        ]),
        end_turn("Checked."),
    ]));
    let mut cfg = RunConfig::new("test");
    let temp = tempfile::tempdir().unwrap();
    cfg.blobs = Some(temp.path().to_owned());
    cfg.blob_reader = Some(|_, _| Err(std::io::ErrorKind::NotFound.into()));
    cfg.carried = Some(std::sync::Arc::new(vangogh_io::CarriedImages::from([(hash.clone(), bytes)])));
    let mut draft = Draft::new(&live);
    let out = Agent { provider: &provider, registry: &reg, tools: &tools }
        .run(&mut draft, &mut IdGen::for_session(50, &live), "Add image", &cfg, &mut |_| {})
        .await;
    assert_eq!(out.steps.iter().map(|s| s.ok).collect::<Vec<_>>(), [false, true, true], "{:?}", out.steps);
    assert!(out.steps[0].result.contains("missing_revision"));
    assert_eq!(draft.view().users_of(&vangogh_doc::Ref::Image(hash)).count(), 1);
    assert_eq!(out.snapshots, 1);
}

#[tokio::test]
async fn finish_seals_the_batch_and_only_live_artifacts_count() {
    let (live, registry, tools) = setup();
    // An unlinked declaration refuses finish (outcomes::finish_waits_only_for_what_the_agent_can_settle).
    for (targets, eligible) in [(json!(["1:1"]), true)] {
        let provider = Provider::new(FakeProvider::new(vec![tool_turn(&[
            ("a", "track_work", json!({"id":"home","expected":"Recolour Home","check":{"count":1}})),
            ("b", "node_setFill", json!({"ids":["1:1"],"color":"#F7F7F8"})),
            ("c", "track_work", json!({"id":"home","expected":"Recolour Home","targets":targets,"check":{"count":1}})),
            ("d", "finish", json!({"summary":"Recoloured."})),
            ("e", "node_delete", json!({"ids":["1:1"]})),
        ])]));
        let mut draft = Draft::new(&live);
        let mut ids = IdGen::for_session(50, &live);
        let cfg = RunConfig::new("test");
        let out = Agent { provider: &provider, registry: &registry, tools: &tools }
            .run(&mut draft, &mut ids, "Recolour Home", &cfg, &mut |_| {})
            .await;
        assert_eq!(out.stop, Stop::Finished);
        assert_eq!(out.steps.len(), 4);
        assert!(draft.view().get("1:1".parse().unwrap()).is_some());
        let paired = &out.messages.last().unwrap().content;
        assert_eq!(paired.len(), 5);
        assert_eq!(paired[4]["tool_use_id"], "e");
        assert_eq!(paired[4]["is_error"], true);
        let evidence = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        let receipt =
            crate::completion::decide(&out.stop, &out.steps, Some(&draft), Some(&evidence), Some(live.version()));
        assert_eq!(receipt.commitments.len(), 1);
        assert_eq!(receipt.may_apply(), eligible);
        if eligible {
            // Clean evidence from a different revision or a different patch cannot release these edits.
            let other = crate::verify::verify(&live, &live, &[], &cfg.lint, &cfg.rules);
            for (v, base) in [(&other, live.version()), (&evidence, live.version() + 1)] {
                let stale = crate::completion::decide(&out.stop, &out.steps, Some(&draft), Some(v), Some(base));
                assert!(!stale.may_apply());
            }
        }
    }
}

#[tokio::test]
async fn failed_finalization_cannot_authorize_auto_apply() {
    use crate::messages::{Message, Request};
    use crate::provider::{Adapter, Capabilities, Close, Events, ProviderError, SendCtx};
    struct LostConnection;
    #[async_trait::async_trait]
    impl Adapter for LostConnection {
        fn id(&self) -> &'static str {
            "disconnect"
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities { close: Close::Finalize, ..Default::default() }
        }
        async fn send(&self, _: &Request, _: SendCtx<'_>, _: &mut Events<'_>) -> Result<Turn, ProviderError> {
            unreachable!()
        }
        async fn finalize(&self, _: &str, _: &mut Events<'_>) -> Result<Turn, ProviderError> {
            Err(ProviderError::Protocol("lost response".into()))
        }
    }
    let provider = Provider::new(LostConnection);
    let cfg = RunConfig::new("test");
    let mut driver = crate::driver::Driver::new(
        &provider,
        &cfg,
        "test".into(),
        false,
        String::new(),
        vec![],
        Message::user_text("Help"),
        String::new(),
    );
    driver.finish();
    let out = driver.end(&mut |_| {}).await;
    assert!(matches!(out.stop, Stop::Failed(_)));
    assert!(out.session_id.is_none());
}

#[tokio::test]
async fn a_repaired_batch_needs_a_live_verified_edit_before_both_attempts_can_clear() {
    use crate::completion::{WorkState, decide};
    let (live, registry, tools) = setup();
    let broken = r##"<Vector d="M0 0 l20z" stroke="#3D3D3D" strokeWeight=1/>"##;
    for parent in ["1:1", "1:2"] {
        let provider = Provider::new(FakeProvider::new(vec![
            tool_turn(&[
                ("a", "markup_apply", json!({"markup":broken,"parent":"1:1"})),
                ("b", "finish", json!({"summary":"Drew the path."})),
            ]),
            tool_turn(&[
                ("c", "markup_apply", json!({"markup":broken.replace("l20z","l20 40z"),"parent":parent})),
                ("d", "finish", json!({"summary":"Drew the path."})),
            ]),
            tool_turn(&[("e", "finish", json!({"summary":"Drew the path."}))]),
        ]));
        let mut draft = Draft::new(&live);
        let cfg = RunConfig::new("test");
        let out = Agent { provider: &provider, registry: &registry, tools: &tools }
            .run(&mut draft, &mut IdGen::for_session(50, &live), "Draw a path in Login", &cfg, &mut |_| {})
            .await;
        assert_eq!(out.stop, Stop::Finished);
        let elsewhere: &[bool] = &[false, false, true, false, true];
        let steps = out.steps.iter().map(|s| s.ok).collect::<Vec<_>>();
        assert_eq!(steps, if parent == "1:1" { &[false, false, true, true] } else { elsewhere });
        let evidence = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        let receipt = |version| decide(&out.stop, &out.steps, Some(&draft), Some(&evidence), Some(version));
        let mut work = receipt(live.version());
        if parent == "1:1" {
            assert!(work.may_apply(), "{work:?}");
            assert!(work.refused.is_empty());
            work.invalidate();
            assert_eq!(work.state, WorkState::Unverified);
        } else {
            assert!(!work.may_apply());
            assert_eq!(work.refused.iter().map(|r| r.step).collect::<Vec<_>>(), [0]);
        }
        assert!(!receipt(live.version() + 1).may_apply());
    }
}

/// A failed read changes nothing, so it leaves the result to be verified on its own. A refused
/// change leaves an intended one undone: a later step makes it, or its author is asked once and
/// the person sees it.
#[tokio::test]
async fn a_failed_read_needs_nobody_and_a_refused_change_is_made_or_shown() {
    let (live, reg, tools) = setup();
    for (first, made) in [
        (("a", "get_node", json!({"id":"9:99"})), true),
        (("a", "find_layers", json!({"name":"x","colour":"#F7F7F8"})), true),
        (("a", "node_setFill", json!({"ids":["1:1"],"colour":"#F7F7F8"})), true),
        (("a", "node_setFill", json!({"ids":["9:99"],"color":"#F7F7F8"})), false),
        (("a", "node_setFill", json!({"ids":["1:2"],"color":"blurple"})), false),
    ] {
        let finish = ("c", "finish", json!({"summary":"Recoloured."}));
        let provider = Provider::new(FakeProvider::new(vec![
            tool_turn(std::slice::from_ref(&first)),
            tool_turn(&[("b", "node_setFill", json!({"ids":["1:1"],"color":"#F7F7F8"})), finish.clone()]),
            tool_turn(&[finish]),
        ]));
        let mut draft = Draft::new(&live);
        let cfg = RunConfig::new("test");
        let out = Agent { provider: &provider, registry: &reg, tools: &tools }
            .run(&mut draft, &mut IdGen::for_session(50, &live), "Recolour", &cfg, &mut |_| {})
            .await;
        assert_eq!(out.steps[2].ok, made, "{}", first.2);
        assert_eq!((out.steps.len(), &out.stop), (if made { 3 } else { 4 }, &Stop::Finished), "asked once");
        assert!(made || out.steps[2].result.contains("step 1, node_setFill"), "{}", out.steps[2].result);
        let evidence = crate::verify::verify(&live, draft.view(), draft.staged_ops(), &cfg.lint, &cfg.rules);
        let work =
            crate::completion::decide(&out.stop, &out.steps, Some(&draft), Some(&evidence), Some(live.version()));
        assert_eq!(work.state, crate::completion::WorkState::Checked, "{}: {work:?}", first.2);
        assert_eq!((work.refused.is_empty(), work.may_apply()), (made, made), "{}", first.2);
    }
}
