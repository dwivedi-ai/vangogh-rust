//! Interact mode's live apps (docs/api § Live apps): the app a Lens file was opened from,
//! running again, so a captured screen can show the real thing and take clicks, typing and
//! scrolling.
//!
//! - `POST /api/live/open {fileId}` starts (or reuses) the file's app and answers at once; the
//!   app's `origin` is known from the start (its proxy listens before the app is up), its
//!   `status` goes `starting` → `ready` (or `failed`, or `needsConsent` when it would run code
//!   the person hasn't agreed to). `GET /api/live/:id` reads it; `POST …/ping` keeps it running
//!   (idle apps stop after [`IDLE`]); `POST …/stop` stops it.
//! - How it runs is Lens's own plan for the codebase, in its order: a URL as it is; HTML files
//!   or a built folder served as files; the dev server (installing packages first only if they
//!   aren't there); a production build served as files.
//! - Every app sits behind a small proxy on its own loopback port (so the app's absolute paths,
//!   cookies and HMR socket work as they do at its own address). The proxy adds vanGogh's in-frame
//!   script (`live_bridge.js`, at `/__vangogh/live.js`) to the top of every HTML page, drops the
//!   headers that would stop it running in a frame (CSP, X-Frame-Options), and passes
//!   WebSocket upgrades straight through.

use crate::AppState;
use crate::error::{ApiError, ApiResult, Json};
use crate::lens::{self, LensSource};
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, Request, Response, StatusCode, header};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Component, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use ts_rs::TS;
use vangogh_capture::probe::{Input, Rung};
use vangogh_capture::run::{self, Failure};

/// A live app nobody has pinged for this long stops.
pub const IDLE: Duration = Duration::from_secs(10 * 60);

/// The script every proxied HTML page gets first.
pub const BRIDGE_JS: &str = include_str!("live_bridge.js");
/// Where the proxy serves it.
pub const BRIDGE_PATH: &str = "/__vangogh/live.js";
/// An app served as files: its pages hear here which files changed (server-sent events).
pub const CHANGES_PATH: &str = "/__vangogh/changes";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LiveStatus {
    Starting,
    Ready,
    Failed,
    /// It would run the codebase's commands, and the person hasn't agreed to them yet.
    NeedsConsent,
    Stopped,
}

/// One file's live app (docs/api § Live apps).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LiveApp {
    pub id: String,
    pub file_id: String,
    pub status: LiveStatus,
    /// The one calm status line ("Starting the Vite dev server: `npm run dev`").
    pub line: String,
    /// Where the frames load it: the proxy's address (`http://localhost:<port>`).
    pub origin: String,
    /// The commands run and the last log lines (≤ 40), behind "Details".
    pub details: Vec<String>,
    /// `needsConsent`: what it would run, and the key to send back with `consent: true`.
    pub commands: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub consent_key: Option<String>,
}

/// What the proxy forwards to.
#[derive(Debug, Clone)]
enum Upstream {
    /// Not up yet (requests wait a little, then get a "starting" page).
    None,
    Http(String),
    Dir(PathBuf),
}

struct App {
    state: Mutex<LiveApp>,
    upstream: Mutex<Upstream>,
    last_seen: Mutex<Instant>,
    cancel: Arc<AtomicBool>,
    /// The app's server, when it started one.
    proc: Mutex<Option<run::Proc>>,
    /// Stops the proxy.
    shutdown: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}

impl App {
    fn snapshot(&self) -> LiveApp {
        self.state.lock().expect("live").clone()
    }

    fn set(&self, f: impl FnOnce(&mut LiveApp)) {
        f(&mut self.state.lock().expect("live"));
    }

    fn detail(&self, line: impl Into<String>) {
        let line = run::strip_ansi(&line.into());
        if line.trim().is_empty() {
            return;
        }
        self.set(|s| {
            s.details.push(line);
            let n = s.details.len();
            if n > 40 {
                s.details.drain(..n - 40);
            }
        });
    }

    fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        if let Some(mut p) = self.proc.lock().expect("live").take() {
            p.kill();
        }
        if let Some(tx) = self.shutdown.lock().expect("live").take() {
            let _ = tx.send(());
        }
        *self.upstream.lock().expect("live") = Upstream::None;
        self.set(|s| {
            if s.status != LiveStatus::Failed && s.status != LiveStatus::NeedsConsent {
                s.status = LiveStatus::Stopped;
                s.line = "Stopped".into();
            }
        });
    }

    fn ended(&self) -> bool {
        matches!(self.snapshot().status, LiveStatus::Failed | LiveStatus::Stopped | LiveStatus::NeedsConsent)
    }
}

/// The server's live apps: one per file at a time.
pub struct Live {
    apps: Mutex<HashMap<String, Arc<App>>>,
    idle: Mutex<Duration>,
    reaper: AtomicBool,
}

