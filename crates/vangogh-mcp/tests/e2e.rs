//! End to end: an MCP client → vangogh-mcp (`HttpBackend`) → an in-process vangogh-server on a temp
//! workspace (its external-run endpoints), watched by a person in vanGogh over the sync socket.

mod support;

use serde_json::{Value, json};
use support::VanGogh;
use vangogh_mcp::{HttpBackend, McpServer, RunMode, SessionConfig};

type Server = McpServer<HttpBackend>;

async fn mcp(vangogh: &VanGogh, config: SessionConfig) -> Server {
    let mut s =
        McpServer::new(HttpBackend::new(&vangogh.url), SessionConfig { file: Some(vangogh.file_id.clone()), ..config });
    let r = s
        .handle(json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"2.1"}}}))
        .await
        .unwrap();
    assert_eq!(r["result"]["serverInfo"]["name"], "vangogh-mcp");
    s
}

async fn call(s: &mut Server, name: &str, args: Value) -> (String, bool) {
    let r = s
        .handle(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}))
        .await
        .unwrap();
    assert!(r.get("error").is_none(), "{name}: {r}");
    (r["result"]["content"][0]["text"].as_str().unwrap().to_string(), r["result"]["isError"] == true)
}

async fn ok(s: &mut Server, name: &str, args: Value) -> String {
    let (text, err) = call(s, name, args).await;
    assert!(!err, "{name} failed: {text}");
    text
}

async fn fails(s: &mut Server, name: &str, args: Value) -> String {
    let (text, err) = call(s, name, args).await;
    assert!(err, "{name} should fail: {text}");
    text
}

/// "Run 01K… started on …" → the run id.
fn run_id(started: &str) -> String {
    started.strip_prefix("Run ").unwrap().split_whitespace().next().unwrap().to_string()
}

fn node<'a>(doc: &'a Value, id: &str) -> Option<&'a Value> {
    doc["nodes"].get(id)
}

