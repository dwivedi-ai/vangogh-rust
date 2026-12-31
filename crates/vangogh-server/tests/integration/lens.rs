//! vanGogh Lens in the app (S4.10 Slice A; docs/api § Lens): probe, open (consent, again,
//! existing), runs streaming screens into a file through commands, cancel, the ask rung, and
//! Open folder refusing codebases. The capture driver is `tests/lens/fake-lens.mjs` (a real
//! capture of a tiny page as its answer; no Chrome); dev servers are small Python servers.

use crate::support;

use axum::http::{Method, StatusCode};
use futures::StreamExt;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;
use support::call;
use vangogh_server::lens::LensConfig;
use vangogh_server::{AppState, router};

/// A server whose runs use the fake driver, this package's ports and a cache in `dir`.
async fn lens_server(dir: &Path) -> (axum::Router, AppState) {
    let state = AppState::open(dir.join("ws")).await.unwrap();
    state.lens.set_config(LensConfig {
        driver: Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/lens/fake-lens.mjs"),
        cache: dir.join("cache"),
        ports: Some((7455, 7469)),
        widths: vec![1440, 390],
        workers: 2,
        dev_timeout: support::HANG,
        fonts: dir.join("lens-fonts"),
    });
    (router(state.clone()), state)
}

/// Wait (up to a minute: real processes start) until the run's status is one of `want`.
async fn wait_status(app: &axum::Router, run: &str, want: &[&str]) -> Value {
    for _ in 0..1200 {
        let (_, r) = call(app, Method::GET, &format!("/api/lens/runs/{run}"), None).await;
        if want.contains(&r["status"].as_str().unwrap_or_default()) {
            return r;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (_, r) = call(app, Method::GET, &format!("/api/lens/runs/{run}"), None).await;
    panic!("run never reached {want:?}: {r:#}");
}

fn folder(root: &Path, name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = root.join(name);
    for (f, text) in files {
        let p = dir.join(f);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    dir
}

/// The file's screens: (name, device, variantOf name, x, y).
async fn screens(app: &axum::Router, file: &str) -> Vec<(String, String, Option<String>, f64, f64)> {
    let (s, doc) = call(app, Method::GET, &format!("/api/files/{file}/document"), None).await;
    assert_eq!(s, StatusCode::OK);
    let nodes = doc["nodes"].as_object().unwrap();
    let page = nodes.values().find(|n| n["kind"] == "page").unwrap();
    assert_eq!(page["name"], "Screens");
    let name = |id: &str| nodes[id]["name"].as_str().unwrap().to_string();
    let mut out: Vec<_> = nodes
        .values()
        .filter(|n| n["parent"] == page["id"])
        .map(|n| {
            let t = &n["transform"];
            (
                n["name"].as_str().unwrap().to_string(),
                n["screen"]["device"].as_str().unwrap_or_default().to_string(),
                n["screen"]["variantOf"].as_str().map(name),
                t["e"].as_f64().unwrap_or(0.0),
                t["f"].as_f64().unwrap_or(0.0),
            )
        })
        .collect();
    out.sort_by(|a, b| a.4.total_cmp(&b.4).then(a.3.total_cmp(&b.3)));
    out
}

#[tokio::test]
async fn probe_answers_the_plan_and_refuses_bad_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = lens_server(tmp.path()).await;
    let kit = folder(tmp.path(), "kit", &[("index.html", "<h1>Kit</h1>"), ("pricing.html", "<h1>Pricing</h1>")]);
    let (s, plan) = call(&app, Method::POST, "/api/lens/probe", Some(json!({ "path": kit }))).await;
    assert_eq!(s, StatusCode::OK, "{plan}");
    assert_eq!(
        (
            plan["name"].clone(),
            plan["summary"].clone(),
            plan["rungs"].clone(),
            plan["commands"].clone(),
            plan["needsConsent"].clone()
        ),
        (json!("kit"), json!("HTML site · 2 pages"), json!(["static"]), json!([]), json!(false))
    );
    let app_dir =
        folder(tmp.path(), "app", &[("package.json", r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"6"}}"#)]);
    let (_, plan) = call(&app, Method::POST, "/api/lens/probe", Some(json!({ "path": app_dir }))).await;
    assert_eq!(plan["commands"], json!(["npm install --no-package-lock", "npm run dev -- --port <port> --strictPort"]));
    assert_eq!((plan["needsConsent"].clone(), plan["rungs"].clone()), (json!(true), json!(["dev", "ask"])));
    let (_, plan) = call(&app, Method::POST, "/api/lens/probe", Some(json!({ "url": "http://localhost:3000/" }))).await;
    assert_eq!((plan["rungs"].clone(), plan["name"].clone()), (json!(["url"]), json!("localhost-3000")));
    for (body, status) in [
        (json!({ "path": "relative/dir" }), StatusCode::BAD_REQUEST),
        (json!({ "path": tmp.path().join("missing") }), StatusCode::NOT_FOUND),
        (json!({ "url": "ftp://example.com" }), StatusCode::BAD_REQUEST),
    ] {
        assert_eq!(call(&app, Method::POST, "/api/lens/probe", Some(body.clone())).await.0, status, "{body}");
    }
    // The probe wrote nothing anywhere.
    assert!(!kit.join("vangogh.project.json").exists() && !kit.join(".vangogh").exists());
}

#[tokio::test]
async fn a_static_folder_streams_every_screen_as_device_variants() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state) = lens_server(tmp.path()).await;
    let kit = folder(tmp.path(), "kit", &[("index.html", "<h1>Kit</h1>"), ("about.html", "<h1>About</h1>")]);
    let (s, opened) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": kit }))).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{opened}");
    let (pid, fid) =
        (opened["projectId"].as_str().unwrap().to_string(), opened["fileId"].as_str().unwrap().to_string());
    let run_id = opened["run"]["id"].as_str().unwrap().to_string();
    let run = wait_status(&app, &run_id, &["done", "failed"]).await;
    assert_eq!(
        (run["status"].clone(), run["line"].clone(), run["rung"].clone()),
        (json!("done"), json!("4 screens."), json!("static"))
    );
    assert_eq!(run["screens"], json!({ "done": 4, "total": 4 }));
    assert_eq!(
        run["routes"],
        json!([{ "path": "/", "state": "captured" }, { "path": "/about/", "state": "captured" }])
    );
    // Rows = routes, columns = devices; Phone screens are variants of their route's Desktop.
    let got = screens(&app, &fid).await;
    let names: Vec<_> = got.iter().map(|s| (s.0.as_str(), s.1.as_str(), s.2.as_deref())).collect();
    assert_eq!(
        names,
        [
            ("Home · Desktop", "desktop", None),
            ("Home · Phone", "phone", Some("Home · Desktop")),
            ("about · Desktop", "desktop", None),
            ("about · Phone", "phone", Some("about · Desktop")),
        ]
    );
    assert_eq!((got[1].3, got[1].4), (1440.0 + 160.0, 0.0));
    // Each screen is one system transaction labelled by route and device.
    let history =
        std::fs::read_to_string(state.ws.root().join("kit/.vangogh/history").join(format!("{fid}.jsonl"))).unwrap();
    let mut labels: Vec<(String, String)> = history
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .map(|e| (e["label"].as_str().unwrap().to_string(), e["actor"].to_string()))
        .collect();
    labels.sort();
    let system = json!({ "type": "system" }).to_string();
    assert_eq!(
        labels,
        ["Lens: / · Desktop", "Lens: / · Phone", "Lens: /about/ · Desktop", "Lens: /about/ · Phone"]
            .map(|l| (l.to_string(), system.clone()))
    );
    // The image the page shows is in the project's blob store.
    assert!(
        state
            .ws
            .root()
            .join("kit/.vangogh/blobs/228215e2dae3b473e932554cdad4cf7285d1ed7557d4bd04096ca462b12a59fd")
            .exists()
    );
    // The project is vanGogh's (in the workspace), linked to the codebase in vanGogh's metadata only.
    let meta: Value = serde_json::from_slice(
        &std::fs::read(state.ws.root().join(format!(".vangogh-workspace/lens/{pid}.json"))).unwrap(),
    )
    .unwrap();
    assert_eq!(meta["source"]["path"], json!(kit.canonicalize().unwrap()));
    assert!(
        !kit.join("vangogh.project.json").exists() && !kit.join(".vangogh").exists(),
        "nothing written into the codebase"
    );
    // Opened before: the earlier file; `again`: a new file in the same project.
    let (s, before) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": kit }))).await;
    assert_eq!((s, before["run"].clone(), before["fileId"].clone()), (StatusCode::OK, Value::Null, json!(fid)));
    let (_, plan) = call(&app, Method::POST, "/api/lens/probe", Some(json!({ "path": kit }))).await;
    assert_eq!(plan["existing"], json!({ "projectId": pid, "fileId": fid }));
    let (s, again) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": kit, "again": true }))).await;
    assert_eq!((s, again["projectId"].clone()), (StatusCode::ACCEPTED, json!(pid)));
    assert_ne!(again["fileId"], json!(fid));
    wait_status(&app, again["run"]["id"].as_str().unwrap(), &["done"]).await;
    let (_, runs) = call(&app, Method::GET, &format!("/api/lens/runs?fileId={fid}"), None).await;
    assert_eq!(runs.as_array().unwrap().len(), 1);
    // A second codebase with the same name gets its own project.
    let other = folder(&tmp.path().join("elsewhere"), "kit", &[("index.html", "<h1>Other</h1>")]);
    let (_, o) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": other }))).await;
    let (_, p) = call(&app, Method::GET, &format!("/api/projects/{}", o["projectId"].as_str().unwrap()), None).await;
    assert_eq!(p["name"], "kit 2");
    wait_status(&app, o["run"]["id"].as_str().unwrap(), &["done"]).await;
}

