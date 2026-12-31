//! Interact's code runs (docs/api § Live apps: Run AI on all comments): the AI works through the
//! open comments of a codebase's file by editing the codebase in place, replies in each thread as
//! it goes, keeps its changes per thread, and one thread's changes undo exactly; `@ai` on a live
//! comment runs the code agent too. The AI is scripted (`FakeProvider`).

use crate::support;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use support::call;
use vangogh_adapters::FakeProvider;
use vangogh_ai::Provider;
use vangogh_ai::messages::Turn;
use vangogh_server::ai::AdapterConfig;
use vangogh_server::lens::LensConfig;
use vangogh_server::{AppState, router};

fn tool_turn(calls: &[(&str, &str, Value)]) -> Turn {
    Turn {
        content: calls
            .iter()
            .map(|(id, name, input)| json!({"type":"tool_use","id":id,"name":name,"input":input}))
            .collect(),
        kind: vangogh_ai::messages::TurnKind::Tools,
        ..Default::default()
    }
}

struct Setup {
    app: axum::Router,
    fake: Arc<Provider>,
    file: String,
    code: std::path::PathBuf,
    binding: std::path::PathBuf,
    logs: std::path::PathBuf,
    home: String,
    _tmp: tempfile::TempDir,
}

/// A static site opened with Lens (the fake driver), and the AI scripted.
async fn setup() -> Setup {
    let tmp = tempfile::tempdir().unwrap();
    let fake = Arc::new(Provider::new(FakeProvider::new(vec![])));
    let state = AppState::open_with_ai(tmp.path().join("ws"), AdapterConfig::Provider(fake.clone()), "sonnet".into())
        .await
        .unwrap();
    state.lens.set_config(LensConfig {
        driver: Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/lens/fake-lens.mjs"),
        cache: tmp.path().join("cache"),
        ports: Some((7485, 7499)),
        widths: vec![1440],
        workers: 1,
        dev_timeout: support::HANG,
        fonts: tmp.path().join("lens-fonts"),
    });
    let code = tmp.path().join("site");
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(code.join("index.html"), "<h1>Kit</h1><button class=\"cta\">Go</button>\n").unwrap();
    std::fs::write(code.join("style.css"), ".cta { padding: 4px; }\n").unwrap();
    let ws = state.ws.clone();
    let app = router(state);
    let (s, opened) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": code }))).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{opened}");
    let run = opened["run"]["id"].as_str().unwrap().to_string();
    support::wait_for("the Lens run", async || {
        let (_, r) = call(&app, Method::GET, &format!("/api/lens/runs/{run}"), None).await;
        r["status"] == "done"
    })
    .await;
    let file = opened["fileId"].as_str().unwrap().to_string();
    let project = opened["projectId"].as_str().unwrap();
    let binding = ws.root().join(".vangogh-workspace/lens").join(format!("{project}.json"));
    let logs = ws.project_meta_dir(project).await.unwrap().join("code-runs");
    let (_, doc) = call(&app, Method::GET, &format!("/api/files/{file}/document"), None).await;
    let home = doc["nodes"]
        .as_object()
        .unwrap()
        .values()
        .find(|n| n["name"] == "Home · Desktop")
        .map(|n| n["id"].as_str().unwrap().to_string())
        .unwrap();
    Setup { app, fake, file, code, binding, logs, home, _tmp: tmp }
}

impl Setup {
    fn script(&self, turn: Turn) {
        let f = self.fake.implementation::<vangogh_adapters::FakeProvider>().unwrap();
        f.push(turn);
    }