impl Default for Live {
    fn default() -> Self {
        Live { apps: Mutex::new(HashMap::new()), idle: Mutex::new(IDLE), reaper: AtomicBool::new(false) }
    }
}

impl Live {
    /// How long an app may go without a ping (tests shorten it).
    pub fn set_idle(&self, d: Duration) {
        *self.idle.lock().expect("live") = d;
    }

    pub(crate) fn running(&self, files: &[&str]) -> bool {
        let apps = self.apps.lock().expect("live");
        files.iter().any(|file| apps.get(*file).is_some_and(|app| !app.ended()))
    }

    fn by_id(&self, id: &str) -> ApiResult<Arc<App>> {
        self.apps
            .lock()
            .expect("live")
            .values()
            .find(|a| a.state.lock().expect("live").id == id)
            .cloned()
            .ok_or_else(|| ApiError::not_found(format!("live app {id} not found")))
    }

    /// Stop every app (the server is stopping).
    pub fn shutdown(&self) {
        for a in self.apps.lock().expect("live").values() {
            a.stop();
        }
    }

    /// Stop apps nobody looked at for [`Live::set_idle`], every few seconds.
    fn start_reaper(self: &Arc<Self>) {
        if self.reaper.swap(true, Ordering::Relaxed) {
            return;
        }
        let me = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let Some(live) = me.upgrade() else { return };
                let idle = *live.idle.lock().expect("live");
                for a in live.apps.lock().expect("live").values() {
                    if !a.ended() && a.last_seen.lock().expect("live").elapsed() > idle {
                        tracing::info!("live app for {} idle: stopping it", a.snapshot().file_id);
                        a.stop();
                    }
                }
            }
        });
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenBody {
    file_id: String,
    /// With the `consentKey` it was shown: run the codebase's commands.
    consent: Option<bool>,
    consent_key: Option<String>,
}

/// `POST /api/live/open`.
pub async fn open(State(app): State<AppState>, Json(body): Json<OpenBody>) -> ApiResult<Json<LiveApp>> {
    let _registration = app.hub.lifecycle.read().await;
    app.live.start_reaper();
    let existing = app.live.apps.lock().expect("live").get(&body.file_id).cloned();
    if let Some(a) = existing {
        let consenting = body.consent == Some(true) && a.snapshot().status == LiveStatus::NeedsConsent;
        if !a.ended() || (a.snapshot().status == LiveStatus::NeedsConsent && !consenting) {
            *a.last_seen.lock().expect("live") = Instant::now();
            return Ok(Json(a.snapshot()));
        }
    }
    let src = lens::file_source(&app, &body.file_id).await?;
    let runs_code = src.plan.rungs.iter().any(|r| matches!(r, Rung::Dev | Rung::Build));
    let mut consented = src.consented;
    if !consented && runs_code && body.consent == Some(true) {
        if body.consent_key.as_deref() != Some(&src.plan.consent_id()) {
            return Err(ApiError::bad_request("that consent was for another plan; ask again"));
        }
        lens::record_consent(&app, &src.project_id, &src.plan)?;
        consented = true;
    }

    // The proxy first: its address is the app's from the start.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let a = Arc::new(App {
        state: Mutex::new(LiveApp {
            id: ulid::Ulid::generate().to_string(),
            file_id: body.file_id.clone(),
            status: LiveStatus::Starting,
            line: "Starting the app".into(),
            origin: format!("http://localhost:{port}"),
            details: vec![],
            commands: vec![],
            consent_key: None,
        }),
        upstream: Mutex::new(Upstream::None),
        last_seen: Mutex::new(Instant::now()),
        cancel: Arc::new(AtomicBool::new(false)),
        proc: Mutex::new(None),
        shutdown: Mutex::new(Some(tx)),
    });
    let proxy = Proxy::new(a.clone(), port)?;
    tokio::spawn(async move {
        let router = axum::Router::new().fallback(move |req: Request<Body>| {
            let p = proxy.clone();
            async move { p.handle(req).await }
        });
        let _ = axum::serve(listener, router)
            .with_graceful_shutdown(async move {
                let _ = rx.await;
            })
            .await;
    });
    app.live.apps.lock().expect("live").insert(body.file_id.clone(), a.clone());

    if runs_code && !consented && !src.plan.rungs.iter().any(|r| matches!(r, Rung::Static | Rung::Built | Rung::Url)) {
        a.set(|s| {
            s.status = LiveStatus::NeedsConsent;
            s.line = format!(
                "Interacting runs its code: {}. Run it?",
                src.plan.commands().iter().map(|c| format!("`{c}`")).collect::<Vec<_>>().join(", then ")
            );
            s.commands = src.plan.commands();
            s.consent_key = Some(src.plan.consent_id());
        });
        a.stop();
        return Ok(Json(a.snapshot()));
    }
    let cache = app.lens.config().cache;
    let ports = app.lens.config().ports;
    let worker = a.clone();
    std::thread::spawn(move || start(worker, src, consented, cache, ports));
    Ok(Json(a.snapshot()))
}