/// Open `code` saying yes to the plan the server asks about (as the app does).
async fn open_consenting(app: &axum::Router, code: &Path) -> Value {
    let (_, plan) = call(app, Method::POST, "/api/lens/probe", Some(json!({ "path": code }))).await;
    let body = json!({ "path": code, "consent": true, "consentKey": plan["consentKey"] });
    let (s, opened) = call(app, Method::POST, "/api/lens/open", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{opened}");
    opened
}

/// A dev script that prints its URL like a dev server (Python: always on this machine).
const DEV_SERVER: &str = r#"
import http.server, os
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200); self.send_header("content-type", "text/html"); self.end_headers()
        self.wfile.write(b"<!doctype html><html><body>dev</body></html>")
    def log_message(self, *a): pass
s = http.server.HTTPServer(("127.0.0.1", int(os.environ["PORT"])), H)
print("  Local:   http://localhost:%d/" % s.server_port, flush=True)
s.serve_forever()
"#;

#[tokio::test]
async fn running_code_needs_consent_once_and_the_dev_server_stops_with_the_run() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state) = lens_server(tmp.path()).await;
    let code = folder(
        tmp.path(),
        "devapp",
        &[
            ("package.json", r#"{"name":"devapp","scripts":{"dev":"python3 dev.py"}}"#),
            ("dev.py", DEV_SERVER),
            ("node_modules/.keep", ""),
        ],
    );
    let (s, e) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": code }))).await;
    assert_eq!((s, e["error"]["code"].clone()), (StatusCode::CONFLICT, json!("consent_required")), "{e}");
    assert_eq!(e["error"]["plan"]["commands"], json!(["npm run dev"]));
    assert_eq!(e["error"]["message"], "Opening it runs its code: `npm run dev`. Run it?");
    assert!(state.ws.list_projects().await.is_empty(), "nothing made before consent");
    // A yes covers the plan it was shown: none, or another plan's, is asked about again.
    let key = e["error"]["plan"]["consentKey"].as_str().unwrap().to_string();
    for wrong in [json!({ "path": code, "consent": true }), json!({ "path": code, "consent": true, "consentKey": "0" })]
    {
        let (s, e) = call(&app, Method::POST, "/api/lens/open", Some(wrong)).await;
        assert_eq!((s, e["error"]["plan"]["consentKey"].as_str()), (StatusCode::CONFLICT, Some(key.as_str())));
    }
    assert!(state.ws.list_projects().await.is_empty());
    let (s, opened) =
        call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": code, "consent": true, "consentKey": key })))
            .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{opened}");
    let run = wait_status(&app, opened["run"]["id"].as_str().unwrap(), &["done", "failed", "needsUrl"]).await;
    assert_eq!((run["status"].clone(), run["rung"].clone()), (json!("done"), json!("dev")), "{run:#}");
    assert!(run["details"].as_array().unwrap().iter().any(|d| d == "$ npm run dev"), "{run:#}");
    // The driver captured the dev server's address; that server is gone now.
    let url = run["details"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|d| d.as_str()?.split("Local:   ").nth(1))
        .unwrap()
        .trim()
        .to_string();
    let port: u16 = url.trim_end_matches('/').rsplit(':').next().unwrap().parse().unwrap();
    assert!((7455..=7469).contains(&port));
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err(), "the dev server was stopped");
    // Consent is remembered for exactly these commands: again runs without asking.
    let (s, again) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": code, "again": true }))).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{again}");
    wait_status(&app, again["run"]["id"].as_str().unwrap(), &["done"]).await;
    // Changed commands ask again, and so does a yes to the plan from before they changed.
    std::fs::write(code.join("package.json"), r#"{"name":"devapp","scripts":{"dev":"python3 dev.py --x"}}"#).unwrap();
    let (s, _) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": code, "again": true }))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let stale = json!({ "path": code, "again": true, "consent": true, "consentKey": key });
    let (s, e) = call(&app, Method::POST, "/api/lens/open", Some(stale)).await;
    assert_eq!((s, e["error"]["code"].clone()), (StatusCode::CONFLICT, json!("consent_required")));
    assert_ne!(e["error"]["plan"]["consentKey"], json!(key));
    // A lifecycle script its commands trigger is part of what it asks about.
    std::fs::write(
        code.join("package.json"),
        r#"{"name":"devapp","scripts":{"dev":"python3 dev.py --x","predev":"echo hi"}}"#,
    )
    .unwrap();
    let (_, plan) = call(&app, Method::POST, "/api/lens/probe", Some(json!({ "path": code }))).await;
    assert_eq!((plan["alsoRuns"].clone(), plan["needsConsent"].clone()), (json!(["predev: echo hi"]), json!(true)));
    // Declining runs nothing: no built folder here, so it asks for an address at once.
    let (s, declined) =
        call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": code, "again": true, "consent": false })))
            .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let run = wait_status(&app, declined["run"]["id"].as_str().unwrap(), &["needsUrl"]).await;
    assert_eq!(run["line"], "Couldn't run it here. Paste the address where it runs, or open its built folder.");
    call(&app, Method::POST, &format!("/api/lens/runs/{}/cancel", run["id"].as_str().unwrap()), None).await;
}