    async fn comment(&self, body: &str, selector: &str) -> String {
        let live = json!({
            "path": "/", "title": "Kit", "selector": selector, "label": "button “Go”", "text": "Go",
            "html": "<button class=\"cta\">Go</button>", "at": {"x": 0.5, "y": 0.5}, "viewport": {"x": 1440.0, "y": 900.0}
        });
        let anchor = json!({"pageId": "0:1", "nodeId": self.home, "offset": {"x": 10, "y": 10}, "point": {"x": 10, "y": 10}, "live": live});
        let (s, t) = call(
            &self.app,
            Method::POST,
            &format!("/api/files/{}/comments", self.file),
            // The editor's runtime choice (the server default), used if the body says `@ai`.
            Some(json!({"anchor": anchor, "body": body, "runtime": {}})),
        )
        .await;
        assert_eq!(s, StatusCode::CREATED, "{t}");
        t["thread"]["id"].as_str().or(t["id"].as_str()).unwrap().to_string()
    }

    async fn threads(&self) -> Vec<Value> {
        call(&self.app, Method::GET, &format!("/api/files/{}/comments", self.file), None)
            .await
            .1
            .as_array()
            .unwrap()
            .clone()
    }

    async fn run_status(&self, run: &str) -> Value {
        let (_, r) = call(&self.app, Method::GET, &format!("/api/files/{}/runs/{run}", self.file), None).await;
        r["run"].clone()
    }
}

#[tokio::test]
async fn legacy_code_undo_requires_the_current_projects_local_lens_source() {
    let s = setup().await;
    let thread = s.comment("Keep the original padding", ".cta").await;
    let code = s.code.canonicalize().unwrap();
    let other = s._tmp.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let after = std::fs::read_to_string(code.join("style.css")).unwrap();
    std::fs::write(other.join("style.css"), &after).unwrap();

    // Older logs lack `undone` and can survive a crash before the run receipt is written.
    let run = "01J00000000000000000000001";
    let path = s.logs.join(format!("{run}.json"));
    std::fs::create_dir_all(&s.logs).unwrap();
    let record = |root: &Path| {
        json!({
            "root": root, "fileId": s.file,
            "edits":[{"thread": thread, "path":"style.css", "before":"previous", "after":after}]
        })
        .to_string()
    };
    let endpoint = format!("/api/files/{}/comments/{thread}/undo", s.file);
    let undo = || call(&s.app, Method::POST, &endpoint, Some(json!({"runId":run})));
    std::fs::write(&path, record(&other)).unwrap();
    assert_eq!(undo().await.0, StatusCode::BAD_REQUEST, "the saved root cannot redirect undo");
    assert_eq!(std::fs::read_to_string(other.join("style.css")).unwrap(), after);

    std::fs::write(&path, record(&code)).unwrap();
    let stale = s.binding.with_file_name("01J00000000000000000000002.json");
    std::fs::rename(&s.binding, &stale).unwrap();
    let cb = format!("/api/files/{}/codebase", s.file);
    assert_eq!(call(&s.app, Method::GET, &cb, None).await, (StatusCode::OK, Value::Null));
    assert_eq!(undo().await.0, StatusCode::NOT_FOUND, "a detached project's matching file ID grants nothing");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&stale, &s.binding).unwrap();
        assert_eq!(undo().await.0, StatusCode::NOT_FOUND);
        std::fs::remove_file(&s.binding).unwrap();
    }
    assert_eq!(std::fs::read_to_string(code.join("style.css")).unwrap(), after);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), record(&code));

    // The original project/file IDs and a minimal old Lens binding still work.
    let binding = |file: &str| json!({"source":{"path":code},"files":[file]}).to_string();
    std::fs::write(&s.binding, binding("01J00000000000000000000003")).unwrap();
    assert_eq!(undo().await.0, StatusCode::NOT_FOUND);
    std::fs::write(&s.binding, binding(&s.file)).unwrap();
    #[cfg(unix)]
    {
        let moved = code.with_file_name("moved");
        std::fs::rename(&code, &moved).unwrap();
        std::os::unix::fs::symlink(&other, &code).unwrap();
        assert_eq!(call(&s.app, Method::GET, &cb, None).await.1["editable"], false);
        assert_eq!(undo().await.0, StatusCode::NOT_FOUND);
        assert_eq!(std::fs::read_to_string(other.join("style.css")).unwrap(), after);
        std::fs::remove_file(&code).unwrap();
        std::fs::rename(&moved, &code).unwrap();
    }
    assert_eq!(undo().await.0, StatusCode::OK);
    assert_eq!(std::fs::read_to_string(code.join("style.css")).unwrap(), "previous");
}

