//! Interact mode's live apps (docs/api § Live apps): a Lens file's app running again behind
//! vanGogh's proxy — HTML folders served as files, a dev server started (after consent) with its
//! frame-blocking headers dropped, redirects kept on the proxy, upgrades passed through; vanGogh's
//! script first in every page; stop and idle stop end its processes.

use crate::support;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;
use support::call;
use vangogh_server::lens::LensConfig;
use vangogh_server::{AppState, router};

const SCRIPT: &str = r#"<script src="/__vangogh/live.js"></script>"#;
/// Pages served as files: the script also follows the folder's changes.
const WATCHING: &str = r#"<script src="/__vangogh/live.js" data-watch></script>"#;

async fn server(dir: &Path) -> (axum::Router, AppState) {
    let state = AppState::open(dir.join("ws")).await.unwrap();
    state.lens.set_config(LensConfig {
        driver: Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/lens/fake-lens.mjs"),
        cache: dir.join("cache"),
        ports: Some((7470, 7484)),
        widths: vec![1440],
        workers: 1,
        dev_timeout: support::HANG,
        fonts: dir.join("lens-fonts"),
    });
    (router(state.clone()), state)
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

/// Open `body` with Lens and wait for its run to end; the file's id.
async fn lens_open(app: &axum::Router, body: Value) -> String {
    let (s, opened) = call(app, Method::POST, "/api/lens/open", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{opened}");
    let run = opened["run"]["id"].as_str().unwrap().to_string();
    for _ in 0..1200 {
        let (_, r) = call(app, Method::GET, &format!("/api/lens/runs/{run}"), None).await;
        if ["done", "failed", "cancelled"].contains(&r["status"].as_str().unwrap_or_default()) {
            assert_eq!(r["status"], "done", "{r:#}");
            return opened["fileId"].as_str().unwrap().to_string();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the Lens run didn't end");
}

async fn wait_live(app: &axum::Router, id: &str, want: &[&str]) -> Value {
    for _ in 0..1200 {
        let (_, r) = call(app, Method::GET, &format!("/api/live/{id}"), None).await;
        if want.contains(&r["status"].as_str().unwrap_or_default()) {
            return r;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let (_, r) = call(app, Method::GET, &format!("/api/live/{id}"), None).await;
    panic!("live app never reached {want:?}: {r:#}");
}

fn http() -> reqwest::Client {
    reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).no_proxy().build().unwrap()
}

#[tokio::test]
async fn an_html_folder_is_served_with_vangoghs_script_in_every_page() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, _) = server(tmp.path()).await;
    let kit = folder(
        tmp.path(),
        "kit",
        &[
            ("index.html", "<!doctype html><html><head><title>Kit</title></head><body><h1>Kit</h1></body></html>"),
            ("about.html", "<h1>About</h1>"),
            ("style.css", "h1{color:red}"),
        ],
    );
    std::fs::write(tmp.path().join("secret.txt"), "no").unwrap();
    let file = lens_open(&app, json!({ "path": kit })).await;

    let (s, live) = call(&app, Method::POST, "/api/live/open", Some(json!({ "fileId": file }))).await;
    assert_eq!(s, StatusCode::OK, "{live}");
    let id = live["id"].as_str().unwrap().to_string();
    let live = wait_live(&app, &id, &["ready", "failed"]).await;
    assert_eq!((live["status"].clone(), live["line"].clone()), (json!("ready"), json!("Live from the HTML files")));
    let (s, failed) = call(&app, Method::DELETE, &format!("/api/files/{file}"), None).await;
    assert_eq!(s, StatusCode::CONFLICT, "{failed}");
    assert_eq!(failed["error"]["code"], "run_active");
    let origin = live["origin"].as_str().unwrap().to_string();
    assert!(origin.starts_with("http://localhost:"), "{origin}");
    // Opening it again reuses it.
    let (_, again) = call(&app, Method::POST, "/api/live/open", Some(json!({ "fileId": file }))).await;
    assert_eq!(again["id"], id.as_str());

    let c = http();
    let home = c.get(format!("{origin}/")).send().await.unwrap();
    assert_eq!(home.headers()["content-type"], "text/html; charset=utf-8");
    let home = home.text().await.unwrap();
    assert!(home.starts_with(&format!("<!doctype html><html><head>{WATCHING}<title>Kit")), "{home}");
    // Routes as Lens named them: `/about/` is about.html.
    let about = c.get(format!("{origin}/about/")).send().await.unwrap().text().await.unwrap();
    assert_eq!(about, format!("{WATCHING}<h1>About</h1>"));
    let css = c.get(format!("{origin}/style.css")).send().await.unwrap();
    assert_eq!(css.headers()["content-type"], "text/css; charset=utf-8");
    assert_eq!(css.text().await.unwrap(), "h1{color:red}");
    let js = c.get(format!("{origin}/__vangogh/live.js")).send().await.unwrap().text().await.unwrap();
    assert!(js.contains("vangogh-live:"), "the bridge script");
    // Nothing outside the folder.
    for p in ["/../secret.txt", "/%2e%2e/secret.txt", "/missing.png"] {
        assert_eq!(c.get(format!("{origin}{p}")).send().await.unwrap().status(), 404, "{p}");
    }

    // Its pages hear which files change (no dev server reloads them).
    let mut events = c.get(format!("{origin}/__vangogh/changes")).send().await.unwrap();
    assert_eq!(events.headers()["content-type"], "text/event-stream");
    std::fs::write(kit.join("style.css"), "h1{color:blue}").unwrap();
    let chunk = tokio::time::timeout(support::HANG, events.chunk()).await.unwrap().unwrap().unwrap();
    assert_eq!(String::from_utf8_lossy(&chunk), "data: {\"paths\":[\"style.css\"]}\n\n");
    drop(events);

    // Stopped, its proxy is gone; opening again starts afresh.
    let (_, stopped) = call(&app, Method::POST, &format!("/api/live/{id}/stop"), None).await;
    assert_eq!(stopped["status"], "stopped");
    support::wait_for("the proxy to close", async || c.get(format!("{origin}/")).send().await.is_err()).await;
    let (_, fresh) = call(&app, Method::POST, "/api/live/open", Some(json!({ "fileId": file }))).await;
    assert_ne!(fresh["id"], id.as_str());
}

#[tokio::test]
async fn a_file_not_opened_from_code_has_no_live_app() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state) = server(tmp.path()).await;
    let p = state.ws.create_project("Plain", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Designs")).await.unwrap();
    let (s, e) = call(&app, Method::POST, "/api/live/open", Some(json!({ "fileId": f.id }))).await;
    assert_eq!(
        (s, e["error"]["message"].clone()),
        (StatusCode::NOT_FOUND, json!("This file wasn't opened from a codebase"))
    );
    let (s, _) = call(&app, Method::GET, "/api/live/nope", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// A dev server like a framework's: it prints its address, sends headers that keep pages out of
/// frames, redirects with absolute URLs, and answers upgrades by echoing what it gets.
const DEV_SERVER: &str = r#"
import http.server, os
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def do_GET(self):
        if self.headers.get("Upgrade"):
            self.wfile.write(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: echo\r\nConnection: Upgrade\r\nX-Seen-Origin: " + self.headers.get("Origin", "-").encode() + b"\r\n\r\n")
            self.wfile.flush()
            while True:
                b = self.connection.recv(1024)
                if not b: return
                self.connection.sendall(b)
        if self.path == "/old":
            self.send_response(302); self.send_header("Location", "http://localhost:%d/new" % self.server.server_port)
            self.send_header("Content-Length", "0"); self.end_headers(); return
        body = ("<html><head></head><body>dev %s host=%s</body></html>" % (self.path, self.headers.get("Host"))).encode()
        self.send_response(200)
        self.send_header("content-type", "text/html; charset=utf-8")
        self.send_header("content-security-policy", "script-src 'none'")
        self.send_header("x-frame-options", "DENY")
        self.send_header("content-length", str(len(body)))
        self.end_headers(); self.wfile.write(body)
    def log_message(self, *a): pass
s = http.server.ThreadingHTTPServer(("127.0.0.1", int(os.environ["PORT"])), H)
print("  Local:   http://localhost:%d/" % s.server_port, flush=True)
s.serve_forever()
"#;

#[tokio::test]
async fn a_dev_server_runs_after_consent_behind_the_proxy_and_stops_when_idle() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state) = server(tmp.path()).await;
    let code = folder(
        tmp.path(),
        "devapp",
        &[
            ("package.json", r#"{"name":"devapp","scripts":{"dev":"python3 dev.py"}}"#),
            ("dev.py", DEV_SERVER),
            ("node_modules/.keep", ""),
        ],
    );
    // Opened without running its code (the person said no): Interact asks before it runs any.
    let file = {
        let (s, opened) =
            call(&app, Method::POST, "/api/lens/open", Some(json!({ "path": code, "consent": false }))).await;
        assert!(s.is_success(), "{opened}");
        opened["fileId"].as_str().unwrap().to_string()
    };
    let (_, live) = call(&app, Method::POST, "/api/live/open", Some(json!({ "fileId": file }))).await;
    assert_eq!(live["status"], "needsConsent", "{live:#}");
    assert_eq!(live["commands"], json!(["npm run dev"]));
    assert_eq!(live["line"], "Interacting runs its code: `npm run dev`. Run it?");
    let key = live["consentKey"].as_str().unwrap().to_string();
    let (s, _) = call(
        &app,
        Method::POST,
        "/api/live/open",
        Some(json!({ "fileId": file, "consent": true, "consentKey": "stale" })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (_, live) =
        call(&app, Method::POST, "/api/live/open", Some(json!({ "fileId": file, "consent": true, "consentKey": key })))
            .await;
    let id = live["id"].as_str().unwrap().to_string();
    let live = wait_live(&app, &id, &["ready", "failed"]).await;
    assert_eq!(live["status"], "ready", "{live:#}");
    assert!(live["details"].as_array().unwrap().iter().any(|d| d == "$ npm run dev"), "{live:#}");
    let origin = live["origin"].as_str().unwrap().to_string();
    let port: u16 = origin.rsplit(':').next().unwrap().parse().unwrap();

    let c = http();
    let res = c.get(format!("{origin}/pricing?x=1")).header("origin", &origin).send().await.unwrap();
    assert!(res.headers().get("content-security-policy").is_none() && res.headers().get("x-frame-options").is_none());
    let body = res.text().await.unwrap();
    // The app sees its own host, gets the path as asked, and the page has vanGogh's script first.
    let dev_port = body.split("host=localhost:").nth(1).and_then(|r| r.split('<').next()).unwrap().to_string();
    assert_eq!(
        body,
        format!("<html><head>{SCRIPT}</head><body>dev /pricing?x=1 host=localhost:{dev_port}</body></html>")
    );
    // A redirect to the app's own address stays on the proxy.
    let r = c.get(format!("{origin}/old")).send().await.unwrap();
    assert_eq!(
        (r.status().as_u16(), r.headers()["location"].to_str().unwrap()),
        (302, format!("{origin}/new").as_str())
    );

    // An upgrade (HMR's WebSocket) is joined straight through, its Origin the app's own.
    let echoed = tokio::task::spawn_blocking(move || {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(support::HANG)).unwrap();
        write!(
            s,
            "GET /hmr HTTP/1.1\r\nHost: localhost:{port}\r\nOrigin: http://localhost:{port}\r\nConnection: Upgrade\r\nUpgrade: echo\r\n\r\n"
        )
        .unwrap();
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut b).unwrap();
            head.push(b[0]);
        }
        s.write_all(b"ping").unwrap();
        let mut got = [0u8; 4];
        s.read_exact(&mut got).unwrap();
        (String::from_utf8_lossy(&head).to_string(), String::from_utf8_lossy(&got).to_string())
    })
    .await
    .unwrap();
    assert!(echoed.0.starts_with("HTTP/1.1 101"), "{}", echoed.0);
    assert!(
        echoed.0.to_ascii_lowercase().contains(&format!("x-seen-origin: http://localhost:{dev_port}")),
        "{}",
        echoed.0
    );
    assert_eq!(echoed.1, "ping");

    // Nobody looking: it stops, with its dev server.
    state.live.set_idle(Duration::from_millis(300));
    let live = wait_live(&app, &id, &["stopped"]).await;
    assert_eq!(live["line"], "Stopped");
    let dev = format!("http://127.0.0.1:{dev_port}/");
    support::wait_for("the dev server to stop", async || c.get(&dev).send().await.is_err()).await;
}
