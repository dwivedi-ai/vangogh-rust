//! MCP conformance and session-safety tests against the in-memory backend.

use serde_json::{Value, json};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use vangogh_mcp::backend::{AiPolicy, Decision, MaxScope, ReadScope, RunMode, RunStatus};
use vangogh_mcp::jsonrpc;
use vangogh_mcp::{McpServer, PROTOCOL_VERSIONS, SessionConfig};

#[path = "support/fake.rs"]
mod fake;
use fake::{FakeBackend, Fixture};

type Server = McpServer<Arc<FakeBackend>>;

fn server(config: SessionConfig) -> (Server, Fixture) {
    let (s, _, fx) = server_and_backend(config);
    (s, fx)
}

/// The server and a handle on its backend, to see what reached it.
fn server_and_backend(config: SessionConfig) -> (Server, Arc<FakeBackend>, Fixture) {
    let (backend, fx) = FakeBackend::new();
    let backend = Arc::new(backend);
    (McpServer::new(backend.clone(), config), backend, fx)
}

async fn rpc(s: &mut Server, id: i64, method: &str, params: Value) -> Value {
    s.handle(json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})).await.expect("a response")
}

async fn init(s: &mut Server) -> Value {
    let r = rpc(
        s,
        0,
        "initialize",
        json!({"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"claude-code","version":"2.1"}}),
    )
    .await;
    assert!(s.handle(json!({"jsonrpc":"2.0","method":"notifications/initialized"})).await.is_none());
    r
}

/// Call a tool; returns (text, isError).
async fn call(s: &mut Server, name: &str, args: Value) -> (String, bool) {
    let r = rpc(s, 1, "tools/call", json!({"name": name, "arguments": args})).await;
    assert!(r.get("error").is_none(), "{name}: protocol error {r}");
    let result = &r["result"];
    assert_eq!(result["content"][0]["type"], "text");
    (result["content"][0]["text"].as_str().unwrap().to_string(), result["isError"].as_bool().unwrap())
}

async fn ok(s: &mut Server, name: &str, args: Value) -> String {
    let (text, err) = call(s, name, args).await;
    assert!(!err, "{name} failed: {text}");
    text
}

async fn fails(s: &mut Server, name: &str, args: Value) -> String {
    let (text, err) = call(s, name, args).await;
    assert!(err, "{name} should fail, got: {text}");
    text
}

fn file_config() -> SessionConfig {
    SessionConfig { file: Some("F1".into()), ..Default::default() }
}

// ---- protocol ------------------------------------------------------------------------------

#[tokio::test]
async fn initialize_negotiates_the_version_and_describes_the_server() {
    let (mut s, _) = server(SessionConfig::default());
    let r = init(&mut s).await;
    let res = &r["result"];
    assert_eq!(r["id"], 0);
    assert_eq!(res["protocolVersion"], "2025-06-18");
    assert_eq!(res["serverInfo"]["name"], "vangogh-mcp");
    assert_eq!(res["capabilities"]["tools"], json!({"listChanged": false}));
    assert_eq!(res["capabilities"]["resources"], json!({"subscribe": false, "listChanged": false}));
    assert!(res["capabilities"].get("prompts").is_none());
    assert!(res["instructions"].as_str().unwrap().contains("start_run"));
    // A second initialize is refused.
    let again = rpc(&mut s, 2, "initialize", json!({"protocolVersion":"2025-06-18"})).await;
    assert_eq!(again["error"]["code"], jsonrpc::INVALID_REQUEST);

    for v in PROTOCOL_VERSIONS {
        let (mut s, _) = server(SessionConfig::default());
        let r = rpc(&mut s, 1, "initialize", json!({"protocolVersion": v, "capabilities": {}})).await;
        assert_eq!(r["result"]["protocolVersion"], *v, "a supported version is echoed");
    }
    let (mut s, _) = server(SessionConfig::default());
    let r = rpc(&mut s, 1, "initialize", json!({"protocolVersion":"1999-01-01"})).await;
    assert_eq!(r["result"]["protocolVersion"], PROTOCOL_VERSIONS[0], "unknown → our newest");
    let (mut s, _) = server(SessionConfig::default());
    let r = rpc(&mut s, 1, "initialize", json!({})).await;
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS);
}

#[tokio::test]
async fn requests_before_initialize_are_refused_but_ping_works() {
    let (mut s, _) = server(SessionConfig::default());
    assert_eq!(rpc(&mut s, 1, "ping", json!({})).await["result"], json!({}));
    let r = rpc(&mut s, 2, "tools/list", json!({})).await;
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_REQUEST);
    assert_eq!(r["id"], 2);
}

#[tokio::test]
async fn malformed_input_gets_json_rpc_errors() {
    let (mut s, _) = server(SessionConfig::default());
    init(&mut s).await;
    let parse: Value = serde_json::from_str(&s.handle_line("{not json").await.unwrap()).unwrap();
    assert_eq!(parse["error"]["code"], jsonrpc::PARSE_ERROR);
    assert_eq!(parse["id"], Value::Null);
    assert!(s.handle_line("   ").await.is_none(), "blank lines are ignored");
    let r = s.handle(json!({"jsonrpc":"2.0","id":"x","method":"prompts/list"})).await.unwrap();
    assert_eq!((r["id"].clone(), r["error"]["code"].clone()), (json!("x"), json!(jsonrpc::METHOD_NOT_FOUND)));
    let r = s.handle(json!({"jsonrpc":"2.0","id":3,"method":"tools/list","params":[1]})).await.unwrap();
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS);
    let r = s.handle(json!({"id":4,"method":"ping"})).await.unwrap();
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_REQUEST);
    // Notifications (known or not) and stray responses get no reply.
    assert!(
        s.handle(json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}})).await.is_none()
    );
    assert!(s.handle(json!({"jsonrpc":"2.0","method":"notifications/whatever"})).await.is_none());
    assert!(s.handle(json!({"jsonrpc":"2.0","id":9,"result":{}})).await.is_none());
}