/// `GET /api/live/:id`.
pub async fn get(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<LiveApp>> {
    Ok(Json(app.live.by_id(&id)?.snapshot()))
}

/// `POST /api/live/:id/ping`: someone is still looking at it.
pub async fn ping(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<LiveApp>> {
    let a = app.live.by_id(&id)?;
    *a.last_seen.lock().expect("live") = Instant::now();
    Ok(Json(a.snapshot()))
}

/// `POST /api/live/:id/stop`.
pub async fn stop(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<LiveApp>> {
    let a = app.live.by_id(&id)?;
    tokio::task::spawn_blocking({
        let a = a.clone();
        move || a.stop()
    })
    .await
    .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok(Json(a.snapshot()))
}

/// Get the app running (a thread: dev servers take a while), following Lens's plan.
fn start(a: Arc<App>, src: lens::FileSource, consented: bool, cache: PathBuf, ports: Option<(u16, u16)>) {
    let plan = &src.plan;
    let mut why: Option<String> = None;
    let ready = |a: &App, up: Upstream, line: String| {
        *a.upstream.lock().expect("live") = up;
        a.set(|s| {
            s.status = LiveStatus::Ready;
            s.line = line;
        });
    };
    for rung in &plan.rungs {
        if a.cancel.load(Ordering::Relaxed) {
            return;
        }
        match rung {
            Rung::Url => {
                let LensSource::Url { url } = &src.source else { continue };
                a.set(|s| s.line = format!("Connecting to {url}"));
                match run::ready(url, Duration::from_secs(10)) {
                    Ok(true) => return ready(&a, Upstream::Http(url.clone()), format!("Live from {url}")),
                    Ok(false) => {
                        why = Some(match run::get(url, Duration::from_secs(5)) {
                            Ok((status, _)) if status > 0 => {
                                format!("{url} answers ({status}), but not with a web page")
                            }
                            _ => format!("{url} doesn't answer"),
                        })
                    }
                    Err(e) => why = Some(format!("{url} answers with an error: {e}")),
                }
            }
            Rung::Static | Rung::Built => {
                let Some(root) = &src.root else { continue };
                let dir = match rung {
                    Rung::Static => root.join(plan.static_dir.clone().unwrap_or_default()),
                    _ => match &plan.built {
                        Some(b) => root.join(&b.dir),
                        None => continue,
                    },
                };
                let line = match (&plan.input, rung) {
                    (Input::HtmlFile(f), _) => format!("Live from `{f}`"),
                    (_, Rung::Built) => "Live from the built site".to_string(),
                    _ => "Live from the HTML files".to_string(),
                };
                return ready(&a, Upstream::Dir(dir), line);
            }
            Rung::Dev if consented => match dev(&a, &src, ports) {
                Ok((server, url)) => {
                    *a.proc.lock().expect("live") = Some(server);
                    let fw = plan.framework.map(|f| format!("{} ", f.label())).unwrap_or_default();
                    ready(&a, Upstream::Http(url), format!("Live from the {fw}dev server"));
                    return supervise(&a);
                }
                Err(Failure::Cancelled) => return,
                Err(f) => why = Some(f.line("dev server")),
            },
            Rung::Build if consented => {
                let Some(root) = &src.root else { continue };
                let Some(cmd) = &plan.build else { continue };
                let out = cache.join(format!("live-{}", a.snapshot().id)).join("build");
                if let Err(f) = install(&a, &src) {
                    why = Some(f.line("install"));
                    continue;
                }
                a.set(|s| s.line = format!("Building it: `{}`", cmd.display()));
                a.detail(format!("$ {}", cmd.display()));
                let args = cmd.args_for(0, &out);
                let log = a.clone();
                let r = run::run_to_end(
                    &run::Spec { program: &cmd.program, args: &args, dir: root, port: None, env: &[] },
                    Duration::from_secs(10 * 60),
                    &a.cancel,
                    &mut |_, l| log.detail(l),
                );
                match r {
                    Ok(()) if out.join("index.html").exists() => {
                        return ready(&a, Upstream::Dir(out), "Live from a fresh build (no dev server)".into());
                    }
                    Ok(()) => why = Some("The build finished but wrote no pages".into()),
                    Err(Failure::Cancelled) => return,
                    Err(f) => why = Some(f.line("build")),
                }
            }
            _ => {}
        }
    }
    let why = why.unwrap_or_else(|| "There's no way to run this one here".into());
    a.set(|s| {
        s.status = LiveStatus::Failed;
        s.line = format!("{why}.");
    });
    if let Some(tx) = a.shutdown.lock().expect("live").take() {
        let _ = tx.send(());
    }
}

/// Watch a ready dev server: when it stops by itself (a crash, an edit that broke its config),
/// the app says so with the reason from its log, instead of staying "ready" behind 502s.
fn supervise(a: &Arc<App>) {
    loop {
        std::thread::sleep(Duration::from_secs(1));
        if a.cancel.load(Ordering::Relaxed) || a.snapshot().status != LiveStatus::Ready {
            return;
        }
        let mut proc = a.proc.lock().expect("live");
        let Some(p) = proc.as_mut() else { return };
        if p.exited().is_none() || !p.members().is_empty() {
            continue;
        }
        let tail = p.tail();
        if let Some(mut p) = proc.take() {
            p.kill();
        }
        drop(proc);
        for l in tail.iter().rev().take(10).rev() {
            a.detail(l.clone());
        }
        *a.upstream.lock().expect("live") = Upstream::None;
        a.set(|s| {
            s.status = LiveStatus::Failed;
            s.line = format!("{}.", run::classify(&tail).line("dev server").trim_end_matches('.'));
        });
        if let Some(tx) = a.shutdown.lock().expect("live").take() {
            let _ = tx.send(());
        }
        return;
    }
}

/// Install packages only when they aren't there (Lens installed them when it opened the code).
fn install(a: &Arc<App>, src: &lens::FileSource) -> Result<(), Failure> {
    let (Some(root), Some(cmd)) = (&src.root, &src.plan.install) else { return Ok(()) };
    if root.join(&src.plan.app).join("node_modules").exists() || root.join("node_modules").exists() {
        return Ok(());
    }
    a.set(|s| s.line = format!("Installing packages: `{}`", cmd.display()));
    a.detail(format!("$ {}", cmd.display()));
    let log = a.clone();
    run::run_to_end(
        &run::Spec { program: &cmd.program, args: &cmd.args, dir: root, port: None, env: &[] },
        Duration::from_secs(15 * 60),
        &a.cancel,
        &mut |_, l| log.detail(l),
    )
}

/// Start the dev server (once more with `.env.example`'s values if it stops for missing ones).
fn dev(a: &Arc<App>, src: &lens::FileSource, ports: Option<(u16, u16)>) -> Result<(run::Proc, String), Failure> {
    install(a, src)?;
    let (Some(root), Some(cmd)) = (&src.root, &src.plan.dev) else {
        return Err(Failure::Exited("no dev script".into()));
    };
    let fw = src.plan.framework.map(|f| format!("{} ", f.label())).unwrap_or_default();
    a.set(|s| s.line = format!("Starting the {fw}dev server: `{}`", cmd.display()));
    let work = std::env::temp_dir();
    let mut env: Vec<(String, String)> = vec![];
    let mut tried_env = false;
    loop {
        a.detail(format!("$ {}", cmd.display()));
        let c = cmd.clone();
        let w = work.clone();
        let args = move |port: u16| c.args_for(port, &w);
        let log = a.clone();
        let r = run::start_server(&cmd.program, &args, root, &env, ports, run::DEV_TIMEOUT, &a.cancel, &mut |_, l| {
            log.detail(l)
        });
        match r {
            Ok(server) => return Ok((server.proc, server.url)),
            Err(Failure::Env(vars)) if !tried_env && !src.plan.env_example.is_empty() => {
                tried_env = true;
                env = src.plan.env_example.clone();
                env.push(("SKIP_ENV_VALIDATION".into(), "1".into()));
                a.detail(Failure::Env(vars).line("dev server"));
            }
            Err(f) => return Err(f),
        }
    }
}

// ── the proxy ────────────────────────────────────────────────────────────────────────────

#[derive(Clone)]
struct Proxy {
    app: Arc<App>,
    origin: String,
    /// Plain `http://` apps (local, never through a configured HTTP proxy).
    client: reqwest::Client,
    /// `https://` on loopback: a dev server's own (self-signed) certificate is accepted.
    local_tls: reqwest::Client,
    /// `https://` anywhere else: certificates are verified as usual.
    remote_tls: reqwest::Client,
}

/// Headers that belong to one connection (never forwarded).
const HOP: &[&str] = &["connection", "keep-alive", "proxy-connection", "transfer-encoding", "te", "trailer", "upgrade"];
/// Headers that would stop vanGogh's script or the frame (dropped from responses).
const FRAME_BLOCKERS: &[&str] = &["content-security-policy", "content-security-policy-report-only", "x-frame-options"];

impl Proxy {
    fn new(app: Arc<App>, port: u16) -> Result<Proxy, ApiError> {
        let origin = format!("http://localhost:{port}");
        let built = |b: reqwest::ClientBuilder| b.build().map_err(|e| ApiError::internal(e.to_string()));
        let client = built(vangogh_ai::provider::endpoint_client_builder(&origin))?;
        let no_redirects = || reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
        let local_tls = built(no_redirects().no_proxy().tls_danger_accept_invalid_certs(true))?;
        let remote_tls = built(no_redirects())?;
        Ok(Proxy { app, origin, client, local_tls, remote_tls })
    }

    /// The client for an app at `base` (see the fields).
    fn client_for(&self, base: &str) -> &reqwest::Client {
        if !base.starts_with("https://") {
            &self.client
        } else if run::is_loopback_url(base) {
            &self.local_tls
        } else {
            &self.remote_tls
        }
    }

    async fn handle(&self, req: Request<Body>) -> Response<Body> {
        // The same rule as the main server (`guard`): a page that rebinds its own name to
        // 127.0.0.1 must not read the app or the files the proxy serves.
        let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok());
        if !host.is_some_and(crate::guard::is_loopback_host) {
            return plain(StatusCode::FORBIDDEN, "This app only answers requests addressed to localhost");
        }
        if req.uri().path() == CHANGES_PATH {
            return match self.app.upstream.lock().expect("live").clone() {
                Upstream::Dir(dir) => changes(dir, self.app.clone()),
                _ => plain(StatusCode::NOT_FOUND, "Not found"),
            };
        }
        if req.uri().path() == BRIDGE_PATH {
            return Response::builder()
                .header(header::CONTENT_TYPE, "text/javascript; charset=utf-8")
                .header(header::CACHE_CONTROL, "no-store")
                .body(Body::from(BRIDGE_JS))
                .expect("a response");
        }
        // A page asked for before the app is up waits for it (a few seconds), then says so.
        let mut up = self.app.upstream.lock().expect("live").clone();
        for _ in 0..50 {
            if !matches!(up, Upstream::None) || self.app.ended() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
            up = self.app.upstream.lock().expect("live").clone();
        }
        let r = match up {
            Upstream::None => Ok(plain(StatusCode::SERVICE_UNAVAILABLE, &self.app.snapshot().line)),
            Upstream::Dir(dir) => serve_file(&dir, req.uri().path()).await,
            Upstream::Http(base) if is_upgrade(req.headers()) => self.tunnel(req, &base).await,
            Upstream::Http(base) => self.forward(req, &base).await,
        };
        r.unwrap_or_else(|e| plain(StatusCode::BAD_GATEWAY, &format!("The app didn't answer: {e}")))
    }

    async fn forward(&self, req: Request<Body>, base: &str) -> anyhow::Result<Response<Body>> {
        let base = base.trim_end_matches('/');
        let pq = req.uri().path_and_query().map(|p| p.as_str()).unwrap_or("/");
        let url = upstream_url(base, pq);
        let (parts, body) = req.into_parts();
        let body = axum::body::to_bytes(body, 64 << 20).await?;
        let mut out = self.client_for(base).request(parts.method.clone(), &url);
        for (k, v) in &parts.headers {
            let name = k.as_str();
            if HOP.contains(&name) || name == "host" || name == "accept-encoding" || name == "content-length" {
                continue;
            }
            if name == "origin" || name == "referer" {
                out = out.header(k, rewrite(v.to_str().unwrap_or_default(), &self.origin, base));
                continue;
            }
            out = out.header(k, v);
        }
        // Plain bytes back, so pages can be read and changed.
        out = out.header(header::ACCEPT_ENCODING, "identity");
        if parts.method != Method::GET && parts.method != Method::HEAD {
            out = out.body(body);
        }
        let res = out.send().await?;
        let status = res.status();
        let html = res.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(is_html);
        let mut b = Response::builder().status(status);
        let headers = b.headers_mut().expect("a builder");
        copy_headers(res.headers(), headers, html, &self.origin, base);
        if html && parts.method != Method::HEAD {
            let bytes = page_bytes(res).await?;
            return Ok(b.body(Body::from(inject(&bytes)))?);
        }
        Ok(b.body(Body::from_stream(res.bytes_stream()))?)
    }

    /// A WebSocket (or other upgrade): the request goes to the app as it is, then both sides
    /// are joined byte for byte.
    async fn tunnel(&self, mut req: Request<Body>, base: &str) -> anyhow::Result<Response<Body>> {
        // Byte-for-byte joining needs a plain connection; pages still load from an https app,
        // only its WebSockets (hot reload) don't pass.
        if base.starts_with("https://") {
            anyhow::bail!("WebSockets to an https:// app aren't passed through yet");
        }
        let target: reqwest::Url = base.parse()?;
        let host = target.host_str().unwrap_or("localhost").to_string();
        let port = target.port_or_known_default().unwrap_or(80);
        let addr = if host == "localhost" { format!("127.0.0.1:{port}") } else { format!("{host}:{port}") };
        let mut up = match tokio::net::TcpStream::connect(&addr).await {
            Ok(s) => s,
            // `localhost` may be IPv6 only.
            Err(_) if host == "localhost" => tokio::net::TcpStream::connect(format!("[::1]:{port}")).await?,
            Err(e) => return Err(e.into()),
        };
        let pq = req.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or_else(|| "/".into());
        let mut head = format!("{} {pq} HTTP/1.1\r\nHost: {host}:{port}\r\n", req.method());
        let base_origin = base.trim_end_matches('/');
        for (k, v) in req.headers() {
            if k == header::HOST {
                continue;
            }
            let v = v.to_str().unwrap_or_default();
            let v = if k == header::ORIGIN { rewrite(v, &self.origin, base_origin) } else { v.to_string() };
            head.push_str(&format!("{}: {v}\r\n", k.as_str()));
        }
        head.push_str("\r\n");
        let on_upgrade = hyper::upgrade::on(&mut req);
        up.write_all(head.as_bytes()).await?;
        // The app's answer: its head, and whatever came after it in the same read.
        let mut buf = Vec::with_capacity(1024);
        let end = loop {
            let mut chunk = [0u8; 1024];
            let n = up.read(&mut chunk).await?;
            if n == 0 {
                anyhow::bail!("the app closed the connection");
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            if buf.len() > 64 << 10 {
                anyhow::bail!("the app's answer has no end");
            }
        };
        let text = String::from_utf8_lossy(&buf[..end]).to_string();
        let mut lines = text.split("\r\n");
        let status: u16 = lines.next().and_then(|l| l.split(' ').nth(1)).and_then(|s| s.parse().ok()).unwrap_or(502);
        let mut b = Response::builder().status(status);
        for l in lines {
            if let Some((k, v)) = l.split_once(':')
                && let (Ok(k), Ok(v)) = (HeaderName::try_from(k.trim()), HeaderValue::from_str(v.trim()))
            {
                b = b.header(k, v);
            }
        }
        if status != 101 {
            return Ok(b.body(Body::from(buf[end..].to_vec()))?);
        }
        let rest = buf[end..].to_vec();
        tokio::spawn(async move {
            let Ok(upgraded) = on_upgrade.await else { return };
            let mut client = hyper_util::rt::TokioIo::new(upgraded);
            if !rest.is_empty() && client.write_all(&rest).await.is_err() {
                return;
            }
            let _ = tokio::io::copy_bidirectional(&mut client, &mut up).await;
        });
        Ok(b.body(Body::empty())?)
    }
}

/// Server-sent events for a folder served as files: `{"paths": [...]}` whenever files change
/// (checked twice a second; dependency and VCS folders left out), until the app stops.
fn changes(dir: PathBuf, app: Arc<App>) -> Response<Body> {
    fn scan(dir: &std::path::Path) -> HashMap<String, std::time::SystemTime> {
        let mut out = HashMap::new();
        let walker = walk_files(dir);
        for (rel, time) in walker.into_iter().take(5000) {
            out.insert(rel, time);
        }
        out
    }
    let first = scan(&dir);
    let stream = futures::stream::unfold((dir, first, app), |(dir, before, app)| async move {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            if app.ended() {
                return None;
            }
            let d = dir.clone();
            let now = tokio::task::spawn_blocking(move || scan(&d)).await.unwrap_or_default();
            let mut paths: Vec<&String> =
                now.iter().filter(|(p, t)| before.get(*p) != Some(*t)).map(|(p, _)| p).collect();
            paths.extend(before.keys().filter(|p| !now.contains_key(*p)));
            if paths.is_empty() {
                continue;
            }
            let line = format!("data: {}\n\n", serde_json::json!({ "paths": paths }));
            return Some((Ok::<_, std::io::Error>(line), (dir, now, app)));
        }
    });
    Response::builder()
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from_stream(stream))
        .expect("a response")
}

/// Every file under `dir` (relative, `/`-separated) with its modification time.
fn walk_files(dir: &std::path::Path) -> Vec<(String, std::time::SystemTime)> {
    let mut out = vec![];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                if !vangogh_ai::code::SKIPPED_DIRS.contains(&name.as_str()) {
                    stack.push(e.path());
                }
            } else if t.is_file()
                && let Ok(m) = e.metadata().and_then(|m| m.modified())
            {
                let rel = e.path().strip_prefix(dir).unwrap_or(&e.path()).to_string_lossy().replace('\\', "/");
                out.push((rel, m));
            }
            if out.len() >= 5000 {
                return out;
            }
        }
    }
    out
}

