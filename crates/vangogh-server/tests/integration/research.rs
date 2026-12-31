//! Research mode (S4.6c): a plan run, then a research run on the edited plan; read-only by
//! construction; web only for the research run and only when the policy allows; notes listed,
//! read and deleted over REST; design runs see the notes.

use serde_json::{Value, json};
use std::sync::Arc;
use support::json_request as call;
use vangogh_adapters::FakeProvider;
use vangogh_ai::Provider;
use vangogh_ai::messages::Turn;
use vangogh_server::ai::{AdapterConfig, RunRequest};
use vangogh_server::{AppState, router};

use crate::support;
use support::wait_for;

fn calls(blocks: Vec<Value>) -> Turn {
    Turn { content: blocks, kind: vangogh_ai::messages::TurnKind::Tools, ..Default::default() }
}

fn tool(id: &str, name: &str, input: Value) -> Value {
    json!({"type":"tool_use","id":id,"name":name,"input":input})
}

async fn status(app: &axum::Router, file: &str, run: &str) -> Value {
    call(app, "GET", &format!("/api/files/{file}/runs/{run}"), None).await.1
}

#[tokio::test]
async fn a_research_session_plans_then_researches_and_saves_notes() {
    let dir = tempfile::tempdir().unwrap();
    let url = "https://practicaltypography.com/line-length.html";
    let note = json!({"title":"Reading measure","question":"What measure suits the essays?","answer":"About 70 characters per line for posts.",
        "appliesTo":["Layers 1:1"],"confidence":"moderate","findings":[{"finding":"45–90 cpl","grade":"D","source":"Butterick","url":url,"soWhat":"82 is inside"}]});
    let turns = vec![
        // The plan run reads the project and proposes a plan.
        calls(vec![tool("p1", "read_project_file", json!({"path": "README.md"}))]),
        calls(vec![
            tool(
                "p2",
                "propose_plan",
                json!({"questions": ["Reading measure?", "Hero name?", "Logo strip?"], "perspectives": ["reader"]}),
            ),
            tool("p3", "finish", json!({"summary": "A content-first site; 3 questions."})),
        ]),
        // Markers must use the edited plan, not the original three questions.
        calls(vec![
            tool("invalid", "begin_question", json!({"number":2})),
            tool("q", "begin_question", json!({"number":1})),
        ]),
        // The research run: a web round, a refused edit, a note.
        calls(vec![
            json!({"type":"server_tool_use","id":"s1","name":"web_search","input":{"query":"line length"}}),
            json!({"type":"web_search_tool_result","tool_use_id":"s1","content":[{"type":"web_search_result","url":url}]}),
            json!({"type":"server_tool_use","id":"s2","name":"web_fetch","input":{"url":url}}),
            json!({"type":"web_fetch_tool_result","tool_use_id":"s2","content":{"type":"web_fetch_result","url":url}}),
            tool("r1", "node_setFill", json!({"ids":["1:1"],"color":"#FF0000"})),
        ]),
        calls(vec![tool("r2", "save_note", note), tool("r3", "finish", json!({"summary": "1 note, 1 source."}))]),
        // A design run afterwards reads the note.
        calls(vec![
            tool("find", "list_research_notes", json!({"query": "measure"})),
            tool("d1", "read_research_note", json!({"id": "R-001"})),
            tool("d2", "finish", json!({"summary": "Used R-001."})),
        ]),
        calls(vec![
            tool("previous", "read_research_note", json!({"id": "R-001"})),
            tool("end", "finish", json!({"summary": "R-001 is superseded."})),
        ]),
    ];
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("Site", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    std::fs::write(dir.path().join("Site/README.md"), "A minimalist, content-first personal site.").unwrap();
    let app = router(state.clone());

    let (s, e) = call(&app, "POST", &format!("/api/files/{}/research", f.id), Some(json!({"question": " "}))).await;
    assert_eq!(s, 400, "{e}");
    let (s, started) = call(
        &app,
        "POST",
        &format!("/api/files/{}/research", f.id),
        Some(json!({"question": "How should my site be designed for its visitors?", "goal": "read an essay"})),
    )
    .await;
    assert_eq!(s, 201, "{started}");
    let (run, sid) =
        (started["runId"].as_str().unwrap().to_string(), started["sessionId"].as_str().unwrap().to_string());
    wait_for("the plan run", async || status(&app, &f.id, &run).await["run"]["status"] == "completed").await;
    let view = status(&app, &f.id, &run).await;
    assert_eq!(view["run"]["skill"], "research-project");
    assert_eq!(view["run"]["prompt"], "Research: How should my site be designed for its visitors?");
    let (_, session) = call(&app, "GET", &format!("/api/projects/{}/research/sessions/{sid}", p.id), None).await;
    assert_eq!(session["plan"]["questions"], json!(["Reading measure?", "Hero name?", "Logo strip?"]));
    assert_eq!(session["plan"]["budget"], json!({"searches": 15, "pageReads": 12, "minutes": 11}));
    assert_eq!(session["estimates"][2], session["plan"]["budget"]);
    assert_eq!(session["estimates"][0], json!({"searches":5,"pageReads":4,"minutes":5}));
    let stored = dir.path().join(format!("Site/.vangogh/research/sessions/{sid}.json"));
    assert!(!std::fs::read_to_string(stored).unwrap().contains("estimates"));
    assert_eq!(
        (session["answers"]["goal"].as_str(), session["started"].as_bool()),
        (Some("read an essay"), Some(false))
    );
    let names = state.sessions.list(&p.id).await.unwrap();
    assert!(names.iter().any(|s| s.id == sid && s.name.starts_with("Research · How should")));

    // The person keeps one question and starts, naming the plan run the editor showed.
    let start = format!("/api/files/{}/research/{sid}/start", f.id);
    let (s, e) = call(&app, "POST", &start, Some(json!({"questions": ["Reading measure?"]}))).await;
    assert_eq!(s, 422, "{e}");
    let (s, e) = call(&app, "POST", &start, Some(json!({"questions": [], "afterRunId": run}))).await;
    assert_eq!(s, 400, "{e}");
    let (s, started) = call(
        &app,
        "POST",
        &format!("/api/files/{}/research/{sid}/start", f.id),
        Some(json!({"questions": ["Reading measure?"], "afterRunId": run})),
    )
    .await;
    assert_eq!(s, 200, "{started}");
    assert_eq!(started["sessionId"], sid.as_str());
    let run2 = started["runId"].as_str().unwrap().to_string();
    wait_for("the research run", async || status(&app, &f.id, &run2).await["run"]["status"] == "completed").await;
    let view = status(&app, &f.id, &run2).await;
    assert_eq!(view["steps"][0]["ok"], false, "{view}");
    assert_eq!(view["steps"][1]["summary"], "R1", "{view}");
    let steps: Vec<(String, bool)> = view["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| (s["tool"].as_str().unwrap().to_string(), s["ok"].as_bool().unwrap()))
        .collect();
    assert!(
        steps.contains(&("web_search".into(), true)) && steps.contains(&("node_setFill".into(), false)),
        "{steps:?}"
    );
    let doc = state.hub.open(&f.id).await.unwrap();
    assert!(state.hub.document(&doc).await.nodes.len() <= 2, "nothing changed in the design");

    // Web only for the research run: the plan run's first request had none.
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let reqs = fake.requests.lock().unwrap().clone();
    let webs = fake.webs.lock().unwrap().clone();
    let first_of =
        |prompt: &str| reqs.iter().position(|r| r["messages"][0]["content"].to_string().contains(prompt)).unwrap();
    assert!(!webs[first_of("Research request:")] && webs[first_of("Approved plan for:")]);
    let research_req = &reqs[first_of("Approved plan for:")];
    let task = research_req["messages"][0]["content"].to_string();
    assert!(task.contains("R1. Reading measure?") && task.contains("Budget: about 5 searches"), "{task}");
    let tools: Vec<&str> =
        research_req["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert!(
        tools.contains(&"save_note") && !tools.contains(&"node_setFill") && !tools.contains(&"run_command"),
        "{tools:?}"
    );

    // The library lists, reads and deletes notes.
    let (_, notes) = call(&app, "GET", &format!("/api/projects/{}/research/notes", p.id), None).await;
    assert_eq!(notes[0]["id"], "R-001");
    assert_eq!(notes[0]["answer"], "About 70 characters per line for posts.");
    assert_eq!(notes[0]["session"], sid.as_str());
    let (s, note) = call(&app, "GET", &format!("/api/projects/{}/research/notes/R-001", p.id), None).await;
    assert_eq!(s, 200);
    assert!(note["content"].as_str().unwrap().contains("(opened in this run)"), "{note}");

    assert!(note["content"].as_str().unwrap().contains(&format!("File {} · Layers 1:1", f.id)));
    // A design run of the project sees the index and reads the note.
    let req = RunRequest { prompt: "Make the post page calmer".into(), ..Default::default() };
    let (run3, design) = state.ai.start_run(doc.clone(), &p.id, 1, req).await.unwrap();
    wait_for("the design run", async || status(&app, &f.id, &run3).await["run"]["status"] == "completed").await;
    let view = status(&app, &f.id, &run3).await;
    assert!(view["context"].as_str().unwrap().starts_with("<research-notes>"));
    assert_eq!(view["steps"][0]["tool"], "list_research_notes");
    assert_eq!(view["steps"][0]["ok"], true);
    assert_eq!(view["steps"][1]["ok"], true);
    let latest = fake.requests.lock().unwrap().last().unwrap().clone();
    assert!(latest["tools"].as_array().unwrap().iter().any(|v| v["name"] == "list_research_notes"));

    // Older citations remain readable after an explicit status change.
    let path = dir.path().join("Site/.vangogh/research").join(notes[0]["file"].as_str().unwrap());
    let current = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, current.replace("status: current", "status: superseded by R-002")).unwrap();
    let req =
        RunRequest { session_id: Some(design), prompt: "Check the previous citation".into(), ..Default::default() };
    let (run4, _) = state.ai.start_run(doc.clone(), &p.id, 1, req).await.unwrap();
    wait_for("read an older citation", async || status(&app, &f.id, &run4).await["run"]["status"] == "completed").await;
    let follow = status(&app, &f.id, &run4).await;
    assert!(!follow["context"].as_str().unwrap().contains("<research-notes>"));
    assert_eq!(follow["steps"][0]["ok"], true);
    assert!(follow["steps"][0]["result"].as_str().unwrap().contains("superseded by R-002"));

    let (s, _) = call(&app, "DELETE", &format!("/api/projects/{}/research/notes/R-001", p.id), None).await;
    assert_eq!(s, 204);
    let (_, notes) = call(&app, "GET", &format!("/api/projects/{}/research/notes", p.id), None).await;
    assert_eq!(notes, json!([]));
    let (s, _) = call(&app, "GET", &format!("/api/projects/{}/research/notes/R-001", p.id), None).await;
    assert_eq!(s, 404);
    // The research skill only runs as a research session.
    let e = state.skills.resolve(&p.id, "research-project").await.unwrap_err();
    assert!(e.message.contains("Sessions ▸ New ▸ Research"), "{}", e.message);
}

#[tokio::test]
async fn concurrent_or_stale_research_starts_keep_one_plan_and_retry_retains_finished_notes() {
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(Provider::new(FakeProvider::new(vec![
        calls(vec![
            tool("propose", "propose_plan", json!({"questions":["Q1?", "Q2?"]})),
            tool("finish", "finish", json!({"summary":"Review the questions."})),
        ]),
        // The next model call fails after this note has been published.
        calls(vec![tool(
            "data",
            "save_note",
            json!({
                "question":"Q1?", "title":"First answer", "answer":"Visible labels",
                "confidence":"moderate", "findings":[
                    {"finding":"Visible label", "source":"Project", "soWhat":"Keep it", "grade":"J"}]
            }),
        )]),
    ])));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "test".into()).await.unwrap();
    let project = state.ws.create_project("Research", "").await.unwrap();
    let file = state.ws.create_file(&project.id, None).await.unwrap();
    let app = router(state);
    let url = format!("/api/files/{}/research", file.id);
    let (code, planned) = call(&app, "POST", &url, Some(json!({"question":"Checkout?"}))).await;
    assert_eq!(code, 201, "{planned}");
    let sid = planned["sessionId"].as_str().unwrap();
    let run = planned["runId"].as_str().unwrap();
    let start = format!("{url}/{sid}/start");
    let view = format!("/api/projects/{}/research/sessions/{sid}", project.id);
    wait_for("plan", async || status(&app, &file.id, run).await["run"]["status"] == "completed").await;
    let body = |question: &str| Some(json!({"afterRunId":run,"questions":["Q1?", question]}));
    let (a, b) = tokio::join!(call(&app, "POST", &start, body("A?")), call(&app, "POST", &start, body("B?")));
    let (success, duplicate, accepted) = if a.0 == 200 { (a, b, "A?") } else { (b, a, "B?") };
    assert_eq!(success.0, 200, "{success:?}");
    assert_eq!(duplicate.0, 409, "{duplicate:?}");
    let first = success.1["runId"].as_str().unwrap();
    wait_for("partial research", async || status(&app, &file.id, first).await["run"]["status"] == "failed").await;
    let (code, stale) = call(&app, "POST", &start, body("Stale?")).await;
    assert_eq!(code, 409, "{stale}");
    assert_eq!(stale["error"]["code"], "research_changed");
    let (_, saved) = call(&app, "GET", &view, None).await;
    assert_eq!(saved["notes"], json!(["R-001"]), "{saved}");
    assert_eq!(saved["plan"]["questions"], json!(["Q1?", accepted]));

    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    fake.push(calls(vec![tool("done", "finish", json!({"summary":"Checked remaining question."}))]));
    let (code, retry) = call(&app, "POST", &start, Some(json!({"afterRunId":first, "questions":[accepted]}))).await;
    assert_eq!(code, 200, "{retry}");
    let next = retry["runId"].as_str().unwrap();
    wait_for("retry", async || status(&app, &file.id, next).await["run"]["status"] == "completed").await;
    let (_, after) = call(&app, "GET", &view, None).await;
    assert_eq!(after["notes"], saved["notes"]);
    assert_eq!(after["plan"]["questions"], json!([accepted]));
    assert_eq!(after["plan"]["budget"]["searches"], 5);
}