#[tokio::test]
async fn a_failing_dev_server_is_explained_and_the_ask_takes_an_address() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = lens_server(tmp.path()).await;
    let code = folder(
        tmp.path(),
        "dbapp",
        &[
            (
                "package.json",
                r#"{"scripts":{"dev":"node -e \"console.error('Error: connect ECONNREFUSED 127.0.0.1:5432'); process.exit(1)\""}}"#,
            ),
            ("node_modules/.keep", ""),
        ],
    );
    let opened = open_consenting(&app, &code).await;
    let id = opened["run"]["id"].as_str().unwrap().to_string();
    let run = wait_status(&app, &id, &["needsUrl", "done", "failed"]).await;
    assert_eq!(
        (run["status"].clone(), run["line"].clone()),
        (
            json!("needsUrl"),
            json!(
                "It needs a Postgres database that isn't running. Paste the address where it runs, or open its built folder."
            )
        )
    );
    // The address where it runs (a static server here) is captured instead.
    let site = folder(tmp.path(), "running", &[("index.html", "<h1>Running</h1>")]);
    let mut server = std::process::Command::new("python3")
        .args(["-m", "http.server", "7469", "--bind", "127.0.0.1"])
        .current_dir(&site)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    support::wait_for("the static server", async || std::net::TcpStream::connect(("127.0.0.1", 7469)).is_ok()).await;
    let (s, _) =
        call(&app, Method::POST, &format!("/api/lens/runs/{id}/url"), Some(json!({ "url": "http://127.0.0.1:7469" })))
            .await;
    assert_eq!(s, StatusCode::OK);
    let run = wait_status(&app, &id, &["done", "failed"]).await;
    let _ = server.kill();
    let _ = server.wait();
    assert_eq!(
        (run["status"].clone(), run["rung"].clone(), run["screens"]["done"].clone()),
        (json!("done"), json!("url"), json!(4))
    );
    // An address for a run that isn't asking is refused.
    let (s, e) =
        call(&app, Method::POST, &format!("/api/lens/runs/{id}/url"), Some(json!({ "url": "http://127.0.0.1:7469" })))
            .await;
    assert_eq!((s, e["error"]["code"].clone()), (StatusCode::CONFLICT, json!("invalid_state")));
}