fn is_upgrade(h: &HeaderMap) -> bool {
    h.get(header::UPGRADE).is_some()
        && h.get(header::CONNECTION)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.to_ascii_lowercase().contains("upgrade"))
}

fn is_html(content_type: &str) -> bool {
    content_type.trim_start().to_ascii_lowercase().starts_with("text/html")
}

/// `from`'s origin in `v` becomes `to`'s (an `Origin`, `Referer` or `Location`).
fn rewrite(v: &str, from: &str, to: &str) -> String {
    match v.strip_prefix(from) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') || rest.starts_with('?') => format!("{to}{rest}"),
        _ => v.to_string(),
    }
}

fn copy_headers(from: &HeaderMap, to: &mut HeaderMap, html: bool, proxy: &str, base: &str) {
    for (k, v) in from {
        let name = k.as_str();
        if HOP.contains(&name) || FRAME_BLOCKERS.contains(&name) || name == "content-encoding" {
            continue;
        }
        if html && name == "content-length" {
            continue;
        }
        if name == "location"
            && let Ok(s) = v.to_str()
            && let Ok(v) = HeaderValue::from_str(&rewrite(s, base, proxy))
        {
            to.append(k, v);
            continue;
        }
        to.append(k, v.clone());
    }
    if html {
        // Pages are read fresh, so a frame shows the code as it is now.
        to.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
}

/// The page with vanGogh's script first in its `<head>` (or first of all, without one).
pub fn inject(page: &[u8]) -> Vec<u8> {
    inject_tag(page, &format!(r#"<script src="{BRIDGE_PATH}"></script>"#))
}

/// Pages served as files: the script also follows the folder's changes (no dev server reloads them).
fn inject_watching(page: &[u8]) -> Vec<u8> {
    inject_tag(page, &format!(r#"<script src="{BRIDGE_PATH}" data-watch></script>"#))
}

fn inject_tag(page: &[u8], tag: &str) -> Vec<u8> {
    let lower: Vec<u8> = page.iter().take(64 << 10).map(|b| b.to_ascii_lowercase()).collect();
    let after_tag = |name: &[u8]| -> Option<usize> {
        let mut from = 0;
        while let Some(i) = lower[from..].windows(name.len()).position(|w| w == name) {
            let at = from + i;
            let next = lower.get(at + name.len()).copied();
            // `<head>` or `<head …>`, not `<header>`.
            if matches!(next, Some(b'>') | Some(b' ') | Some(b'\t') | Some(b'\n') | Some(b'\r')) {
                return lower[at..].iter().position(|b| *b == b'>').map(|j| at + j + 1);
            }
            from = at + name.len();
        }
        None
    };
    let at = after_tag(b"<head").or_else(|| after_tag(b"<html")).unwrap_or_else(|| {
        // After a doctype, if there is one.
        if lower.starts_with(b"<!doctype") { lower.iter().position(|b| *b == b'>').map_or(0, |j| j + 1) } else { 0 }
    });
    let mut out = Vec::with_capacity(page.len() + tag.len());
    out.extend_from_slice(&page[..at]);
    out.extend_from_slice(tag.as_bytes());
    out.extend_from_slice(&page[at..]);
    out
}

fn plain(status: StatusCode, text: &str) -> Response<Body> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Body::from(text.to_string()))
        .expect("a response")
}

/// A file from `dir` for a URL path: `/` and folders → `index.html`, `/about` → `about.html`
/// when there's no such file; pages get vanGogh's script. Nothing outside `dir`.
async fn serve_file(dir: &std::path::Path, path: &str) -> anyhow::Result<Response<Body>> {
    let decoded = percent_decode(path);
    let mut rel = PathBuf::new();
    for c in std::path::Path::new(decoded.trim_start_matches('/')).components() {
        match c {
            // Dotfiles and dot-folders (`.env`, `.git`) are never part of a page.
            Component::Normal(p) if p.to_string_lossy().starts_with('.') => {
                return Ok(plain(StatusCode::NOT_FOUND, "Not found"));
            }
            Component::Normal(p) => rel.push(p),
            Component::CurDir => {}
            _ => return Ok(plain(StatusCode::NOT_FOUND, "Not found")),
        }
    }
    let mut file = dir.join(&rel);
    if file.is_dir() {
        file = file.join("index.html");
    }
    if !file.exists() && file.extension().is_none() {
        file.set_extension("html");
    }
    let Ok(file) = file.canonicalize() else { return Ok(plain(StatusCode::NOT_FOUND, "Not found")) };
    let root = dir.canonicalize()?;
    if !file.starts_with(&root) || !file.is_file() {
        return Ok(plain(StatusCode::NOT_FOUND, "Not found"));
    }
    let bytes = tokio::fs::read(&file).await?;
    let ext = file.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    let ct = content_type(&ext);
    let body = if is_html(ct) { inject_watching(&bytes) } else { bytes };
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, ct)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(body))?)
}