#[tokio::test]
async fn batches_answer_each_request() {
    let (mut s, _) = server(SessionConfig::default());
    init(&mut s).await;
    let r = s
        .handle(json!([
            {"jsonrpc":"2.0","id":1,"method":"ping"},
            {"jsonrpc":"2.0","method":"notifications/initialized"},
            {"jsonrpc":"2.0","id":2,"method":"nope"}
        ]))
        .await
        .unwrap();
    let items = r.as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["result"], json!({}));
    assert_eq!(items[1]["error"]["code"], jsonrpc::METHOD_NOT_FOUND);
    assert!(s.handle(json!([{"jsonrpc":"2.0","method":"notifications/initialized"}])).await.is_none());
    assert_eq!(s.handle(json!([])).await.unwrap()["error"]["code"], jsonrpc::INVALID_REQUEST);
}

#[tokio::test]
async fn tools_list_has_reads_run_control_and_every_command() {
    let (mut s, _) = server(SessionConfig::default());
    init(&mut s).await;
    let r = rpc(&mut s, 1, "tools/list", json!({})).await;
    let tools = r["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    let required = [
        "list_files",
        "open_file",
        "create_file",
        "export_file",
        "get_outline",
        "get_node",
        "get_guidance",
        "get_snapshot",
        "find_layers",
        "find_fonts",
        "find_project_assets",
        "run_lint",
        "generate_code",
        "track_work",
        "start_run",
        "finish_run",
        "get_run",
        "accept_run",
        "reject_run",
        "cancel_run",
        "find_commands",
        "run_command",
    ];
    for fixed in required {
        assert!(names.contains(&fixed), "{fixed}");
    }
    // The core commands are listed; find_commands names every other one (the in-app AI's set).
    let commands = vangogh_commands::Registry::standard().list();
    assert_eq!(names.len(), required.len() + vangogh_ai::tools::CORE_COMMANDS.len());
    let find = tools.iter().find(|t| t["name"] == "find_commands").unwrap()["description"].as_str().unwrap();
    for c in &commands {
        let name = c.name.replace('.', "_");
        let offered = names.contains(&name.as_str()) || find.contains(&name);
        // Commands vanGogh runs itself (screen.addCaptured) are no agent's.
        assert_eq!(offered, !c.system, "{}", c.name);
    }
    for t in tools {
        assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
        assert!(t["description"].as_str().is_some_and(|d| !d.is_empty()));
    }
    // Stable across calls.
    assert_eq!(rpc(&mut s, 2, "tools/list", json!({})).await["result"], r["result"]);
}

#[tokio::test]
async fn tools_call_protocol_errors() {
    let (mut s, _) = server(SessionConfig::default());
    init(&mut s).await;
    let r = rpc(&mut s, 1, "tools/call", json!({"name":"no_such_tool","arguments":{}})).await;
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS);
    assert!(r["error"]["message"].as_str().unwrap().contains("no_such_tool"));
    let r = rpc(&mut s, 2, "tools/call", json!({"arguments":{}})).await;
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS);
    let r = rpc(&mut s, 3, "tools/call", json!({"name":"list_files","arguments":[1]})).await;
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS);
    // No arguments at all is fine.
    let r = rpc(&mut s, 4, "tools/call", json!({"name":"list_files"})).await;
    assert_eq!(r["result"]["isError"], false);
}

// ---- reads & scope -------------------------------------------------------------------------

#[tokio::test]
async fn files_are_listed_and_opened_within_the_session_scope() {
    let (mut s, _) = server(SessionConfig::default());
    init(&mut s).await;
    let list = ok(&mut s, "list_files", json!({})).await;
    assert!(list.contains("F1 “Home”") && list.contains("F2 “Elsewhere”"), "{list}");
    assert!(fails(&mut s, "get_outline", json!({})).await.contains("no file open"));
    let opened = ok(&mut s, "open_file", json!({"fileId":"F1"})).await;
    assert!(opened.contains("<Screen") && opened.contains("name=\"Login\""), "{opened}");
    assert!(ok(&mut s, "list_files", json!({})).await.contains("updated 2026-10-08T00:00:00Z (open)"));
    assert!(fails(&mut s, "open_file", json!({"fileId":"F9"})).await.starts_with("not_found"));

    // --file: only that file, opened automatically.
    let (mut s, _) = server(file_config());
    init(&mut s).await;
    let list = ok(&mut s, "list_files", json!({})).await;
    assert!(list.contains("F1") && !list.contains("F2"), "{list}");
    assert!(ok(&mut s, "get_outline", json!({})).await.contains("Login"));
    assert!(fails(&mut s, "open_file", json!({"fileId":"F2"})).await.starts_with("out_of_scope"));

    // --project.
    let (mut s, _) = server(SessionConfig { project: Some("P2".into()), ..Default::default() });
    init(&mut s).await;
    let list = ok(&mut s, "list_files", json!({})).await;
    assert!(list.contains("F2") && !list.contains("F1"), "{list}");
}