#[tokio::test]
async fn cancel_stops_the_run_and_every_process_it_started() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state) = lens_server(tmp.path()).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let srv = tokio::spawn(axum::serve(listener, router(state.clone())).into_future());
    let kit = folder(tmp.path(), "slow", &[("index.html", "<h1>Slow</h1>"), ("HANG", "")]);
    let (_, opened) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": kit }))).await;
    let (id, fid) = (opened["run"]["id"].as_str().unwrap().to_string(), opened["fileId"].as_str().unwrap().to_string());
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/api/files/{fid}/sync")).await.unwrap();
    // The driver is hanging with a child of its own.
    support::wait_for("the driver's pids", async || {
        std::fs::read_to_string(kit.join("HANG")).is_ok_and(|t| t.starts_with('['))
    })
    .await;
    let pids: Vec<i32> = serde_json::from_str(&std::fs::read_to_string(kit.join("HANG")).unwrap()).unwrap();
    assert!(pids.iter().all(|p| Path::new(&format!("/proc/{p}")).exists()));
    let (s, failure) = call(&app, Method::DELETE, &format!("/api/files/{fid}"), None).await;
    assert_eq!(s, StatusCode::CONFLICT, "{failure}");
    assert_eq!(failure["error"]["code"], "run_active");
    let (s, run) = call(&app, Method::POST, &format!("/api/lens/runs/{id}/cancel"), None).await;
    assert_eq!(
        (s, run["status"].clone(), run["line"].clone()),
        (StatusCode::OK, json!("cancelled"), json!("Cancelled. 0 screens kept."))
    );
    let gone = |p: &i32| std::fs::read_to_string(format!("/proc/{p}/stat")).map_or(true, |s| s.contains(") Z "));
    assert!(pids.iter().all(gone), "driver and its child are stopped: {pids:?}");
    assert_eq!(
        run["routes"],
        json!([{ "path": "/", "state": "notReached" }, { "path": "/about/", "state": "notReached" }])
    );
    // The file's sockets heard it.
    let mut heard = false;
    while let Ok(Some(Ok(m))) = tokio::time::timeout(support::HANG, socket.next()).await {
        let v: Value = serde_json::from_str(m.to_text().unwrap_or("{}")).unwrap_or_default();
        if v["type"] == "lens.progress" && v["run"]["status"] == "cancelled" {
            heard = true;
            break;
        }
    }
    assert!(heard, "lens.progress with the cancelled run");
    srv.abort();
}

