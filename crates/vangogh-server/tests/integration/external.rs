//! External-agent runs (TODO P8.3.2, H1 S14): `POST /api/files/:id/runs`, `…/calls`, `…/finish`,
//! and the agent's reviews, with a person watching over the sync socket.

use crate::support;

use futures::SinkExt;
use serde_json::{Value, json};
use std::sync::Arc;
use support::wait_for;
use support::{Ws, until};
use tokio_tungstenite::tungstenite::Message;
use vangogh_server::{AppState, router};

struct VanGogh {
    base: String,
    state: AppState,
    file: String,
    project: String,
    http: reqwest::Client,
    _dir: tempfile::TempDir,
}

impl VanGogh {
    /// A server with AI off (external runs don't need a provider) and a file with one phone
    /// screen "Login" (1:1) holding a text (1:2).
    async fn start() -> (VanGogh, Ws) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(dir.path()).await.unwrap();
        let p = state.ws.create_project("Shop", "").await.unwrap();
        let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = router(state.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let base = format!("http://{addr}");
        let (mut ws, _) =
            tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{}/sync", f.id)).await.unwrap();
        until(&mut ws, |m| m["type"] == "welcome").await;
        for (seq, (command, args)) in [
            ("frame.create", json!({"device": "phone", "name": "Login"})),
            ("text.create", json!({"parent": "1:1", "characters": "Welcome"})),
        ]
        .into_iter()
        .enumerate()
        {
            let msg = json!({"type":"exec","clientSeq":seq,"command":command,"args":args});
            ws.send(Message::Text(msg.to_string().into())).await.unwrap();
            until(&mut ws, |m| m["type"] == "ack").await;
        }
        let vangogh = VanGogh { base, state, file: f.id, project: p.id, http: reqwest::Client::new(), _dir: dir };
        (vangogh, ws)
    }

    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        let r =
            self.http.post(format!("{}/api/files/{}{path}", self.base, self.file)).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        let r = self.http.get(format!("{}/api/files/{}{path}", self.base, self.file)).send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }

    async fn start_run(&self, extra: Value) -> String {
        let mut body = json!({"prompt": "Add a sign-in button", "scope": ["1:1"], "agent": {"name": "claude-code", "version": "2.1"}});
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let (s, v) = self.post("/runs", body).await;
        assert_eq!(s, 201, "{v}");
        v["runId"].as_str().unwrap().to_string()
    }

    /// Start a run the way an agent does that keeps its connection: the answer is the first line.
    async fn attach(&self, extra: Value) -> (String, reqwest::Response) {
        let mut body = json!({"prompt": "Add a sign-in button", "agent": {"name": "claude-code"}, "attached": true});
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let url = format!("{}/api/files/{}/runs", self.base, self.file);
        let mut r = self.http.post(url).json(&body).send().await.unwrap();
        assert_eq!(r.status().as_u16(), 201);
        let line = r.chunk().await.unwrap().unwrap();
        assert!(line.ends_with(b"\n"));
        let v: Value = serde_json::from_slice(&line).unwrap();
        (v["runId"].as_str().unwrap().to_string(), r)
    }

    /// The run once it is no longer running.
    async fn ended(&self, run: &str) -> Value {
        let status = async || self.get(&format!("/runs/{run}")).await.1["run"]["status"].clone();
        wait_for("the run to end", async || status().await != "running").await;
        self.get(&format!("/runs/{run}")).await.1["run"].clone()
    }

    async fn layers(&self) -> usize {
        self.state.hub.peek_document(&self.file).await.unwrap().nodes.len()
    }

    async fn call(&self, run: &str, calls: Value) -> (u16, Value) {
        self.post(&format!("/runs/{run}/calls"), json!({ "calls": calls })).await
    }

    async fn set_policy(&self, policy: Value) {
        let r = self
            .http
            .put(format!("{}/api/projects/{}/ai-policy", self.base, self.project))
            .json(&policy)
            .send()
            .await
            .unwrap();
        assert!(r.status().is_success());
    }
}

fn button() -> Value {
    json!({"name": "shape_createRectangle", "input": {"parent": "1:1", "x": 24, "y": 400, "w": 200, "h": 44}})
}

#[tokio::test]
async fn solved_creations_report_each_layer_once_in_creation_order() {
    let (v, mut ws) = VanGogh::start().await;
    let run = v.start_run(json!({"scope": []})).await;
    let duplicate = json!({"command": "screen.duplicateAsDevice", "args": {"id": "1:1", "device": "tablet"}});
    let markup = r#"<Frame layout="vertical" w=hug h=hug><Text>Hello</Text></Frame>"#;
    for call in [
        json!({"name": "run_command", "input": duplicate}),
        json!({"name": "markup_apply", "input": {"markup": markup}}),
    ] {
        let (status, reply) = v.call(&run, json!([call])).await;
        assert_eq!(status, 200, "{reply}");
        assert_eq!(reply["results"][0]["ok"], true, "{reply}");
        let draft = until(&mut ws, |m| m["type"] == "ai.draft").await;
        let created: Vec<_> =
            draft["ops"].as_array().unwrap().iter().filter_map(|op| op.get("node").map(|n| &n["id"])).collect();
        assert_eq!(created.len(), 2);
        assert_eq!(reply["results"][0]["changed"], json!(created));
    }
}

#[tokio::test]
async fn concurrent_external_starts_reserve_capacity_before_preparing_the_document() {
    let (v, _socket) = VanGogh::start().await;
    let starts = (0..12).map(|_| v.post("/runs", json!({"prompt":"Check", "agent":{"name":"fixture"}})));
    let replies = futures::future::join_all(starts).await;
    let mut started = Vec::new();
    for (status, reply) in replies {
        if status == 201 {
            started.push(reply["runId"].as_str().unwrap().to_owned());
        } else {
            assert_eq!((status, reply["error"]["code"].as_str()), (409, Some("too_many_runs")));
        }
    }
    assert_eq!(started.len(), 8);
    assert_eq!(v.post(&format!("/runs/{}/cancel", started[0]), json!({})).await.0, 200);
    let invalid = v.post("/runs", json!({"prompt":"Check", "agent":{"name":"fixture"}, "scope":["99:99"]})).await;
    assert_ne!(invalid.0, 201);
    let next = v.start_run(json!({})).await;
    assert_eq!(v.post(&format!("/runs/{next}/finish"), json!({"summary":"Checked"})).await.0, 200);
    let last = v.start_run(json!({})).await;
    assert_eq!(v.post(&format!("/runs/{last}/cancel"), json!({})).await.0, 200);
}

#[tokio::test]
async fn a_partial_review_guards_undo_and_redo_but_leaves_manual_properties_alone() {
    let (v, _socket) = VanGogh::start().await;
    let run = v.start_run(json!({})).await;
    let (_, response) = v
        .call(
            &run,
            json!([
                {"name":"node_rename","input":{"id":"1:1","name":"Sign in"}},
                {"name":"node_setOpacity","input":{"ids":["1:1"],"opacity":0.9}}
            ]),
        )
        .await;
    assert!(response["results"].as_array().unwrap().iter().all(|r| r["ok"] == true));
    let (_, result) = v.post(&format!("/runs/{run}/finish"), json!({"summary":"Change title and opacity"})).await;
    assert_eq!(result["run"]["status"], "awaitingReview", "{result}");
    let hub = &v.state.hub;
    let d = hub.open(&v.file).await.unwrap();
    let reviewer = hub.join(&d).await.session;
    let other = hub.join(&d).await.session;
    hub.exec(&d, other, "node.setOpacity", json!({"ids":["1:1"],"opacity":0.75}), None).await.unwrap();
    let layer = "1:1".parse().unwrap();
    let only = vec![vangogh_doc::Pick { id: layer, paths: Some(vec!["name".into()]) }];
    v.state.ai.accept_some(&d, reviewer, &run, Some(only), vangogh_server::ai::Reviewer::Person).await.unwrap();
    let rename = async |name: &str| {
        hub.exec(&d, other, "node.rename", json!({"id":layer,"name":name}), None).await.unwrap();
    };
    for (redo, expected, restored) in [(false, "Sign in", "Login"), (true, "Login", "Sign in")] {
        rename("Manual").await;
        assert_eq!(hub.undo_redo_with(&d, reviewer, redo, None).await.unwrap_err().code, "conflict");
        assert_eq!(hub.document(&d).await.nodes[&layer].name, "Manual");
        // Resolving the conflicting property makes the same step available again.
        rename(expected).await;
        hub.undo_redo_with(&d, reviewer, redo, None).await.unwrap();
        let doc = hub.document(&d).await;
        assert_eq!(doc.nodes[&layer].name, restored);
        assert_eq!(doc.nodes[&layer].opacity, 0.75);
    }
}

