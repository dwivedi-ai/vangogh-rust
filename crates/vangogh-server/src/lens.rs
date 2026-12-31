//! vanGogh Lens in the app (S4.10 Slice A; docs/api § Lens: open a codebase): open any web
//! project, built folder, HTML folder or running URL as a vanGogh file with every screen.
//!
//! - `POST /api/lens/probe` reads the folder (`vangogh_capture::probe`) and answers its open plan.
//! - `POST /api/lens/open` makes a project in vanGogh's workspace (never in the codebase) and a file
//!   with one page "Screens", and starts a **run**: a thread climbs the opening ladder
//!   (`vangogh_capture::run`: the project's own scripts in their own process groups), runs the
//!   capture driver (`tools/vangogh-lens/lens.mjs --stream`) and converts each screen as the driver
//!   reports it (`vangogh_capture::convert`); the server adds each one as one `screen.addCaptured`
//!   transaction by `Actor::System`, labelled `Lens: <route> · <Device>`.
//! - Progress goes to the file's sockets (`lens.progress`) and is readable over REST.
//! - The codebase's link (source, the commands it consented to, the last plan) is vanGogh metadata:
//!   `<workspace>/.vangogh-workspace/lens/<projectId>.json`.

use crate::AppState;
use crate::error::{ApiError, ApiResult, Json};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use ts_rs::TS;
use vangogh_capture::convert::{Converter, Screen};
use vangogh_capture::probe::{self, Input, OpenPlan, Rung};
use vangogh_capture::run::{self, Failure, Stream};
use vangogh_schema::{Device, NodeId};

mod capture;
mod progress;
use crate::model::now;
use capture::start;