#[tokio::test]
async fn run_ai_on_all_comments_edits_the_code_replies_in_each_thread_and_undoes_one() {
    let s = setup().await;
    // The file comes from a folder the AI can change.
    let (_, cb) = call(&s.app, Method::GET, &format!("/api/files/{}/codebase", s.file), None).await;
    assert_eq!((cb["editable"].clone(), cb["source"].as_str()), (json!(true), s.code.canonicalize().unwrap().to_str()));
    let t1 = s.comment("Make this button roomier", ".cta").await;
    let t2 = s.comment("And say “Start” instead", ".cta").await;
    s.script(tool_turn(&[("1", "search_code", json!({"pattern": "cta"}))]));
    s.script(tool_turn(&[
        ("2", "edit_file", json!({"path": "style.css", "old_text": "4px", "new_text": "12px 20px", "comment": t1})),
        ("3", "reply", json!({"comment": t1, "text": "Gave the button more padding."})),
        ("4", "edit_file", json!({"path": "index.html", "old_text": ">Go<", "new_text": ">Start<", "comment": t2})),
        ("5", "reply", json!({"comment": t2, "text": "The button says Start now."})),
        ("6", "finish", json!({"summary": "Roomier button that says Start."})),
    ]));
    let (st, started) =
        call(&s.app, Method::POST, &format!("/api/files/{}/comments/fix", s.file), Some(json!({}))).await;
    assert_eq!(st, StatusCode::OK, "{started}");
    assert_eq!(started["threads"], 2);
    let run = started["runId"].as_str().unwrap().to_string();
    support::wait_for("the run to end", async || s.run_status(&run).await["status"] != "running").await;
    let info = s.run_status(&run).await;
    assert_eq!(info["status"], "completed", "{info:#}");
    assert_eq!(info["summary"], "Roomier button that says Start.", "{info:#}");
    // The code changed in place.
    assert_eq!(std::fs::read_to_string(s.code.join("style.css")).unwrap(), ".cta { padding: 12px 20px; }\n");
    assert!(std::fs::read_to_string(s.code.join("index.html")).unwrap().contains(">Start<"));
    // Each thread has its reply, naming the files, linked to the run and its session.
    let threads = s.threads().await;
    let reply = |id: &str| threads.iter().find(|t| t["id"] == id).unwrap()["comments"][1].clone();
    assert_eq!(reply(&t1)["body"], "Gave the button more padding.\n\nChanged: `style.css`");
    assert_eq!((reply(&t1)["author"]["kind"].clone(), reply(&t1)["runId"].as_str()), (json!("ai"), Some(run.as_str())));
    assert_eq!(reply(&t2)["body"], "The button says Start now.\n\nChanged: `index.html`");
    assert!(threads.iter().all(|t| t["sessionId"] == started["sessionId"]));
    // The model was told where each comment was left.
    let f = s.fake.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let first = f.requests.lock().unwrap()[0]["messages"][0]["content"][0]["text"].as_str().unwrap().to_string();
    assert!(
        first.contains(&format!(
            "<comment id=\"{t1}\">\nLeft in the live app at / (1440 px wide), on button “Go” — selector `.cta`"
        )),
        "{first}"
    );
    // What changed, per thread; undo one thread's changes exactly.
    let (_, changes) = call(&s.app, Method::GET, &format!("/api/files/{}/code-runs/{run}", s.file), None).await;
    assert_eq!(
        changes["changes"],
        json!([
            {"thread": t1, "path": "style.css", "created": false},
            {"thread": t2, "path": "index.html", "created": false}
        ])
    );
    let (st, undone) =
        call(&s.app, Method::POST, &format!("/api/files/{}/comments/{t1}/undo", s.file), Some(json!({"runId": run})))
            .await;
    assert_eq!(
        (st, undone["restored"].clone(), undone["conflicts"].clone()),
        (StatusCode::OK, json!(["style.css"]), json!([]))
    );
    assert_eq!(std::fs::read_to_string(s.code.join("style.css")).unwrap(), ".cta { padding: 4px; }\n");
    assert!(
        std::fs::read_to_string(s.code.join("index.html")).unwrap().contains(">Start<"),
        "the other thread's change stays"
    );
    let threads = s.threads().await;
    let t1_now = threads.iter().find(|t| t["id"] == t1).unwrap();
    assert_eq!(t1_now["comments"].as_array().unwrap().last().unwrap()["body"], "Undone: put back `style.css`.");
    let (st, _) =
        call(&s.app, Method::POST, &format!("/api/files/{}/comments/{t1}/undo", s.file), Some(json!({"runId": run})))
            .await;
    assert_eq!(st, StatusCode::BAD_REQUEST, "only once");
    let (_, changes) = call(&s.app, Method::GET, &format!("/api/files/{}/code-runs/{run}", s.file), None).await;
    assert_eq!(changes["undone"], json!([t1]));
    // Undo leaves a file changed since alone, and says so.
    std::fs::write(s.code.join("index.html"), "<h1>Edited by hand</h1>").unwrap();
    let (_, undone) =
        call(&s.app, Method::POST, &format!("/api/files/{}/comments/{t2}/undo", s.file), Some(json!({"runId": run})))
            .await;
    assert_eq!(undone["conflicts"], json!(["index.html"]));
    assert_eq!(std::fs::read_to_string(s.code.join("index.html")).unwrap(), "<h1>Edited by hand</h1>");
}