/// An agent does a whole run: people see it live, it lands as a suggestion attributed to the
/// agent, and only a person can accept a suggestion.
#[tokio::test]
async fn an_agent_run_is_tracked_like_any_run() {
    let (vangogh, mut ws) = VanGogh::start().await;
    let (s, v) = vangogh
        .post("/runs", json!({"prompt": "Add a sign-in button", "scope": ["1:1"], "agent": {"name": "claude-code"}}))
        .await;
    assert_eq!(s, 201, "{v}");
    let run = v["runId"].as_str().unwrap().to_string();
    assert!(v["sessionId"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(v["context"].as_str().unwrap().contains("Add a sign-in button"), "the task is in the context");
    assert_eq!(
        (v["run"]["status"].as_str(), v["run"]["model"].as_str()),
        (Some("running"), Some("external:claude-code"))
    );
    until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["runId"] == run.as_str()).await;

    // Calls run like the model's: reads, edits (staged, not applied), and errors the agent can read.
    let (s, v) = vangogh
        .call(&run, json!([{"name": "get_outline", "input": {}}, button(), {"name": "node_rename", "input": {"id": "9:9", "name": "x"}}]))
        .await;
    assert_eq!(s, 200, "{v}");
    let r = v["results"].as_array().unwrap();
    assert_eq!(r.iter().map(|r| r["ok"].as_bool().unwrap()).collect::<Vec<_>>(), [true, true, false]);
    assert!(r[0]["result"].as_str().unwrap().contains("Welcome"));
    assert_eq!(r[1]["changed"].as_array().unwrap().len(), 1);
    assert_eq!(v["run"]["stepCount"], 3);
    let event = until(&mut ws, |m| m["type"] == "ai.event" && m["event"]["name"] == "shape_createRectangle").await;
    assert_eq!(event["event"]["ok"], true);
    let draft = until(&mut ws, |m| m["type"] == "ai.draft").await;
    assert!(!draft["ops"].as_array().unwrap().is_empty());
    let doc = vangogh.state.hub.peek_document(&vangogh.file).await.unwrap();
    assert_eq!(doc.nodes.len(), 4, "nothing applied yet (document, page, screen, text)");
    // Unfinished runs answer GET, with their steps.
    let (s, got) = vangogh.get(&format!("/runs/{run}")).await;
    assert_eq!((s, got["run"]["status"].as_str(), got["steps"].as_array().unwrap().len()), (200, Some("running"), 3));

    // A snapshot comes as a base64 PNG next to its text (P2.1.3), and the run counts it.
    let (_, v) = vangogh.call(&run, json!([{"name": "get_snapshot", "input": {"node": "1:1"}}])).await;
    let png = v["results"][0]["image"].as_str().expect("an image");
    assert!(png.starts_with("iVBORw0KGgo"), "a PNG");
    assert!(v["results"][0]["result"].as_str().unwrap().starts_with("snapshot of 1:1"));

    // Write scope and the finish rule.
    let (_, v) = vangogh.call(&run, json!([{"name": "node_rename", "input": {"id": "1:1", "name": "Sign in"}}])).await;
    assert_eq!(v["results"][0]["ok"], true);
    let (s, _) = vangogh.call(&run, json!([{"name": "finish", "input": {"summary": "x"}}])).await;
    assert_eq!(s, 400);
    let (s, v) = vangogh.post(&format!("/runs/{run}/finish"), json!({"summary": "  "})).await;
    assert_eq!((s, v["error"]["code"].as_str()), (400, Some("invalid_args")));

    // The rename of a layer that isn't there is asked about once.
    let finish =
        async || vangogh.post(&format!("/runs/{run}/finish"), json!({"summary": "Added a sign-in button."})).await;
    let (s, v) = finish().await;
    assert_eq!((s, v["error"]["code"].as_str()), (409, Some("not_finished")), "{v}");
    assert!(v["error"]["message"].as_str().unwrap().contains("node_rename: not_found"), "{v}");
    let (s, v) = finish().await;
    assert_eq!((s, v["run"]["status"].as_str()), (200, Some("awaitingReview")), "{v}");
    assert_eq!(v["run"]["summary"], "Added a sign-in button.");
    let mut finishes = async || until(&mut ws, |m| m["type"] == "ai.event" && m["event"]["name"] == "finish").await;
    assert_eq!(finishes().await["event"]["ok"], false);
    assert_eq!(finishes().await["event"]["ok"], true);
    let (s, v) = vangogh.call(&run, json!([button()])).await;
    assert_eq!((s, v["error"]["code"].as_str()), (409, Some("invalid_state")));

    // H1 S14: the agent can't accept a suggestion; a person can, and history says the agent did it.
    let (s, v) = vangogh.post(&format!("/runs/{run}/accept"), json!({})).await;
    assert_eq!((s, v["error"]["code"].as_str()), (403, Some("policy")), "{v}");
    let msg = json!({"type": "ai.accept", "clientSeq": 9, "runId": run});
    ws.send(Message::Text(msg.to_string().into())).await.unwrap();
    let applied = until(&mut ws, |m| m["type"] == "applied").await;
    assert_eq!(applied["tx"]["actor"], json!({"type": "agent", "runId": run}));
    let (_, got) = vangogh.get(&format!("/runs/{run}")).await;
    assert_eq!((got["run"]["status"].as_str(), got["canRevert"].as_bool()), (Some("applied"), Some(true)));
    assert!(got["context"].as_str().unwrap().contains("Add a sign-in button"), "what the agent saw is logged");
}

/// A run has no limit on its calls. One a person stopped keeps its work and waits for a person even
/// in Apply mode, so its agent can't accept it either (Apply wouldn't have).
#[tokio::test]
async fn long_runs_finish_and_agents_accept_only_what_apply_allows() {
    let (vangogh, mut ws) = VanGogh::start().await;
    let long = vangogh.start_run(json!({})).await;
    for _ in 0..5 {
        let (s, v) = vangogh.call(&long, Value::Array(vec![button(); 50])).await;
        assert_eq!((s, v["run"]["status"].as_str()), (200, Some("running")), "{v}");
    }
    let (s, v) = vangogh.post(&format!("/runs/{long}/finish"), json!({"summary": "Added buttons."})).await;
    assert_eq!((s, v["run"]["stepCount"].as_u64()), (200, Some(251)), "{v}");
    assert_eq!(vangogh.post(&format!("/runs/{long}/reject"), json!({})).await.0, 200);

    let run = vangogh.start_run(json!({"mode": "apply"})).await;
    vangogh.call(&run, json!([button(), button()])).await;
    support::send(&mut ws, json!({"type": "ai.cancel", "clientSeq": 8, "runId": run})).await;
    let stopped = vangogh.ended(&run).await;
    assert_eq!(stopped["status"], "awaitingReview", "held for review, not applied or lost: {stopped}");
    assert_eq!(stopped["stoppedEarly"], "stopped by user", "{stopped}");
    let (s, v) = vangogh.post(&format!("/runs/{run}/accept"), json!({})).await;
    assert_eq!((s, v["error"]["code"].as_str()), (403, Some("policy")), "{v}");
    assert!(v["error"]["message"].as_str().unwrap().contains("stopped before it finished"), "{v}");
    assert_eq!(vangogh.layers().await, 4, "nothing applied");
    // A person accepts it in vanGogh.
    let msg = json!({"type": "ai.accept", "clientSeq": 9, "runId": run});
    ws.send(Message::Text(msg.to_string().into())).await.unwrap();
    until(&mut ws, |m| m["type"] == "applied").await;
    assert_eq!(vangogh.layers().await, 6);

    // The policy: no Apply runs, and agents can't apply what's left either.
    vangogh.set_policy(json!({"allowApply": false})).await;
    let (s, v) = vangogh.post("/runs", json!({"prompt": "x", "mode": "apply", "agent": {"name": "a"}})).await;
    assert_eq!((s, v["error"]["code"].as_str()), (403, Some("policy")));
    vangogh.state.hub.versions.flush().await;
}

/// Apply mode commits a finished run; the destructive-change gate still holds big deletes for
/// a person, even against the agent's own accept.
#[tokio::test]
async fn apply_mode_and_the_gate() {
    let (vangogh, mut ws) = VanGogh::start().await;
    let run = vangogh.start_run(json!({"mode": "apply"})).await;
    vangogh.call(&run, json!([button()])).await;
    let (_, v) = vangogh.post(&format!("/runs/{run}/finish"), json!({"summary": "Added it."})).await;
    assert_eq!(v["run"]["status"], "applied");
    until(&mut ws, |m| m["type"] == "applied" && m["tx"]["actor"]["type"] == "agent").await;

    let gated = vangogh.start_run(json!({"mode": "apply", "scope": [], "prompt": "Clean up"})).await;
    let (_, v) = vangogh.call(&gated, json!([{"name": "node_delete", "input": {"ids": ["1:1"]}}])).await;
    assert_eq!(v["results"][0]["ok"], true, "{v}");
    let (_, v) = vangogh.post(&format!("/runs/{gated}/finish"), json!({"summary": "Removed the screen."})).await;
    assert_eq!(v["run"]["status"], "awaitingReview");
    assert!(v["run"]["gate"].as_str().unwrap().contains("Login"));
    let (s, v) = vangogh.post(&format!("/runs/{gated}/accept"), json!({})).await;
    assert_eq!((s, v["error"]["code"].as_str()), (403, Some("policy")));
    assert!(v["error"]["message"].as_str().unwrap().contains("explicit accept"));
    let (s, v) = vangogh.post(&format!("/runs/{gated}/reject"), json!({})).await;
    assert_eq!((s, v["run"]["status"].as_str()), (200, Some("rejected")));
}

#[tokio::test]
async fn apply_rechecks_policy_after_an_agent_starts() {
    let (v, _socket) = VanGogh::start().await;
    for (scope, policy) in [(json!(["1:1"]), json!({"allowApply":false})), (json!([]), json!({"maxScope":"selection"}))]
    {
        v.set_policy(json!({})).await;
        let run = v.start_run(json!({"mode":"apply","scope":scope})).await;
        let (_, call) = v.call(&run, json!([button()])).await;
        assert_eq!(call["results"][0]["ok"], true);
        v.set_policy(policy).await;
        let (_, result) = v.post(&format!("/runs/{run}/finish"), json!({"summary":"Added"})).await;
        assert_eq!(result["run"]["status"], "awaitingReview", "{result}");
        assert!(result["run"]["gate"].as_str().unwrap().contains("policy"));
        assert_eq!(v.post(&format!("/runs/{run}/accept"), json!({})).await.0, 403);
        assert_eq!(v.post(&format!("/runs/{run}/reject"), json!({})).await.0, 200);
    }
    v.set_policy(json!({})).await;
    let add = v.start_run(json!({"mode":"apply"})).await;
    v.call(&add, json!([button()])).await;
    let (_, result) = v.post(&format!("/runs/{add}/finish"), json!({"summary":"Added"})).await;
    assert_eq!(result["run"]["status"], "applied");
    let before = v.state.hub.peek_document(&v.file).await.unwrap();
    let button_id = before.nodes.values().find(|n| n.kind == vangogh_schema::NodeKind::Rectangle).unwrap().id;
    let remove = v.start_run(json!({"mode":"apply"})).await;
    let (_, call) = v.call(&remove, json!([{"name":"node_delete","input":{"ids":[button_id]}}])).await;
    assert_eq!(call["results"][0]["ok"], true, "{call}");
    v.set_policy(json!({"confirmDeletesFrom":1})).await;
    let (_, result) = v.post(&format!("/runs/{remove}/finish"), json!({"summary":"Removed"})).await;
    assert_eq!(result["run"]["status"], "awaitingReview", "{result}");
    assert!(result["run"]["gate"].as_str().unwrap().contains("Deletes 1"));
    assert!(v.state.hub.peek_document(&v.file).await.unwrap().nodes.contains_key(&button_id));
}

/// A person can stop an agent's run. An agent that cancels its own run gives its work up.
#[tokio::test]
async fn a_person_or_its_agent_can_end_a_run() {
    let (vangogh, mut ws) = VanGogh::start().await;
    let run = vangogh.start_run(json!({})).await;
    let msg = json!({"type": "ai.cancel", "clientSeq": 5, "runId": run});
    ws.send(Message::Text(msg.to_string().into())).await.unwrap();
    until(&mut ws, |m| m["type"] == "ack" && m["clientSeq"] == 5).await;
    let (s, v) = vangogh.call(&run, json!([button()])).await;
    assert_eq!((s, v["error"]["code"].as_str()), (409, Some("invalid_state")));
    assert!(v["error"]["message"].as_str().unwrap().contains("cancelled"));

    // The agent cancels its own run.
    let own = vangogh.start_run(json!({})).await;
    vangogh.call(&own, json!([button()])).await;
    let (s, v) = vangogh.post(&format!("/runs/{own}/cancel"), json!({})).await;
    assert_eq!((s, v["run"]["status"].as_str()), (200, Some("cancelled")));

    // Only external runs can be reviewed this way, and agents need names.
    let (s, _) = vangogh.post("/runs/01ARZ3NDEKTSV4RRFFQ69G5FAV/cancel", json!({})).await;
    assert_eq!(s, 404);
    let (s, v) = vangogh.post("/runs", json!({"prompt": "x", "agent": {"name": " "}})).await;
    assert_eq!((s, v["error"]["code"].as_str()), (400, Some("invalid_args")));
}

/// A run awaiting review survives a restart, and the agent can still read it before anyone
/// opens the file again (its draft is saved, not logged).
#[tokio::test]
async fn a_run_awaiting_review_is_readable_after_a_restart() {
    let (vangogh, _ws) = VanGogh::start().await;
    let run = vangogh.start_run(json!({})).await;
    assert_eq!(vangogh.call(&run, json!([button()])).await.0, 200);
    let (_, v) = vangogh.post(&format!("/runs/{run}/finish"), json!({"summary": "Added a button."})).await;
    assert_eq!(v["run"]["status"], "awaitingReview", "{v}");

    let restarted = AppState::open(vangogh._dir.path()).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router(restarted)).await.unwrap() });
    let get = async |path: String| {
        let r = vangogh.http.get(format!("{base}/api/files/{}/runs/{path}", vangogh.file)).send().await.unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap())
    };
    let (s, v) = get(run.clone()).await;
    assert_eq!(
        (s, v["run"]["status"].as_str(), v["run"]["summary"].as_str()),
        (200, Some("awaitingReview"), Some("Added a button.")),
        "{v}"
    );
    let (s, v) = get("01J0000000000000000000000Z".into()).await;
    assert_eq!((s, v["error"]["code"].as_str()), (404, Some("not_found")), "{v}");
}

/// Misspelled fields are refused, not ignored (`scopes` would make the run file-wide, `picks` the
/// review all-or-nothing), in the API's error format.
#[tokio::test]
async fn bodies_with_unknown_fields_are_refused() {
    let (vangogh, _ws) = VanGogh::start().await;
    let (s, v) = vangogh.post("/runs", json!({"prompt": "x", "scopes": ["1:2"], "agent": {"name": "a"}})).await;
    assert_eq!((s, v["error"]["code"].as_str()), (422, Some("invalid_request")), "{v}");
    assert!(v["error"]["message"].as_str().unwrap().contains("scopes"), "{v}");
    let run = vangogh.start_run(json!({})).await;
    // A forwarded tool_use block is fine.
    let block = json!({"type": "tool_use", "id": "t1", "name": "get_node", "input": {"id": "1:2"}});
    let (s, v) = vangogh.call(&run, json!([block])).await;
    assert_eq!((s, v["results"][0]["ok"].as_bool()), (200, Some(true)), "{v}");
    assert_eq!(vangogh.call(&run, json!([button()])).await.0, 200);
    vangogh.post(&format!("/runs/{run}/finish"), json!({"summary": "Added a button."})).await;
    let (s, v) = vangogh.post(&format!("/runs/{run}/reject"), json!({"picks": [{"id": "1:3"}]})).await;
    assert_eq!((s, v["error"]["code"].as_str()), (422, Some("invalid_request")), "{v}");
    let (_, v) = vangogh.get(&format!("/runs/{run}")).await;
    assert_eq!(v["run"]["status"], "awaitingReview", "nothing was rejected: {v}");
    let (s, v) = vangogh.post("/runs", json!({"prompt": "x", "agent": "claude"})).await;
    assert_eq!((s, v["error"]["code"].as_str()), (422, Some("invalid_request")), "{v}");
}