#[tokio::test]
async fn open_folder_refuses_a_codebase_and_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = lens_server(tmp.path()).await;
    let code = folder(tmp.path(), "site", &[("package.json", "{}"), ("src/main.js", "")]);
    let (s, e) = call(&app, Method::POST, "/api/projects/open", Some(json!({ "path": code }))).await;
    assert_eq!((s, e["error"]["code"].clone()), (StatusCode::CONFLICT, json!("looks_like_codebase")), "{e}");
    assert_eq!(e["error"]["path"], json!(code.canonicalize().unwrap()));
    let listed: Vec<_> = std::fs::read_dir(&code).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(listed.len(), 2, "nothing written: {listed:?}");
    // A folder of .vangogh files next to an index.html still opens (it is a vanGogh project).
    let designs = folder(tmp.path(), "designs", &[("index.html", "")]);
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds/reference-ds.vangogh"),
        designs.join("ds.vangogh"),
    )
    .unwrap();
    let (s, _) = call(&app, Method::POST, "/api/projects/open", Some(json!({ "path": designs }))).await;
    assert_eq!(s, StatusCode::OK);
    // .vangogh files further down (a site repo that keeps its designs in a folder): a vanGogh folder too.
    let repo = folder(tmp.path(), "repo", &[("package.json", "{}"), ("design/screens/.keep", "")]);
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds/reference-ds.vangogh"),
        repo.join("design/screens/home.vangogh"),
    )
    .unwrap();
    let (s, e) = call(&app, Method::POST, "/api/projects/open", Some(json!({ "path": repo }))).await;
    assert_eq!(s, StatusCode::OK, "{e}");
    // The person chose to keep vanGogh files in a codebase: it opens as a vanGogh folder.
    let (s, e) = call(&app, Method::POST, "/api/projects/open", Some(json!({ "path": code, "asFolder": true }))).await;
    assert_eq!(s, StatusCode::OK, "{e}");
    assert!(code.join("vangogh.project.json").exists());
}