#[tokio::test]
async fn reads_outside_a_run_use_the_live_document() {
    let (mut s, backend, fx) = server_and_backend(file_config());
    init(&mut s).await;
    let outline = ok(&mut s, "get_outline", json!({"root": fx.login.to_string()})).await;
    assert!(outline.starts_with("<Screen") && outline.contains("Welcome"), "{outline}");
    let shallow = ok(&mut s, "get_outline", json!({"depth": 1})).await;
    assert!(shallow.contains("Page 1") && !shallow.contains("Welcome"), "{shallow}");
    let next = ok(&mut s, "get_outline", json!({"root":fx.page, "offset":1})).await;
    assert!(next.contains("Home") && !next.contains("Login"), "{next}");
    assert!(fails(&mut s, "get_outline", json!({"root":fx.page,"offset":2})).await.starts_with("invalid_args"));
    let node: Value =
        serde_json::from_str(&ok(&mut s, "get_node", json!({"id": fx.welcome.to_string()})).await).unwrap();
    assert_eq!(node["text"]["characters"], "Welcome");
    assert!(fails(&mut s, "get_node", json!({"id":fx.welcome,"offset":1})).await.starts_with("invalid_args"));
    assert!(fails(&mut s, "get_node", json!({"id":fx.welcome,"revision":"old"})).await.starts_with("stale"));
    let found = ok(&mut s, "find_layers", json!({"name":"home"})).await;
    assert_eq!(found, format!("{} screen “Home” in “Page 1” ({})", fx.home, fx.page));
    assert_eq!(ok(&mut s, "find_layers", json!({"text":"nothing like it"})).await, "no layers match");
    assert!(fails(&mut s, "get_node", json!({"id":"9:99"})).await.starts_with("not_found"));
    assert!(fails(&mut s, "get_node", json!({"id":"nope"})).await.starts_with("invalid_args"));
    assert!(fails(&mut s, "get_node", json!({})).await.starts_with("invalid_args"));
    assert!(fails(&mut s, "get_outline", json!({"root":"9:99"})).await.starts_with("not_found"));
    assert!(fails(&mut s, "get_outline", json!({"depth":-1})).await.starts_with("invalid_args"));
    assert!(fails(&mut s, "find_layers", json!({"kind":"spaceship"})).await.starts_with("invalid_args"));
    assert!(backend.state.lock().unwrap().calls.is_empty(), "reads outside a run never touch a run");
}

#[tokio::test]
async fn outline_revisions_do_not_grant_access_after_a_policy_change() {
    let (_, fx) = server(file_config());
    let (mut s, backend, _) = server_and_backend(SessionConfig { nodes: vec![fx.login], ..file_config() });
    init(&mut s).await;
    let mut args = json!({"view":"compare","roots":[fx.login,fx.home]});
    let report = ok(&mut s, "get_outline", args.clone()).await;
    assert!(report.contains("Login") && report.contains("Home"));
    let revision = report.lines().next().unwrap().strip_prefix("revision ").unwrap();
    args["ifRevision"] = json!(revision);
    assert_eq!(ok(&mut s, "get_outline", args.clone()).await, format!("unchanged {revision}"));
    backend.set_policy("P1", AiPolicy { read_scope: ReadScope::Selection, ..Default::default() });
    let refused = fails(&mut s, "get_outline", args).await;
    assert!(refused.starts_with("out_of_scope") && !refused.contains("Home"));
    let map = ok(&mut s, "get_outline", json!({"view":"map"})).await;
    assert!(map.contains("Login") && !map.contains("Home") && !map.contains("Page 1"));
}

#[tokio::test]
async fn reads_follow_the_projects_read_policy() {
    // readScope "selection" without session layers: nothing may be read.
    let (mut s, backend, fx) = server_and_backend(file_config());
    backend.set_policy("P1", AiPolicy { read_scope: ReadScope::Selection, ..Default::default() });
    init(&mut s).await;
    assert!(fails(&mut s, "get_outline", json!({})).await.starts_with("policy"));

    // With session layers, only those.
    let (mut s, backend, _) = server_and_backend(SessionConfig { nodes: vec![fx.login], ..file_config() });
    backend.set_policy("P1", AiPolicy { read_scope: ReadScope::Selection, ..Default::default() });
    init(&mut s).await;
    assert!(ok(&mut s, "get_outline", json!({})).await.starts_with("<Screen"));
    assert!(ok(&mut s, "get_node", json!({"id": fx.welcome.to_string()})).await.contains("Welcome"));
    assert!(fails(&mut s, "get_node", json!({"id": fx.home.to_string()})).await.starts_with("out_of_scope"));
    assert!(fails(&mut s, "get_outline", json!({"root": fx.page.to_string()})).await.starts_with("out_of_scope"));
    let found = ok(&mut s, "find_layers", json!({"kind":"screen"})).await;
    assert!(found.contains("Login") && !found.contains("Home"), "{found}");
    assert!(fails(&mut s, "find_layers", json!({"within": fx.home.to_string()})).await.starts_with("out_of_scope"));

    // "pages": the pages of the session layers.
    let (mut s, backend, _) = server_and_backend(SessionConfig { nodes: vec![fx.welcome], ..file_config() });
    backend.set_policy("P1", AiPolicy { read_scope: ReadScope::Pages, ..Default::default() });
    init(&mut s).await;
    assert!(ok(&mut s, "get_node", json!({"id": fx.home.to_string()})).await.contains("Home"));
}

// ---- runs ----------------------------------------------------------------------------------

#[tokio::test]
async fn design_tools_need_a_run() {
    let (mut s, backend, fx) = server_and_backend(file_config());
    init(&mut s).await;
    for name in ["get_guidance", "get_snapshot", "find_project_assets", "find_fonts", "track_work", "run_command"] {
        assert!(fails(&mut s, name, json!({})).await.contains("start_run"), "{name}");
    }
    let text = fails(&mut s, "node_setFill", json!({"ids":[fx.login.to_string()],"color":"#FF0000"})).await;
    assert!(text.contains("start_run"), "{text}");
    assert!(backend.state.lock().unwrap().calls.is_empty());
}