#[tokio::test]
async fn a_request_carries_one_to_fifty_calls_for_a_run_of_its_own_file() {
    let (vangogh, _ws) = VanGogh::start().await;
    let run = vangogh.start_run(json!({})).await;
    for calls in [vec![], vec![button(); 51]] {
        let (s, v) = vangogh.call(&run, Value::Array(calls)).await;
        assert_eq!((s, v["error"]["code"].as_str()), (400, Some("invalid_args")), "{v}");
    }
    let other = vangogh.state.ws.create_file(&vangogh.project, Some("Other")).await.unwrap();
    let url = format!("{}/api/files/{}/runs/{run}/calls", vangogh.base, other.id);
    let r = vangogh.http.post(url).json(&json!({"calls": [button()]})).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 404);
    let (s, v) = vangogh.call(&run, Value::Array(vec![button(); 50])).await;
    assert_eq!((s, v["results"].as_array().map(Vec::len)), (200, Some(50)), "{v}");
}

/// A run ends in the background after a pause, so wait for that before looking at it.
#[tokio::test]
async fn pausing_ai_ends_agent_runs_keeps_their_work_and_refuses_new_ones() {
    let (vangogh, _ws) = VanGogh::start().await;
    let idle = vangogh.start_run(json!({})).await;
    let busy = vangogh.start_run(json!({})).await;
    assert_eq!(vangogh.call(&busy, json!([button()])).await.0, 200);
    let url = format!("{}/api/ai/pause", vangogh.base);
    let pause = async |paused: bool| {
        let r = vangogh.http.post(&url).json(&json!({ "paused": paused })).send().await.unwrap();
        assert!(r.status().is_success());
    };
    pause(true).await;
    assert_eq!(vangogh.ended(&idle).await["status"], "cancelled", "it staged nothing");
    assert_eq!(vangogh.ended(&busy).await["status"], "awaitingReview", "its work is kept");
    let (s, v) = vangogh.call(&idle, json!([button()])).await;
    assert_eq!((s, v["error"]["code"].as_str()), (409, Some("invalid_state")), "{v}");
    let (s, v) = vangogh.post("/runs", json!({"prompt": "x", "agent": {"name": "a"}})).await;
    assert_eq!((s, v["error"]["code"].as_str()), (409, Some("ai_paused")), "{v}");
    pause(false).await;
    vangogh.start_run(json!({})).await;
}

/// Cancelling an external run doesn't ask the AI provider to stop anything (its requests are the
/// agent's own); cancelling the in-app AI's run still does.
#[tokio::test]
async fn cancelling_an_external_run_leaves_the_provider_alone() {
    use vangogh_adapters::FakeProvider;
    use vangogh_ai::Provider;
    use vangogh_server::ai::AdapterConfig;
    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(Provider::new(FakeProvider::new(vec![])));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "sonnet".into()).await.unwrap();
    let p = state.ws.create_project("Shop", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/api/files/{}", listener.local_addr().unwrap(), f.id);
    tokio::spawn(async move { axum::serve(listener, router(state)).await.unwrap() });
    let http = reqwest::Client::new();
    let post = async |path: &str, body: Value| {
        let r = http.post(format!("{base}{path}")).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.json::<Value>().await.unwrap())
    };
    let (s, v) = post("/runs", json!({"prompt": "x", "agent": {"name": "a"}})).await;
    assert_eq!(s, 201, "{v}");
    let run = v["runId"].as_str().unwrap();
    let (s, v) = post(&format!("/runs/{run}/cancel"), json!({})).await;
    assert_eq!((s, v["run"]["status"].as_str()), (200, Some("cancelled")), "{v}");
    let fake = provider.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    assert!(fake.cancels.lock().unwrap().is_empty(), "{:?}", fake.cancels.lock().unwrap());
}

/// A run lasts as long as the connection its agent holds, however the agent's process ends. Its work
/// then waits for a person, even in Apply mode, and nothing the agent sends later lands. A run that
/// ended before a restart still answers 409, not 404.
#[tokio::test]
async fn an_attached_run_ends_with_its_agents_connection_and_keeps_its_work() {
    let (vangogh, _ws) = VanGogh::start().await;
    let (run, connection) = vangogh.attach(json!({"mode": "apply"})).await;
    assert_eq!(vangogh.call(&run, json!([button()])).await.0, 200);
    drop(connection);
    let kept = vangogh.ended(&run).await;
    assert_eq!(kept["status"], "awaitingReview", "held for a person, not applied: {kept}");
    assert_eq!(kept["stoppedEarly"], "external agent disconnected", "{kept}");
    let (s, v) = vangogh.post(&format!("/runs/{run}/finish"), json!({"summary": "Late."})).await;
    assert_eq!((s, v["error"]["code"].as_str()), (409, Some("invalid_state")), "{v}");
    assert!(v["error"]["message"].as_str().unwrap().contains("disconnected"), "{v}");
    assert_eq!(vangogh.layers().await, 4);

    // One that changed nothing leaves nothing to review.
    let (idle, connection) = vangogh.attach(json!({})).await;
    drop(connection);
    assert_eq!(vangogh.ended(&idle).await["status"], "cancelled");

    let done = vangogh.start_run(json!({})).await;
    assert_eq!(vangogh.post(&format!("/runs/{done}/cancel"), json!({})).await.0, 200);

    // The connection ends with the run, and all of them when the server stops.
    let (finished, mut connection) = vangogh.attach(json!({})).await;
    assert_eq!(vangogh.post(&format!("/runs/{finished}/finish"), json!({"summary": "Looked."})).await.0, 200);
    assert_eq!(connection.chunk().await.unwrap(), None);
    let (open, mut connection) = vangogh.attach(json!({})).await;
    let loose = vangogh.start_run(json!({})).await;
    vangogh.call(&loose, json!([button()])).await;
    vangogh.call(&open, json!([button()])).await;
    vangogh.state.ai.release_agents().await;
    assert_eq!(connection.chunk().await.unwrap(), None);
    let left = json!("external agent disconnected");
    for run in [&open, &loose] {
        let kept = vangogh.ended(run).await;
        assert_eq!((&kept["status"], &kept["stoppedEarly"]), (&json!("awaitingReview"), &left), "nobody pressed Stop");
    }
    // Its agent may not have noticed. What was kept for a person is not its to throw away.
    for decision in ["cancel", "reject", "accept"] {
        let (s, v) = vangogh.post(&format!("/runs/{open}/{decision}"), json!({})).await;
        assert_eq!((s, v["error"]["code"].as_str()), (403, Some("policy")), "{decision}: {v}");
    }
    assert_eq!(vangogh.ended(&open).await["status"], "awaitingReview");

    let restarted = AppState::open(vangogh._dir.path()).await.unwrap();
    let doc = restarted.hub.open(&vangogh.file).await.unwrap();
    let e =
        restarted.ai.external_calls(&doc, &done, vec![serde_json::from_value(button()).unwrap()]).await.unwrap_err();
    assert_eq!(e.code, "invalid_state", "{}", e.message);
    assert!(e.message.contains("cancelled"), "{}", e.message);
}

/// Every reading tool keeps to the project's read policy inside an agent's run.
#[tokio::test]
async fn calls_keep_to_the_read_policy() {
    let (vangogh, _ws) = VanGogh::start().await;
    vangogh.set_policy(json!({"readScope": "selection"})).await;
    let run = vangogh.start_run(json!({"scope": ["1:2"]})).await; // the text only, not its screen
    let tool = |name: &str, input: Value| json!({"name": name, "input": input});
    let (s, v) = vangogh
        .call(
            &run,
            json!([
                tool("get_node", json!({"id": "1:1"})),
                tool("generate_code", json!({"node": "1:1"})),
                tool("run_lint", json!({"scope": ["1:1"]})),
                tool("get_node", json!({"id": "1:2"})),
                tool("generate_code", json!({"node": "1:2", "target": "html"})),
                tool("find_layers", json!({"name": "Login"})),
            ]),
        )
        .await;
    assert_eq!(s, 200, "{v}");
    let r = v["results"].as_array().unwrap();
    for refused in &r[..3] {
        assert!(!refused["ok"].as_bool().unwrap(), "{refused}");
        assert!(
            refused["result"].as_str().unwrap().contains("outside what this project lets the AI read"),
            "{refused}"
        );
    }
    assert!(r[3]["ok"].as_bool().unwrap() && r[3]["result"].as_str().unwrap().contains("Welcome"), "{}", r[3]);
    assert!(r[4]["ok"].as_bool().unwrap() && r[4]["result"].as_str().unwrap().contains("Welcome"), "{}", r[4]);
    assert!(!r[5]["result"].as_str().unwrap().contains("1:1"), "the screen isn't found: {}", r[5]);
}

/// An external agent finishes through the same acceptance check as the in-app AI: a finish of a
/// draft that adds a lint error is refused (409 `not_finished`, with the problem named) as often
/// as it is resubmitted, and the run goes on; a finish that lists it in remaining hands it to review.
#[tokio::test]
async fn finish_is_checked_like_the_in_app_ai() {
    let (v, _ws) = VanGogh::start().await;
    let run = v.start_run(json!({"mode":"apply"})).await;
    let faint =
        json!({"markup": "<Text name=\"Hint\" x=24 y=300 size=14 fill=\"#F4F4F4\">Faint</Text>", "parent": "1:1"});
    let (s, body) = v.call(&run, json!([{ "name": "markup_apply", "input": faint }])).await;
    assert_eq!(s, 200, "{body}");
    let (s, refused) = v.post(&format!("/runs/{run}/finish"), json!({ "summary": "Added a hint." })).await;
    assert_eq!(s, 409, "{refused}");
    assert_eq!(refused["error"]["code"], "not_finished");
    assert!(refused["error"]["message"].as_str().unwrap().contains("[contrast/text]"), "{refused}");
    let (s, info) = v.get(&format!("/runs/{run}")).await;
    assert_eq!((s, info["run"]["status"].clone()), (200, json!("running")), "the run goes on");
    let (s, again) = v.post(&format!("/runs/{run}/finish"), json!({ "summary": "Added a hint." })).await;
    assert_eq!((s, &again["error"]["code"]), (409, &json!("not_finished")), "{again}");
    let handed_over = json!({ "summary": "Added a hint.", "remaining": ["The hint is faint on purpose."] });
    let (s, done) = v.post(&format!("/runs/{run}/finish"), handed_over).await;
    assert_eq!(s, 200, "{done}");
    assert_eq!(done["run"]["status"], "awaitingReview");
    assert_eq!(done["run"]["work"]["state"], "partial");
    assert_eq!(done["run"]["work"]["remaining"], json!(["The hint is faint on purpose."]));
    assert!(done["run"]["gate"].is_string());
    let (s, body) = v.post(&format!("/runs/{run}/accept"), json!({})).await;
    assert_eq!(s, 403, "{body}");
}

