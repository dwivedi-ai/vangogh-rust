//! Skills: built-in + user + project skills, editing, and runs that follow a skill.

use crate::support;
use axum::http::{Method, StatusCode};
use futures::SinkExt;
use serde_json::{Value, json};
use std::sync::Arc;
use support::{Ws, call, until};
use tokio_tungstenite::tungstenite::Message;
use vangogh_adapters::FakeProvider;
use vangogh_ai::Provider;
use vangogh_ai::messages::Turn;
use vangogh_server::ai::AdapterConfig;
use vangogh_server::{AppState, router};

const TIDY: &str = "---\nname: tidy\ndescription: Tidy the selection.\nscope: screen\ntools: [node.rename]\n---\n## Steps\nRename things.\n";

#[tokio::test]
async fn skills_merge_sources_and_can_be_edited() {
    let dir = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    // A user skill that overrides a built-in, and a broken one.
    std::fs::create_dir_all(user.path().join("skills/explain")).unwrap();
    std::fs::write(
        user.path().join("skills/explain/SKILL.md"),
        "---\nname: explain\ndescription: My explain.\n---\nExplain briefly.\n",
    )
    .unwrap();
    std::fs::create_dir_all(user.path().join("skills/broken")).unwrap();
    std::fs::write(user.path().join("skills/broken/SKILL.md"), "no frontmatter").unwrap();
    let state = AppState::open_with(dir.path(), AdapterConfig::None, "sonnet".into(), Some(user.path().to_path_buf()))
        .await
        .unwrap();
    let p = state.ws.create_project("S", "").await.unwrap();
    let app = router(state);
    let base = format!("/api/projects/{}/skills", p.id);

    let (s, list) = call(&app, Method::GET, &base, None).await;
    assert_eq!(s, StatusCode::OK);
    let find = |list: &Value, name: &str| list.as_array().unwrap().iter().find(|x| x["name"] == name).cloned();
    let explain = find(&list, "explain").unwrap();
    assert_eq!((explain["source"].as_str(), explain["overrides"].as_str()), (Some("user"), Some("builtin")));
    assert_eq!(explain["description"], "My explain.");
    let broken = find(&list, "broken").unwrap();
    assert_eq!((broken["valid"].as_bool(), broken["problems"][0]["line"].as_u64()), (Some(false), Some(1)));
    let fix = find(&list, "fix-issues").unwrap();
    assert_eq!(
        (fix["source"].as_str(), fix["scope"].as_str(), fix["valid"].as_bool()),
        (Some("builtin"), Some("selection"), Some(true))
    );

    // Validate, then save a project skill; its detail carries the content.
    let (_, v) =
        call(&app, Method::POST, "/api/skills/validate", Some(json!({"content": "---\nname: x\n---\n"}))).await;
    assert_eq!(v["ok"], false);
    let (_, v) = call(&app, Method::POST, "/api/skills/validate", Some(json!({"content": TIDY}))).await;
    assert_eq!(v, json!({"ok": true, "problems": []}));
    let (s, e) = call(&app, Method::PUT, &format!("{base}/other"), Some(json!({"content": TIDY}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "name mismatch: {e}");
    let (s, e) = call(
        &app,
        Method::PUT,
        &format!("{base}/tidy"),
        Some(json!({"content": "---\nname: tidy\ntools: [node.fly]\n---\nx"})),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(e["error"]["message"].as_str().unwrap().starts_with("line "), "{e}");
    let (s, d) = call(&app, Method::PUT, &format!("{base}/tidy"), Some(json!({"content": TIDY}))).await;
    assert_eq!((s, d["source"].as_str(), d["content"].as_str()), (StatusCode::OK, Some("project"), Some(TIDY)));
    assert!(dir.path().join("S/.vangogh/skills/tidy/SKILL.md").exists());

    // Delete: project skills only.
    let (s, _) = call(&app, Method::DELETE, &format!("{base}/fix-issues"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&app, Method::DELETE, &format!("{base}/tidy"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&app, Method::GET, &format!("{base}/tidy"), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

async fn open_selected_skill(state: &AppState) -> (vangogh_server::model::Project, Ws) {
    let p = state.ws.create_project("S", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    state.skills.save(&p.id, "tidy", TIDY).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    until(&mut ws, |m| m["type"] == "welcome").await;
    let exec = |seq: u64, command: &str, args: Value| {
        Message::Text(json!({"type":"exec","clientSeq":seq,"command":command,"args":args}).to_string().into())
    };
    ws.send(exec(1, "frame.create", json!({"device": "phone", "name": "Login"}))).await.unwrap();
    until(&mut ws, |m| m["type"] == "ack").await;
    ws.send(exec(2, "text.create", json!({"parent": "1:1", "characters": "Hi"}))).await.unwrap();
    until(&mut ws, |m| m["type"] == "ack").await;
    (p, ws)
}

#[tokio::test]
async fn a_stale_skill_cannot_expand_the_confirmed_selection() {
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(Provider::new(FakeProvider::new(vec![])));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into()).await.unwrap();
    let (p, mut ws) = open_selected_skill(&state).await;

    // A second tab widens a skill while the first tab still shows a
    // selection-only retry. No stale Apply or retargeted Suggest may start.
    for (seq, scope, mode, selected) in [
        (3, "file", "apply", json!(["1:2"])),
        (4, "file", "apply", json!([])),
        (5, "page", "suggest", json!(["1:2"])),
        (6, "screen", "apply", json!(["1:2"])),
    ] {
        state.skills.save(&p.id, "tidy", &TIDY.replace("scope: screen", &format!("scope: {scope}"))).await.unwrap();
        let request = json!({
            "type":"ai.run", "clientSeq":seq, "prompt":"", "skill":"tidy", "scope":selected,
            "skillScope":"selection", "mode":mode,
        });
        support::send(&mut ws, request).await;
        let reply = until(&mut ws, |m| m["clientSeq"] == seq).await;
        assert_eq!(reply["error"]["code"], "skill_changed", "{scope}: {reply}");
    }
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    assert!(fake.requests.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_skill_run_gets_the_skills_scope_and_tools() {
    let dir = tempfile::tempdir().unwrap();
    let turns = vec![
        Turn {
            content: vec![json!({"type":"tool_use","id":"a","name":"node_rename","input":{"id":"1:2","name":"Title"}})],
            kind: vangogh_ai::messages::TurnKind::Tools,
            ..Default::default()
        },
        Turn {
            content: vec![json!({"type":"tool_use","id":"b","name":"finish","input":{"summary":"Renamed."}})],
            kind: vangogh_ai::messages::TurnKind::Tools,
            ..Default::default()
        },
    ];
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into()).await.unwrap();
    let (p, mut ws) = open_selected_skill(&state).await;

    // Without a selection a screen-scoped skill is refused.
    ws.send(Message::Text(json!({"type":"ai.run","clientSeq":3,"prompt":"","skill":"tidy"}).to_string().into()))
        .await
        .unwrap();
    let r = until(&mut ws, |m| m["clientSeq"] == 3).await;
    assert_eq!(r["type"], "reject");
    assert!(r["error"]["message"].as_str().unwrap().contains("select the layers"));
    ws.send(Message::Text(
        json!({"type":"ai.run","clientSeq":4,"prompt":"","skill":"/nope","scope":["1:2"]}).to_string().into(),
    ))
    .await
    .unwrap();
    let r = until(&mut ws, |m| m["clientSeq"] == 4).await;
    assert_eq!((r["type"].as_str(), r["error"]["code"].as_str()), (Some("reject"), Some("not_found")));

    // Skill defaults never broaden a selection-only grant.
    let meta = state.ws.project_meta_dir(&p.id).await.unwrap();
    for (seq, policy) in [(5, json!({"maxScope":"selection"})), (6, json!({"readScope":"selection"}))] {
        serde_json::from_value::<vangogh_server::policy::AiPolicy>(policy).unwrap().save(&meta).unwrap();
        support::send(&mut ws, json!({"type":"ai.run","clientSeq":seq,"prompt":"","skill":"tidy","scope":["1:2"]}))
            .await;
        let rejected = until(&mut ws, |m| m["clientSeq"] == seq).await;
        assert_eq!(rejected["error"]["code"], "policy", "{rejected}");
    }
    vangogh_server::policy::AiPolicy::default().save(&meta).unwrap();

    // Selecting the text inside the screen: the run's scope widens to the screen (scope: screen).
    ws.send(Message::Text(
        json!({"type":"ai.run","clientSeq":7,"prompt":"","skill":"tidy","scope":["1:2"]}).to_string().into(),
    ))
    .await
    .unwrap();
    until(&mut ws, |m| m["type"] == "ai.started").await;
    let run = until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] == "awaitingReview").await;
    assert_eq!(run["run"]["skill"], "tidy");
    assert_eq!(run["run"]["scope"], json!(["1:1"]));
    assert_eq!(run["run"]["prompt"], "Run the skill /tidy on the selection.");
    let sid = run["run"]["sessionId"].as_str().unwrap().to_string();
    let info = state.sessions.detail(&p.id, &sid).await.unwrap();
    assert_eq!(info.info.name, "/tidy · Login", "the session is named after the skill and its target");
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let req = fake.requests.lock().unwrap()[0].clone();
    assert!(req["system"].as_str().unwrap().contains("## Skill: tidy"));
    let tools: Vec<&str> = req["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    let mut expected = vangogh_ai::tools::READ_TOOLS.to_vec();
    expected.push("node_rename");
    assert_eq!(tools, expected);
}

/// H1 S15: a run that doesn't ask for a mode follows its skill's default mode; asking for one
/// wins, and a policy without Apply narrows the default to Suggest instead of refusing the run.
#[tokio::test]
async fn a_skills_default_mode_applies_unless_overridden() {
    let dir = tempfile::tempdir().unwrap();
    let rename = |n: &str| Turn {
        content: vec![json!({"type":"tool_use","id":n,"name":"node_rename","input":{"id":"1:1","name":n}})],
        kind: vangogh_ai::messages::TurnKind::Tools,
        ..Default::default()
    };
    let finish = || Turn {
        content: vec![json!({"type":"tool_use","id":"f","name":"finish","input":{"summary":"Renamed."}})],
        kind: vangogh_ai::messages::TurnKind::Tools,
        ..Default::default()
    };
    let mut turns = vec![];
    for n in ["A", "B", "C"] {
        turns.extend([rename(n), finish()]);
    }
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("S", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    state.skills.save(&p.id, "tidy", &TIDY.replace("scope: screen\n", "scope: screen\nmode: apply\n")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    until(&mut ws, |m| m["type"] == "welcome").await;
    let send = |v: Value| Message::Text(v.to_string().into());
    ws.send(send(json!({"type":"exec","clientSeq":1,"command":"frame.create","args":{"device":"phone"}})))
        .await
        .unwrap();
    until(&mut ws, |m| m["type"] == "ack").await;

    let finished = async |ws: &mut Ws, seq: u64, extra: Value| {
        let mut run = json!({"type":"ai.run","clientSeq":seq,"prompt":"","skill":"tidy","scope":["1:1"]});
        run.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        ws.send(send(run)).await.unwrap();
        let r = until(ws, |m| m["type"] == "ai.run" && m["run"]["status"] != "running").await;
        (r["run"]["status"].as_str().unwrap().to_string(), r["run"]["mode"].as_str().unwrap().to_string())
    };
    assert_eq!(finished(&mut ws, 2, json!({})).await, ("applied".into(), "apply".into()));
    assert_eq!(finished(&mut ws, 3, json!({"mode": "suggest"})).await, ("awaitingReview".into(), "suggest".into()));
    let (s, _) =
        call(&app, Method::PUT, &format!("/api/projects/{}/ai-policy", p.id), Some(json!({"allowApply": false}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(finished(&mut ws, 4, json!({})).await, ("awaitingReview".into(), "suggest".into()));
}

/// Designer settings survive a skill update. No summary is a settings write.
#[tokio::test]
async fn design_sense_uses_explicit_settings_and_preserves_inert_history() {
    let dir = tempfile::tempdir().unwrap();
    let call_turn = |id: &str, name: &str, input: Value| Turn {
        content: vec![json!({"type":"tool_use","id":id,"name":name,"input":input})],
        kind: vangogh_ai::messages::TurnKind::Tools,
        ..Default::default()
    };
    let fill = |id: &str| call_turn(id, "node_setFill", json!({"ids":["1:1"],"color":"#EEEEEE"}));
    let kept = "Widened the column as asked. Kept it at 688 px: about 82 characters per line, above the 45–75 readers do best with [read-measure].";
    let turns = vec![
        fill("a"),
        call_turn("b", "finish", json!({"summary": kept})),
        fill("c"),
        call_turn("d", "finish", json!({"summary": kept})),
        call_turn("e", "node_rename", json!({"id":"1:1","name":"Login"})),
        call_turn("f", "finish", json!({"summary":"Renamed."})),
        call_turn("g", "finish", json!({"summary":"Looked."})),
        call_turn("h", "finish", json!({"summary":"Looked again."})),
    ];
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("S", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    state.skills.save(&p.id, "tidy", TIDY).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = router(state.clone());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
    until(&mut ws, |m| m["type"] == "welcome").await;
    let send = |v: Value| Message::Text(v.to_string().into());
    ws.send(send(json!({"type":"exec","clientSeq":1,"command":"frame.create","args":{"device":"phone"}})))
        .await
        .unwrap();
    until(&mut ws, |m| m["type"] == "ack").await;
    let settings = format!("/api/projects/{}/design-sense", p.id);
    let config_path = state.ws.project_meta_dir(&p.id).await.unwrap().join("config/design-sense.json");
    let run = async |ws: &mut Ws, seq: u64, extra: Value| {
        let mut run = json!({"type":"ai.run","clientSeq":seq,"prompt":"Make it lighter","scope":["1:1"]});
        run.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        ws.send(send(run)).await.unwrap();
        let r = until(ws, |m| m["type"] == "ai.run" && m["run"]["status"] != "running").await;
        r["run"]["runId"].as_str().unwrap().to_string()
    };
    // A native turn can include a final tool-result receipt. Use the
    // first request belonging to this run, independent of turn count.
    let system = |id: &str| {
        let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
        let tag = vangogh_ai::run_tag(id);
        let i = fake.tags.lock().unwrap().iter().position(|t| t.as_ref() == Some(&tag)).unwrap();
        fake.requests.lock().unwrap()[i]["system"].as_str().unwrap().to_string()
    };

    // A rejected suggestion leaves nothing behind.
    let r1 = run(&mut ws, 2, json!({})).await;
    assert_eq!(system(&r1).matches("## Skill: design-sense").count(), 1, "a free prompt is a design run");
    assert!(!system(&r1).contains("multiples of 4/8) and clear hierarchy"), "moved out of SYSTEM, not duplicated");
    ws.send(send(json!({"type":"ai.reject","clientSeq":3,"runId":r1}))).await.unwrap();
    until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] == "rejected").await;
    assert!(!config_path.exists());
    // Accepting the edit has the same effect on settings as rejecting it.
    let r2 = run(&mut ws, 4, json!({})).await;
    ws.send(send(json!({"type":"ai.accept","clientSeq":5,"runId":r2}))).await.unwrap();
    until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] == "applied").await;
    assert!(!config_path.exists());
    // A rename-only skill runs without it.
    let tidy = run(&mut ws, 6, json!({"prompt":"","skill":"tidy"})).await;
    let rename = system(&tidy);
    assert!(rename.contains("## Skill: tidy") && !rename.contains("design-sense"), "{rename}");
    // History on disk names both a current and a retired rule.
    let history = json!([
        {"rule":"read-measure","note":"Do not mention 86 chars [read-measure]","date":"2026-11-07"},
        {"rule":"old-rule","note":"Other historical entry","date":""}
    ]);
    std::fs::create_dir_all(config_path.parent().unwrap()).unwrap();
    std::fs::write(&config_path, json!({"kept":history}).to_string()).unwrap();
    let (s, v) = call(&app, Method::GET, &settings, None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(v["rules"].as_array().unwrap().iter().any(|r| r["id"] == "read-measure" && r["skill"] == "design-sense"));
    assert_eq!(v["config"]["kept"], history);
    // A PUT sets only the rules turned off; the history stays, and nothing else is accepted.
    let off = json!({"off": [{"rule": "grp-rule", "note": "The faint rules are deliberate"}]});
    let (s, v) = call(&app, Method::PUT, &settings, Some(off)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["config"]["kept"], history);
    assert_eq!(v["config"]["off"][0]["date"].as_str().unwrap().len(), 10);
    let (s, _) = call(&app, Method::PUT, &settings, Some(json!({"off": [{"rule": "no-such-rule"}]}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = call(&app, Method::PUT, &settings, Some(json!({"off": [], "kept": []}))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(call(&app, Method::GET, &settings, None).await.1["config"]["kept"], history);
    let after = run(&mut ws, 7, json!({})).await;
    let sys = system(&after);
    assert!(sys.contains("- [read-measure]") && !sys.contains("Do not mention 86 chars"), "{sys}");
    assert!(!sys.contains("Already kept by the owner") && !sys.contains("Kept it at 688 px"));
    std::fs::write(&config_path, "{ not json").unwrap();
    let (s, _) = call(&app, Method::PUT, &settings, Some(json!({"off":[]}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(std::fs::read_to_string(&config_path).unwrap(), "{ not json");
    assert_eq!(
        vangogh_server::design_sense::load(&state.ws.project_meta_dir(&p.id).await.unwrap()),
        Default::default()
    );
    assert!(!sys.contains("- [grp-rule]") && sys.contains("- [grp-gap]"));
    // It never runs on its own.
    ws.send(send(json!({"type":"ai.run","clientSeq":8,"prompt":"","skill":"design-sense","scope":["1:1"]})))
        .await
        .unwrap();
    let r = until(&mut ws, |m| m["clientSeq"] == 8).await;
    assert_eq!(r["type"], "reject");
    assert!(r["error"]["message"].as_str().unwrap().contains("joins design runs by itself"), "{r}");
}

#[cfg(unix)]
#[tokio::test]
async fn portable_metadata_links_cannot_change_another_projects_skills_or_settings() {
    use std::os::unix::fs::symlink;
    use vangogh_server::policy::AiPolicy;
    let root = tempfile::tempdir().unwrap();
    let state = AppState::open(root.path()).await.unwrap();
    let source = state.ws.create_project("Source", "").await.unwrap();
    let target = state.ws.create_project("Target", "").await.unwrap();
    let meta = state.ws.project_meta_dir(&target.id).await.unwrap();
    let original = state.ws.project_meta_dir(&source.id).await.unwrap();
    state.skills.save(&source.id, "tidy", TIDY).await.unwrap();
    let policy = AiPolicy { allow_apply: false, ..Default::default() };
    policy.save(&original).unwrap();
    std::fs::create_dir_all(&meta).unwrap();
    symlink(original.join("config"), meta.join("config")).unwrap();
    assert!(AiPolicy::load(&meta).is_err());
    assert!(AiPolicy::default().save(&meta).is_err());
    assert!(vangogh_server::lint::load(&meta).is_err());
    assert_eq!(AiPolicy::load(&original).unwrap(), policy);
    let skills = meta.join("skills");
    symlink(original.join("skills"), &skills).unwrap();
    assert!(state.skills.get(&target.id, "tidy").await.is_err());
    assert!(state.skills.save(&target.id, "tidy", &TIDY.replace("Rename", "Change")).await.is_err());
    assert!(state.skills.delete(&target.id, "tidy").await.is_err());
    std::fs::remove_file(&skills).unwrap();
    std::fs::create_dir(&skills).unwrap();
    symlink(original.join("skills/tidy"), skills.join("tidy")).unwrap();
    assert!(state.skills.save(&target.id, "tidy", TIDY).await.is_err());
    assert!(state.skills.delete(&target.id, "tidy").await.is_err());
    assert_eq!(std::fs::read_to_string(original.join("skills/tidy/SKILL.md")).unwrap(), TIDY);
}