#[tokio::test]
async fn a_run_stages_calls_and_finishes_for_review() {
    let (mut s, backend, fx) = server_and_backend(file_config());
    init(&mut s).await;
    let started = ok(&mut s, "start_run", json!({"prompt":"Make the login screen friendlier"})).await;
    assert!(started.starts_with("Run R1 started on “Home”"), "{started}");
    assert!(started.contains("Mode: suggest") && started.contains("You may change: the whole file"), "{started}");
    assert!(started.contains("<design>"), "the design context is included");
    assert_eq!(s.active_run(), Some("R1"));
    {
        let st = backend.state.lock().unwrap();
        let (file, req) = &st.started[0];
        assert_eq!(file, "F1");
        assert_eq!(req.agent.name, "claude-code", "the MCP client is the agent");
        assert_eq!(req.agent.version.as_deref(), Some("2.1"));
        assert_eq!(req.mode, Some(RunMode::Suggest));
    }
    let args = json!({"parent": fx.login.to_string(), "characters": "Hi"});
    assert_eq!(ok(&mut s, "text_create", args.clone()).await, "ok: text_create");
    // Reads inside a run go to the run (they see its draft).
    assert_eq!(ok(&mut s, "get_outline", json!({})).await, "ok: get_outline");
    {
        let st = backend.state.lock().unwrap();
        assert_eq!(st.calls.len(), 2);
        assert_eq!((st.calls[0].1.name.as_str(), &st.calls[0].1.input), ("text_create", &args));
        assert_eq!(st.calls[1].1.name, "get_outline");
    }
    assert!(fails(&mut s, "start_run", json!({"prompt":"another"})).await.contains("in progress"));
    assert!(fails(&mut s, "finish_run", json!({"summary":"  "})).await.starts_with("invalid_args"));
    let done = ok(&mut s, "finish_run", json!({"summary":"Added a greeting."})).await;
    assert_eq!(done, "Run R1 is waiting for review in vanGogh.");
    assert_eq!(s.active_run(), None);
    assert!(fails(&mut s, "finish_run", json!({"summary":"again"})).await.starts_with("invalid_state"));
    assert!(fails(&mut s, "text_create", args).await.contains("start_run"));
    let status = ok(&mut s, "get_run", json!({})).await;
    assert!(status.contains("\"status\": \"awaitingReview\"") && status.contains("Added a greeting."), "{status}");
}

/// The agent hears of a person's Stop only from its next call. A new run then starts, and the old
/// one is left to the person.
#[tokio::test]
async fn a_run_a_person_stopped_does_not_block_the_next_one() {
    let (mut s, backend, _) = server_and_backend(file_config());
    init(&mut s).await;
    ok(&mut s, "start_run", json!({"prompt":"Draw"})).await;
    backend.state.lock().unwrap().runs.get_mut("R1").unwrap().1.status = RunStatus::AwaitingReview;
    ok(&mut s, "start_run", json!({"prompt":"Draw again"})).await;
    assert_eq!(s.active_run(), Some("R2"));
    assert!(backend.state.lock().unwrap().reviews.is_empty());
    assert_eq!(*backend.closed.lock().unwrap(), ["R1"]);
}

#[tokio::test]
async fn a_snapshot_comes_back_as_mcp_image_content() {
    // P2.1.3: the server answers get_snapshot with a PNG; the agent sees it as an image.
    let (mut s, fx) = server(file_config());
    init(&mut s).await;
    let args = json!({"node": fx.login.to_string()});
    assert!(fails(&mut s, "get_snapshot", args.clone()).await.contains("start_run"), "rendered on the server");
    ok(&mut s, "start_run", json!({"prompt":"Look"})).await;
    let r = rpc(&mut s, 1, "tools/call", json!({"name": "get_snapshot", "arguments": args})).await;
    let content = &r["result"]["content"];
    assert_eq!((content[0]["type"].as_str(), content[0]["mimeType"].as_str()), (Some("image"), Some("image/png")));
    assert_eq!(content[1]["text"], "ok: get_snapshot");
}

#[tokio::test]
async fn start_run_checks_arguments_mode_policy_and_scope() {
    let (mut s, backend, fx) = server_and_backend(SessionConfig { nodes: vec![fx_login()], ..file_config() });
    init(&mut s).await;
    assert!(fails(&mut s, "start_run", json!({})).await.starts_with("invalid_args"));
    assert!(fails(&mut s, "start_run", json!({"prompt":"x","mode":"yolo"})).await.starts_with("invalid_args"));
    assert!(fails(&mut s, "start_run", json!({"prompt":"x","scope":"1:2"})).await.starts_with("invalid_args"));
    assert!(fails(&mut s, "start_run", json!({"prompt":"x","scope":["oops"]})).await.starts_with("invalid_args"));
    assert!(fails(&mut s, "start_run", json!({"prompt":"x","scope":["9:99"]})).await.starts_with("not_found"));
    // Suggest-only session: no Apply.
    let t = fails(&mut s, "start_run", json!({"prompt":"x","mode":"apply"})).await;
    assert!(t.starts_with("policy") && t.contains("--mode apply"), "{t}");
    // Outside the session's layers.
    let t = fails(&mut s, "start_run", json!({"prompt":"x","scope":[fx.home.to_string()]})).await;
    assert!(t.starts_with("out_of_scope") && t.contains(&fx.home.to_string()), "{t}");
    assert!(backend.state.lock().unwrap().started.is_empty(), "nothing reached vanGogh");
    // Inside: a layer within the session's subtree is fine; no scope = the session's layers.
    ok(&mut s, "start_run", json!({"prompt":"x","scope":[fx.welcome.to_string()]})).await;
    ok(&mut s, "cancel_run", json!({})).await;
    let started = ok(&mut s, "start_run", json!({"prompt":"y"})).await;
    assert!(started.contains(&format!("You may change: {}", fx.login)), "{started}");
    assert_eq!(backend.state.lock().unwrap().started[1].1.scope, vec![fx.login]);
}