/// The diagram case through the external path: 25 of 120 labels ask for a family this machine
/// lacks. The agent learns which layers render with what, the requested family is kept, and the
/// run waits for a person instead of applying substituted type.
#[tokio::test]
async fn a_missing_family_on_some_labels_is_named_and_held_for_review() {
    let (v, _ws) = VanGogh::start().await;
    let run = v
        .start_run(json!({"mode":"apply","scope":[],"prompt":"Label the nodes; core nodes in VG Absent Grotesk."}))
        .await;
    let absent = "VG Absent Grotesk";
    let labels: String = (0..120)
        .map(|i| {
            let font = if i % 5 == 2 || i == 0 { format!(r#" font="{absent}""#) } else { String::new() };
            format!(r#"<Text x={} y={} size=14{font}>Node {i}</Text>"#, (i % 10) * 110, (i / 10) * 30)
        })
        .collect();
    let markup = format!(r##"<Frame name="Diagram" w=1100 h=360 fill="#fff">{labels}</Frame>"##);
    let (s, body) =
        v.call(&run, json!([{ "name": "markup_apply", "input": {"markup": markup, "parent": "0:1"} }])).await;
    assert_eq!(s, 200, "{body}");
    let feedback = body.to_string();
    assert!(feedback.contains("Missing font") && feedback.contains(absent), "{feedback}");
    let (s, done) = v.post(&format!("/runs/{run}/finish"), json!({ "summary": "Labelled the nodes." })).await;
    assert_eq!(s, 200, "{done}");
    assert_eq!(done["run"]["status"], "awaitingReview", "{done}");
    let remaining = &done["run"]["work"]["remaining"];
    let line = remaining.as_array().into_iter().flatten().filter_map(Value::as_str).find(|l| l.contains(absent));
    let layers = line.and_then(|l| l.rsplit_once(" on ")).map(|(_, ids)| ids.trim_end_matches('.').split(", ").count());
    assert_eq!(layers, Some(25), "{remaining}");
}

#[tokio::test]
async fn disk_changes_are_visible_when_a_run_finishes_or_stops_on_an_idle_canvas() {
    let (v, mut ws) = VanGogh::start().await;
    let doc = v.state.hub.open(&v.file).await.unwrap();
    v.state.hub.snapshot(&doc).await.unwrap();
    let (path, _) = v.state.ws.file_paths(&v.file).await.unwrap();
    let original = std::fs::read(&path).unwrap();

    let run = v.start_run(json!({})).await;
    std::fs::remove_file(&path).unwrap();
    let (s, result) = v.post(&format!("/runs/{run}/finish"), json!({"summary":"No edits"})).await;
    assert_eq!(s, 200, "{result}");
    let conflict = until(&mut ws, |m| m["type"] == "disk.conflict").await;
    assert_eq!(conflict["revision"], "missing");
    assert!(!path.exists());

    let run = v.start_run(json!({})).await;
    std::fs::write(&path, b"another version").unwrap();
    support::send(&mut ws, json!({"type": "ai.cancel", "clientSeq": 5, "runId": run})).await;
    let conflict = until(&mut ws, |m| m["type"] == "disk.conflict").await;
    let revision = vangogh_store::sha256_hex(b"another version");
    assert_eq!(conflict["revision"], revision);
    assert_eq!(std::fs::read(&path).unwrap(), b"another version");
    support::send(&mut ws, json!({"type": "disk.keepBoth", "clientSeq": 6, "revision": revision})).await;
    until(&mut ws, |m| m["type"] == "ack" && m["clientSeq"] == 6).await;
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[tokio::test]
async fn image_changes_recheck_the_selected_revisions_after_staging_and_before_apply() {
    use crate::portable::swatch;
    use vangogh_render::skia_safe::Color;
    use vangogh_server::ai::Reviewer;
    let (v, _socket) = VanGogh::start().await;
    let doc = v.state.hub.open(&v.file).await.unwrap();
    let session = v.state.hub.join(&doc).await.session;
    let bytes = swatch(Color::RED);
    let hash = v.state.storage.blobs.put(&v.project, bytes.clone()).await.unwrap();
    let pin = v.state.ws.blobs_dir(&v.file).await.unwrap().join(&hash);
    let run = v.start_run(json!({"mode":"apply"})).await;
    let (status, calls) = v.call(&run, json!([
        {"name":"image_place","input":{"parent":"1:1","hash":"a".repeat(64),"width":2,"height":1}},
        {"name":"node_setPaints","input":{"ids":["1:1"],"list":"fills","paints":[vangogh_schema::Paint::image(&hash,2,1)]}},
        {"name":"node_rename","input":{"id":"1:2","name":"Payment"}}
    ])).await;
    assert_eq!(status, 200, "{calls}");
    assert_eq!(calls["results"][0]["ok"], false, "{calls}");
    assert!(calls["results"][0]["result"].as_str().unwrap().contains("missing_revision"));
    assert_eq!(calls["results"][1]["ok"], true, "{calls}");
    assert_eq!(calls["results"][2]["ok"], true, "{calls}");
    std::fs::remove_file(&pin).unwrap();
    let finish = async || v.post(&format!("/runs/{run}/finish"), json!({"summary":"Payment image."})).await.1;
    let asked = finish().await;
    assert!(asked["error"]["message"].as_str().unwrap().contains("image_place: missing_revision"), "{asked}");
    let reply = finish().await;
    assert_eq!(reply["run"]["status"], "awaitingReview", "{reply}");
    assert!(reply["run"]["gate"].as_str().unwrap().contains("missing"));
    let before = v.state.hub.document(&doc).await;
    let err = v.state.ai.accept_some(&doc, session, &run, None, Reviewer::Person).await.unwrap_err();
    assert_eq!(err.code, "missing_revision");
    assert_eq!(v.state.hub.document(&doc).await, before);
    let text = "1:2".parse().unwrap();
    let pick = vangogh_doc::Pick { id: text, paths: None };
    v.state.ai.accept_some(&doc, session, &run, Some(vec![pick]), Reviewer::Person).await.unwrap();
    assert_eq!(v.state.hub.document(&doc).await.nodes[&text].name, "Payment");
    std::fs::write(&pin, b"damaged").unwrap();
    let err = v.state.ai.accept_some(&doc, session, &run, None, Reviewer::Person).await.unwrap_err();
    assert_eq!(err.code, "damaged_revision");
    std::fs::write(pin, &bytes).unwrap();
    v.state.ai.accept_some(&doc, session, &run, None, Reviewer::Person).await.unwrap();
    let screen: vangogh_schema::NodeId = "1:1".parse().unwrap();
    assert_eq!(v.state.hub.document(&doc).await.nodes[&screen].fills[0], vangogh_schema::Paint::image(hash, 2, 1));
    v.state.hub.versions.flush().await;
}

#[tokio::test]
async fn snapshot_references_recheck_their_originals_and_final_apply_uses_current_evidence() {
    use crate::portable::swatch;
    use vangogh_render::skia_safe::Color;
    let (v, _socket) = VanGogh::start().await;
    let doc = v.state.hub.open(&v.file).await.unwrap();
    let session = v.state.hub.join(&doc).await.session;
    let bytes = swatch(Color::WHITE);
    let hash = v.state.storage.blobs.put(&v.project, bytes.clone()).await.unwrap();
    let pin = v.state.ws.blobs_dir(&v.file).await.unwrap().join(&hash);
    let paints = json!({"ids":["1:1"],"list":"fills","paints":[vangogh_schema::Paint::image(&hash,2,1)]});
    v.state.hub.exec(&doc, session, "node.setPaints", paints, None).await.unwrap();
    let whole = json!({"name":"get_snapshot","input":{"node":"1:1","scale":0.25}});
    let label = json!({"name":"get_snapshot","input":{"node":"1:2","scale":0.25}});
    for case in ["restored", "unrelated", "damaged", "missing"] {
        let run = v.start_run(json!({"mode":"apply"})).await;
        let target = if case == "unrelated" { &label } else { &whole };
        let (_, reply) = v
            .call(
                &run,
                json!([
                    {"name":"node_rename","input":{"id":"1:2","name":case}},
                    target, target,
                ]),
            )
            .await;
        let out = &reply["results"];
        assert!(out[1]["image"].is_string(), "{}", out[1]["result"]);
        assert!(out[2]["ok"] == true && out[2]["image"].is_null());
        if case == "missing" {
            std::fs::remove_file(&pin).unwrap();
        } else {
            std::fs::write(&pin, swatch(Color::BLUE)).unwrap();
        }
        if case == "restored" {
            let (_, damaged) = v.call(&run, json!([whole, label])).await;
            assert_eq!(damaged["results"][0]["ok"], false);
            assert!(damaged["results"][0]["image"].is_null());
            assert!(damaged["results"][1]["image"].is_string());
            std::fs::write(&pin, &bytes).unwrap();
            let (_, again) = v.call(&run, json!([whole])).await;
            assert_eq!(again["results"][0]["ok"], true);
            assert!(again["results"][0]["image"].is_null());
        }
        let (_, reply) = v.post(&format!("/runs/{run}/finish"), json!({"summary":"Updated label."})).await;
        let record = &reply["run"];
        assert_eq!(record["usage"]["snapshots"], if case == "restored" { 2 } else { 1 });
        assert!(record["usage"]["snapshotPixels"].as_u64().unwrap() > 0);
        if matches!(case, "missing" | "damaged") {
            assert_eq!(record["status"], "awaitingReview", "{record}");
            assert_eq!(record["work"]["state"], "unverified");
            assert!(record["gate"].as_str().unwrap().contains(case), "{record}");
        } else {
            assert_eq!(record["status"], "applied", "{record}");
        }
        std::fs::write(&pin, &bytes).unwrap();
    }
}

#[tokio::test]
async fn undo_run_rechecks_restored_image_revisions_after_a_project_move() {
    use crate::portable::swatch;
    use vangogh_render::skia_safe::Color;
    use vangogh_schema::Paint;
    use vangogh_server::ai::Reviewer;
    let (v, _socket) = VanGogh::start().await;
    let doc = v.state.hub.open(&v.file).await.unwrap();
    let session = v.state.hub.join(&doc).await.session;
    let original = swatch(Color::RED);
    let red = v.state.storage.blobs.put(&v.project, original.clone()).await.unwrap();
    let blue = v.state.storage.blobs.put(&v.project, swatch(Color::BLUE)).await.unwrap();
    let paints = |hash: &str| json!({"ids":["1:1"],"list":"fills","paints":[Paint::image(hash,2,1)]});
    v.state.hub.exec(&doc, session, "node.setPaints", paints(&red), None).await.unwrap();
    let run = v.start_run(json!({})).await;
    let (_, calls) = v.call(&run, json!([{"name":"node_setPaints","input":paints(&blue)}])).await;
    assert_eq!(calls["results"][0]["ok"], true, "{calls}");
    v.post(&format!("/runs/{run}/finish"), json!({"summary":"Replace payment image."})).await;
    v.state.ai.accept_some(&doc, session, &run, None, Reviewer::Person).await.unwrap();
    v.state.hub.flush_all().await.unwrap();

    let moved = tempfile::tempdir().unwrap();
    crate::copy_dir(v._dir.path(), moved.path());
    let state = AppState::open(moved.path()).await.unwrap();
    let pin = state.ws.blobs_dir(&v.file).await.unwrap().join(&red);
    std::fs::remove_file(&pin).unwrap();
    let doc = state.hub.open(&v.file).await.unwrap();
    let session = state.hub.join(&doc).await.session;
    let screen: vangogh_schema::NodeId = "1:1".parse().unwrap();
    let before = state.hub.document(&doc).await;
    assert_eq!(before.nodes[&screen].fills[0], Paint::image(&blue, 2, 1));
    let app = router(state.clone());
    let url = format!("/api/files/{}/runs/{run}", v.file);
    for reason in ["missing_revision", "damaged_revision"] {
        let err = state.ai.revert(&state.hub, &doc, session, &run).await.unwrap_err();
        assert_eq!(err.code, reason);
        assert_eq!(state.hub.document(&doc).await, before);
        let (_, receipt) = support::json_request(&app, "GET", &url, None).await;
        assert_eq!(receipt["run"]["status"], "applied", "{receipt}");
        std::fs::write(&pin, b"damaged").unwrap();
    }
    std::fs::write(&pin, original).unwrap();
    state.ai.revert(&state.hub, &doc, session, &run).await.unwrap();
    assert_eq!(state.hub.document(&doc).await.nodes[&screen].fills[0], Paint::image(&red, 2, 1));
    let (_, receipt) = support::json_request(&app, "GET", &url, None).await;
    assert_eq!(receipt["run"]["status"], "reverted", "{receipt}");
}

#[tokio::test]
async fn undo_of_a_reviewed_image_respects_a_later_manual_replacement_in_another_tab() {
    use crate::portable::swatch;
    use vangogh_render::skia_safe::Color;
    use vangogh_schema::Paint;
    use vangogh_server::ai::Reviewer;
    let (v, _socket) = VanGogh::start().await;
    let doc = v.state.hub.open(&v.file).await.unwrap();
    let reviewer = v.state.hub.join(&doc).await.session;
    let other = v.state.hub.join(&doc).await.session;
    let red = v.state.storage.blobs.put(&v.project, swatch(Color::RED)).await.unwrap();
    let blue = v.state.storage.blobs.put(&v.project, swatch(Color::BLUE)).await.unwrap();
    let paints = |hash: &str| json!({"ids":["1:1"],"list":"fills","paints":[Paint::image(hash,2,1)]});
    let run = v.start_run(json!({})).await;
    let (_, calls) = v.call(&run, json!([{"name":"node_setPaints","input":paints(&red)}])).await;
    assert_eq!(calls["results"][0]["ok"], true, "{calls}");
    v.post(&format!("/runs/{run}/finish"), json!({"summary":"Payment image."})).await;
    v.state.ai.accept_some(&doc, reviewer, &run, None, Reviewer::Person).await.unwrap();
    let screen: vangogh_schema::NodeId = "1:1".parse().unwrap();
    let original = v.state.hub.document(&doc).await.nodes[&screen].fills.clone();
    assert_eq!(original[0], Paint::image(red, 2, 1));
    v.state.hub.exec(&doc, other, "node.setPaints", paints(&blue), None).await.unwrap();
    let err = v.state.hub.undo_redo_with(&doc, reviewer, false, None).await.unwrap_err();
    assert_eq!(err.code, "conflict");
    assert_eq!(v.state.hub.document(&doc).await.nodes[&screen].fills[0], Paint::image(blue, 2, 1));
    v.state.hub.undo_redo_with(&doc, other, false, None).await.unwrap();
    v.state.hub.undo_redo_with(&doc, reviewer, false, None).await.unwrap();
    assert_ne!(v.state.hub.document(&doc).await.nodes[&screen].fills, original);
    v.state.hub.versions.flush().await;
}

#[tokio::test]
async fn a_refused_command_is_made_once_the_design_has_what_it_was_for() {
    let invalid = r##"<Vector name="作🛒" d="M0 0 l20z" stroke="#333333" strokeWeight=1/>"##;
    let fixed = invalid.replace("l20z", "l20 40z");
    for (case, retry) in [
        ("repair", fixed.clone()),
        ("different markup", "<Rect w=14 h=12/>".into()),
        ("renamed", fixed.replace("作", "Other")),
        ("different point", fixed.replace("l20", "l30")),
        ("intervening change", fixed.clone()),
        ("removed", fixed.clone()),
    ] {
        let (v, _ws) = VanGogh::start().await;
        let run = v.start_run(json!({"mode":"apply","scope":[],"prompt":"Draw a path from 0,0 to 20,40."})).await;
        let (_, failed) = v
            .call(&run, json!([{"name":"run_command","input":{"command":"markup.apply","args":{"markup":invalid}}}]))
            .await;
        let attempt = &failed["results"][0];
        assert_eq!(attempt["ok"], false, "{failed}");
        if case == "intervening change" {
            assert_eq!(v.call(&run, json!([button()])).await.1["results"][0]["ok"], true);
        }
        let (_, result) = v
            .call(
                &run,
                json!([
                    {"name":"get_outline","input":{}},
                    {"name":"markup_apply","input":{"markup":retry}},
                ]),
            )
            .await;
        assert_eq!(result["results"][1]["ok"], true, "{result}");
        if case == "removed" {
            let id = &result["results"][1]["changed"][0];
            let (_, edit) = v.call(&run, json!([{"name":"node_delete","input":{"ids":[id]}},button()])).await;
            assert_eq!(edit["results"][0]["ok"], true, "{edit}");
        }
        let finish = async || v.post(&format!("/runs/{run}/finish"), json!({"summary":"Done."})).await;
        let (mut status, mut done) = finish().await;
        if matches!(case, "different markup" | "renamed" | "removed") {
            assert_eq!(done["error"]["code"], "not_finished", "asked once, {case}: {done}");
            assert!(done["error"]["message"].as_str().unwrap().contains("step 1, markup_apply"), "{done}");
            (status, done) = finish().await;
        }
        assert_eq!(status, 200, "{case}: {done}");
        let record = &done["run"];
        let work = &record["work"];
        // How it was made doesn't matter, and neither does what else was done in between.
        if matches!(case, "repair" | "different point" | "intervening change") {
            assert_eq!(record["status"], "applied", "{case}: {record}");
            assert!(work["refused"].is_null(), "{case}: {record}");
        } else {
            assert_eq!(record["status"], "awaitingReview", "{case}: {record}");
            assert_eq!(work["refused"][0]["step"], 0, "{case}: {record}");
            assert_eq!(v.post(&format!("/runs/{run}/accept"), json!({})).await.0, 403);
        }
        let (_, details) = v.get(&format!("/runs/{run}")).await;
        assert_eq!(details["steps"][0]["ok"], false);
        assert_eq!(details["steps"][0]["input"]["markup"], invalid);
        assert!(!attempt["result"].as_str().unwrap().contains("markup_apply args:"), "{attempt}");
    }
}

#[tokio::test]
async fn only_repairing_the_flagged_layer_resolves_a_refused_finish() {
    for case in ["delete", "repeat", "hide", "clear", "transparent", "unmeasured", "clipped", "repair"] {
        let (v, _ws) = VanGogh::start().await;
        let run = v.start_run(json!({"mode":"apply","scope":[],"prompt":"Add an explanatory hint."})).await;
        let markup = r##"<Screen name="Home" w=320 h=420 clip=true><Text name="Hint" x=24 y=300 size=14 fill="#F4F4F4">Faint</Text></Screen>"##;
        let (_, created) = v.call(&run, json!([{"name":"markup_apply","input":{"markup":markup}}])).await;
        assert_eq!(created["results"][0]["ok"], true, "{created}");
        let outline = v.call(&run, json!([{"name":"get_outline","input":{}}])).await.1;
        let id = outline["results"][0]["result"]
            .as_str()
            .unwrap()
            .split("<Text id=\"")
            .find(|line| line.split('>').next().unwrap().contains("Hint"))
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let finish = async || v.post(&format!("/runs/{run}/finish"), json!({"summary":"Add hint."})).await;
        let (_, blocked) = finish().await;
        assert_eq!(blocked["error"]["code"], "not_finished", "{blocked}");
        let fix = match case {
            "delete" => Some(json!({"name":"node_delete","input":{"ids":[id]}})),
            "hide" => Some(json!({"name":"markup_apply","input":{"markup":format!("<Text id=\"{id}\" opacity=0/>")}})),
            "clear" | "transparent" | "unmeasured" | "clipped" => {
                let attr = match case {
                    "clear" => r#"fill="none""#,
                    "transparent" => r##"fill="#22222200""##,
                    "unmeasured" => r#"fill="linear-gradient(90deg, #111111 0%, #111114 100%)""#,
                    _ => "x=5000 rotation=3",
                };
                Some(json!({"name":"markup_apply","input":{"markup":format!("<Text id=\"{id}\" {attr}/>")}}))
            }
            "repair" => {
                Some(json!({"name":"markup_apply","input":{"markup":format!("<Text id=\"{id}\" fill=\"#151515\"/>")}}))
            }
            _ => None,
        };
        if let Some(fix) = &fix {
            let (_, edit) = v.call(&run, json!([fix])).await;
            assert_eq!(edit["results"][0]["ok"], true, "{case}: {edit}");
        }
        let (status, done) = if fix.is_none() {
            let (_, again) = finish().await;
            assert_eq!(again["error"]["code"], "not_finished", "unchanged: {again}");
            let over = json!({"summary":"Add hint.","remaining":["The hint is faint on purpose."]});
            v.post(&format!("/runs/{run}/finish"), over).await
        } else {
            finish().await
        };
        assert_eq!(status, 200, "{case}: {done}");
        let record = &done["run"];
        let refused = &record["work"]["refused"];
        if case == "repair" {
            assert_eq!(record["status"], "applied", "{record}");
            assert!(refused.is_null(), "{record}");
        } else {
            assert_eq!(record["status"], "awaitingReview", "{case}: {record}");
            assert_eq!(record["work"]["state"], if case == "repeat" { "partial" } else { "checked" }, "{case}");
            // Also what its author handed over: going on with the run doesn't lose it.
            assert_eq!(refused[0]["step"], 2, "{case}: {record}");
        }
    }
}

/// A failed read changes nothing: like a read never made, it leaves the result to be verified
/// on its own, so it needs neither a retry nor a person.
#[tokio::test]
async fn a_failed_read_leaves_the_result_to_its_own_verification() {
    let (v, _ws) = VanGogh::start().await;
    let run = v.start_run(json!({"mode":"apply"})).await;
    let (_, edited) = v
        .call(
            &run,
            json!([
                {"name":"get_node","input":{"id":"99:88"}},
                {"name":"get_node","input":{"id":"1:1"}},
                button()
            ]),
        )
        .await;
    assert_eq!(edited["results"][0]["ok"], false);
    assert_eq!(edited["results"][1]["ok"], true);
    let (_, done) = v.post(&format!("/runs/{run}/finish"), json!({"summary":"Inspect and add button."})).await;
    assert_eq!(done["run"]["status"], "applied", "{done}");
    assert!(done["run"]["work"]["refused"].is_null(), "{done}");
}

#[tokio::test]
async fn a_finish_refusal_survives_cancellation_and_includes_targets_outside_the_display_sample() {
    let (v, _ws) = VanGogh::start().await;
    let run = v.start_run(json!({"mode":"apply","scope":[]})).await;
    let count = vangogh_ai::verify::MAX_LISTED + 1;
    let mut markup = format!(r#"<Screen name="Collection" w=420 h={}>"#, 40 * count + 100);
    for n in 0..count {
        markup.push_str(&format!(r##"<Text x=24 y={} size=14 fill="#F4F4F4">Hint {n}</Text>"##, 20 + 40 * n));
    }
    markup.push_str("</Screen>");
    let (_, created) = v.call(&run, json!([{"name":"markup_apply","input":{"markup":markup}}])).await;
    assert_eq!(created["results"][0]["ok"], true, "{created}");
    let (_, blocked) = v.post(&format!("/runs/{run}/finish"), json!({"summary":"Added hints."})).await;
    assert_eq!(blocked["error"]["code"], "not_finished");
    let before = v.get(&format!("/runs/{run}")).await.1;
    assert_eq!(before["run"]["stepCount"], 2);
    assert_eq!(before["steps"][1]["ok"], false);
    assert!(before["steps"][1]["summary"].as_str().unwrap().contains("contrast/text"));
    assert!(blocked["error"]["message"].as_str().unwrap().contains(&format!("{count} problem")));
    let (code, _) = v.post(&format!("/runs/{run}/cancel"), json!({})).await;
    assert_eq!(code, 200);
    let saved = v.get(&format!("/runs/{run}")).await.1;
    assert_eq!(saved["steps"], before["steps"]);
}

#[tokio::test]
async fn a_chain_of_token_repairs_counts_even_when_other_work_is_outstanding() {
    let (v, _ws) = VanGogh::start().await;
    let run = v.start_run(json!({"mode":"apply","scope":[]})).await;
    let broken = r##"<Vector d="M0 0 l20z" stroke="#444444"/><Vector d="M0 0 l10z" stroke="#444444"/>"##;
    let second = broken.replace("l20z", "l20 40z");
    let corrected = second.replace("l10z", "l10 22z");
    for (source, ok) in [(broken, false), (second.as_str(), false), (corrected.as_str(), true)] {
        let (_, batch) = v.call(&run, json!([{"name":"markup_apply","input":{"markup":source}}])).await;
        assert_eq!(batch["results"][0]["ok"], ok, "{batch}");
    }
    let (_, done) = v
        .post(&format!("/runs/{run}/finish"), json!({"summary":"Drew two paths.","remaining":["Draw the legend."]}))
        .await;
    let info = &done["run"];
    assert_eq!(info["status"], "awaitingReview", "{done}");
    assert_eq!(info["work"]["state"], "partial");
    assert!(info["work"]["refused"].is_null(), "{done}");
}

#[tokio::test]
async fn restricted_agent_receives_the_clipping_finding_without_the_private_screen() {
    let (app, _ws) = VanGogh::start().await;
    app.set_policy(json!({"readScope":"selection"})).await;
    let run = app.start_run(json!({"scope":["1:2"],"mode":"apply"})).await;
    let (_, change) = app
        .call(
            &run,
            json!([
                {"name":"markup_apply","input":{"markup":r#"<Text id="1:2" x=450/>"#}},
                {"name":"run_lint","input":{"rules":["structure/text-overflow"]}}
            ]),
        )
        .await;
    let clean = |body: &Value| {
        // A clock value such as 20:01:18 also contains the string "1:1".
        let mut body = body.clone();
        if let Some(run) = body.get_mut("run").and_then(Value::as_object_mut) {
            run.remove("createdAt");
            run.remove("finishedAt");
        }
        let text = body.to_string();
        assert!(!text.contains("Login") && !text.contains("1:1"), "{text}");
    };
    clean(&change);
    for result in change["results"].as_array().unwrap() {
        assert!(
            result["ok"] == true && result["result"].as_str().unwrap().contains("structure/text-overflow"),
            "{result}"
        );
    }
    let finish = format!("/runs/{run}/finish");
    let (s, refusal) = app.post(&finish, json!({"summary":"Moved."})).await;
    assert_eq!(s, 409, "{refusal}");
    clean(&refusal);
    assert!(refusal.to_string().contains("structure/text-overflow"));
    let (s, response) = app
        .post(&finish, json!({"summary":"Moved.","remaining":["The overflow is intended: a person decides."]}))
        .await;
    assert_eq!(s, 200, "{response}");
    assert_eq!(response["run"]["status"], "awaitingReview");
    clean(&response);
    let (_, review) = app.get(&format!("/runs/{run}")).await;
    assert!(review["run"]["verification"]["lint"]["new"].to_string().contains("Login"), "{review}");
    let (s, response) = app.post(&format!("/runs/{run}/reject"), json!({})).await;
    assert_eq!(s, 200, "{response}");
    clean(&response);
}

#[tokio::test]
async fn a_changed_read_grant_blocks_the_original_batch_even_after_access_returns() {
    let (v, _ws) = VanGogh::start().await;
    for (from, to, restore) in
        [("file", "selection", false), ("pages", "selection", true), ("selection", "file", false)]
    {
        v.set_policy(json!({"readScope":from})).await;
        let run = v.start_run(json!({"mode":"apply","scope":["1:2"]})).await;
        let read = json!({"name":"get_node","input":{"id":"1:2"}});
        let shot = json!({"name":"get_snapshot","input":{"node":"1:2"}});
        let (_, opened) = v.call(&run, json!([read, shot])).await;
        assert!(opened["results"][1]["image"].is_string(), "{opened}");
        v.set_policy(json!({"readScope":to})).await;
        if restore {
            v.set_policy(json!({"readScope":from})).await;
        }
        let (_,held)=v.call(&run,json!([read,shot,
            {"name":"track_work","input":{"id":"login","targets":["1:2"],"expected":"Title","check":{"count":1}}},
            {"name":"node_rename","input":{"id":"1:2","name":"Private copy"}}
        ])).await;
        let replies = held["results"].as_array().unwrap();
        assert_eq!(replies.len(), 4);
        for r in replies {
            assert_eq!(r["ok"], false, "{} → {} {}", from, to, r["result"]);
            assert!(
                r["result"].as_str().unwrap().contains("policy")
                    && r["image"].is_null()
                    && !r.to_string().contains("Welcome")
            );
        }
        let (s, end) = v.post(&format!("/runs/{run}/finish"), json!({"summary":"Done."})).await;
        assert_eq!((s, end["run"]["status"].as_str()), (200, Some("failed")), "{end}");
        assert!(end["run"]["work"].is_null());
        assert!(!v.state.hub.peek_document(&v.file).await.unwrap().nodes.values().any(|n| n.name == "Private copy"));
    }
}

#[tokio::test]
async fn an_earlier_grant_cannot_submit_measurements_or_apply_after_a_policy_change() {
    let (v, mut ws) = VanGogh::start().await;
    let run = v.start_run(json!({"mode":"apply","scope":[]})).await;
    let (_, created) = v.call(&run, json!([button()])).await;
    let rectangle = created["results"][0]["changed"][0].as_str().unwrap();
    let (_, checked) = v
        .call(
            &run,
            json!([{"name":"track_work","input":{
                "id":"only","expected":"Keep exactly two children","targets":["1:1"],"check":{"children":true,"count":2}
            }}]),
        )
        .await;
    assert!(checked["results"][0]["result"].as_str().unwrap().contains("passed"), "{checked}");
    v.set_policy(json!({"readScope":"selection"})).await;
    let (s, end) = v.post(&format!("/runs/{run}/finish"), json!({"summary":"Added a button."})).await;
    assert_eq!((s, end["run"]["status"].as_str()), (200, Some("awaitingReview")), "{end}");
    assert!(
        end["run"]["work"].is_null()
            && end["run"]["verification"].is_null()
            && !end.to_string().contains("Keep exactly")
    );
    assert_eq!(v.state.hub.peek_document(&v.file).await.unwrap().nodes.len(), 4);
    v.set_policy(json!({})).await;
    assert_eq!(v.post(&format!("/runs/{run}/accept"), json!({})).await.0, 403);
    let (_, view) = v.get(&format!("/runs/{run}")).await;
    assert!(view["run"]["work"].to_string().contains("Keep exactly"), "{view}");
    ws.send(Message::Text(json!({"type":"ai.accept","clientSeq":70,"runId":run}).to_string().into())).await.unwrap();
    until(&mut ws, |m| m["type"] == "ack" && m["clientSeq"] == 70).await;
    assert!(v.state.hub.peek_document(&v.file).await.unwrap().nodes.contains_key(&rectangle.parse().unwrap()));
}

#[tokio::test]
async fn an_external_status_after_revocation_withholds_the_original_request() {
    let (v, _socket) = VanGogh::start().await;
    let run = v.start_run(json!({"prompt":"Private title on Login"})).await;
    let (_, call) = v.call(&run, json!([button()])).await;
    assert_eq!(call["results"][0]["ok"], true);
    let (_, response) = v.post(&format!("/runs/{run}/finish"), json!({"summary":"Private change on Login"})).await;
    assert_eq!(response["run"]["status"], "awaitingReview");
    let status = format!("/runs/{run}/status");
    let (_, before) = v.get(&status).await;
    assert_eq!(before["run"]["summary"], "Private change on Login");
    v.set_policy(json!({"readScope":"selection"})).await;
    let (code, after) = v.get(&status).await;
    assert_eq!((code, after["run"]["status"].as_str()), (200, Some("awaitingReview")));
    assert!(after["run"]["error"].as_str().unwrap().contains("read access"));
    for text in ["Private", "Login", "\"1:1\""] {
        assert!(!after.to_string().contains(text), "{after}");
    }
    for action in ["cancel", "reject", "accept"] {
        let (code, response) = v.post(&format!("/runs/{run}/{action}"), json!({})).await;
        assert_eq!(code, 403, "{response}");
    }
    let (_, person) = v.get(&format!("/runs/{run}")).await;
    assert_eq!(person["run"]["summary"], "Private change on Login");
}

#[tokio::test]
async fn a_policy_edit_seen_during_an_active_poll_or_review_also_retires_the_grant() {
    use vangogh_server::policy::{AiPolicy, ReadScope};
    let (v, _socket) = VanGogh::start().await;
    let meta = v.state.ws.project_meta_dir(&v.project).await.unwrap();
    for endpoint in ["status", "accept", "reject", "cancel"] {
        let run = v.start_run(json!({"mode":"apply"})).await;
        let (_, call) = v.call(&run, json!([button()])).await;
        assert_eq!(call["results"][0]["ok"], true);
        AiPolicy { read_scope: ReadScope::Selection, ..Default::default() }.save(&meta).unwrap();
        let path = format!("/runs/{run}/{endpoint}");
        if endpoint == "status" {
            let (_, receipt) = v.get(&path).await;
            assert!(receipt["run"]["error"].as_str().unwrap().contains("read access"));
        } else {
            assert_eq!(v.post(&path, json!({})).await.0, 403);
        }
        AiPolicy::default().save(&meta).unwrap();
        let (_, end) = v.post(&format!("/runs/{run}/finish"), json!({"summary":"Done."})).await;
        assert_eq!(end["run"]["status"], "awaitingReview", "{end}");
        assert!(end["run"]["work"].is_null() && end["run"]["prompt"].is_null());
        assert_eq!(end["run"]["stoppedEarly"].as_str(), Some("Project read access changed. Start a new run."));
        assert_eq!(v.state.hub.peek_document(&v.file).await.unwrap().nodes.len(), 4);
    }
}

/// An unmet deliverable goes back to the agent: Finish is refused with what was measured, the
/// refusal is recorded, and once the agent meets it the run applies.
#[tokio::test]
async fn finish_waits_for_an_unmet_deliverable_and_then_applies() {
    let (v, _ws) = VanGogh::start().await;
    let run = v.start_run(json!({"mode":"apply","scope":[],"prompt":"Stack two rows 8 px apart."})).await;
    let markup = r##"<Screen name="List" w=240 h=120 fill="#fff"><Rect name="First" x=20 y=20 w=200 h=20 fill="#1f4266"/><Rect name="Second" x=20 y=64 w=200 h=20 fill="#1f4266"/></Screen>"##;
    let (_, created) = v.call(&run, json!([{"name":"markup_apply","input":{"markup":markup}}])).await;
    assert_eq!(created["results"][0]["ok"], true, "{created}");
    let id = async |name: &str| {
        let (_, found) = v.call(&run, json!([{"name":"find_layers","input":{"name":name}}])).await;
        let listed = found["results"][0]["result"].as_str().unwrap().to_owned();
        listed.lines().find(|l| l.contains(&format!("“{name}”"))).and_then(|l| l.split(' ').next()).unwrap().to_owned()
    };
    let (first, second) = (id("First").await, id("Second").await);
    let declare = json!({"id":"rows","expected":"Two rows 8 px apart","targets":[first, second],"check":{"gapY":8}});
    let (_, declared) = v.call(&run, json!([{"name":"track_work","input":declare}])).await;
    assert!(declared["results"][0]["result"].as_str().unwrap().contains("Layout failed"), "{declared}");
    let finish = async || v.post(&format!("/runs/{run}/finish"), json!({"summary":"Stacked."})).await;
    let (_, refused) = finish().await;
    let message = refused["error"]["message"].as_str().unwrap_or_default();
    assert_eq!(refused["error"]["code"], "not_finished", "{refused}");
    assert!(message.contains("is not met") && message.contains("expected 8 px (+16 px)"), "{refused}");
    let moved = json!({"command":"node.setPosition","args":{"id":second,"x":20,"y":48}});
    let (_, fixed) = v.call(&run, json!([{"name":"run_command","input":moved}])).await;
    assert!(fixed["results"][0]["result"].as_str().unwrap().contains("Layout passed"), "{fixed}");
    let (status, done) = finish().await;
    assert_eq!((status, done["run"]["status"].as_str()), (200, Some("applied")), "{done}");
    assert!(done["run"]["work"]["refused"].is_null(), "{done}");
}

/// A hidden head is feedback for the author only, even where a project raised its rule to error:
/// the write names it and Finish is not refused. Neither the review, the file's Design Check nor
/// the project's rule list shows it, and the Apply run applies.
#[tokio::test]
async fn a_hidden_arrowhead_reaches_only_the_author() {
    let (v, _ws) = VanGogh::start().await;
    let r = v
        .http
        .put(format!("{}/api/projects/{}/lint-config", v.base, v.project))
        .json(&json!({"rules": {"structure/hidden-arrowhead": "error"}}))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    let config: Value = r.json().await.unwrap();
    assert!(!config["rules"].to_string().contains("hidden-arrowhead"), "{config}");
    let run = v.start_run(json!({"mode":"apply","scope":[],"prompt":"Connect the peer to the inbox."})).await;
    let markup = r##"<Screen name="Network" w=240 h=112 fill="#fff"><Rect name="Inbox" x=154 y=18 w=72 h=62 fill="#1460CC"/><Line name="Peer" x1=42 y1=45 x2=190 y2=45 stroke="#1460CC" strokeWeight=3 endCap="arrow"/></Screen>"##;
    let (_, created) = v.call(&run, json!([{"name":"markup_apply","input":{"markup":markup}}])).await;
    let feedback = created["results"][0]["result"].as_str().unwrap();
    assert!(feedback.contains("structure/hidden-arrowhead") && feedback.contains("end arrowhead"), "{created}");
    let (status, done) = v.post(&format!("/runs/{run}/finish"), json!({"summary":"Connected."})).await;
    assert_eq!((status, done["run"]["status"].as_str()), (200, Some("applied")), "{done}");
    assert!(!done["run"]["verification"].to_string().contains("hidden-arrowhead"), "{done}");
    let lint: Value =
        v.http.get(format!("{}/api/files/{}/lint", v.base, v.file)).send().await.unwrap().json().await.unwrap();
    assert!(lint["findings"].is_array() && !lint.to_string().contains("hidden-arrowhead"), "{lint}");
}

/// A finding that holds Finish can vanish without evidence that it was fixed: here the clipped
/// text is deleted. The run stays with a person: an agent can accept neither all of it nor part
/// of it, before or after a restart.
#[tokio::test]
async fn a_vanished_finding_needs_a_person_after_restart_and_in_part() {
    let (v, _ws) = VanGogh::start().await;
    let run = v.start_run(json!({"mode":"apply","scope":[],"prompt":"Label the inbox."})).await;
    let markup = r##"<Screen name="Network" w=240 h=112 fill="#fff"><Rect name="Inbox" x=154 y=18 w=72 h=62 fill="#1460CC"/><Frame name="Label" w=120 h=40 clip><Text name="Peer" w=400 resize="fixed" size=14>A heading that does not fit</Text></Frame></Screen>"##;
    let (_, created) = v.call(&run, json!([{"name":"markup_apply","input":{"markup":markup}}])).await;
    assert_eq!(created["results"][0]["ok"], true, "{created}");
    let (_, found) = v.call(&run, json!([{"name":"find_layers","input":{"name":"Peer"}}])).await;
    let listed = found["results"][0]["result"].as_str().unwrap().to_owned();
    let line = listed.lines().find(|l| l.contains("“Peer”")).and_then(|l| l.split(' ').next()).unwrap().to_owned();
    let (_, found) = v.call(&run, json!([{"name":"find_layers","input":{"name":"Inbox"}}])).await;
    let listed = found["results"][0]["result"].as_str().unwrap().to_owned();
    let inbox = listed.lines().find(|l| l.contains("“Inbox”")).and_then(|l| l.split(' ').next()).unwrap().to_owned();
    let finish = async || v.post(&format!("/runs/{run}/finish"), json!({"summary":"Connected."})).await;
    let (_, refused) = finish().await;
    assert_eq!(refused["error"]["code"], "not_finished", "{refused}");
    let (_, deleted) = v.call(&run, json!([{"name":"node_delete","input":{"ids":[line]}}])).await;
    assert_eq!(deleted["results"][0]["ok"], true, "{deleted}");
    let (status, done) = finish().await;
    assert_eq!(status, 200, "{done}");
    assert_eq!(
        (done["run"]["status"].as_str(), done["run"]["work"]["state"].as_str()),
        (Some("awaitingReview"), Some("checked"))
    );
    assert_eq!(done["run"]["work"]["refused"][0]["flagged"], true, "{done}");
    for only in [None, Some(json!([{"id": inbox}]))] {
        let body = only.map(|only| json!({"only": only})).unwrap_or(json!({}));
        let (status, v) = v.post(&format!("/runs/{run}/accept"), body).await;
        assert_eq!((status, v["error"]["code"].as_str()), (403, Some("policy")), "{v}");
    }

    let restarted = AppState::open(v._dir.path()).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/api/files/{}/runs/{run}", listener.local_addr().unwrap(), v.file);
    tokio::spawn(async move { axum::serve(listener, router(restarted)).await.unwrap() });
    for body in [json!({}), json!({"only": [{"id": inbox}]})] {
        let r = v.http.post(format!("{base}/accept")).json(&body).send().await.unwrap();
        let status = r.status().as_u16();
        let answer: Value = r.json().await.unwrap();
        assert_eq!((status, answer["error"]["code"].as_str()), (403, Some("policy")), "after restart: {answer}");
    }
    let state: Value = v.http.get(&base).send().await.unwrap().json().await.unwrap();
    assert_eq!(state["run"]["status"], "awaitingReview", "{state}");
}

fn fill(color: &str) -> Value {
    json!({"name": "node_setFill", "input": {"ids": ["1:2"], "color": color}})
}

impl VanGogh {
    async fn carry_on(&self, run: &str, extra: Value) -> (u16, Value) {
        let mut body = json!({"prompt": "Now the label", "agent": {"name": "claude-code"}, "continues": run});
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        self.post("/runs", body).await
    }

    async fn finish(&self, run: &str) -> Value {
        let (s, v) =
            self.post(&format!("/runs/{run}/finish"), json!({"summary": "Done.", "remaining": ["Copy"]})).await;
        assert_eq!(s, 200, "{v}");
        v["run"].clone()
    }

    async fn exec(&self, ws: &mut Ws, command: &str, args: Value) {
        let msg = json!({"type": "exec", "clientSeq": 90, "command": command, "args": args});
        ws.send(Message::Text(msg.to_string().into())).await.unwrap();
        until(ws, |m| m["type"] == "ack" && m["clientSeq"] == 90).await;
    }

    async fn picture(&self, body: Value) -> (u16, Vec<u8>) {
        let url = format!("{}/api/files/{}/export", self.base, self.file);
        let r = self.http.post(url).json(&body).send().await.unwrap();
        (r.status().as_u16(), r.bytes().await.unwrap().to_vec())
    }
}

/// An agent goes on with its own unreviewed work: one run, one suggestion, however many stints.
#[tokio::test]
async fn an_agent_carries_on_its_own_suggestion() {
    let (vangogh, mut ws) = VanGogh::start().await;
    let run = vangogh.start_run(json!({})).await;
    vangogh.call(&run, json!([button()])).await;
    assert_eq!(vangogh.finish(&run).await["status"], "awaitingReview");
    until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] == "awaitingReview").await;
    let (_, waiting) = vangogh.get("/runs?agent=claude-code").await;
    assert_eq!(waiting["runs"][0]["runId"], json!(run), "{waiting}");
    assert_eq!(vangogh.get("/runs?agent=codex").await.1["runs"], json!([]));

    let (s, v) = vangogh.carry_on(&run, json!({})).await;
    assert_eq!((s, &v["runId"], &v["run"]["status"]), (201, &json!(run), &json!("running")), "{v}");
    assert_eq!(v["run"]["prompt"], "Add a sign-in button", "people know it by its task");
    assert_eq!(v["run"]["steering"], json!(["Now the label"]));
    let context = v["context"].as_str().unwrap();
    assert!(context.contains("go on with your run") && context.contains("Rectangle"), "{context}");
    // An open tab follows it back to work, with all of it.
    until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] == "running").await;
    let draft = until(&mut ws, |m| m["type"] == "ai.draft").await;
    assert_eq!(draft["from"], 0);
    assert!(draft["ops"].as_array().unwrap().iter().any(|op| op.to_string().contains("create")), "{draft}");

    let (_, v) = vangogh.call(&run, json!([fill("#C2552D")])).await;
    assert_eq!(v["results"][0]["ok"], true, "{v}");
    let done = vangogh.finish(&run).await;
    assert_eq!((&done["status"], &done["stepCount"]), (&json!("awaitingReview"), &json!(4)), "{done}");
    let (_, v) = vangogh.get(&format!("/runs/{run}")).await;
    let tools: Vec<_> = v["steps"].as_array().unwrap().iter().map(|s| s["tool"].as_str().unwrap()).collect();
    assert_eq!(tools, ["shape_createRectangle", "finish", "node_setFill", "finish"], "both stints are on the record");

    // A person accepts it once, with everything in it.
    let (s, v) = vangogh.post(&format!("/runs/{run}/accept"), json!({})).await;
    assert_eq!((s, v["error"]["code"].as_str()), (403, Some("policy")), "not its agent: {v}");
    ws.send(Message::Text(json!({"type": "ai.accept", "clientSeq": 7, "runId": run}).to_string().into()))
        .await
        .unwrap();
    until(&mut ws, |m| m["type"] == "ai.run" && m["run"]["status"] == "applied").await;
    assert_eq!(vangogh.layers().await, 5);
    let text = vangogh.state.hub.peek_document(&vangogh.file).await.unwrap();
    assert!(serde_json::to_string(&text).unwrap().contains("0.76"), "the second stint's colour is in");
    assert_eq!(vangogh.carry_on(&run, json!({})).await.0, 409, "it was decided");
}

/// A new session may go on the moment the old connection is gone, while the old stint still winds down.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_suggestion_changes_hands_while_its_last_session_winds_down() {
    let (vangogh, _ws) = VanGogh::start().await;
    let (run, mut connection) = vangogh.attach(json!({})).await;
    assert_eq!(vangogh.call(&run, json!([button()])).await.0, 200);
    let url = format!("{}/api/files/{}/runs", vangogh.base, vangogh.file);
    let body = json!({"prompt": "Go on", "agent": {"name": "claude-code"}, "attached": true, "continues": run});
    for stint in 0..25 {
        drop(connection);
        connection = loop {
            let r = vangogh.http.post(&url).json(&body).send().await.unwrap();
            if r.status() == 201 {
                break r;
            }
            assert_eq!(r.status(), 409, "only until the old stint is over");
        };
        connection.chunk().await.unwrap().unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(stint % 5)).await;
        let (s, v) = vangogh.call(&run, json!([button()])).await;
        assert_eq!((s, &v["results"][0]["ok"]), (200, &json!(true)), "stint {stint}: {v}");
    }
    let done = vangogh.finish(&run).await;
    assert_eq!((&done["status"], &done["stepCount"]), (&json!("awaitingReview"), &json!(27)), "{done}");
}

/// Pause AI at any moment of going on leaves the suggestion for a person: it was reviewable before.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pausing_while_an_agent_goes_on_keeps_its_suggestion() {
    let (vangogh, _ws) = VanGogh::start().await;
    let ai = &vangogh.state.ai;
    for round in 0..30 {
        let run = vangogh.start_run(json!({})).await;
        vangogh.call(&run, json!([button()])).await;
        vangogh.finish(&run).await;
        let pause = async {
            tokio::time::sleep(std::time::Duration::from_micros(round * 200)).await;
            vangogh.http.post(format!("{}/api/ai/pause", vangogh.base)).json(&json!({"paused": true})).send().await
        };
        let ((s, v), paused) = tokio::join!(vangogh.carry_on(&run, json!({})), pause);
        assert!(paused.unwrap().status().is_success() && [201, 409].contains(&s), "{s} {v}");
        let kept = vangogh.ended(&run).await;
        assert_eq!(kept["status"], "awaitingReview", "round {round}: {kept}");
        ai.set_paused(false);
    }
}

/// What an agent declared before it stopped still counts after it goes on: finish waits for it, and
/// the receipt covers the steps of both stints. The suggestion then waits for a person, whatever its mode.
#[tokio::test]
async fn a_receipt_covers_the_whole_run() {
    let (v, _ws) = VanGogh::start().await;
    let run = v.start_run(json!({"mode": "apply", "scope": [], "prompt": "Two rows 8 px apart"})).await;
    let markup = r##"<Screen name="List" w=240 h=120 fill="#fff"><Rect name="First" x=20 y=20 w=200 h=20 fill="#1f4266"/><Rect name="Second" x=20 y=64 w=200 h=20 fill="#1f4266"/></Screen>"##;
    let (_, created) = v.call(&run, json!([{"name": "markup_apply", "input": {"markup": markup}}])).await;
    assert_eq!(created["results"][0]["ok"], true, "{created}");
    let id = async |name: &str| {
        let (_, found) = v.call(&run, json!([{"name": "find_layers", "input": {"name": name}}])).await;
        let listed = found["results"][0]["result"].as_str().unwrap().to_owned();
        listed.lines().find(|l| l.contains(&format!("“{name}”"))).and_then(|l| l.split(' ').next()).unwrap().to_owned()
    };
    let (first, second) = (id("First").await, id("Second").await);
    let missing = json!({"name": "node_setFill", "input": {"ids": ["99:99"], "color": "#fff"}});
    let declare =
        json!({"id": "rows", "expected": "Two rows 8 px apart", "targets": [first, second], "check": {"gapY": 8}});
    let (_, answer) = v.call(&run, json!([missing, {"name": "track_work", "input": declare}])).await;
    assert_eq!((&answer["results"][0]["ok"], &answer["results"][1]["ok"]), (&json!(false), &json!(true)), "{answer}");
    let held = v.finish(&run).await;
    assert_eq!((&held["status"], &held["work"]["refused"][0]["step"]), (&json!("awaitingReview"), &json!(3)), "{held}");

    let (_, on) = v.carry_on(&run, json!({})).await;
    assert_eq!((&on["run"]["mode"], &on["run"]["work"]), (&json!("suggest"), &Value::Null), "{on}");
    let context = on["context"].as_str().unwrap();
    assert!(context.contains("Still open: Copy") && context.contains("Declared: rows"), "{context}");
    let finish = async || v.post(&format!("/runs/{run}/finish"), json!({"summary": "Stacked."})).await;
    let (_, refused) = finish().await;
    assert_eq!(refused["error"]["code"], "not_finished", "{refused}");
    let moved = json!({"command": "node.setPosition", "args": {"id": second, "x": 20, "y": 48}});
    let (_, fixed) = v.call(&run, json!([{"name": "run_command", "input": moved}])).await;
    assert!(fixed["results"][0]["result"].as_str().unwrap().contains("Layout passed"), "{fixed}");
    let done = finish().await.1["run"].clone();
    assert_eq!(done["status"], "awaitingReview", "it waited for a person before: {done}");
    assert_eq!(done["work"]["commitments"][0]["result"]["state"], "passed", "{done}");
    let (_, all) = v.get(&format!("/runs/{run}")).await;
    let refused = done["work"]["refused"].as_array().unwrap();
    assert_eq!((refused.len(), &refused[0]["step"]), (1, &json!(3)), "still not made: {done}");
    assert_eq!(all["steps"].as_array().unwrap().len(), 9, "{all}");
}

/// Going on clears a refused change it makes, never the note about a flagged layer it deleted. When the
/// earlier stint broke off, the layer still has to be measured again: fixing it clears the note.
#[tokio::test]
async fn going_on_keeps_the_note_about_a_flagged_layer_until_it_is_fixed() {
    for fixed in [false, true] {
        let (v, _ws) = VanGogh::start().await;
        let run = v.start_run(json!({})).await;
        let faint = json!({"name": "markup_apply", "input": {"parent": "1:1",
            "markup": "<Text name=\"Hint\" x=24 y=300 size=14 fill=\"#F4F4F4\">Faint</Text>"}});
        let (_, made) = v.call(&run, json!([button(), faint])).await;
        let hint = &made["results"][1]["changed"][0];
        let finish = async |more: Value| {
            let mut input = json!({"summary": "Added a button."});
            input.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            v.post(&format!("/runs/{run}/finish"), input).await
        };
        assert_eq!(finish(json!({})).await.0, 409, "the hint is too faint");
        let (_, edit) = v.call(&run, json!([fill("blurple")])).await;
        assert_eq!(edit["results"][0]["ok"], false, "{edit}");
        let held = finish(json!({"remaining": ["The hint is too faint."]})).await.1["run"].clone();
        assert_eq!(held["work"]["refused"].as_array().unwrap().len(), 2, "{held}");

        assert_eq!(v.carry_on(&run, json!({})).await.0, 201);
        let settle = match fixed {
            true => json!({"name": "node_setFill", "input": {"ids": [hint], "color": "#111111"}}),
            false => json!({"name": "node_delete", "input": {"ids": [hint]}}),
        };
        let (_, edits) = v.call(&run, json!([fill("#C2552D"), settle])).await;
        assert!(edits["results"].as_array().unwrap().iter().all(|r| r["ok"] == true), "{edits}");
        let (status, done) = finish(json!({})).await;
        assert_eq!(status, 200, "{done}");
        let left: Vec<_> = done["run"]["work"]["refused"].as_array().into_iter().flatten().collect();
        assert_eq!(left.len(), usize::from(!fixed), "the fill was made: {done}");
        assert!(left.iter().all(|r| r["step"] == 2 && r["flagged"] == true), "{done}");
    }
}

/// The saved copy stays until the run ends: a crash while it works again loses only what was added since.
#[tokio::test]
async fn a_suggestion_carries_on_after_a_restart_and_a_crash() {
    let (vangogh, _ws) = VanGogh::start().await;
    let run = vangogh.start_run(json!({})).await;
    vangogh.call(&run, json!([button()])).await;
    vangogh.finish(&run).await;
    let restarted = AppState::open(vangogh._dir.path()).await.unwrap();
    let doc = restarted.hub.open(&vangogh.file).await.unwrap();
    let body = json!({"prompt": "And again", "agent": {"name": "claude-code"}, "continues": run});
    let started = restarted.ai.start_external(doc.clone(), &vangogh.project, serde_json::from_value(body).unwrap());
    let started = started.await.unwrap();
    assert_eq!(started.run_id, run);
    let calls = vec![serde_json::from_value(fill("#111111")).unwrap()];
    restarted.ai.external_calls(&doc, &run, calls).await.unwrap();
    let session = async |state: &AppState| {
        let found = state.sessions.detail(&vangogh.project, &started.session_id).await.unwrap();
        assert_eq!(found.runs.len(), 1, "one run in its session");
        json!(found.runs[0].info.status)
    };
    assert_eq!(session(&restarted).await, "running");
    let crashed = AppState::open(vangogh._dir.path()).await.unwrap();
    let body = json!({"prompt": "After a crash", "agent": {"name": "claude-code"}, "continues": run});
    assert_eq!(session(&crashed).await, "awaitingReview");
    let doc = crashed.hub.open(&vangogh.file).await.unwrap();
    let again = crashed.ai.start_external(doc, &vangogh.project, serde_json::from_value(body).unwrap()).await.unwrap();
    assert_eq!((again.run.step_count, again.run.steering.len()), (2, 1));
}

#[tokio::test]
async fn only_its_agent_carries_a_suggestion_on_and_a_persons_decision_is_final() {
    let (vangogh, mut ws) = VanGogh::start().await;
    let refused = async |run: &str, extra: Value, code: &str| {
        let (s, v) = vangogh.carry_on(run, extra.clone()).await;
        assert!(s >= 400 && v["error"]["code"] == code, "{extra} should be refused with {code}: {s} {v}");
    };
    let run = vangogh.start_run(json!({})).await;
    vangogh.call(&run, json!([button(), fill("#C2552D")])).await;
    refused(&run, json!({}), "invalid_state").await;
    vangogh.finish(&run).await;
    refused(&run, json!({"agent": {"name": "codex"}}), "policy").await;
    refused("01NONE", json!({}), "not_found").await;
    for own in
        [json!({"scope": ["1:1"]}), json!({"mode": "apply"}), json!({"skill": "tidy"}), json!({"sessionId": "x"})]
    {
        refused(&run, own, "invalid_args").await;
    }

    // An unrelated edit is no obstacle. One to the same layer is the person's to settle.
    vangogh.exec(&mut ws, "text.create", json!({"parent": "1:1", "characters": "Help"})).await;
    let (s, v) = vangogh.carry_on(&run, json!({})).await;
    assert_eq!(s, 201, "{v}");
    vangogh.finish(&run).await;
    vangogh.exec(&mut ws, "node.setFill", json!({"ids": ["1:2"], "color": "#0000FF"})).await;
    refused(&run, json!({}), "conflict").await;
    let blue = vangogh.state.hub.peek_document(&vangogh.file).await.unwrap();
    assert_eq!(vangogh.get(&format!("/runs/{run}")).await.1["run"]["status"], "awaitingReview");

    // Stopped by a person: kept for them, with both stints, and not its agent's any more.
    vangogh.exec(&mut ws, "node.setFill", json!({"ids": ["1:2"], "color": "#000000"})).await;
    let stopped = vangogh.start_run(json!({})).await;
    vangogh.call(&stopped, json!([button()])).await;
    vangogh.finish(&stopped).await;
    assert_eq!(vangogh.carry_on(&stopped, json!({})).await.0, 201);
    vangogh.call(&stopped, json!([button()])).await;
    ws.send(Message::Text(json!({"type": "ai.cancel", "clientSeq": 8, "runId": stopped}).to_string().into()))
        .await
        .unwrap();
    let kept = vangogh.ended(&stopped).await;
    assert_eq!(
        (&kept["status"], &kept["stoppedEarly"]),
        (&json!("awaitingReview"), &json!("stopped by user")),
        "{kept}"
    );
    assert!(kept["summary"].as_str().unwrap().contains("2 additions"), "{kept}");
    refused(&stopped, json!({}), "policy").await;

    // Its agent throws its own away: gone for good, with the copy that was saved before. While the
    // project lets the AI read less than when it was made, it is not even listed.
    let mine = vangogh.start_run(json!({})).await;
    vangogh.call(&mine, json!([button()])).await;
    vangogh.finish(&mine).await;
    let listed = async || {
        let (_, v) = vangogh.get("/runs?agent=claude-code").await;
        v["runs"].as_array().unwrap().iter().any(|r| r["runId"] == json!(mine))
    };
    assert!(listed().await);
    vangogh.set_policy(json!({"readScope": "selection"})).await;
    assert!(!listed().await);
    refused(&mine, json!({}), "policy").await;
    vangogh.set_policy(json!({})).await;
    assert_eq!(vangogh.carry_on(&mine, json!({})).await.0, 201);
    assert_eq!(vangogh.post(&format!("/runs/{mine}/cancel"), json!({})).await.0, 200);
    let restarted = AppState::open(vangogh._dir.path()).await.unwrap();
    let doc = restarted.hub.open(&vangogh.file).await.unwrap();
    let e =
        restarted.ai.external_calls(&doc, &mine, vec![serde_json::from_value(button()).unwrap()]).await.unwrap_err();
    assert!(e.message.contains("cancelled"), "{}", e.message);
    assert_eq!(vangogh.state.hub.peek_document(&vangogh.file).await.unwrap().nodes.len(), blue.nodes.len());
}

/// A run limited to some layers is still limited to them, for reading and changing, when its agent goes on.
#[tokio::test]
async fn going_on_never_widens_what_an_agent_may_touch() {
    let (vangogh, _ws) = VanGogh::start().await;
    vangogh.set_policy(json!({"readScope": "selection"})).await;
    let run = vangogh.start_run(json!({"scope": ["1:2"]})).await;
    let (_, v) = vangogh.call(&run, json!([fill("#C2552D")])).await;
    assert_eq!(v["results"][0]["ok"], true, "{v}");
    let before = vangogh.finish(&run).await;

    let (s, on) = vangogh.carry_on(&run, json!({})).await;
    assert_eq!(s, 201, "{on}");
    assert_eq!((&on["run"]["scope"], &on["run"]["grant"]), (&json!(["1:2"]), &before["grant"]), "{on}");
    assert_eq!(on["run"]["grant"]["selectionOnly"], true, "{on}");
    let outside = json!([
        {"name": "node_setFill", "input": {"ids": ["1:1"], "color": "#111111"}},
        {"name": "get_node", "input": {"ids": ["1:1"]}},
        fill("#111111")
    ]);
    let (_, v) = vangogh.call(&run, outside).await;
    let ok: Vec<_> = v["results"].as_array().unwrap().iter().map(|r| r["ok"] == true).collect();
    assert_eq!(ok, [false, false, true], "{v}");
}

/// What an agent may save as a picture: its own work before anyone reviewed it, within its reach.
#[tokio::test]
async fn unreviewed_work_exports_as_its_agent_left_it() {
    let (vangogh, _ws) = VanGogh::start().await;
    let ask = |run: Option<&str>| json!({"ids": ["1:1"], "format": "png", "run": run});
    let (_, saved) = vangogh.picture(ask(None)).await;
    let run = vangogh.start_run(json!({})).await;
    vangogh.call(&run, json!([button(), fill("#C2552D")])).await;
    let (s, working) = vangogh.picture(ask(Some(&run))).await;
    assert!(s == 200 && working != saved && working.starts_with(b"\x89PNG"), "{s}");
    vangogh.finish(&run).await;
    let (s, waiting) = vangogh.picture(ask(Some(&run))).await;
    assert!(s == 200 && waiting == working, "the same picture while it waits for review: {s}");
    assert_eq!(vangogh.picture(ask(None)).await.1, saved, "the design itself is untouched");
    let pdf = vangogh.http.post(format!("{}/api/files/{}/export/pdf", vangogh.base, vangogh.file));
    let pdf = pdf.json(&json!({"ids": ["1:1"], "run": run})).send().await.unwrap();
    assert!(pdf.status().is_success() && pdf.bytes().await.unwrap().starts_with(b"%PDF"));
    assert_eq!(vangogh.picture(ask(Some("01NONE"))).await.0, 404);

    vangogh.set_policy(json!({"readScope": "selection"})).await;
    let (s, body) = vangogh.picture(ask(Some(&run))).await;
    assert_eq!(s, 403, "its read access changed: {}", String::from_utf8_lossy(&body));
    let narrow = vangogh.start_run(json!({"scope": ["1:2"]})).await;
    let (s, body) = vangogh.picture(ask(Some(&narrow))).await;
    assert!(s >= 400 && String::from_utf8_lossy(&body).contains("out_of_scope"), "{s}");
    let own = json!({"ids": ["1:2"], "format": "png", "run": narrow});
    assert_eq!(vangogh.picture(own).await.0, 200);
    assert_eq!(vangogh.post(&format!("/runs/{run}/cancel"), json!({})).await.0, 403);
}