/// A page's bytes. What arrived counts even if the body ends badly: plenty of servers close a TLS
/// connection without `close_notify`, which reads as an error after the whole page.
async fn page_bytes(res: reqwest::Response) -> anyhow::Result<Vec<u8>> {
    use futures::StreamExt;
    let mut bytes = vec![];
    let mut body = res.bytes_stream();
    while let Some(chunk) = body.next().await {
        match chunk {
            Ok(c) => bytes.extend_from_slice(&c),
            Err(_) if !bytes.is_empty() => break,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(bytes)
}

/// The app's address for a request path: `base` may carry the app's own base path
/// (`http://host:port/app`); a request already under it (the app's own `/app/assets/x.js`) goes
/// to the origin as it is, anything else is placed under the base path.
fn upstream_url(base: &str, pq: &str) -> String {
    let base = base.trim_end_matches('/');
    let after_scheme = base.find("://").map_or(0, |i| i + 3);
    let (origin, base_path) = match base[after_scheme..].find('/') {
        Some(i) => base.split_at(after_scheme + i),
        None => (base, ""),
    };
    let under_base = !base_path.is_empty()
        && pq.strip_prefix(base_path).is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']));
    if under_base { format!("{origin}{pq}") } else { format!("{base}{pq}") }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 2 < b.len()
            && let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16)
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn content_type(ext: &str) -> &'static str {
    match ext {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" | "cjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "txt" => "text/plain; charset=utf-8",
        "xml" => "application/xml",
        "wasm" => "application/wasm",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_base_path_is_added_once() {
        let b = "http://127.0.0.1:7601/app";
        assert_eq!(upstream_url(b, "/app/assets/x.js"), "http://127.0.0.1:7601/app/assets/x.js");
        assert_eq!(upstream_url(b, "/app"), "http://127.0.0.1:7601/app");
        assert_eq!(upstream_url(b, "/app?x=1"), "http://127.0.0.1:7601/app?x=1");
        assert_eq!(upstream_url(b, "/"), "http://127.0.0.1:7601/app/");
        assert_eq!(upstream_url(b, "/application"), "http://127.0.0.1:7601/app/application");
        assert_eq!(upstream_url("http://localhost:3000", "/a?b"), "http://localhost:3000/a?b");
        assert_eq!(upstream_url("http://localhost:3000/", "/"), "http://localhost:3000/");
    }

    #[tokio::test]
    async fn dotfiles_are_not_served() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), "<p>hi</p>").unwrap();
        std::fs::write(dir.path().join(".env"), "SECRET=1").unwrap();
        std::fs::create_dir(dir.path().join(".git")).unwrap();
        std::fs::write(dir.path().join(".git").join("config"), "x").unwrap();
        assert_eq!(serve_file(dir.path(), "/").await.unwrap().status(), StatusCode::OK);
        for p in ["/.env", "/.git/config", "/%2Eenv"] {
            assert_eq!(serve_file(dir.path(), p).await.unwrap().status(), StatusCode::NOT_FOUND, "{p}");
        }
    }

    #[test]
    fn the_script_goes_first_in_the_head() {
        let tag = format!(r#"<script src="{BRIDGE_PATH}"></script>"#);
        let cases = [
            ("<!doctype html><html><head><title>x</title></head></html>", "<!doctype html><html><head>{T}<title>"),
            ("<HTML><HEAD lang=en>a", "<HTML><HEAD lang=en>{T}a"),
            ("<html><body><header>h</header>", "<html>{T}<body><header>"),
            ("<!DOCTYPE html><p>bare", "<!DOCTYPE html>{T}<p>"),
            ("<p>no html at all", "{T}<p>"),
        ];
        for (page, want) in cases {
            let got = String::from_utf8(inject(page.as_bytes())).unwrap();
            assert!(got.starts_with(&want.replace("{T}", &tag)), "{page} → {got}");
        }
    }

    #[test]
    fn origins_are_rewritten_only_at_the_start() {
        assert_eq!(rewrite("http://localhost:9/a?b", "http://localhost:9", "http://x:1"), "http://x:1/a?b");
        assert_eq!(rewrite("http://localhost:9", "http://localhost:9", "http://x:1"), "http://x:1");
        assert_eq!(rewrite("http://localhost:90/a", "http://localhost:9", "http://x:1"), "http://localhost:90/a");
        assert_eq!(rewrite("https://elsewhere/", "http://localhost:9", "http://x:1"), "https://elsewhere/");
    }

    #[test]
    fn paths_decode() {
        assert_eq!(percent_decode("/a%20b/%2e%2e"), "/a b/..");
        assert_eq!(percent_decode("/100%"), "/100%");
    }
}