/// The fixture's ids are deterministic; this is the Login screen's.
fn fx_login() -> vangogh_schema::NodeId {
    fake::fixture_document().1.login
}

#[tokio::test]
async fn new_files_stay_inside_the_session() {
    let (mut s, backend, _) = server_and_backend(SessionConfig::default());
    init(&mut s).await;
    let t = fails(&mut s, "create_file", json!({"name":"Fern"})).await;
    assert!(t.starts_with("invalid_args") && t.contains("P1 “Project”") && t.contains("P2"), "{t}");
    assert!(fails(&mut s, "create_file", json!({"project":"P1"})).await.contains("name is required"));
    let both = json!({"name":"Fern","project":"P1","newProject":"Plants"});
    assert!(fails(&mut s, "create_file", both).await.starts_with("invalid_args"));
    let t = ok(&mut s, "create_file", json!({"name":"Fern","newProject":"Plants"})).await;
    assert!(t.contains("Created “Fern” (F3) in project P3") && t.contains("Opened") && t.contains("Page 1"), "{t}");
    ok(&mut s, "start_run", json!({"prompt":"Draw a fern"})).await;
    assert_eq!(backend.state.lock().unwrap().started[0].0, "F3", "it is open");
    assert!(fails(&mut s, "create_file", json!({"name":"x","project":"P1"})).await.starts_with("invalid_state"));

    // A project that limits what its AI reads refuses the overview, not the file.
    let (mut s, backend, _) = server_and_backend(SessionConfig::default());
    init(&mut s).await;
    backend.set_policy("P2", AiPolicy { read_scope: ReadScope::Selection, ..Default::default() });
    let t = ok(&mut s, "create_file", json!({"name":"Fern","project":"P2"})).await;
    assert!(t.contains("Created “Fern” (F3)") && t.contains("policy"), "{t}");
    assert!(fails(&mut s, "open_file", json!({"fileId":"F3"})).await.starts_with("policy"));
    ok(&mut s, "start_run", json!({"prompt":"Draw a fern","scope":["0:1"]})).await;
    assert_eq!(backend.state.lock().unwrap().started[0].0, "F3", "it is open all the same");

    // --project: only there, and it needn't be said.
    let (mut s, backend, _) = server_and_backend(SessionConfig { project: Some("P2".into()), ..Default::default() });
    init(&mut s).await;
    for out in [json!({"name":"x","project":"P1"}), json!({"name":"x","newProject":"New"})] {
        assert!(fails(&mut s, "create_file", out).await.starts_with("out_of_scope"));
    }
    ok(&mut s, "create_file", json!({"name":"Fern"})).await;
    let made = backend.state.lock().unwrap().files.last().unwrap().clone();
    assert_eq!((made.project_id.as_str(), made.name.as_str()), ("P2", "Fern"));

    // --file: neither offered nor possible.
    let (mut s, backend, _) = server_and_backend(file_config());
    init(&mut s).await;
    let r = rpc(&mut s, 1, "tools/list", json!({})).await;
    assert!(r["result"]["tools"].as_array().unwrap().iter().all(|t| t["name"] != "create_file"));
    assert!(fails(&mut s, "create_file", json!({"name":"x","project":"P1"})).await.starts_with("out_of_scope"));
    assert_eq!(backend.state.lock().unwrap().files.len(), 2);
}

#[tokio::test]
async fn pictures_need_a_folder_and_stay_inside_the_session() {
    use vangogh_mcp::{Exports, backend::ExportFormat};
    let dir = tempfile::tempdir().unwrap();
    let (mut s, backend, fx) = server_and_backend(SessionConfig { nodes: vec![fx_login()], ..file_config() });
    init(&mut s).await;
    let login = json!({"name":"login.png","ids":[fx.login.to_string()]});
    let t = fails(&mut s, "export_file", login.clone()).await;
    assert!(t.starts_with("policy") && t.contains("--exports"), "{t}");

    let mut s = s.exporting_to(Exports::open(dir.path()).unwrap());
    let t = ok(&mut s, "export_file", login.clone()).await;
    let path = dir.path().canonicalize().unwrap().join("login.png");
    assert!(t.contains(path.to_str().unwrap()) && t.contains("as it is now"), "{t}");
    assert_eq!(std::fs::read(&path).unwrap(), b"Png");
    for (args, code) in [
        (json!({"name":"../login.png","ids":[fx.login.to_string()]}), "invalid_args"),
        (json!({"name":"login.svg","ids":[fx.login.to_string()]}), "invalid_args"),
        (json!({"name":"a.png","ids":[]}), "invalid_args"),
        (json!({"name":"a.png","ids":["x"]}), "invalid_args"),
        (json!({"name":"home.png","ids":[fx.home.to_string()]}), "out_of_scope"),
        (json!({"name":"a.png","ids":[fx.login.to_string()],"runId":"R9"}), "not_found"),
    ] {
        let t = fails(&mut s, "export_file", args.clone()).await;
        assert!(t.starts_with(code), "{args}: {t}");
    }
    // Its own run, while it works and while it waits for review; then the design again.
    ok(&mut s, "start_run", json!({"prompt":"Red"})).await;
    ok(&mut s, "export_file", login.clone()).await;
    ok(&mut s, "node_setFill", json!({"ids":[fx.login.to_string()],"color":"#FF0000"})).await;
    ok(&mut s, "finish_run", json!({"summary":"Red."})).await;
    ok(&mut s, "export_file", json!({"name":"login.pdf","ids":[fx.login.to_string()]})).await;
    ok(&mut s, "reject_run", json!({})).await;
    ok(&mut s, "export_file", json!({"name":"login.jpg","ids":[fx.login.to_string()],"scale":1})).await;
    let st = backend.state.lock().unwrap();
    let sent: Vec<_> = st.exported.iter().map(|(_, e)| (e.run.as_deref(), e.format, e.scale)).collect();
    let (png, pdf, jpg) = (ExportFormat::Png, ExportFormat::Pdf, ExportFormat::Jpg);
    assert_eq!(sent, [(None, png, 2.0), (Some("R1"), png, 2.0), (Some("R1"), pdf, 2.0), (None, jpg, 1.0)]);
}