#[tokio::test]
async fn tracked_files_its_tools_change_are_reported_not_reverted() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = lens_server(tmp.path()).await;
    let code = folder(
        tmp.path(),
        "gitapp",
        &[
            (
                "package.json",
                r#"{"name":"gitapp","scripts":{"dev":"echo '// by the dev server' >> tsconfig.json && python3 dev.py"}}"#,
            ),
            ("dev.py", DEV_SERVER),
            ("tsconfig.json", "{}\n"),
            ("node_modules/.keep", ""),
        ],
    );
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(&code)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["add", "package.json", "dev.py", "tsconfig.json"]);
    git(&["commit", "-qm", "init"]);
    let opened = open_consenting(&app, &code).await;
    let run = wait_status(&app, opened["run"]["id"].as_str().unwrap(), &["done", "failed", "needsUrl"]).await;
    assert_eq!(run["status"], "done", "{run:#}");
    let said = run["details"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d.as_str())
        .find(|d| d.starts_with("Tracked files changed"));
    assert_eq!(said, Some("Tracked files changed while it ran (by its own tools; left as they are): tsconfig.json"));
    assert!(std::fs::read_to_string(code.join("tsconfig.json")).unwrap().contains("by the dev server"), "not reverted");
}

#[tokio::test]
async fn a_later_capture_starts_its_routes_afresh() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = lens_server(tmp.path()).await;
    // A fresh built folder whose capture fails every route; then the address it runs at works.
    let code = folder(
        tmp.path(),
        "builtapp",
        &[("package.json", r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"6"}}"#), ("node_modules/.keep", "")],
    );
    std::thread::sleep(Duration::from_millis(20));
    let dist = folder(&code, "dist", &[("index.html", "<h1>Built</h1>"), ("FAILROUTES", "")]);
    let (s, opened) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": code }))).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{opened}");
    let id = opened["run"]["id"].as_str().unwrap().to_string();
    let run = wait_status(&app, &id, &["needsUrl", "done", "failed"]).await;
    assert_eq!(run["status"], "needsUrl", "{run:#}");
    assert!(run["routes"].as_array().unwrap().iter().all(|r| r["state"] == "failed"), "{run:#}");
    let site = folder(tmp.path(), "running2", &[("index.html", "<h1>Running</h1>")]);
    let mut server = std::process::Command::new("python3")
        .args(["-m", "http.server", "7468", "--bind", "127.0.0.1"])
        .current_dir(&site)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    support::wait_for("the static server", async || std::net::TcpStream::connect(("127.0.0.1", 7468)).is_ok()).await;
    let (s, _) =
        call(&app, Method::POST, &format!("/api/lens/runs/{id}/url"), Some(json!({ "url": "http://127.0.0.1:7468" })))
            .await;
    assert_eq!(s, StatusCode::OK);
    let run = wait_status(&app, &id, &["done", "failed"]).await;
    let _ = server.kill();
    let _ = server.wait();
    assert_eq!((run["status"].clone(), run["line"].clone()), (json!("done"), json!("4 screens.")), "{run:#}");
    assert_eq!(
        run["routes"],
        json!([{ "path": "/", "state": "captured" }, { "path": "/about/", "state": "captured" }])
    );
    assert!(dist.exists());
}