fn texts(doc: &Value) -> Vec<String> {
    doc["nodes"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(|n| n["text"]["characters"].as_str().map(str::to_string))
        .collect()
}

#[tokio::test]
async fn an_agent_run_stages_a_live_draft_that_a_person_accepts() {
    let vangogh = VanGogh::start().await;
    let mut designer = vangogh.designer().await;
    let mut s = mcp(&vangogh, SessionConfig::default()).await;

    // The tools are the server's registry, named as in the in-app AI: the core commands are
    // listed, find_commands names every other one (each callable, directly or by run_command).
    let list = s.handle(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"})).await.unwrap();
    let tools = list["result"]["tools"].as_array().unwrap();
    let names: Vec<String> = tools.iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    let find = tools.iter().find(|t| t["name"] == "find_commands").expect("find_commands is listed");
    assert!(names.contains(&"run_command".to_string()));
    for c in vangogh.state.registry.list().into_iter().filter(|c| !c.system) {
        let name = c.name.replace('.', "_");
        assert!(names.contains(&name) || find["description"].as_str().unwrap().contains(&name), "{} missing", c.name);
    }
    let found = ok(&mut s, "find_commands", json!({ "query": "auto layout" })).await;
    assert!(found.contains("autoLayout_add"), "{found}");

    // Read the live design before starting.
    let outline = ok(&mut s, "get_outline", json!({})).await;
    assert!(outline.contains("name=\"Login\"") && outline.contains("Welcome back"), "{outline}");
    // The design lint, on the live design (before a run) and in the run's draft (inside one).
    let lint = ok(&mut s, "run_lint", json!({})).await;
    assert!(lint.starts_with("Health ") || lint.starts_with("No problems"), "{lint}");
    // A broken lint.json: the default rules, with a note (as inside a run), not a failure.
    let rules = vangogh.state.ws.project_meta_dir(&vangogh.project_id).await.unwrap().join("config/lint.json");
    std::fs::create_dir_all(rules.parent().unwrap()).unwrap();
    std::fs::write(&rules, r#"{"rules": {"contrast/nope": "off"}}"#).unwrap();
    let noted = ok(&mut s, "run_lint", json!({})).await;
    assert!(
        noted.starts_with("Note: the project's lint rules are invalid") && noted.contains("contrast/nope"),
        "{noted}"
    );
    assert!(noted.ends_with(&lint), "same findings as with the defaults: {noted}");
    std::fs::remove_file(&rules).unwrap();

    let started =
        ok(&mut s, "start_run", json!({"prompt":"Add a sign-up link under the greeting","scope":[vangogh.login]}))
            .await;
    let rid = run_id(&started);
    assert!(started.contains("<design>") && started.contains("Add a sign-up link"), "context: {started}");
    assert!(started.contains(&format!("You may change: {}", vangogh.login)), "{started}");
    let run = designer.until(|m| m["type"] == "ai.run" && m["run"]["runId"] == rid).await;
    assert_eq!(run["run"]["status"], "running");
    assert_eq!(run["run"]["model"], "external:claude-code", "the agent is named on the run");

    let created = ok(
        &mut s,
        "text_create",
        json!({"parent": vangogh.login, "characters": "New here? Sign up", "x": 24, "y": 120}),
    )
    .await;
    assert!(created.starts_with("ok: ") && created.contains("created"), "{created}");
    // The write checks itself: the new layer as it is now, and what lint says about the change.
    assert!(created.contains("\nNow:\n<Text ") && created.contains("\nLint: "), "{created}");
    // A command that isn't listed, by run_command, with the same checks (the scope here).
    let styled = ok(
        &mut s,
        "run_command",
        json!({"command": "node_setStrokeStyle", "args": {"ids": [vangogh.login], "dashes": [4, 2]}}),
    )
    .await;
    assert!(styled.starts_with("ok: "), "{styled}");
    let outside = fails(
        &mut s,
        "run_command",
        json!({"command": "node.setStrokeStyle", "args": {"ids": [vangogh.home], "dashes": [4, 2]}}),
    )
    .await;
    assert!(outside.contains("out_of_scope"), "{outside}");
    let lint = ok(&mut s, "run_lint", json!({})).await;
    assert!(lint.starts_with("Health ") || lint.starts_with("No problems"), "{lint}");

    // The person sees the suggestion appear live, and the event for the step.
    let draft = designer.until(|m| m["type"] == "ai.draft" && m["runId"] == rid).await;
    let ops = draft["ops"].as_array().unwrap();
    assert!(
        ops.iter().any(|op| op["op"] == "create" && op["node"]["text"]["characters"] == "New here? Sign up"),
        "{draft}"
    );
    // Inside the run the agent reads its draft; the live document is untouched.
    let mine = ok(&mut s, "find_layers", json!({"text":"sign up"})).await;
    assert!(mine.contains("New here? Sign up"), "{mine}");
    assert!(!texts(&vangogh.document().await).contains(&"New here? Sign up".to_string()));

    let summary = json!({"summary":"Added a sign-up link under the greeting."});
    let asked = fails(&mut s, "finish_run", summary.clone()).await;
    assert!(asked.contains("step 3, node_setStrokeStyle"), "the refused change is asked about once: {asked}");
    let done = ok(&mut s, "finish_run", summary).await;
    let unmade = "1 refused change(s) that no later step made.";
    assert_eq!(done, format!("Run {rid} is waiting for review in vanGogh. {unmade}"));
    let awaiting =
        designer.until(|m| m["type"] == "ai.run" && m["run"]["runId"] == rid && m["run"]["status"] != "running").await;
    assert_eq!(awaiting["run"]["status"], "awaitingReview");
    assert_eq!(awaiting["run"]["summary"], "Added a sign-up link under the greeting.");

    // Suggest session: the agent can't accept its own suggestion…
    let refused = fails(&mut s, "accept_run", json!({})).await;
    assert!(refused.starts_with("policy"), "{refused}");
    // …a person does.
    let ack = designer.review("ai.accept", &rid).await;
    assert_eq!(ack["type"], "ack", "{ack}");
    let doc = vangogh.document().await;
    let added = doc["nodes"].as_object().unwrap().values().find(|n| n["text"]["characters"] == "New here? Sign up");
    assert_eq!(added.unwrap()["parent"], vangogh.login.as_str());

    let status = ok(&mut s, "get_run", json!({})).await;
    assert!(status.starts_with(&format!("Run {rid} was applied")), "{status}");
    // Tracked like any AI run: the run log has the steps; history attributes the change to the agent.
    let log: Value = reqwest::get(format!("{}/api/files/{}/runs/{rid}", vangogh.url, vangogh.file_id))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let steps: Vec<&str> = log["steps"].as_array().unwrap().iter().map(|s| s["tool"].as_str().unwrap()).collect();
    assert_eq!(
        steps,
        vec![
            "text_create",
            "node_setStrokeStyle",
            "node_setStrokeStyle",
            "run_lint",
            "find_layers",
            "finish",
            "finish"
        ],
        "run_command steps are recorded as the command they ran"
    );
    let history: Value =
        reqwest::get(format!("{}/api/files/{}/history?node={}&deep=true", vangogh.url, vangogh.file_id, vangogh.login))
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
    let entry = &history["entries"][0];
    assert_eq!(entry["actor"], json!({"type":"agent","runId": rid}), "{history}");
    assert_eq!(entry["run"]["prompt"], "Add a sign-up link under the greeting");
}

#[tokio::test]
async fn scope_violations_are_rejected_by_the_session_and_by_vangogh() {
    let vangogh = VanGogh::start().await;
    let login: vangogh_schema::NodeId = vangogh.login.parse().unwrap();
    // A session limited to the Login screen can't start a run on Home.
    let mut s = mcp(&vangogh, SessionConfig { nodes: vec![login], ..Default::default() }).await;
    let t = fails(&mut s, "start_run", json!({"prompt":"Recolor home","scope":[vangogh.home]})).await;
    assert!(t.starts_with("out_of_scope"), "{t}");

    // A run scoped to Login can't touch Home: vanGogh itself refuses the op.
    let started = ok(&mut s, "start_run", json!({"prompt":"Recolor"})).await;
    let rid = run_id(&started);
    let t = fails(&mut s, "node_setFill", json!({"ids":[vangogh.home], "color":"#FF0000"})).await;
    assert!(t.starts_with("out_of_scope:") && t.contains(&vangogh.home), "{t}");
    let t = fails(&mut s, "node_rename", json!({"id": vangogh.home, "name": "Hacked"})).await;
    assert!(t.starts_with("out_of_scope:"), "{t}");
    // In scope works.
    ok(&mut s, "node_rename", json!({"id": vangogh.welcome, "name": "Greeting"})).await;
    let asked = fails(&mut s, "finish_run", json!({"summary":"Renamed the greeting."})).await;
    assert!(asked.contains("node_setFill") && asked.contains("node_rename"), "{asked}");
    let done = ok(&mut s, "finish_run", json!({"summary":"Renamed the greeting."})).await;
    assert!(done.contains("waiting for review"), "{done}");
    // Nothing reached the live document; the staged rename waits for review.
    let doc = vangogh.document().await;
    assert_eq!(node(&doc, &vangogh.home).unwrap()["name"], "Home");
    assert_eq!(node(&doc, &vangogh.welcome).unwrap()["name"], "Welcome back");
    let mut designer = vangogh.designer().await;
    let drafts = designer.welcome["drafts"].as_array().unwrap().clone();
    assert_eq!(drafts.len(), 1);
    assert_eq!(drafts[0]["runId"], rid.as_str());
    // The welcome names the waiting suggestion; the editor asks for the one it shows.
    designer.send(json!({"type":"ai.preview","clientSeq":1,"runId":rid})).await;
    let shown = designer.until(|m| m["type"] == "ai.preview" || m["type"] == "reject").await;
    let ops = shown["draft"]["ops"].as_array().unwrap_or_else(|| panic!("{shown}"));
    assert!(!ops.is_empty() && ops.iter().all(|op| op["id"] == vangogh.welcome.as_str()), "{shown}");
    // The agent may withdraw it.
    let t = ok(&mut s, "reject_run", json!({})).await;
    assert!(t.contains("rejected"), "{t}");
    designer.until(|m| m["type"] == "ai.run" && m["run"]["runId"] == rid && m["run"]["status"] == "rejected").await;
}

#[tokio::test]
async fn project_asset_lookup_is_read_only_scoped_and_revision_aware() {
    let vangogh = VanGogh::start().await;
    let project = vangogh.state.ws.project_folder(&vangogh.project_id).await.unwrap();
    let dir = project.join("assets");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Mark.txt"), b"private contents").unwrap();
    let before = vangogh.document().await;
    let mut s = mcp(&vangogh, SessionConfig::default()).await;
    let find = "find_project_assets";
    assert!(fails(&mut s, find, json!({})).await.contains("start_run"));
    // A write selection still allows project lookup under the default file read policy.
    ok(&mut s, "start_run", json!({"prompt":"Check logos","scope":[vangogh.login]})).await;
    assert!(fails(&mut s, find, json!({"projectId":"other"})).await.starts_with("invalid_args"));
    let text = ok(&mut s, find, json!({"query":"mark"})).await;
    assert!(!text.contains("private contents") && !text.contains(project.to_str().unwrap()));
    let first: Value = serde_json::from_str(&text).unwrap();
    let mark = &first["assets"][0];
    assert_eq!(mark["path"], "Mark.txt");
    assert_eq!(mark["bytes"], 16);
    std::fs::write(dir.join("Mark.txt"), b"new").unwrap();
    let text = ok(&mut s, find, json!({"query":mark["hash"]})).await;
    let old: Value = serde_json::from_str(&text).unwrap();
    let revision = &old["assets"][0];
    assert_eq!(revision["id"], mark["id"]);
    assert_eq!(revision["hash"], mark["hash"]);
    assert_ne!(revision["currentHash"], mark["hash"]);
    assert_eq!(revision["bytes"], 16);
    ok(&mut s, "finish_run", json!({"summary":"Checked revisions."})).await;
    assert_eq!(vangogh.document().await, before);
}

#[tokio::test]
async fn mixed_external_batch_preserves_draft_and_call_order() {
    use vangogh_mcp::{Backend, backend::ToolCall};

    let vangogh = VanGogh::start().await;
    let mut s = mcp(&vangogh, SessionConfig::default()).await;
    let rid = run_id(&ok(&mut s, "start_run", json!({"prompt":"Test a name"})).await);
    let calls = [
        ToolCall { name: "node_rename".into(), input: json!({"id":vangogh.login,"name":"Fresh"}) },
        ToolCall { name: "find_project_assets".into(), input: json!({}) },
        ToolCall { name: "get_node".into(), input: json!({"id":vangogh.login}) },
    ];
    let batch = HttpBackend::new(&vangogh.url).call_tools(&vangogh.file_id, &rid, &calls).await.unwrap();
    assert_eq!(batch.results.len(), calls.len());
    for (result, call) in batch.results.iter().zip(calls) {
        assert_eq!(result.name, call.name);
        assert!(result.ok, "{}", result.result);
    }
    assert!(batch.results[1].changed.is_empty());
    assert!(batch.results[2].result.contains("Fresh"));
    ok(&mut s, "cancel_run", json!({})).await;
}

#[tokio::test]
async fn read_policy_limits_what_the_agent_sees() {
    let vangogh = VanGogh::start().await;
    vangogh
        .set_policy(json!({"allowApply": true, "maxScope": "file", "confirmDeletesFrom": 10, "readScope": "selection"}))
        .await;
    let login: vangogh_schema::NodeId = vangogh.login.parse().unwrap();
    let mut s = mcp(&vangogh, SessionConfig { nodes: vec![login], ..Default::default() }).await;
    // Outside a run (vangogh-mcp) and inside one (vanGogh) the same rule applies.
    let t = fails(&mut s, "get_node", json!({"id": vangogh.home})).await;
    assert!(t.starts_with("out_of_scope"), "{t}");
    ok(&mut s, "start_run", json!({"prompt":"Look around"})).await;
    let t = fails(&mut s, "get_node", json!({"id": vangogh.home})).await;
    assert!(t.contains("outside what this project lets the AI read"), "{t}");
    assert!(fails(&mut s, "find_project_assets", json!({})).await.starts_with("policy"));
    assert!(ok(&mut s, "get_node", json!({"id": vangogh.welcome})).await.contains("Welcome back"));
    ok(&mut s, "finish_run", json!({"summary":"Looked."})).await;
}

/// Runs used to end at 60 calls here and 200 in vanGogh, and a session at 20 runs.
#[tokio::test]
async fn a_session_works_for_as_long_as_its_task_takes() {
    let vangogh = VanGogh::start().await;
    let mut s = mcp(&vangogh, SessionConfig::default()).await;
    ok(&mut s, "start_run", json!({"prompt":"Rename a lot"})).await;
    for i in 1..=205 {
        ok(&mut s, "node_rename", json!({"id": vangogh.welcome, "name": format!("Greeting {i}")})).await;
    }
    assert!(ok(&mut s, "finish_run", json!({"summary":"Renamed it."})).await.contains("waiting for review"));
    for _ in 0..21 {
        ok(&mut s, "start_run", json!({"prompt":"Look again"})).await;
        ok(&mut s, "finish_run", json!({"summary":"Looked."})).await;
    }
}

#[tokio::test]
async fn apply_sessions_apply_within_the_policy_and_the_gate() {
    let vangogh = VanGogh::start().await;
    let mut s = mcp(&vangogh, SessionConfig { mode: RunMode::Apply, ..Default::default() }).await;
    // Apply mode: committed when the run finishes, as the agent.
    ok(&mut s, "start_run", json!({"prompt":"Rename Home","mode":"apply"})).await;
    ok(&mut s, "node_rename", json!({"id": vangogh.home, "name": "Dashboard"})).await;
    let done = ok(&mut s, "finish_run", json!({"summary":"Renamed Home to Dashboard."})).await;
    assert!(done.contains("was applied"), "{done}");
    assert_eq!(node(&vangogh.document().await, &vangogh.home).unwrap()["name"], "Dashboard");

    // A suggestion waits for a person even in an Apply session: vanGogh refuses the agent's own
    // accept (H1 S14; the run card said "suggestion").
    let rid = run_id(&ok(&mut s, "start_run", json!({"prompt":"Rename Login"})).await);
    ok(&mut s, "node_rename", json!({"id": vangogh.login, "name": "Sign in"})).await;
    ok(&mut s, "finish_run", json!({"summary":"Renamed Login."})).await;
    let t = fails(&mut s, "accept_run", json!({})).await;
    assert!(t.starts_with("policy") && t.contains("a person reviews"), "{t}");
    let mut designer = vangogh.designer().await;
    assert_eq!(designer.review("ai.accept", &rid).await["type"], "ack");
    assert_eq!(node(&vangogh.document().await, &vangogh.login).unwrap()["name"], "Sign in");

    // …but not one past the destructive-change gate (deleting a screen).
    ok(&mut s, "start_run", json!({"prompt":"Remove the dashboard","mode":"apply"})).await;
    ok(&mut s, "node_delete", json!({"ids": [vangogh.home]})).await;
    let done = ok(&mut s, "finish_run", json!({"summary":"Removed the dashboard."})).await;
    assert!(done.contains("explicit accept") && done.contains("Deletes the screen"), "{done}");
    let t = fails(&mut s, "accept_run", json!({})).await;
    assert!(t.starts_with("policy") && t.contains("Deletes the screen"), "{t}");
    assert!(node(&vangogh.document().await, &vangogh.home).is_some(), "nothing deleted");

    // The project can forbid Apply altogether.
    vangogh
        .set_policy(json!({"allowApply": false, "maxScope": "file", "confirmDeletesFrom": 10, "readScope": "file"}))
        .await;
    let t = fails(&mut s, "start_run", json!({"prompt":"x","mode":"apply"})).await;
    assert!(t.starts_with("policy"), "{t}");
}

#[tokio::test]
async fn cancelling_and_disconnecting() {
    let vangogh = VanGogh::start().await;
    let mut designer = vangogh.designer().await;
    let mut s = mcp(&vangogh, SessionConfig::default()).await;
    let rid = run_id(&ok(&mut s, "start_run", json!({"prompt":"Try something"})).await);
    ok(&mut s, "node_rename", json!({"id": vangogh.home, "name": "Maybe"})).await;
    assert!(ok(&mut s, "cancel_run", json!({})).await.contains("cancelled"));
    designer.until(|m| m["type"] == "ai.run" && m["run"]["runId"] == rid && m["run"]["status"] == "cancelled").await;
    assert_eq!(s.active_run(), None);

    // A person stops a run that changed nothing yet: the agent's next call says so.
    let rid = run_id(&ok(&mut s, "start_run", json!({"prompt":"Another try"})).await);
    assert_eq!(designer.review("ai.cancel", &rid).await["type"], "ack");
    let t = fails(&mut s, "node_rename", json!({"id": vangogh.home, "name": "Nope"})).await;
    assert!(t.starts_with("invalid_state") && t.contains("cancelled"), "{t}");
    assert_eq!(s.active_run(), None);

    // A person stops a run with work in it: the work waits for review and the agent hears why.
    let rid = run_id(&ok(&mut s, "start_run", json!({"prompt":"Stopped halfway"})).await);
    ok(&mut s, "node_rename", json!({"id": vangogh.home, "name": "Halfway"})).await;
    assert_eq!(designer.review("ai.cancel", &rid).await["type"], "ack");
    let run =
        designer.until(|m| m["type"] == "ai.run" && m["run"]["runId"] == rid && m["run"]["status"] != "running").await;
    assert_eq!(
        (&run["run"]["status"], &run["run"]["stoppedEarly"]),
        (&json!("awaitingReview"), &json!("stopped by user"))
    );
    let t = fails(&mut s, "node_rename", json!({"id": vangogh.home, "name": "Nope"})).await;
    assert!(t.starts_with("invalid_state") && t.contains("stopped by user"), "{t}");
    assert_eq!(s.active_run(), None);

    // The agent's process ends mid-run, without a word: its work waits for review too.
    let rid = run_id(&ok(&mut s, "start_run", json!({"prompt":"Last try"})).await);
    ok(&mut s, "node_rename", json!({"id": vangogh.home, "name": "Later"})).await;
    drop(s);
    let run =
        designer.until(|m| m["type"] == "ai.run" && m["run"]["runId"] == rid && m["run"]["status"] != "running").await;
    assert_eq!(run["run"]["status"], "awaitingReview");
    assert_eq!(run["run"]["stoppedEarly"], "external agent disconnected");
    assert_eq!(run["run"]["work"]["state"], "partial");
    assert_eq!(node(&vangogh.document().await, &vangogh.home).unwrap()["name"], "Home");
}

/// From nothing to a picture, with no editor and no person: a new project and file, a design, its PNG;
/// then the agent's process dies and a later session goes on with the same suggestion.
#[tokio::test]
async fn an_agent_makes_a_design_saves_its_picture_and_goes_on_later() {
    let vangogh = VanGogh::start().await;
    let out = tempfile::tempdir().unwrap();
    let session = async || {
        let exports = vangogh_mcp::Exports::open(out.path()).unwrap();
        let mut s = McpServer::new(HttpBackend::new(&vangogh.url), SessionConfig::default()).exporting_to(exports);
        let init = json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code"}});
        s.handle(json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":init})).await.unwrap();
        s
    };
    let png = |name: &str| std::fs::read(out.path().join(name)).unwrap();
    let mut s = session().await;
    let made = ok(&mut s, "create_file", json!({"name":"Fern care","newProject":"Plants"})).await;
    let file = made.split_once("(").unwrap().1.split_once(")").unwrap().0.to_string();
    let rid = run_id(&ok(&mut s, "start_run", json!({"prompt":"Design a fern care screen"})).await);
    let t = ok(&mut s, "frame_create", json!({"device":"phone","name":"Fern"})).await;
    let screen = t.split_once("created ").unwrap().1.split([' ', ';', ',', '\n', '.']).next().unwrap().to_string();
    let t = ok(&mut s, "export_file", json!({"name":"fern.png","ids":[screen],"scale":1})).await;
    assert!(t.contains("fern.png") && t.contains(&rid), "{t}");
    let first = png("fern.png");
    assert!(first.starts_with(b"\x89PNG"));
    let t = fails(&mut s, "export_file", json!({"name":"gone.png","ids":["9:99"]})).await;
    assert!(t.contains("9:99") && !out.path().join("gone.png").exists(), "{t}");
    drop(s);

    let mut s = session().await;
    let mut opened = String::new();
    for _ in 0..3000 {
        opened = ok(&mut s, "open_file", json!({"fileId": file})).await;
        if opened.contains(&rid) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(opened.contains(&format!("{rid} “Design a fern care screen”")), "{opened}");
    let on = ok(&mut s, "start_run", json!({"prompt":"Add a title","continues":rid})).await;
    assert!(on.starts_with(&format!("Run {rid} goes on")) && on.contains("name=\"Fern\""), "{opened}\n{on}");
    ok(&mut s, "text_create", json!({"parent":screen,"characters":"Boston fern","x":24,"y":64})).await;
    ok(&mut s, "finish_run", json!({"summary":"A fern care screen."})).await;
    ok(&mut s, "export_file", json!({"name":"fern-2.png","ids":[screen],"scale":1})).await;
    assert_ne!(png("fern-2.png"), first, "with the title");
    let t = fails(&mut s, "export_file", json!({"name":"fern.png","ids":[screen]})).await;
    assert!(t.contains("choose another name") && png("fern.png") == first, "an earlier session's: {t}");
    let runs: Value = reqwest::get(format!("{}/api/files/{file}/runs?agent=claude-code", vangogh.url))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(runs["runs"].as_array().unwrap().len(), 1, "one suggestion: {runs}");
}

#[tokio::test]
async fn resources_read_the_live_design() {
    let vangogh = VanGogh::start().await;
    let mut s = mcp(&vangogh, SessionConfig::default()).await;
    let r = s.handle(json!({"jsonrpc":"2.0","id":3,"method":"resources/list"})).await.unwrap();
    let uris: Vec<String> =
        r["result"]["resources"].as_array().unwrap().iter().map(|r| r["uri"].as_str().unwrap().to_string()).collect();
    let login_uri = format!("vangogh://files/{}/nodes/{}", vangogh.file_id, vangogh.login);
    assert!(uris.contains(&format!("vangogh://files/{}", vangogh.file_id)) && uris.contains(&login_uri), "{uris:?}");
    let r =
        s.handle(json!({"jsonrpc":"2.0","id":4,"method":"resources/read","params":{"uri": login_uri}})).await.unwrap();
    let text = r["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(text.starts_with("<Screen") && text.contains("Welcome back"), "{text}");
}

#[tokio::test]
async fn a_server_without_external_runs_says_so() {
    let vangogh = VanGogh::start_with(false).await;
    let mut s = mcp(&vangogh, SessionConfig::default()).await;
    // Reads work against today's server…
    assert!(ok(&mut s, "list_files", json!({})).await.contains("“Home”"));
    // …runs need the external-run endpoints.
    let t = fails(&mut s, "start_run", json!({"prompt":"x"})).await;
    assert!(t.starts_with("unsupported:") && t.contains("README"), "{t}");
    assert_eq!(s.active_run(), None);
}

#[tokio::test]
async fn an_unreachable_server_is_reported_plainly() {
    let mut s = McpServer::new(HttpBackend::new("http://127.0.0.1:9"), SessionConfig::default());
    s.handle(json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18"}})).await;
    let r =
        s.handle(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_files"}})).await.unwrap();
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(r["result"]["isError"], true);
    assert!(text.starts_with("unreachable: vanGogh isn't reachable at http://127.0.0.1:9"), "{text}");
}

/// The built program, as an MCP client starts it. Its run ends in the background once its connection
/// closes, so a person's editor waits for that.
#[tokio::test]
async fn the_binary_serves_a_session_and_leaves_its_work_for_review() {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let vangogh = VanGogh::start().await;
    let mut designer = vangogh.designer().await;
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_vangogh-mcp"))
        .args(["--server", &vangogh.url, "--file", &vangogh.file_id, "--node", &vangogh.login])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut ask = async |id: u64, method: &str, params: Value| {
        let request = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        stdin.write_all(format!("{request}\n").as_bytes()).await.unwrap();
        let answer: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(answer["id"], id, "{answer}");
        answer["result"].clone()
    };
    let hello =
        json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"2"}});
    assert_eq!(ask(1, "initialize", hello).await["serverInfo"]["name"], "vangogh-mcp");
    let start = json!({"name":"start_run","arguments":{"prompt":"Tidy the login screen"}});
    let started = ask(2, "tools/call", start).await["content"][0]["text"].as_str().unwrap().to_string();
    assert!(started.contains(&format!("You may change: {}", vangogh.login)), "--node scopes the run: {started}");
    let rename = json!({"name":"node_rename","arguments":{"id": vangogh.welcome, "name": "Greeting"}});
    let renamed = ask(3, "tools/call", rename).await;
    assert_eq!(renamed["isError"], false, "{renamed}");

    drop(stdin);
    assert!(child.wait().await.unwrap().success());
    let rid = run_id(&started);
    let ended =
        designer.until(|m| m["type"] == "ai.run" && m["run"]["runId"] == rid && m["run"]["status"] != "running").await;
    assert_eq!(
        (&ended["run"]["status"], &ended["run"]["model"]),
        (&json!("awaitingReview"), &json!("external:claude-code"))
    );
}

#[test]
fn the_binary_refuses_layers_without_a_file() {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_vangogh-mcp")).args(["--node", "1:2"]).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--node needs --file"));
    assert!(out.stdout.is_empty(), "stdout is reserved for the protocol");
}

#[tokio::test]
async fn guidance_reads_follow_the_active_file_and_readable_layer_ids() {
    let v = VanGogh::start().await;
    let mut s = mcp(&v, SessionConfig::default()).await;
    assert!(fails(&mut s, "get_guidance", json!({})).await.contains("start_run"));
    let url = format!("{}/api/projects/{}/guidance", v.url, v.project_id);
    for (text, layers) in [("Home only", v.home.clone()), ("Shared copy", format!("{}, {}", v.login, v.home))] {
        reqwest::Client::new()
            .post(&url)
            .json(&json!({"text":text,"scope":format!("File {} · Layers {layers}",v.file_id)}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
    }
    v.set_policy(json!({"readScope":"selection"})).await;
    let start = ok(&mut s, "start_run", json!({"scope":[v.login],"prompt":"Check copy"})).await;
    let result = ok(&mut s, "get_guidance", json!({})).await;
    for text in [start, result] {
        assert!(text.contains("Shared copy") && text.contains(&v.login), "{text}");
        assert!(!text.contains("Home only") && !text.contains(&v.home), "{text}");
    }
    assert_eq!(ok(&mut s, "get_guidance", json!({"query":v.home})).await, "[]");
    assert!(fails(&mut s, "get_guidance", json!({"file":v.home})).await.contains("invalid_args"));
    ok(&mut s, "finish_run", json!({"summary":"Read the login guidance"})).await;
    assert!(fails(&mut s, "get_guidance", json!({})).await.contains("start_run"));
}

#[tokio::test]
async fn find_fonts_checks_the_server_renderer_in_a_read_only_run() {
    let vangogh = VanGogh::start().await;
    let mut s = mcp(&vangogh, SessionConfig::default()).await;
    assert!(fails(&mut s, "find_fonts", json!({})).await.contains("start_run"));
    ok(&mut s, "start_run", json!({"prompt":"Check fonts"})).await;
    let missing = ok(&mut s, "find_fonts", json!({"family":"VG Absent 9393", "sample":"Hello"})).await;
    let answer: Value = serde_json::from_str(&missing).unwrap();
    assert_eq!(answer["available"], false);
    assert_eq!(answer["drawn"][0]["family"], answer["substitution"]);
    assert!(answer["drawn"][0]["family"].is_string());
    assert!(fails(&mut s, "find_fonts", json!({"family":"Example","weight":1001})).await.contains("weight"));
    ok(&mut s, "finish_run", json!({"summary":"Checked fonts."})).await;
}

#[tokio::test]
async fn layout_promises_measure_the_last_draft_and_keep_failures_open() {
    let app = VanGogh::start().await;
    let mut designer = app.designer().await;
    let shape = |y| json!({"parent":app.home,"x":20,"y":y,"w":220,"h":20});
    designer.exec("shape.createRectangle", shape(20)).await;
    let second = designer.exec("shape.createRectangle", shape(48)).await;
    let mut s = mcp(&app, SessionConfig { mode: RunMode::Apply, ..Default::default() }).await;
    for repair in [false, true] {
        let start = ok(
            &mut s,
            "start_run",
            json!({"prompt":"Align rows and leave an 8 px gap.","mode":"apply","scope":[app.home]}),
        )
        .await;
        let initial = ok(
            &mut s,
            "track_work",
            json!({"id":"rows","expected":"Shared left edges, 8 px apart.",
            "check":{"align":"left","gapY":8,"children":true,"count":2}}),
        )
        .await;
        assert!(initial.contains("Link the resulting layers"), "{initial}");
        let linked = ok(&mut s, "track_work", json!({"id":"rows","targets":[app.home]})).await;
        assert!(linked.contains("Layout passed"), "{linked}");
        let drift =
            ok(&mut s, "run_command", json!({"command":"node.setPosition","args":{"id":second,"x":21,"y":64}})).await;
        assert!(drift.contains("expected 8 px (+16 px)") && drift.contains(&format!("{second} left vs")), "{drift}");
        if repair {
            let corrected =
                ok(&mut s, "run_command", json!({"command":"node.setPosition","args":{"id":second,"x":20,"y":48}}))
                    .await;
            assert!(corrected.contains("Layout passed"), "{corrected}");
        }
        let mut submission = json!({"summary":"Aligned rows."});
        if !repair {
            // The agent's own deliverable is unmet: Finish goes back to it, as often as it is called.
            for _ in 0..2 {
                let refused = fails(&mut s, "finish_run", submission.clone()).await;
                assert!(refused.contains("is not met") && refused.contains("expected 8 px (+16 px)"), "{refused}");
            }
            submission["remaining"] = json!(["The second row is 16 px too low."]);
        }
        let finish = ok(&mut s, "finish_run", submission).await;
        assert_eq!(finish.contains("was applied"), repair, "{finish}");
        if repair {
            assert!(finish.contains("Layout passed"), "{finish}");
        } else {
            assert!(finish.contains("Still open") && finish.contains("expected 8 px (+16 px)"), "{finish}");
            assert!(fails(&mut s, "accept_run", json!({})).await.starts_with("policy"));
            assert_eq!(designer.review("ai.reject", &run_id(&start)).await["type"], "ack");
        }
        let doc = app.document().await;
        assert_eq!(node(&doc, &second).unwrap()["transform"]["f"].as_f64(), Some(48.));
    }
}

/// A declaration with nothing to measure goes straight back to the agent. Whether
/// it adds a check or leaves the deliverable out, the run is not held for a person.
#[tokio::test]
async fn a_declaration_without_a_check_is_returned_and_never_holds_the_run() {
    let app = VanGogh::start().await;
    let mut designer = app.designer().await;
    let shape = |y| json!({"parent":app.home,"x":20,"y":y,"w":220,"h":20});
    let first = designer.exec("shape.createRectangle", shape(20)).await;
    let second = designer.exec("shape.createRectangle", shape(48)).await;
    let mut s = mcp(&app, SessionConfig { mode: RunMode::Apply, ..Default::default() }).await;
    for (fix, y) in [(true, 56), (false, 48)] {
        ok(&mut s, "start_run", json!({"prompt":"Space the rows.","mode":"apply","scope":[app.home]})).await;
        ok(&mut s, "run_command", json!({"command":"node.setPosition","args":{"id":second,"x":20,"y":y}})).await;
        let prose = json!({"id":"rows","expected":"Rows spaced evenly.","targets":[first, second]});
        let refused = fails(&mut s, "track_work", prose).await;
        assert!(refused.contains("Add a check") && refused.contains("gapY"), "{refused}");
        if fix {
            let declared = json!({"id":"rows","expected":"Rows 16 px apart.","targets":[first, second],
                "check":{"align":"left","gapY":16}});
            assert!(ok(&mut s, "track_work", declared).await.contains("Layout passed"));
        }
        let finish = ok(&mut s, "finish_run", json!({"summary":"Spaced the rows."})).await;
        assert!(finish.contains("was applied") && !finish.contains("nverified"), "{finish}");
    }
}

/// Everything the agent can settle goes back to it, and only that: a failed read needs nobody;
/// a lint error is refused as often as it is resubmitted until it is fixed or answered for in
/// kept or remaining; a refused declaration holds finish until it is made again as intended.
#[tokio::test]
async fn finish_returns_what_the_agent_can_settle_and_nothing_else() {
    let app = VanGogh::start().await;
    let mut s = mcp(&app, SessionConfig { mode: RunMode::Apply, ..Default::default() }).await;
    let apply = |prompt: &str| json!({"prompt":prompt,"mode":"apply","scope":[app.home]});

    ok(&mut s, "start_run", apply("Rename Home.")).await;
    fails(&mut s, "get_node", json!({"id":"99:88"})).await;
    ok(&mut s, "node_rename", json!({"id": app.home, "name": "Dashboard"})).await;
    let done = ok(&mut s, "finish_run", json!({"summary":"Renamed Home."})).await;
    assert!(done.contains("was applied"), "a failed read: {done}");

    ok(&mut s, "start_run", apply("Add a hint.")).await;
    let faint = r##"<Text name="Hint" x=24 y=300 size=14 fill="#F4F4F4">Faint</Text>"##;
    ok(&mut s, "markup_apply", json!({"parent":app.home,"markup":faint})).await;
    for _ in 0..2 {
        let refused = fails(&mut s, "finish_run", json!({"summary":"Added a hint."})).await;
        assert!(
            refused.contains("[contrast/text]") && refused.contains("list its layers in kept with why"),
            "{refused}"
        );
    }
    let over = json!({"summary":"Added a hint.","remaining":["The hint is faint on purpose."]});
    let done = ok(&mut s, "finish_run", over).await;
    assert!(!done.contains("was applied"), "a person decides: {done}");

    ok(&mut s, "start_run", apply("Space the rows.")).await;
    let rows = r##"<Frame name="Rows" x=20 y=20 w=200 h=80 layout="vertical" gap=8><Rect w=200 h=20/><Rect w=200 h=20/></Frame>"##;
    let created = ok(&mut s, "markup_apply", json!({"parent":app.home,"markup":rows})).await;
    let frame = created.split("<Frame id=\"").nth(1).unwrap().split('"').next().unwrap().to_string();
    let typo = json!({"id":"rows","expected":"Rows 8 px apart.","targets":[frame],
        "check":{"children":true,"gapY":8,"algin":"left"}});
    fails(&mut s, "track_work", typo).await;
    let refused = fails(&mut s, "finish_run", json!({"summary":"Spaced the rows."})).await;
    assert!(refused.contains("rows · Your declaration was refused"), "{refused}");
    let declared = json!({"id":"rows","expected":"Rows 8 px apart.","targets":[frame],
        "check":{"children":true,"gapY":8,"align":"left"}});
    assert!(ok(&mut s, "track_work", declared).await.contains("Layout passed"));
    let done = ok(&mut s, "finish_run", json!({"summary":"Spaced the rows."})).await;
    assert!(done.contains("was applied"), "{done}");
}

/// A hidden head is the agent's to judge, even where the project raised its rule to error: the
/// write and run_lint name it, Finish applies the run, and the run's review never lists it.
#[tokio::test]
async fn a_hidden_arrowhead_is_feedback_for_the_agent_only() {
    let app = VanGogh::start().await;
    let rules = app.state.ws.project_meta_dir(&app.project_id).await.unwrap().join("config/lint.json");
    std::fs::create_dir_all(rules.parent().unwrap()).unwrap();
    std::fs::write(&rules, r#"{"rules": {"structure/hidden-arrowhead": "error"}}"#).unwrap();
    let mut s = mcp(&app, SessionConfig { mode: RunMode::Apply, ..Default::default() }).await;
    ok(&mut s, "start_run", json!({"prompt":"Connect the peer to the inbox.","mode":"apply","scope":[app.home]})).await;
    let markup = r##"<Rect name="Inbox" x=154 y=18 w=72 h=62 fill="#1460CC"/><Line name="Peer" x1=42 y1=45 x2=190 y2=45 stroke="#1460CC" strokeWeight=3 endCap="arrow"/>"##;
    let created = ok(&mut s, "markup_apply", json!({"parent":app.home,"markup":markup})).await;
    assert!(
        created.contains("structure/hidden-arrowhead") && created.contains("If it is hidden on purpose"),
        "{created}"
    );
    assert!(ok(&mut s, "run_lint", json!({})).await.contains("end arrowhead"));
    let finish = ok(&mut s, "finish_run", json!({"summary":"Connected."})).await;
    assert!(finish.contains("was applied") && !finish.contains("arrowhead"), "{finish}");
    assert!(!ok(&mut s, "get_run", json!({})).await.contains("arrowhead"));
}

#[tokio::test]
async fn stopped_run_and_saved_outcomes_respect_the_new_read_grant() {
    let app = VanGogh::start().await;
    let mut s = mcp(&app, SessionConfig::default()).await;
    let check = json!({"id":"position","expected":"Panels sharing a left edge","check":{"align":"left"},"targets":[app.login,app.home]});
    ok(&mut s, "start_run", json!({"prompt":"Compare screen positions"})).await;
    let feedback = ok(&mut s, "track_work", check.clone()).await;
    assert!(feedback.contains("Layout failed"), "{feedback}");
    ok(&mut s, "finish_run", json!({"summary":"Compared panels.","remaining":["Align the panels."]})).await;
    let before = ok(&mut s, "get_run", json!({})).await;
    assert!(before.contains("left vs") && before.contains("Panels sharing"), "{before}");
    app.set_policy(json!({"readScope":"selection"})).await;
    let after = ok(&mut s, "get_run", json!({})).await;
    assert!(
        !after.contains("left vs") && !after.contains("Panels sharing") && after.contains("read access changed"),
        "{after}"
    );

    ok(&mut s, "start_run", json!({"prompt":"Inspect title","scope":[app.login]})).await;
    app.set_policy(json!({"readScope":"file"})).await;
    assert!(fails(&mut s, "get_node", json!({"id":app.login})).await.contains("policy"));
    assert!(s.active_run().is_none());
    assert!(fails(&mut s, "track_work", check).await.contains("start_run"));
    ok(&mut s, "start_run", json!({"prompt":"Read again"})).await;
    assert!(ok(&mut s, "get_outline", json!({})).await.contains("Welcome back"));
}