#[tokio::test]
async fn an_agent_goes_on_with_its_suggestion_in_a_later_session() {
    let (mut s, backend, fx) = server_and_backend(SessionConfig { file: None, ..file_config() });
    init(&mut s).await;
    ok(&mut s, "open_file", json!({"fileId":"F1"})).await;
    for (prompt, scope) in [("Red", json!([fx.login.to_string()])), ("Blue", json!([]))] {
        ok(&mut s, "start_run", json!({"prompt":prompt,"scope":scope})).await;
        ok(&mut s, "node_setFill", json!({"ids":[fx.login.to_string()],"color":"#FF0000"})).await;
        ok(&mut s, "finish_run", json!({"summary":prompt})).await;
    }
    drop(s);

    let mut s = McpServer::new(backend.clone(), SessionConfig::default());
    init(&mut s).await;
    let opened = ok(&mut s, "open_file", json!({"fileId":"F1"})).await;
    assert!(opened.contains("continues") && opened.contains("R1 “Red” (1 steps)") && opened.contains("R2"), "{opened}");
    // A session that can't open files hears of it when it starts.
    let fresh = ok(&mut s, "start_run", json!({"prompt":"Green"})).await;
    assert!(fresh.starts_with("Run R3 started") && fresh.contains("R1 “Red”"), "{fresh}");
    ok(&mut s, "cancel_run", json!({})).await;
    let on = ok(&mut s, "start_run", json!({"prompt":"Redder","continues":"R1"})).await;
    assert!(on.starts_with("Run R1 goes on in") && on.contains(&format!("You may change: {}", fx.login)), "{on}");
    let sent = backend.state.lock().unwrap().started.last().unwrap().1.clone();
    assert_eq!((sent.continues.as_deref(), sent.mode, sent.scope.len()), (Some("R1"), None, 0), "the run has its own");
    assert!(ok(&mut s, "finish_run", json!({"summary":"Redder."})).await.contains("R1"));

    // A session on some layers can't take on a run that reaches further.
    let locked = SessionConfig { nodes: vec![fx.login], ..file_config() };
    let mut s = McpServer::new(backend.clone(), locked);
    init(&mut s).await;
    let t = fails(&mut s, "start_run", json!({"prompt":"x","continues":"R2"})).await;
    assert!(t.starts_with("out_of_scope") && t.contains("whole file"), "{t}");
    ok(&mut s, "start_run", json!({"prompt":"x","continues":"R1"})).await;
    let mut s = McpServer::new(backend.clone(), SessionConfig { nodes: vec![fx.home], ..file_config() });
    init(&mut s).await;
    assert!(fails(&mut s, "start_run", json!({"prompt":"x","continues":"R1"})).await.starts_with("out_of_scope"));
    assert!(fails(&mut s, "start_run", json!({"prompt":"x","continues":"R9"})).await.starts_with("not_found"));
}

#[tokio::test]
async fn apply_mode_needs_the_session_and_the_project_policy() {
    let apply = SessionConfig { mode: RunMode::Apply, ..file_config() };
    let (mut s, backend, _) = server_and_backend(apply.clone());
    backend.set_policy("P1", AiPolicy { allow_apply: false, ..Default::default() });
    init(&mut s).await;
    assert!(fails(&mut s, "start_run", json!({"prompt":"x","mode":"apply"})).await.starts_with("policy"));
    // maxScope "selection": whole-file runs are refused.
    let (mut s, backend, fx) = server_and_backend(apply);
    backend.set_policy("P1", AiPolicy { max_scope: MaxScope::Selection, ..Default::default() });
    init(&mut s).await;
    assert!(fails(&mut s, "start_run", json!({"prompt":"x"})).await.starts_with("policy"));
    ok(&mut s, "start_run", json!({"prompt":"x","mode":"apply","scope":[fx.login.to_string()]})).await;
    ok(&mut s, "node_setFill", json!({"ids":[fx.login.to_string()],"color":"#FF0000"})).await;
    let done = ok(&mut s, "finish_run", json!({"summary":"Red."})).await;
    assert_eq!(done, "Run R1 was applied to the design (one undoable step).");
}