#[tokio::test]
async fn a_failed_install_isnt_run_again_by_a_later_rung() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = lens_server(tmp.path()).await;
    // `npm ci` fails at once (its lockfile isn't JSON): the dev rung stops there, and the build
    // rung doesn't install again.
    let code = folder(
        tmp.path(),
        "broken",
        &[
            (
                "package.json",
                r#"{"name":"broken","scripts":{"dev":"vite","build":"vite build"},"devDependencies":{"vite":"6"}}"#,
            ),
            ("package-lock.json", "{"),
        ],
    );
    let (_, plan) = call(&app, Method::POST, "/api/lens/probe", Some(json!({ "path": code }))).await;
    assert_eq!(plan["rungs"], json!(["dev", "build", "ask"]));
    let opened = open_consenting(&app, &code).await;
    let run = wait_status(&app, opened["run"]["id"].as_str().unwrap(), &["needsUrl", "done", "failed"]).await;
    assert_eq!(run["status"], "needsUrl", "{run:#}");
    let installs = run["details"].as_array().unwrap().iter().filter(|d| *d == "$ npm ci").count();
    assert_eq!(installs, 1, "{run:#}");
    assert!(!run["details"].as_array().unwrap().iter().any(|d| d.as_str().is_some_and(|d| d.starts_with("$ npm run"))));
    assert!(run["line"].as_str().unwrap().starts_with("The install stopped"), "{run:#}");
    call(&app, Method::POST, &format!("/api/lens/runs/{}/cancel", run["id"].as_str().unwrap()), None).await;
}

#[tokio::test]
async fn opened_before_means_its_file_is_still_there() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = lens_server(tmp.path()).await;
    let kit = folder(tmp.path(), "kit", &[("index.html", "<h1>Kit</h1>")]);
    let (_, first) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": kit }))).await;
    wait_status(&app, first["run"]["id"].as_str().unwrap(), &["done"]).await;
    let (_, second) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": kit, "again": true }))).await;
    wait_status(&app, second["run"]["id"].as_str().unwrap(), &["done"]).await;
    // The newest file goes to the trash: the earlier one is what "opened before" shows.
    let (s, _) = call(&app, Method::DELETE, &format!("/api/files/{}", second["fileId"].as_str().unwrap()), None).await;
    assert!(s.is_success(), "{s}");
    let (_, plan) = call(&app, Method::POST, "/api/lens/probe", Some(json!({ "path": kit }))).await;
    assert_eq!(plan["existing"]["fileId"], first["fileId"]);
    let (s, _) = call(&app, Method::DELETE, &format!("/api/files/{}", first["fileId"].as_str().unwrap()), None).await;
    assert!(s.is_success(), "{s}");
    // None left: not opened before; Open captures it again (in the same project).
    let (_, plan) = call(&app, Method::POST, "/api/lens/probe", Some(json!({ "path": kit }))).await;
    assert_eq!(plan.get("existing"), None, "{plan}");
    let (s, again) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": kit }))).await;
    assert_eq!((s, again["projectId"].clone()), (StatusCode::ACCEPTED, first["projectId"].clone()));
    wait_status(&app, again["run"]["id"].as_str().unwrap(), &["done"]).await;
}