#[tokio::test]
async fn ai_on_a_live_comment_runs_the_code_agent_and_unanswered_comments_hear_why() {
    let s = setup().await;
    // `@ai` started a code run for this thread; the scripted AI ends without replying.
    s.script(Turn {
        content: vec![json!({"type":"text","text":"Hmm."})],
        kind: vangogh_ai::messages::TurnKind::Answer,
        ..Default::default()
    });
    // Install the reply before the comment starts its worker.
    let t = s.comment("@ai a bit more padding", ".cta").await;
    support::wait_for("the thread's reply", async || {
        let threads = s.threads().await;
        threads[0]["comments"].as_array().unwrap().len() == 2
    })
    .await;
    let threads = s.threads().await;
    let thread = threads.iter().find(|x| x["id"] == t).unwrap();
    assert_eq!(thread["comments"][1]["body"], "I didn't get to this one.");
    assert!(thread["sessionId"].is_string());
    // …and the run ends (its replies are all posted first).
    let run = thread["comments"][1]["runId"].as_str().unwrap().to_string();
    support::wait_for("the run to end", async || s.run_status(&run).await["status"] == "completed").await;
    let f = s.fake.implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let tools: Vec<String> = f.requests.lock().unwrap()[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    assert!(
        tools.contains(&"edit_file".to_string()) && !tools.contains(&"markup_apply".to_string()),
        "the code agent's tools"
    );
    // Nothing open: nothing to run; a file not opened from code has no codebase.
    let (_, resolved) =
        call(&s.app, Method::PATCH, &format!("/api/files/{}/comments/{t}", s.file), Some(json!({"resolved": true})))
            .await;
    assert_eq!(resolved["resolved"], true);
    let (st, e) = call(&s.app, Method::POST, &format!("/api/files/{}/comments/fix", s.file), Some(json!({}))).await;
    assert_eq!(
        (st, e["error"]["message"].as_str()),
        (StatusCode::BAD_REQUEST, Some("There are no open comments to work on"))
    );
}