#[tokio::test]
async fn a_run_the_server_stops_ends_the_session_run() {
    let (mut s, backend, fx) = server_and_backend(file_config());
    backend.state.lock().unwrap().stopped_after = Some(1);
    init(&mut s).await;
    ok(&mut s, "start_run", json!({"prompt":"x"})).await;
    let fill = json!({"ids":[fx.login.to_string()],"color":"#FF0000"});
    ok(&mut s, "node_setFill", fill.clone()).await;
    let t = fails(&mut s, "node_setFill", fill.clone()).await;
    assert!(t.contains("The run has stopped (awaitingReview): Stopped."), "{t}");
    assert!(t.contains("waiting for review"), "{t}");
    assert_eq!(s.active_run(), None);
    assert!(fails(&mut s, "node_setFill", fill).await.contains("start_run"));
}

#[tokio::test]
async fn agents_cannot_accept_their_own_suggestions_in_suggest_sessions() {
    let (mut s, backend, fx) = server_and_backend(file_config());
    init(&mut s).await;
    assert!(fails(&mut s, "accept_run", json!({})).await.starts_with("not_found"));
    ok(&mut s, "start_run", json!({"prompt":"x"})).await;
    ok(&mut s, "node_setFill", json!({"ids":[fx.login.to_string()],"color":"#FF0000"})).await;
    ok(&mut s, "finish_run", json!({"summary":"Red."})).await;
    let t = fails(&mut s, "accept_run", json!({"runId":"R1"})).await;
    assert!(t.starts_with("policy") && t.contains("a person"), "{t}");
    assert!(fails(&mut s, "reject_run", json!({"runId":"R1","only":[]})).await.starts_with("invalid_args"));
    assert!(fails(&mut s, "reject_run", json!({"runId":"R1","only":[{"id":"x"}]})).await.starts_with("invalid_args"));
    assert!(
        fails(&mut s, "reject_run", json!({"runId":"R1","only":[{"id":"1:2","paths":[3]}]}))
            .await
            .starts_with("invalid_args")
    );
    // Withdrawing is always fine.
    let only = json!([{"id": fx.login.to_string(), "paths": ["fills"]}]);
    assert_eq!(ok(&mut s, "reject_run", json!({"only": only})).await, "Run R1 was rejected; nothing was applied.");
    let st = backend.state.lock().unwrap();
    assert_eq!(st.reviews, vec![("R1".to_string(), Decision::Reject, Some(only))]);
}

#[tokio::test]
async fn apply_sessions_accept_their_suggestions_except_gated_ones() {
    let (mut s, backend, fx) = server_and_backend(SessionConfig { mode: RunMode::Apply, ..file_config() });
    init(&mut s).await;
    let fill = json!({"ids":[fx.login.to_string()],"color":"#FF0000"});
    ok(&mut s, "start_run", json!({"prompt":"x"})).await;
    // Not finished yet.
    assert!(fails(&mut s, "accept_run", json!({})).await.starts_with("invalid_state"));
    ok(&mut s, "node_setFill", fill.clone()).await;
    ok(&mut s, "finish_run", json!({"summary":"Red."})).await;
    assert_eq!(ok(&mut s, "accept_run", json!({})).await, "Run R1 was applied to the design (one undoable step).");

    // Destructive-change gate: only a person may accept.
    backend.state.lock().unwrap().gate = Some("Deletes the screen “Home”".into());
    ok(&mut s, "start_run", json!({"prompt":"delete home"})).await;
    ok(&mut s, "node_delete", json!({"ids":[fx.home.to_string()]})).await;
    let done = ok(&mut s, "finish_run", json!({"summary":"Removed Home."})).await;
    assert!(done.contains("explicit accept (Deletes the screen “Home”)"), "{done}");
    let t = fails(&mut s, "accept_run", json!({"runId":"R2"})).await;
    assert!(t.starts_with("policy") && t.contains("Deletes the screen"), "{t}");

    // Policy turned off afterwards: accepting stops too.
    backend.state.lock().unwrap().gate = None;
    ok(&mut s, "start_run", json!({"prompt":"x"})).await;
    ok(&mut s, "node_setFill", fill).await;
    ok(&mut s, "finish_run", json!({"summary":"Red."})).await;
    backend.set_policy("P1", AiPolicy { allow_apply: false, ..Default::default() });
    assert!(fails(&mut s, "accept_run", json!({})).await.starts_with("policy"));
    // Someone else's run: no.
    assert!(fails(&mut s, "get_run", json!({"runId":"R77"})).await.starts_with("not_found"));
}

#[tokio::test]
async fn cancel_ends_the_active_run() {
    let (mut s, _) = server(file_config());
    init(&mut s).await;
    ok(&mut s, "start_run", json!({"prompt":"x"})).await;
    assert!(fails(&mut s, "cancel_run", json!({"only":[{"id":"1:1"}]})).await.starts_with("invalid_args"));
    assert_eq!(ok(&mut s, "cancel_run", json!({})).await, "Run R1 was cancelled; nothing was applied.");
    assert_eq!(s.active_run(), None);
    assert!(fails(&mut s, "cancel_run", json!({})).await.starts_with("invalid_state"));
    ok(&mut s, "start_run", json!({"prompt":"again"})).await;
}

#[tokio::test]
async fn an_unreachable_vangogh_gives_clear_tool_errors() {
    let (mut s, backend, _) = server_and_backend(file_config());
    backend.set_reachable(false);
    init(&mut s).await;
    // The tool list still works (built-in registry), so the client can connect first.
    let tools = rpc(&mut s, 1, "tools/list", json!({})).await;
    assert!(tools["result"]["tools"].as_array().unwrap().len() > 11);
    let t = fails(&mut s, "list_files", json!({})).await;
    assert!(t.starts_with("unreachable"), "{t}");
    let r = rpc(&mut s, 2, "resources/list", json!({})).await;
    assert_eq!(r["error"]["code"], jsonrpc::INTERNAL_ERROR);
    backend.set_reachable(true);
    ok(&mut s, "list_files", json!({})).await;
}