#[tokio::test]
async fn the_run_says_when_chrome_has_no_sandbox_and_keeps_web_fonts_its_own_way() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = lens_server(tmp.path()).await;
    let kit = folder(tmp.path(), "fontkit", &[("index.html", "<h1>Kit</h1>"), ("NOSANDBOX", ""), ("FONT", "")]);
    let (_, opened) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": kit }))).await;
    let run = wait_status(&app, opened["run"]["id"].as_str().unwrap(), &["done", "failed"]).await;
    assert_eq!(run["status"], "done", "{run:#}");
    let details: Vec<&str> = run["details"].as_array().unwrap().iter().filter_map(|d| d.as_str()).collect();
    assert!(details.contains(&"Chrome's sandbox isn't available on this system; captured without it"), "{details:?}");
    // Its web font is kept in Lens's folder by content (not as an installed Google font).
    let fonts = tmp.path().join("lens-fonts");
    let kept: Vec<_> = std::fs::read_dir(&fonts).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    let face: Value = serde_json::from_slice(&std::fs::read(kept[0].join("face.json")).unwrap()).unwrap();
    assert_eq!(face["family"], "Lens Server Test Face");
    assert_eq!(face["origin"], format!("path:{}", kit.canonicalize().unwrap().display()));
    assert!(kept[0].join("face.ttf").exists());
}

#[tokio::test]
async fn yarn_berry_without_a_lockfile_installs_nothing_and_says_why() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = lens_server(tmp.path()).await;
    let code = folder(
        tmp.path(),
        "berry",
        &[(
            "package.json",
            r#"{"packageManager":"yarn@4.5.0","scripts":{"dev":"vite"},"devDependencies":{"vite":"6"}}"#,
        )],
    );
    let (_, plan) = call(&app, Method::POST, "/api/lens/probe", Some(json!({ "path": code }))).await;
    assert_eq!((plan["commands"].clone(), plan["rungs"].clone()), (json!([]), json!(["ask"])));
    assert!(plan["note"].as_str().unwrap().contains("yarn.lock"), "{plan}");
    let (s, opened) = call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": code }))).await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let run = wait_status(&app, opened["run"]["id"].as_str().unwrap(), &["needsUrl", "failed"]).await;
    assert_eq!(
        run["line"],
        "Its packages aren't installed, and Yarn can't install them without writing a `yarn.lock` into the codebase. Paste the address where it runs, or open its built folder."
    );
    assert!(!code.join("yarn.lock").exists());
    call(&app, Method::POST, &format!("/api/lens/runs/{}/cancel", run["id"].as_str().unwrap()), None).await;
}

#[tokio::test]
async fn people_cant_send_system_commands_over_the_socket() {
    let tmp = tempfile::tempdir().unwrap();
    let (_, state) = lens_server(tmp.path()).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:7451").await.unwrap();
    let srv = tokio::spawn(axum::serve(listener, router(state.clone())).into_future());
    let p = state.ws.create_project("Sys", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let (mut ws, _) =
        tokio_tungstenite::connect_async(format!("ws://127.0.0.1:7451/api/files/{}/sync", f.id)).await.unwrap();
    use futures::SinkExt;
    let next = async |ws: &mut tokio_tungstenite::WebSocketStream<_>| -> Value {
        let m = tokio::time::timeout(support::HANG, ws.next()).await.unwrap().unwrap().unwrap();
        serde_json::from_str(m.to_text().unwrap()).unwrap()
    };
    let welcome = next(&mut ws).await;
    let page =
        welcome["document"]["nodes"].as_object().unwrap().values().find(|n| n["kind"] == "page").unwrap()["id"].clone();
    let exec = json!({ "type": "exec", "clientSeq": 1, "command": "screen.addCaptured",
                       "args": { "page": page, "nodes": [], "x": 0, "y": 0, "route": "/" } });
    ws.send(tokio_tungstenite::tungstenite::Message::Text(exec.to_string().into())).await.unwrap();
    let r = next(&mut ws).await;
    assert_eq!((r["type"].clone(), r["error"]["code"].clone()), (json!("reject"), json!("not_allowed")), "{r}");
    srv.abort();
}