/// What to open: an absolute folder or `.html` file path, or an http(s) URL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
#[ts(export)]
pub enum LensSource {
    Path { path: String },
    Url { url: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LensRung {
    Url,
    Static,
    Built,
    Dev,
    Build,
    Ask,
}

impl From<Rung> for LensRung {
    fn from(r: Rung) -> Self {
        match r {
            Rung::Url => LensRung::Url,
            Rung::Static => LensRung::Static,
            Rung::Built => LensRung::Built,
            Rung::Dev => LensRung::Dev,
            Rung::Build => LensRung::Build,
            Rung::Ask => LensRung::Ask,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LensExisting {
    pub project_id: String,
    pub file_id: String,
}

/// The open plan as the app shows it (docs/api § Lens).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LensPlan {
    pub source: LensSource,
    pub name: String,
    pub summary: String,
    pub rungs: Vec<LensRung>,
    /// Exactly what it will run, in order, in the codebase's folder (empty: runs nothing).
    pub commands: Vec<String>,
    /// Commands from this index on run only if the ones before don't get the app running (the
    /// build after a dev server that didn't start); absent: they all run, in order.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub fallback_at: Option<usize>,
    pub needs_consent: bool,
    /// What a consent to this plan covers, as one identity: sent back with `consent: true`, so a
    /// consent only ever runs what the person was shown (a changed plan asks again).
    pub consent_key: String,
    /// The scripts its commands run by themselves (npm's `postinstall`, `predev`…), as
    /// `name: what it says`; part of what a consent covers.
    pub also_runs: Vec<String>,
    /// Why it won't run something it otherwise would (Yarn 2+ can't install without writing a
    /// lockfile into the codebase).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub existing: Option<LensExisting>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LensStatus {
    Probing,
    Starting,
    Capturing,
    Done,
    Failed,
    NeedsUrl,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LensRouteState {
    Pending,
    Captured,
    Failed,
    NotReached,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LensRoute {
    pub path: String,
    pub state: LensRouteState,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct LensScreens {
    pub done: u32,
    pub total: Option<u32>,
}

/// One opening of a codebase into a file (docs/api § Lens).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LensRun {
    pub id: String,
    pub project_id: String,
    pub file_id: String,
    pub source: LensSource,
    pub status: LensStatus,
    /// The one calm status line (lens-open-anything §1.6).
    pub line: String,
    /// The exact commands run and the last log lines (≤ 40), behind "Details".
    pub details: Vec<String>,
    pub rung: Option<LensRung>,
    pub screens: LensScreens,
    pub routes: Vec<LensRoute>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

impl LensRun {
    fn ended(&self) -> bool {
        matches!(self.status, LensStatus::Done | LensStatus::Failed | LensStatus::Cancelled)
    }
}

/// Where and how runs run (tests point these at fakes and their own ports).
#[derive(Debug, Clone)]
pub struct LensConfig {
    /// The capture driver (`tools/vangogh-lens/lens.mjs`), run with `node`.
    pub driver: PathBuf,
    /// Captures and builds: `<cache>/<runId>/` (deleted when the run ends).
    pub cache: PathBuf,
    /// Ports for dev and preview servers (`None`: any free port).
    pub ports: Option<(u16, u16)>,
    pub widths: Vec<u32>,
    /// Browser tabs capturing at once.
    pub workers: usize,
    /// How long a dev server may take to answer.
    pub dev_timeout: Duration,
    /// Where captured web fonts are kept (`fonts::lens_dir()`).
    pub fonts: PathBuf,
}

impl Default for LensConfig {
    fn default() -> Self {
        let cache = std::env::var_os("VANGOGH_LENS_CACHE").map(PathBuf::from).unwrap_or_else(|| {
            std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default().join(".cache/vangogh-lens/runs")
        });
        // "7455-7469": dev servers only on these ports (a shared machine).
        let ports = std::env::var("VANGOGH_LENS_PORTS").ok().and_then(|r| {
            let (a, b) = r.split_once('-')?;
            Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
        });
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        LensConfig {
            driver: vangogh_capture::driver_path(),
            cache,
            ports,
            widths: vec![1440, 768, 390],
            workers: (cores / 2).clamp(2, 6),
            dev_timeout: run::DEV_TIMEOUT,
            fonts: crate::fonts::lens_dir(),
        }
    }
}

struct Handle {
    run: Mutex<LensRun>,
    cancel: Arc<AtomicBool>,
    /// The ask rung waits for an address here.
    url: Mutex<Option<std::sync::mpsc::Sender<String>>>,
}

/// The server's Lens runs.
pub struct Lens {
    config: Mutex<LensConfig>,
    runs: Mutex<BTreeMap<String, Arc<Handle>>>,
}

impl Default for Lens {
    fn default() -> Self {
        Lens { config: Mutex::new(LensConfig::default()), runs: Mutex::new(BTreeMap::new()) }
    }
}

/// Ended runs kept in memory: the newest of each file (the editor shows how its last capture
/// went), at most this many in all.
const KEEP_ENDED: usize = 100;

impl Lens {
    /// Record a new run, and let go of ended runs nobody reads any more (see [`KEEP_ENDED`]).
    fn add_run(&self, id: String, handle: Arc<Handle>) {
        let mut runs = self.runs.lock().expect("lens runs");
        runs.insert(id, handle);
        let mut files = std::collections::HashSet::new();
        let stale: Vec<String> = runs
            .iter()
            .rev()
            .filter(|(_, h)| {
                let run = h.run.lock().expect("run");
                run.ended() && !(files.insert(run.file_id.clone()) && files.len() <= KEEP_ENDED)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale {
            runs.remove(&id);
        }
    }

    pub(crate) fn busy(&self, project_id: Option<&str>) -> bool {
        self.runs.lock().expect("lens runs").values().any(|handle| {
            let run = handle.run.lock().expect("run");
            project_id.is_none_or(|id| run.project_id == id) && !run.ended()
        })
    }

    pub(crate) fn capturing(&self, files: &[&str]) -> bool {
        self.runs.lock().expect("lens runs").values().any(|handle| {
            let run = handle.run.lock().expect("run");
            !run.ended() && files.contains(&run.file_id.as_str())
        })
    }

    pub fn config(&self) -> LensConfig {
        self.config.lock().expect("lens config").clone()
    }

    pub fn set_config(&self, c: LensConfig) {
        *self.config.lock().expect("lens config") = c;
    }

    /// The server stops: cancel every run and stop the processes they started.
    pub fn shutdown(&self) {
        for h in self.runs.lock().expect("lens runs").values() {
            h.cancel.store(true, Ordering::Relaxed);
        }
        run::kill_all();
    }

    fn get(&self, id: &str) -> ApiResult<Arc<Handle>> {
        self.runs
            .lock()
            .expect("lens runs")
            .get(id)
            .cloned()
            .ok_or_else(|| ApiError::not_found(format!("Lens run {id} not found")))
    }
}

/// vanGogh's metadata about an opened codebase (`.vangogh-workspace/lens/<projectId>.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    source: Option<LensSource>,
    /// The commands the person agreed to run, exactly, and what their scripts said (changed
    /// commands or scripts ask again).
    consent: Option<Vec<String>>,
    plan: Option<LensPlan>,
    /// Files this source was opened into, oldest first.
    files: Vec<String>,
}

fn meta_dir(app: &AppState) -> PathBuf {
    app.ws.root().join(".vangogh-workspace").join("lens")
}

fn read_meta(app: &AppState, project_id: &str) -> Option<Meta> {
    let dir = meta_dir(app);
    if dir.is_symlink() || dir.parent()?.is_symlink() {
        return None;
    }
    let file = vangogh_store::fs::open_regular(&dir.join(format!("{project_id}.json"))).ok()?;
    serde_json::from_reader(std::io::BufReader::new(file)).ok()
}

fn write_meta(app: &AppState, project_id: &str, m: &Meta) -> ApiResult<()> {
    let dir = meta_dir(app);
    crate::workspace::ensure_child(dir.parent().expect("workspace metadata"))?;
    crate::workspace::ensure_child(&dir)?;
    let path = dir.join(format!("{project_id}.json"));
    crate::workspace::prepare_records(&path)?;
    vangogh_io::write_atomic(&path, &serde_json::to_vec_pretty(m).expect("meta serializes"))?;
    Ok(())
}

/// The newest file this source was opened into that still exists (not trashed or deleted).
async fn surviving_file(app: &AppState, before: Option<&(String, Meta)>) -> Option<LensExisting> {
    let (pid, m) = before?;
    let detail = app.ws.project_detail(pid).await.ok()?;
    let file_id = m.files.iter().rev().find(|f| detail.files.iter().any(|d| d.id == **f))?.clone();
    Some(LensExisting { project_id: pid.clone(), file_id })
}

/// The project this source was opened into before (and that still exists), with its metadata.
async fn opened_before(app: &AppState, source: &LensSource) -> Option<(String, Meta)> {
    let dir = meta_dir(app);
    let entries = std::fs::read_dir(&dir).ok()?;
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(pid) = name.strip_suffix(".json") else { continue };
        let Some(m) = read_meta(app, pid) else { continue };
        if m.source.as_ref() == Some(source) && app.ws.project_detail(pid).await.is_ok() {
            return Some((pid.to_string(), m));
        }
    }
    None
}

/// A file Lens opened, as Interact needs it to run the app again (`live.rs`): its source, the
/// plan for it now, the codebase's folder, and whether the person agreed to what the plan runs.
pub(crate) struct FileSource {
    pub project_id: String,
    pub source: LensSource,
    pub plan: OpenPlan,
    pub root: Option<PathBuf>,
    pub consented: bool,
}

/// A portable project can arrive with the same file ID as an older,
/// detached project. Only the current owner's local binding applies.
async fn file_meta(app: &AppState, file_id: &str) -> ApiResult<(String, Option<Meta>)> {
    let project = app.ws.project_of_file(file_id).await?;
    app.ws.project_folder(&project).await?;
    let meta = read_meta(app, &project).filter(|m| m.files.iter().any(|f| f == file_id));
    Ok((project, meta))
}

/// Lens records the canonical source at open. A later symlink must not
/// transfer script consent or authority to edit files to a new folder.
pub(crate) fn source_available(path: &str) -> bool {
    let saved = std::path::Path::new(path);
    saved.canonicalize().is_ok_and(|current| current == saved)
        && saved.metadata().is_ok_and(|m| m.is_dir() || m.is_file())
}

/// The source `file_id` was opened from (404: the file wasn't opened from a codebase).
pub(crate) async fn file_source(app: &AppState, file_id: &str) -> ApiResult<FileSource> {
    let none = || ApiError::not_found("This file wasn't opened from a codebase");
    let (project_id, meta) = file_meta(app, file_id).await?;
    let meta = meta.ok_or_else(none)?;
    let source = meta.source.ok_or_else(none)?;
    if let LensSource::Path { path } = &source
        && !source_available(path)
    {
        return Err(ApiError::not_found("The original Lens source moved or is unavailable. Reopen it in Lens."));
    }
    let (source, plan, root) = plan_of(&source).await?;
    let consented = meta.consent.as_deref().is_some_and(|c| plan.consented_by(c));
    Ok(FileSource { project_id, source, plan, root, consented })
}

/// The source `file_id` was opened from, from vanGogh's metadata alone (no probing): None when it
/// wasn't opened from a codebase.
pub(crate) async fn file_origin(app: &AppState, file_id: &str) -> ApiResult<Option<LensSource>> {
    Ok(file_meta(app, file_id).await?.1.and_then(|meta| meta.source))
}

/// The person agreed to run `plan` for this project (from Interact).
pub(crate) fn record_consent(app: &AppState, project_id: &str, plan: &OpenPlan) -> ApiResult<()> {
    let mut m = read_meta(app, project_id).unwrap_or_default();
    m.consent = Some(plan.consent_key());
    write_meta(app, project_id, &m)
}

/// The source in one spelling (a canonical path; a URL without a trailing slash), with what the
/// probe needs: the input kind and the folder to read.
fn normalize(source: &LensSource) -> ApiResult<(LensSource, Input, Option<PathBuf>)> {
    match source {
        LensSource::Url { url } => {
            let u = url.trim();
            let ok = (u.starts_with("http://") || u.starts_with("https://"))
                && u.len() > "https://".len()
                && !u.contains(char::is_whitespace);
            if !ok {
                return Err(ApiError::bad_request("enter an http:// or https:// address"));
            }
            let u = if u.matches('/').count() == 3 { u.trim_end_matches('/') } else { u };
            Ok((LensSource::Url { url: u.to_string() }, Input::Url(u.to_string()), None))
        }
        LensSource::Path { path } => {
            let raw = PathBuf::from(path.trim());
            if path.trim().is_empty() || !raw.is_absolute() {
                return Err(ApiError::bad_request("enter the full path, e.g. /home/you/code/my-site"));
            }
            let p = raw.canonicalize().map_err(|_| ApiError::not_found(format!("{} doesn't exist", raw.display())))?;
            let s = LensSource::Path { path: p.to_string_lossy().into_owned() };
            if p.is_dir() {
                Ok((s, Input::Folder, Some(p)))
            } else if p.extension().is_some_and(|e| e == "html" || e == "htm") {
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                Ok((s, Input::HtmlFile(name), p.parent().map(PathBuf::from)))
            } else {
                Err(ApiError::bad_request(format!("{} is not a folder or an .html file", p.display())))
            }
        }
    }
}

/// Probe a source: (normalized source, the plan, the folder it reads).
async fn plan_of(source: &LensSource) -> ApiResult<(LensSource, OpenPlan, Option<PathBuf>)> {
    let (source, input, dir) = normalize(source)?;
    let d = dir.clone();
    let plan = crate::workspace::blocking(move || -> ApiResult<OpenPlan> {
        let mut listing = match (&input, &d) {
            (Input::Folder, Some(dir)) => probe::scan(dir)?,
            _ => probe::Listing::default(),
        };
        if let Input::Url(u) = &input {
            listing.name = u.split("://").nth(1).unwrap_or(u).split('/').next().unwrap_or(u).replace(':', "-");
        }
        Ok(probe::plan(&input, &listing))
    })
    .await?;
    Ok((source, plan, dir))
}

fn wire_plan(
    source: &LensSource,
    p: &OpenPlan,
    meta: Option<&(String, Meta)>,
    existing: Option<LensExisting>,
) -> LensPlan {
    let commands = p.commands();
    let consented = meta.and_then(|(_, m)| m.consent.as_deref()).is_some_and(|c| p.consented_by(c));
    LensPlan {
        source: source.clone(),
        name: p.name.clone(),
        summary: p.summary.clone(),
        rungs: p.rungs.iter().map(|r| (*r).into()).collect(),
        needs_consent: !commands.is_empty() && !consented,
        consent_key: p.consent_id(),
        also_runs: p.also_runs(),
        note: p.note.clone(),
        fallback_at: p.fallback_at(),
        commands,
        existing,
    }
}

/// `POST /api/lens/probe`.
pub async fn probe_source(State(app): State<AppState>, Json(source): Json<LensSource>) -> ApiResult<Json<LensPlan>> {
    let (source, plan, _) = plan_of(&source).await?;
    let before = opened_before(&app, &source).await;
    let existing = surviving_file(&app, before.as_ref()).await;
    Ok(Json(wire_plan(&source, &plan, before.as_ref(), existing)))
}

/// 409 `consent_required` with the plan to ask about.
fn consent_required(wire: &LensPlan) -> ApiError {
    let line = format!(
        "Opening it runs its code: {}. Run it?",
        wire.commands.iter().map(|c| format!("`{c}`")).collect::<Vec<_>>().join(", then ")
    );
    ApiError::new(StatusCode::CONFLICT, "consent_required", line).with("plan", wire)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenBody {
    #[serde(flatten)]
    source: LensSource,
    consent: Option<bool>,
    /// With `consent: true`: the `consentKey` of the plan the person said yes to.
    consent_key: Option<String>,
    again: Option<bool>,
}

#[derive(Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LensOpened {
    pub run: Option<LensRun>,
    pub project_id: String,
    pub file_id: String,
}

/// A project name not taken yet ("ankit-site", "ankit-site 2", …).
async fn project_name(app: &AppState, base: &str) -> String {
    let taken: Vec<String> = app.ws.list_projects().await.into_iter().map(|p| p.name).collect();
    crate::workspace::dedupe(base, |c| taken.iter().any(|t| t == c))
}

/// `POST /api/lens/open`.
pub async fn open(
    State(app): State<AppState>,
    Json(body): Json<OpenBody>,
) -> ApiResult<(StatusCode, Json<LensOpened>)> {
    let (source, mut plan, dir) = plan_of(&body.source).await?;
    let before = opened_before(&app, &source).await;
    let existing = surviving_file(&app, before.as_ref()).await;
    if let Some(e) = &existing
        && body.again != Some(true)
    {
        return Ok((
            StatusCode::OK,
            Json(LensOpened { run: None, project_id: e.project_id.clone(), file_id: e.file_id.clone() }),
        ));
    }
    let wire = wire_plan(&source, &plan, before.as_ref(), None);
    match body.consent {
        Some(false) => plan = plan.declined(),
        None if wire.needs_consent => return Err(consent_required(&wire)),
        // A yes covers exactly the plan it was given to: one that changed since (a pull, an
        // edited script, packages gone) is asked about again.
        Some(true) if !wire.commands.is_empty() && body.consent_key.as_deref() != Some(&wire.consent_key) => {
            return Err(consent_required(&LensPlan { needs_consent: true, ..wire }));
        }
        _ => {}
    }
    let (project_id, mut meta) = match before {
        Some(b) => b,
        None => {
            let name = project_name(&app, &plan.name).await;
            (app.ws.create_project(&name, "").await?.id, Meta::default())
        }
    };
    let file_name = plan.name.clone();
    let document = vangogh_doc::Doc::new_with_page("Screens");
    let file = app.ws.create_file_from(&project_id, &file_name, document.document()).await?;
    meta.source = Some(source.clone());
    if body.consent == Some(true) && !wire.commands.is_empty() {
        meta.consent = Some(plan.consent_key());
    }
    meta.plan = Some(LensPlan { existing: None, needs_consent: false, ..wire });
    meta.files.push(file.id.clone());
    write_meta(&app, &project_id, &meta)?;
    let run = start(&app, &project_id, &file.id, source, plan, dir).await?;
    Ok((StatusCode::ACCEPTED, Json(LensOpened { run: Some(run), project_id, file_id: file.id })))
}

/// `GET /api/lens/runs/:runId`.
pub async fn get_run(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<LensRun>> {
    Ok(Json(app.lens.get(&id)?.run.lock().expect("run").clone()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunsQuery {
    file_id: String,
}

/// `GET /api/lens/runs?fileId=`: the file's runs, newest first.
pub async fn list_runs(State(app): State<AppState>, Query(q): Query<RunsQuery>) -> Json<Vec<LensRun>> {
    let runs = app.lens.runs.lock().expect("lens runs");
    Json(runs.values().rev().map(|h| h.run.lock().expect("run").clone()).filter(|r| r.file_id == q.file_id).collect())
}

#[derive(Deserialize)]
pub struct UrlBody {
    url: String,
}

/// `POST /api/lens/runs/:runId/url`: the ask rung's answer.
pub async fn answer_url(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Json(body): Json<UrlBody>,
) -> ApiResult<Json<LensRun>> {
    let h = app.lens.get(&id)?;
    let (LensSource::Url { url }, _, _) = normalize(&LensSource::Url { url: body.url })? else { unreachable!() };
    if h.run.lock().expect("run").status != LensStatus::NeedsUrl {
        return Err(ApiError::new(StatusCode::CONFLICT, "invalid_state", "this run isn't waiting for an address"));
    }
    let tx = h.url.lock().expect("run").clone();
    tx.and_then(|t| t.send(url).ok())
        .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "invalid_state", "this run has ended"))?;
    Ok(Json(h.run.lock().expect("run").clone()))
}

/// `POST /api/lens/runs/:runId/cancel`.
pub async fn cancel(State(app): State<AppState>, Path(id): Path<String>) -> ApiResult<Json<LensRun>> {
    let h = app.lens.get(&id)?;
    h.cancel.store(true, Ordering::Relaxed);
    // The worker notices within 100 ms and stops its processes; the run reads "cancelled" when
    // it has (an ended run stays as it was).
    let until = Instant::now() + Duration::from_secs(10);
    while !h.run.lock().expect("run").ended() && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    Ok(Json(h.run.lock().expect("run").clone()))
}

/// What the worker thread reports.
enum Ev {
    Status(LensStatus, String, Option<LensRung>),
    Detail(String),
    Routes(Vec<String>),
    /// A route failed in the driver.
    RouteFailed(String, String),
    Screen(String, Box<Screen>),
    /// Web font files registered for the screens the first time: kept for later runs too.
    Fonts(Vec<vangogh_capture::fonts::NewFace>),
    /// The app answered (the first-screen clock starts).
    AppReady,
    /// Captures go to a new folder (a later rung): blobs are read from here.
    CaptureDir(PathBuf),
    End(LensStatus, String),
}

/// Whose web fonts a run's are (see `vangogh_capture::fonts::admit`): the codebase or address.
fn origin_of(source: &LensSource) -> String {
    match source {
        LensSource::Path { path } => format!("path:{path}"),
        LensSource::Url { url } => format!("url:{url}"),
    }
}

/// Whether a folder looks like a codebase (Open folder's `looks_like_codebase`): a
/// `package.json`, an `index.html`, or a known site generator's config at the top.
pub fn looks_like_codebase(dir: &std::path::Path) -> bool {
    const MARKERS: &[&str] = &[
        "package.json",
        "index.html",
        "hugo.toml",
        "hugo.yaml",
        "_config.yml",
        "mkdocs.yml",
        "astro.config.mjs",
        "next.config.js",
        "vite.config.js",
        "Gemfile",
        "manage.py",
        "deno.json",
    ];
    MARKERS.iter().any(|m| dir.join(m).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ended_runs_are_let_go_except_each_files_newest() {
        let run = |id: String, file: &str, status: LensStatus| {
            Arc::new(Handle {
                run: Mutex::new(LensRun {
                    id,
                    project_id: "p".into(),
                    file_id: file.into(),
                    source: LensSource::Url { url: "http://localhost:1".into() },
                    status,
                    line: String::new(),
                    details: vec![],
                    rung: None,
                    screens: LensScreens { done: 0, total: None },
                    routes: vec![],
                    started_at: String::new(),
                    finished_at: None,
                }),
                cancel: Arc::new(AtomicBool::new(false)),
                url: Mutex::new(None),
            })
        };
        let lens = Lens::default();
        let id = |n: usize| format!("{n:04}");
        // Many captures of file a, one active run of b, and more files than are kept.
        for n in 0..5 {
            lens.add_run(id(n), run(id(n), "a", LensStatus::Done));
        }
        lens.add_run(id(5), run(id(5), "b", LensStatus::Capturing));
        for n in 6..(6 + KEEP_ENDED + 10) {
            lens.add_run(id(n), run(id(n), &format!("f{n}"), LensStatus::Failed));
        }
        let runs = lens.runs.lock().unwrap();
        let files: Vec<String> = runs.values().map(|h| h.run.lock().unwrap().file_id.clone()).collect();
        assert!(runs.contains_key(&id(5)), "an active run stays");
        assert_eq!(
            files.iter().filter(|f| *f == "a").count(),
            0,
            "a's runs are older than the newest {KEEP_ENDED} files"
        );
        assert_eq!(runs.len(), KEEP_ENDED + 1, "the newest ended run of {KEEP_ENDED} files, and the active one");
        drop(runs);
        // Each file keeps its newest ended run only.
        let lens = Lens::default();
        for n in 0..3 {
            lens.add_run(id(n), run(id(n), "a", LensStatus::Done));
        }
        assert_eq!(lens.runs.lock().unwrap().keys().cloned().collect::<Vec<_>>(), vec![id(2)]);
    }

    #[test]
    fn sources_are_checked_and_normalized() {
        let bad = |s: LensSource| normalize(&s).err().map(|e| (e.status.as_u16(), e.code.to_string()));
        assert_eq!(bad(LensSource::Url { url: "ftp://x".into() }), Some((400, "invalid_request".into())));
        assert_eq!(bad(LensSource::Path { path: "relative/dir".into() }), Some((400, "invalid_request".into())));
        assert_eq!(bad(LensSource::Path { path: "/no/such/dir/xyz".into() }), Some((404, "not_found".into())));
        let (s, input, _) = normalize(&LensSource::Url { url: " http://localhost:3000/ ".into() }).unwrap();
        assert_eq!(
            (s, input),
            (LensSource::Url { url: "http://localhost:3000".into() }, Input::Url("http://localhost:3000".into()))
        );
    }
}