// ---- resources -----------------------------------------------------------------------------

#[tokio::test]
async fn resources_list_files_pages_and_screens() {
    let (mut s, fx) = server(file_config());
    init(&mut s).await;
    let r = rpc(&mut s, 1, "resources/list", json!({})).await;
    let uris: Vec<&str> =
        r["result"]["resources"].as_array().unwrap().iter().map(|r| r["uri"].as_str().unwrap()).collect();
    assert_eq!(
        uris,
        vec![
            "vangogh://files".to_string(),
            "vangogh://files/F1".to_string(),
            format!("vangogh://files/F1/nodes/{}", fx.page),
            format!("vangogh://files/F1/nodes/{}", fx.login),
            format!("vangogh://files/F1/nodes/{}", fx.home),
        ]
    );
    let t = rpc(&mut s, 2, "resources/templates/list", json!({})).await;
    assert_eq!(t["result"]["resourceTemplates"].as_array().unwrap().len(), 2);

    let read = |uri: String| json!({"uri": uri});
    let r = rpc(&mut s, 3, "resources/read", read("vangogh://files".into())).await;
    let files: Value = serde_json::from_str(r["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(files.as_array().unwrap().len(), 1);
    assert_eq!(r["result"]["contents"][0]["mimeType"], "application/json");
    let r = rpc(&mut s, 4, "resources/read", read("vangogh://files/F1".into())).await;
    assert!(r["result"]["contents"][0]["text"].as_str().unwrap().contains("name=\"Home\""));
    let r = rpc(&mut s, 5, "resources/read", read(format!("vangogh://files/F1/nodes/{}", fx.login))).await;
    let text = r["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(text.starts_with("<Screen") && text.contains("Welcome"), "{text}");
    assert_eq!(r["result"]["contents"][0]["uri"], format!("vangogh://files/F1/nodes/{}", fx.login));

    for (uri, code) in [
        ("https://example.com", jsonrpc::RESOURCE_NOT_FOUND),
        ("vangogh://elsewhere", jsonrpc::RESOURCE_NOT_FOUND),
        ("vangogh://files/F9", jsonrpc::RESOURCE_NOT_FOUND),
        ("vangogh://files/F1/nodes/9:99", jsonrpc::RESOURCE_NOT_FOUND),
        ("vangogh://files/F1/nodes/zzz", jsonrpc::RESOURCE_NOT_FOUND),
        ("vangogh://files/F2", jsonrpc::INVALID_PARAMS),
    ] {
        let r = rpc(&mut s, 6, "resources/read", read(uri.into())).await;
        assert_eq!(r["error"]["code"], code, "{uri}: {r}");
    }
    let r = rpc(&mut s, 7, "resources/read", json!({})).await;
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS);
}

#[tokio::test]
async fn resources_follow_the_read_policy() {
    let (mut s, backend, fx) = server_and_backend(SessionConfig { nodes: vec![fx_login()], ..file_config() });
    backend.set_policy("P1", AiPolicy { read_scope: ReadScope::Selection, ..Default::default() });
    init(&mut s).await;
    let r = rpc(&mut s, 1, "resources/list", json!({})).await;
    let uris: Vec<String> =
        r["result"]["resources"].as_array().unwrap().iter().map(|r| r["uri"].as_str().unwrap().to_string()).collect();
    assert!(uris.contains(&format!("vangogh://files/F1/nodes/{}", fx.login)));
    assert!(!uris.contains(&format!("vangogh://files/F1/nodes/{}", fx.home)));
    let r = rpc(&mut s, 2, "resources/read", json!({"uri": format!("vangogh://files/F1/nodes/{}", fx.home)})).await;
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS);
    let r = rpc(&mut s, 3, "resources/read", json!({"uri": "vangogh://files/F1"})).await;
    let text = r["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(text.starts_with("<Screen") && !text.contains("\"Home\""), "{text}");
}

// ---- stdio transport -----------------------------------------------------------------------

async fn over_stdio(config: SessionConfig, lines: &[Value]) -> (Vec<Value>, Arc<FakeBackend>) {
    let backend = Arc::new(FakeBackend::new().0);
    let server = McpServer::new(backend.clone(), config);
    let (client, server_io) = tokio::io::duplex(1 << 16);
    let (server_read, server_write) = tokio::io::split(server_io);
    let task = tokio::spawn(server.serve(BufReader::new(server_read), server_write));
    let (client_read, mut client_write) = tokio::io::split(client);
    for l in lines {
        client_write.write_all(format!("{l}\n").as_bytes()).await.unwrap();
    }
    client_write.shutdown().await.unwrap();
    drop(client_write);
    let mut out = vec![];
    let mut reader = BufReader::new(client_read).lines();
    while let Some(line) = reader.next_line().await.unwrap() {
        assert!(!line.contains('\n'));
        out.push(serde_json::from_str(&line).unwrap());
    }
    task.await.unwrap().unwrap();
    (out, backend)
}

#[tokio::test]
async fn stdio_serves_newline_delimited_json_and_winds_down_on_eof() {
    let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"t","version":"1"}}});
    let start = json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"start_run","arguments":{"prompt":"multi\nline task"}}});
    let (out, probe) =
        over_stdio(file_config(), &[init, json!({"jsonrpc":"2.0","method":"notifications/initialized"}), start]).await;
    assert_eq!(out.len(), 2, "one line per response; none for the notification");
    assert_eq!(out[0]["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(out[1]["result"]["isError"], false);
    // The session holds the run's connection. The end of input closes it, as a kill would.
    assert_eq!(*probe.closed.lock().unwrap(), ["R1"]);
}