#[tokio::test]
async fn a_policy_without_the_web_keeps_research_offline() {
    let dir = tempfile::tempdir().unwrap();
    let turns = vec![
        calls(vec![
            tool("p1", "propose_plan", json!({"questions": ["Q?"]})),
            tool("p2", "finish", json!({"summary": "Plan."})),
        ]),
        calls(vec![tool("r1", "finish", json!({"summary": "Nothing found."}))]),
    ];
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("Site", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let app = router(state.clone());
    let (s, _) =
        call(&app, "PUT", &format!("/api/projects/{}/ai-policy", p.id), Some(json!({"researchWeb": false}))).await;
    assert_eq!(s, 200);
    let (_, started) =
        call(&app, "POST", &format!("/api/files/{}/research", f.id), Some(json!({"question": "Q"}))).await;
    let (run, sid) =
        (started["runId"].as_str().unwrap().to_string(), started["sessionId"].as_str().unwrap().to_string());
    wait_for("the plan run", async || status(&app, &f.id, &run).await["run"]["status"] == "completed").await;
    let (_, started) =
        call(&app, "POST", &format!("/api/files/{}/research/{sid}/start", f.id), Some(json!({"afterRunId": run})))
            .await;
    let run2 = started["runId"].as_str().unwrap().to_string();
    wait_for("the research run", async || status(&app, &f.id, &run2).await["run"]["status"] == "completed").await;
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    assert!(fake.webs.lock().unwrap().iter().all(|w| !w));
    let reqs = fake.requests.lock().unwrap().clone();
    assert!(
        reqs.iter()
            .any(|r| r["messages"][0]["content"].to_string().contains("Web: internet access is off for this run"))
    );
}

/// A research start that can't run leaves nothing behind: no empty "Research · …" session, and
/// Start on a plan keeps the session unstarted with the proposed plan (L2).
#[tokio::test]
async fn a_refused_research_start_leaves_no_state() {
    let dir = tempfile::tempdir().unwrap();
    let turns = vec![calls(vec![
        tool("p1", "propose_plan", json!({"questions": ["Q1?", "Q2?"]})),
        tool("p2", "finish", json!({"summary": "Plan."})),
    ])];
    let provider = Arc::new(Provider::new(FakeProvider::new(turns)));
    let state = AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("Site", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let app = router(state.clone());
    let (_, started) =
        call(&app, "POST", &format!("/api/files/{}/research", f.id), Some(json!({"question": "Q"}))).await;
    let (run, sid) =
        (started["runId"].as_str().unwrap().to_string(), started["sessionId"].as_str().unwrap().to_string());
    wait_for("the plan run", async || status(&app, &f.id, &run).await["run"]["status"] == "completed").await;

    let policy = format!("/api/projects/{}/ai-policy", p.id);
    let (s, e) = call(&app, "PUT", &policy, Some(json!({"readScope": "selection"}))).await;
    assert_eq!(s, 200, "{e}");
    let before = state.sessions.list(&p.id).await.unwrap().len();
    let (s, e) = call(&app, "POST", &format!("/api/files/{}/research", f.id), Some(json!({"question": "Q2"}))).await;
    assert!(s >= 400 && e["error"]["message"].as_str().unwrap().contains("research reads the whole file"), "{s} {e}");
    assert_eq!(state.sessions.list(&p.id).await.unwrap().len(), before, "no empty research session");
    let records = dir.path().join("Site/.vangogh/research/sessions");
    assert_eq!(std::fs::read_dir(&records).unwrap().count(), 1, "only the first session's record");

    let start = format!("/api/files/{}/research/{sid}/start", f.id);
    let (s, e) = call(&app, "POST", &start, Some(json!({"questions": ["Only Q1?"], "afterRunId": run}))).await;
    assert!(s >= 400 && e["error"]["message"].as_str().unwrap().contains("research reads the whole file"), "{s} {e}");
    let (_, session) = call(&app, "GET", &format!("/api/projects/{}/research/sessions/{sid}", p.id), None).await;
    assert_eq!(
        (session["started"].clone(), session["plan"]["questions"].clone()),
        (json!(false), json!(["Q1?", "Q2?"]))
    );
}

#[tokio::test]
async fn ordinary_design_runs_follow_the_project_internet_setting() {
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(Provider::new(FakeProvider::new(vec![])));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into()).await.unwrap();
    let project = state.ws.create_project("Web policy", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Design")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let app = router(state.clone());
    let fake = provider.as_ref().implementation::<vangogh_adapters::FakeProvider>().unwrap();
    for allowed in [true, false, true] {
        let (code, saved) =
            call(&app, "PUT", &format!("/api/projects/{}/ai-policy", project.id), Some(json!({"researchWeb":allowed})))
                .await;
        assert_eq!(code, 200);
        assert_eq!(saved["researchWeb"], allowed);
        fake.push(Turn {
            content: vec![json!({"type":"text","text":"Ready."})],
            kind: vangogh_ai::messages::TurnKind::Answer,
            ..Default::default()
        });
        let req = RunRequest { prompt: "Check the design".into(), ..Default::default() };
        let (run, _) = state.ai.start_run(doc.clone(), &project.id, 0, req).await.unwrap();
        wait_for("the design run", async || status(&app, &file.id, &run).await["run"]["status"] == "completed").await;
    }
    assert_eq!(*fake.webs.lock().unwrap(), vec![true, false, true]);
}

#[tokio::test]
async fn design_research_pins_only_verified_asset_revisions_and_keeps_working_notes_in_one_thread() {
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(Provider::new(FakeProvider::new(vec![])));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "m".into()).await.unwrap();
    let project = state.ws.create_project("Checkout", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Design")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let app = router(state.clone());
    let root = state.ws.project_folder(&project.id).await.unwrap();
    std::fs::write(root.join("assets/flow.txt"), b"Checkout flow reference").unwrap();
    let (_, index) = call(&app, "GET", &format!("/api/projects/{}/assets", project.id), None).await;
    let source = &index["assets"][0];
    let credit = |origin: &str| json!({"id":source["id"],"hash":source["hash"],"origin":origin});
    let evidence = |hash: Value| {
        json!({
            "title":"Payment form","question":"What changed?","answer":"Labels are visible.","confidence":"moderate",
            "assets":[{"id":source["id"],"hash":hash}],
            "findings":[
                {"finding":"Card number has a label","kind":"observation","grade":"D","source":"flow.txt","soWhat":"Keep the label"},
                {"finding":"People may review totals","kind":"inference","grade":"J","source":"Design hypothesis","soWhat":"Keep total visible"}
            ]
        })
    };
    let fake = provider.as_ref().implementation::<vangogh_adapters::FakeProvider>().unwrap();
    fake.push(calls(vec![
        tool("a", "save_research_note", evidence(json!("0".repeat(64)))),
        tool("b", "save_research_note", evidence(source["hash"].clone())),
        tool("c", "save_working_note", json!({"text":"Compare both payment directions"})),
        tool("credit", "record_asset_source", credit("https://name:private@example.org/source?private=yes")),
        tool("overwrite", "record_asset_source", credit("generated")),
        tool("d", "finish", json!({"summary":"Saved source and progress."})),
    ]));
    let req = RunRequest { prompt: "Research this form".into(), ..Default::default() };
    let (run, session) = state.ai.start_run(doc.clone(), &project.id, 0, req).await.unwrap();
    wait_for("saving evidence", async || status(&app, &file.id, &run).await["run"]["status"] == "completed").await;
    let view = status(&app, &file.id, &run).await;
    for (step, success) in [false, true, true, true, false].into_iter().enumerate() {
        assert_eq!(view["steps"][step]["ok"], success, "{view}");
    }
    let (_, after) = call(&app, "GET", &format!("/api/projects/{}/assets", project.id), None).await;
    assert_eq!(after["assets"][0]["origin"], "https://example.org/source");
    assert_eq!(after["assets"][0]["license"], "unknown");
    assert!(!view["steps"].to_string().contains("private"));
    let url = format!("/api/projects/{}/research/notes/R-001", project.id);
    let (_, note) = call(&app, "GET", &url, None).await;
    let content = note["content"].as_str().unwrap();
    assert!(content.contains("Observation — Card") && content.contains("Inference — People"));
    assert!(content.contains(&format!(
        "asset:{}@{}",
        source["id"].as_str().unwrap(),
        source["hash"].as_str().unwrap()
    )));
    for active in [Some(session), None] {
        fake.push(calls(vec![tool("d", "finish", json!({"summary":"Ready."}))]));
        let req = RunRequest { prompt: "Continue".into(), session_id: active.clone(), ..Default::default() };
        let (run, _) = state.ai.start_run(doc.clone(), &project.id, 0, req).await.unwrap();
        wait_for("reading progress", async || status(&app, &file.id, &run).await["run"]["status"] == "completed").await;
        let view = status(&app, &file.id, &run).await;
        let context = view["context"].as_str().unwrap();
        assert!(context.contains("Payment form"));
        assert_eq!(context.contains("Compare both payment directions"), active.is_some());
    }
}

#[tokio::test]
async fn saved_text_references_are_local_collision_safe_pinned_and_inert() {
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;
    let dir = tempfile::tempdir().unwrap();
    let input = json!({
        "title":"Checkout", "summary":"Use a visible order total. <img src=x>",
        "url":"https://name:private@example.org/pay?token=private#private", "attribution":"Payment team"
    });
    let provider = Arc::new(Provider::new(FakeProvider::new(vec![calls(vec![
        tool("save", "save_reference", input.clone()),
        tool("duplicate", "save_reference", input.clone()),
        tool("bad", "save_reference", json!({"url":"file:/private", "title":"Private", "summary":"No"})),
        tool("finish", "finish", json!({"summary":"Saved reference."})),
    ])])));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "m".into()).await.unwrap();
    let project = state.ws.create_project("Checkout", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Design")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let app = router(state.clone());
    let root = state.ws.project_folder(&project.id).await.unwrap().join("assets");
    let refs = root.join("references");
    std::fs::create_dir(&refs).unwrap();
    let prior = refs.join("ref-checkout.txt");
    std::fs::write(&prior, b"Original").unwrap();
    let run = async |prompt: &str| {
        let req = RunRequest { prompt: prompt.into(), ..Default::default() };
        let (id, _) = state.ai.start_run(doc.clone(), &project.id, 0, req).await.unwrap();
        wait_for("saving a public reference", async || {
            status(&app, &file.id, &id).await["run"]["status"] == "completed"
        })
        .await;
        status(&app, &file.id, &id).await
    };
    let receipt = run("Save the payment reference").await;
    let fake = provider.as_ref().implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let first = fake.requests.lock().unwrap()[0].clone();
    assert!(first["tools"].as_array().unwrap().iter().any(|v| v["name"] == "list_research_notes"));
    let steps = &receipt["steps"];
    assert!(!steps.to_string().contains("private"));
    assert_eq!(steps[0]["ok"], true, "{steps}");
    assert_eq!(steps[1]["ok"], true);
    assert_eq!(steps[2]["ok"], false);
    assert_eq!(std::fs::read(&prior).unwrap(), b"Original");
    let uri = format!("/api/projects/{}/assets", project.id);
    let inventory = call(&app, "GET", &uri, None).await.1;
    let items = inventory["assets"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    let saved = items.iter().find(|v| v["origin"] == "https://example.org/pay").unwrap();
    assert_eq!(saved["mime"], "text/plain");
    assert_eq!(saved["attribution"], "Payment team");
    assert_eq!(saved["license"], "unknown");
    let (id, hash) = (saved["id"].as_str().unwrap(), saved["hash"].as_str().unwrap());
    let pin = format!("asset:{id}@{hash}");
    assert!(steps[0]["summary"].as_str().unwrap().starts_with(&format!("Saved {pin}")));
    assert!(steps[1]["summary"].as_str().unwrap().starts_with(&format!("Reused {pin}")));
    for step in [&steps[0], &steps[1]] {
        let (_, citation) = step["result"].as_str().unwrap().split_once("\nCitation ").unwrap();
        assert_eq!(serde_json::from_str::<Value>(citation).unwrap(), json!({"id":id, "hash":hash}));
    }
    let path = root.join(saved["path"].as_str().unwrap());
    assert_eq!(path.parent(), Some(refs.as_path()));
    let bytes = std::fs::read(&path).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("private"));
    assert_eq!(vangogh_store::sha256_hex(&bytes), hash);
    let url = format!("{uri}/{id}/preview?hash={hash}");
    let preview = app.clone().oneshot(Request::get(&url).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(preview.headers()["content-type"], "text/plain; charset=utf-8");
    assert_eq!(preview.headers()["x-content-type-options"], "nosniff");
    assert_eq!(axum::body::to_bytes(preview.into_body(), 32_000).await.unwrap(), bytes);

    std::fs::write(&path, "Changed original").unwrap();
    let current = call(&app, "GET", &uri, None).await.1;
    let updated = current["assets"].as_array().unwrap().iter().find(|v| v["id"] == id).unwrap();
    assert_ne!(updated["hash"], hash);
    assert_eq!(updated["history"][hash]["origin"], "https://example.org/pay");
    let citation = json!({
        "title":"Payment","question":"How?","answer":"Keep totals visible.","confidence":"low",
        "assets":[{"id":id,"hash":hash}],"findings":[{"finding":"Order review","grade":"J","source":"Checkout","soWhat":"Show total"}]
    });
    fake.push(calls(vec![
        tool("cite", "save_research_note", citation),
        tool("finish", "finish", json!({"summary":"Cited original."})),
    ]));
    let receipt = run("Save a note citing the original reference").await;
    assert_eq!(receipt["steps"][0]["ok"], true);
    assert_eq!(fake.requests.lock().unwrap().last().unwrap()["tools"], first["tools"]);
    let url = format!("/api/projects/{}/research/notes/R-001", project.id);
    assert!(call(&app, "GET", &url, None).await.1["content"].as_str().unwrap().contains(&pin));

    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        std::fs::rename(&refs, root.join("prior-reference-folder")).unwrap();
        std::os::unix::fs::symlink(outside.path(), &refs).unwrap();
        fake.push(calls(vec![
            tool("unsafe", "save_reference", input),
            tool("finish", "finish", json!({"summary":"Refused."})),
        ]));
        assert_eq!(run("Save another reference").await["steps"][0]["ok"], false);
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    }
}
