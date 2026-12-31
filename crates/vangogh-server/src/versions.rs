//! Version history (TODO S4.4b): restore points of each file in the project's own history store
//! (`crates/vangogh-versions`: a private git repository in `.vangogh/versions.git`).
//!
//! Only the server records versions, never the AI: when a person accepts an AI run, when an
//! Apply-mode run lands, after [`IDLE_CHECKPOINT`] without edits by a person, when a file's last
//! editor leaves (or it is trashed, or the server stops), and on "Save version". Commits run in
//! order on one background task; reads go to the project's store on blocking threads.
//! Restoring is an ordinary undoable change of the live document, never a checkout.
//! Contract: docs/api/local-server-api.md § Versions.

use crate::AppState;
use crate::docs::{DocHub, DocState, OpenDoc};
use crate::error::{ApiError, ApiResult, Json};
use crate::workspace::{Workspace, blocking};
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;
use tokio::sync::{Mutex, Notify, mpsc, oneshot};
use ts_rs::TS;
use vangogh_doc::{Doc, LayerChanges};
use vangogh_schema::Document;
use vangogh_versions::{
    Change, CheckpointReason, CommitMeta, CommitOutcome, FileChange, ListQuery, NamedVersion, Page, Person, VersionId,
    VersionInfo, VersionKind, Versions,
};

/// Quiet time after a person's last edit before their edits become a version.
pub const IDLE_CHECKPOINT: Duration = Duration::from_secs(180);
/// Versions per page when a request doesn't say.
const PAGE: usize = 30;
const PAGE_MAX: usize = 200;

/// A project's open history. Calls perform synchronous I/O and belong on a blocking thread.
pub type Store = Arc<Versions>;

impl From<vangogh_versions::Error> for ApiError {
    fn from(e: vangogh_versions::Error) -> Self {
        use vangogh_versions::Error::*;
        match e {
            UnknownVersion(_) | UnknownTag(_) => ApiError::not_found(e.to_string()),
            InvalidName(_) | InvalidPath(_) => ApiError::bad_request(e.to_string()),
            Conflict => ApiError::new(StatusCode::CONFLICT, "conflict", e.to_string()),
            InvalidJson(_) | Git(_) | Io { .. } => {
                tracing::error!("version history: {e}");
                ApiError::internal(e.to_string())
            }
        }
    }
}

/// A file's path in its project's history: its id, so the history follows the file through
/// renames.
pub fn file_path(file_id: &str) -> String {
    format!("{file_id}.vangogh")
}

/// What made a version, as a hook says it (the worker adds who and when).
#[derive(Debug, Clone)]
pub(crate) enum Made {
    Checkpoint(CheckpointReason),
    Manual {
        summary: String,
    },
    Restore {
        from: VersionId,
        summary: String,
    },
    /// A person accepted (some of) a run's suggestion.
    RunAccepted {
        run_id: String,
        session_id: String,
        summary: String,
    },
    /// An Apply-mode run committed itself.
    RunApplied {
        run_id: String,
        session_id: String,
        summary: String,
    },
}

impl Made {
    /// The version an accepted or applied AI run gets: summary = what the run said it did.
    pub(crate) fn run(info: &crate::runs::RunInfo, accepted_by_person: bool) -> Made {
        let (run_id, session_id) = (info.run_id.clone(), info.session_id.clone().unwrap_or_default());
        let summary = info.summary.clone().unwrap_or_else(|| format!("AI: {}", info.prompt));
        if accepted_by_person {
            Made::RunAccepted { run_id, session_id, summary }
        } else {
            Made::RunApplied { run_id, session_id, summary }
        }
    }

    fn meta(self, person: Person) -> CommitMeta {
        let (kind, summary, author, co_authors) = match self {
            Made::Checkpoint(reason) => (VersionKind::Checkpoint { reason }, "Checkpoint".into(), person, vec![]),
            Made::Manual { summary } => (VersionKind::Manual, summary, person, vec![]),
            Made::Restore { from, summary } => (VersionKind::Restore { from: from.0 }, summary, person, vec![]),
            Made::RunAccepted { run_id, session_id, summary } => (
                VersionKind::RunAccepted { run_id: run_id.clone(), session_id, accepted_by: person.clone() },
                summary,
                Person::vangogh_ai(&run_id),
                vec![person],
            ),
            Made::RunApplied { run_id, session_id, summary } => (
                VersionKind::RunApplied { run_id: run_id.clone(), session_id },
                summary,
                Person::vangogh_ai(&run_id),
                vec![],
            ),
        };
        CommitMeta { kind, summary, author, co_authors, time: None }
    }
}

/// An open file's part in versioning: whether people changed it since its last version, and the
/// signal that restarts its idle timer.
#[derive(Default)]
pub(crate) struct FileVersioning {
    pending: AtomicBool,
    edited: Arc<Notify>,
}

impl FileVersioning {
    /// A person changed the document (called under its state lock).
    pub(crate) fn note_edit(&self) {
        self.pending.store(true, Ordering::SeqCst);
        self.edited.notify_one();
    }

    /// Wake the idle task so it notices the file is gone.
    pub(crate) fn wake(&self) {
        self.edited.notify_one();
    }
}

type Reply = oneshot::Sender<ApiResult<Recorded>>;

/// What recording a file did.
#[derive(Debug)]
pub(crate) enum Recorded {
    /// A new version.
    Created(Box<VersionInfo>),
    /// Nothing new: the file is as it is in `latest`, the newest version that changed *this*
    /// file (one store holds the whole project). Resolved in the queue, so a commit that lands
    /// afterwards can't be mistaken for it.
    Unchanged { latest: Option<VersionId> },
}

/// A version on its way: [`Recording::done`] waits for it (dropping it doesn't stop it).
pub(crate) struct Recording(oneshot::Receiver<ApiResult<Recorded>>);

impl Recording {
    pub(crate) async fn done(self) -> ApiResult<Recorded> {
        self.0.await.map_err(|_| ApiError::internal("version history stopped"))?
    }
}

enum Job {
    Commit {
        project_id: String,
        file_id: String,
        doc: Document,
        made: Made,
        reply: Option<Reply>,
    },
    /// Answered once every job before it is done.
    Flush(oneshot::Sender<()>),
}

/// The version history of every project in the workspace.
pub struct VersionHistory {
    ws: Arc<Workspace>,
    hub: Weak<DocHub>,
    /// Open stores by project, with the `.vangogh/` folder each was opened from.
    stores: Mutex<HashMap<String, (PathBuf, Store)>>,
    jobs: mpsc::UnboundedSender<Job>,
    idle_ms: AtomicU64,
    /// Told when `idle_ms` changes.
    idle_changed: Arc<Notify>,
}

impl VersionHistory {
    pub(crate) fn new(ws: Arc<Workspace>, hub: Weak<DocHub>) -> Arc<VersionHistory> {
        let (jobs, rx) = mpsc::unbounded_channel();
        let history = Arc::new(VersionHistory {
            ws,
            hub,
            stores: Mutex::default(),
            jobs,
            idle_ms: AtomicU64::new(IDLE_CHECKPOINT.as_millis() as u64),
            idle_changed: Default::default(),
        });
        tokio::spawn(worker(Arc::downgrade(&history), rx));
        history
    }

    /// How long a file must go without edits by a person before they become a version.
    pub fn idle(&self) -> Duration {
        Duration::from_millis(self.idle_ms.load(Ordering::SeqCst))
    }

    /// Change the idle time (tests); a wait under way starts again with it.
    pub fn set_idle(&self, idle: Duration) {
        self.idle_ms.store(idle.as_millis() as u64, Ordering::SeqCst);
        self.idle_changed.notify_waiters();
    }

    /// A project's store, opened (and created) on first use. Not found once the project is in
    /// the trash; opened again from where it is if its folder moved.
    pub async fn store(&self, project_id: &str) -> ApiResult<Store> {
        let meta = self.ws.project_meta_dir(project_id).await?;
        let mut stores = self.stores.lock().await;
        if let Some((dir, s)) = stores.get(project_id)
            && *dir == meta
        {
            return Ok(s.clone());
        }
        let at = meta.clone();
        let store: Store = blocking(move || Versions::open(&at)).await.map(Arc::new)?;
        stores.insert(project_id.to_string(), (meta, store.clone()));
        Ok(store)
    }

    /// Record `doc` (the file's document now) as a version, after every version asked for before.
    /// Called under the file's state lock, so versions are in the order of the changes; whatever
    /// people changed is in it, so nothing is pending any more.
    pub(crate) fn record(&self, d: &OpenDoc, doc: &Doc, made: Made) -> Recording {
        d.versioning.pending.store(false, Ordering::SeqCst);
        let (reply, rx) = oneshot::channel();
        let job = Job::Commit {
            project_id: d.project_id.clone(),
            file_id: d.file_id.clone(),
            doc: doc.document().clone(), // copy-on-write: shares every node
            made,
            reply: Some(reply),
        };
        if self.jobs.send(job).is_err() {
            tracing::warn!(file_id = d.file_id, "version history is shut down; no version recorded");
        }
        Recording(rx)
    }

    /// Record people's edits not in a version yet, if any (under the file's state lock).
    pub(crate) fn record_pending(&self, d: &OpenDoc, doc: &Doc, reason: CheckpointReason) -> Option<Recording> {
        d.versioning.pending.load(Ordering::SeqCst).then(|| self.record(d, doc, Made::Checkpoint(reason)))
    }

    /// Checkpoint a file's pending edits and wait until it is recorded.
    pub(crate) async fn checkpoint(&self, d: &OpenDoc, reason: CheckpointReason) {
        let rx = {
            let st = d.state.lock().await;
            self.record_pending(d, &st.doc, reason)
        };
        if let Some(rx) = rx {
            let _ = rx.done().await;
        }
    }

    /// Wait until every version asked for so far is recorded.
    pub async fn flush(&self) {
        let (tx, rx) = oneshot::channel();
        if self.jobs.send(Job::Flush(tx)).is_ok() {
            let _ = rx.await;
        }
    }

    /// The person the local server works for (the profile name), as versions credit them.
    fn person(&self) -> Person {
        Person::new(self.ws.profile().name, "")
    }

    /// Tell the clients of the project's open files (or of one file) that its versions changed.
    async fn changed(&self, project_id: &str, file_id: Option<&str>) {
        let Some(hub) = self.hub.upgrade() else { return };
        let files: Vec<String> = match file_id {
            Some(f) => vec![f.to_string()],
            None => self
                .ws
                .project_files()
                .await
                .into_iter()
                .find(|(p, _, _)| p == project_id)
                .map(|(_, _, f)| f)
                .unwrap_or_default(),
        };
        for f in files {
            hub.publish(&f, crate::wire::ServerMessage::VersionsChanged { file_id: f.clone() }.json()).await;
        }
    }
}

/// Records versions one after another, in the order they were asked for.
async fn worker(history: Weak<VersionHistory>, mut jobs: mpsc::UnboundedReceiver<Job>) {
    while let Some(job) = jobs.recv().await {
        let Some(h) = history.upgrade() else { return };
        match job {
            Job::Flush(done) => {
                let _ = done.send(());
            }
            Job::Commit { project_id, file_id, doc, made, reply } => {
                let result = commit(&h, &project_id, &file_id, doc, made).await;
                match &result {
                    Ok(Recorded::Created(version)) => {
                        tracing::debug!(file_id, version = %version.id, "version recorded");
                        h.changed(&project_id, Some(&file_id)).await;
                    }
                    Ok(Recorded::Unchanged { .. }) => {}
                    Err(e) => tracing::error!(file_id, "could not record a version: {}", e.message),
                }
                if let Some(reply) = reply {
                    let _ = reply.send(result);
                }
            }
        }
    }
}

/// The portable history store also recognizes arbitrary hash-shaped text.
/// Only actual image paints can request current bytes or restore a revision.
fn image_refs(doc: &Document) -> HashSet<String> {
    crate::blobs::node_images(doc.nodes.values().map(AsRef::as_ref))
}

/// The document's canonical bytes for the history, built one layer at a time. Serializing the
/// file and parsing it back ([`Change::design`]) held the whole document as a `serde_json::Value`,
/// several times the file's size: about 1–3 GB per version of a 93,000-layer file.
pub(crate) fn canonical_document(doc: &Document) -> Vec<u8> {
    let shell = Document { nodes: Default::default(), ..doc.clone() };
    let serde_json::Value::Object(top) = vangogh_versions::erased::ToValue::to_value(&shell) else {
        unreachable!("a document serializes as an object")
    };
    let entries = doc.nodes.iter().map(|(id, node)| (id.to_string(), node as &dyn vangogh_versions::erased::ToValue));
    // About 1 KB a layer; the buffer grows in place if that's short.
    vangogh_versions::canonical_streamed(&top, "nodes", entries, doc.nodes.len() * 1024)
}

async fn commit(h: &VersionHistory, project_id: &str, file_id: &str, doc: Document, made: Made) -> ApiResult<Recorded> {
    let store = h.store(project_id).await?;
    let blobs = h.ws.project_meta_dir(project_id).await?.join("blobs");
    let meta = made.meta(h.person());
    let path = file_path(file_id);
    let file_id = file_id.to_string();
    let recorded = blocking(move || -> ApiResult<Recorded> {
        let change = Change::canonical_design(path.clone(), canonical_document(&doc));
        let pins = std::cell::LazyCell::new(|| image_refs(&doc));
        let read = |hash: &str| {
            if !pins.contains(hash) {
                return None;
            }
            crate::blobs::read_image(&blobs, hash).ok()
        };
        match store.commit(&[change], &meta, read)? {
            CommitOutcome::Created { version, missing_images } => {
                let missing = missing_images.iter().filter(|hash| pins.contains(*hash)).count();
                if missing > 0 {
                    tracing::warn!(
                        file_id,
                        missing,
                        "version recorded without some images (not in the project's image store)"
                    );
                }
                Ok(Recorded::Created(version))
            }
            CommitOutcome::Unchanged => {
                let page = store.list(&ListQuery { file: Some(path), limit: 1, after: None })?;
                Ok(Recorded::Unchanged { latest: page.versions.into_iter().next().map(|v| v.id) })
            }
        }
    })
    .await;
    // The file's whole serialized form and the store's work on it are freed now: return them.
    crate::memory::give_back();
    recorded
}

/// Per open file: after a person's edits, wait until they stop for [`VersionHistory::idle`],
/// then record what they did. Holds the file weakly (it must not keep it loaded); ends when the
/// file is unloaded or closed.
pub(crate) async fn idle_checkpoints(doc: Weak<OpenDoc>) {
    let Some(edited) = doc.upgrade().map(|d| d.versioning.edited.clone()) else { return };
    loop {
        edited.notified().await;
        // Every new edit restarts the wait.
        loop {
            let Some(d) = doc.upgrade().filter(|d| !d.is_closed()) else { return };
            let changed = d.versions.idle_changed.clone();
            let changed = changed.notified(); // from here on a change is noticed
            let idle = d.versions.idle();
            drop(d);
            tokio::select! {
                () = edited.notified() => {}
                () = changed => {}
                () = tokio::time::sleep(idle) => break,
            }
        }
        let Some(d) = doc.upgrade() else { return };
        if d.is_closed() {
            return;
        }
        d.versions.checkpoint(&d, CheckpointReason::Idle).await;
    }
}

// ---- REST ------------------------------------------------------------------------------------

/// `POST /api/files/:id/versions` (Save version).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SavedVersion {
    pub version: VersionInfo,
    /// False when nothing changed since the latest version (`version` is that one; a name given
    /// was put on it).
    pub created: bool,
}

/// `GET /api/files/:id/versions/:vid/compare`.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VersionCompare {
    /// What it is compared against: a version, `"live"`, or null (it is the first version).
    pub against: Option<String>,
    /// Files that differ between the two versions (empty when compared with `live`).
    pub files: Vec<FileChange>,
    /// Layers of this file going from `against` to the version.
    pub layers: LayerChanges,
}

/// `POST /api/files/:id/versions/:vid/restore`.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Restored {
    /// The transaction that restored it (one undo step of the session); null when the file was
    /// already like the version.
    pub tx_id: Option<String>,
    pub layers: LayerChanges,
    /// The version recording the restore (null when nothing changed).
    pub version: Option<VersionInfo>,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// `DELETE /api/projects/:id/versions/:vid` (purge).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Purged {
    pub removed: VersionId,
    /// Later versions got new ids: `[old, new]` pairs, oldest first.
    pub rewritten: Vec<(VersionId, VersionId)>,
    /// Named versions that were on it and are gone.
    pub names_removed: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageParams {
    limit: Option<usize>,
    after: Option<String>,
    /// Project listing only: just the versions that changed this file.
    file: Option<String>,
}

impl PageParams {
    fn query(self, file: Option<String>) -> ListQuery {
        ListQuery {
            file: file.or(self.file.map(|f| file_path(&f))),
            limit: self.limit.unwrap_or(PAGE).clamp(1, PAGE_MAX),
            after: self.after.map(VersionId),
        }
    }
}

pub(crate) async fn store_of_file(app: &AppState, file_id: &str) -> ApiResult<(String, Store)> {
    let project_id = app.ws.project_of_file(file_id).await?;
    let store = app.hub.versions.store(&project_id).await?;
    Ok((project_id, store))
}

pub async fn list_file(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Query(q): Query<PageParams>,
) -> ApiResult<Json<Page>> {
    let (_, store) = store_of_file(&app, &file_id).await?;
    let query = q.query(Some(file_path(&file_id)));
    Ok(Json(blocking(move || store.list(&query)).await?))
}

pub async fn list_project(
    State(app): State<AppState>,
    Path(project_id): Path<String>,
    Query(q): Query<PageParams>,
) -> ApiResult<Json<Page>> {
    let store = app.hub.versions.store(&project_id).await?;
    let query = q.query(None);
    Ok(Json(blocking(move || store.list(&query)).await?))
}

pub async fn get(
    State(app): State<AppState>,
    Path((file_id, vid)): Path<(String, String)>,
) -> ApiResult<Json<VersionInfo>> {
    let (_, store) = store_of_file(&app, &file_id).await?;
    Ok(Json(blocking(move || store.get(&VersionId(vid))).await?))
}

/// The file as it was in a version (canonical JSON, a `.vangogh` document) for a read-only preview.
pub async fn content(
    State(app): State<AppState>,
    Path((file_id, vid)): Path<(String, String)>,
) -> ApiResult<impl IntoResponse> {
    let (_, store) = store_of_file(&app, &file_id).await?;
    let path = file_path(&file_id);
    let bytes = blocking(move || store.read(&VersionId(vid), &path)).await?;
    let bytes = bytes.ok_or_else(|| ApiError::not_found("this file isn't in that version"))?;
    Ok(([(header::CONTENT_TYPE, "application/json")], bytes))
}

fn checked_version_image(store: &Versions, version: &VersionId, path: &str, hash: &str) -> ApiResult<Option<Vec<u8>>> {
    let bytes = store.read_image(version, path, hash)?;
    if let Some(data) = &bytes
        && (data.len() > crate::blobs::MAX_BLOB_BYTES || vangogh_store::sha256_hex(data) != hash)
    {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "damaged_revision",
            "The image stored in this version is damaged. Restore a verified backup.",
        ));
    }
    Ok(bytes)
}

/// An image of the file as it was in a version (it may be gone from the project's image store).
pub async fn image(
    State(app): State<AppState>,
    Path((file_id, vid, hash)): Path<(String, String, String)>,
) -> ApiResult<impl IntoResponse> {
    if !vangogh_schema::is_blob_hash(&hash) {
        return Err(ApiError::bad_request("an image id is a 64-character SHA-256"));
    }
    let (_, store) = store_of_file(&app, &file_id).await?;
    let path = file_path(&file_id);
    let blobs = app.ws.blobs_dir(&file_id).await?;
    let bytes = blocking(move || -> ApiResult<_> {
        let version = VersionId(vid);
        if let Some(bytes) = checked_version_image(&store, &version, &path, &hash)? {
            return Ok(Some(bytes));
        }
        // A version made with the original offline may list but not carry
        // these exact bytes. A later recovery can make it render again.
        if let Some(doc) = read_document(&store, &version, &path)?
            && image_refs(&doc).contains(&hash)
        {
            return match crate::blobs::read_image(&blobs, &hash) {
                Ok(data) => Ok(Some(data)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(_) => Err(ApiError::new(
                    StatusCode::CONFLICT,
                    "damaged_revision",
                    "The recovered image is damaged. Restore a verified backup.",
                )),
            };
        }
        Ok(None)
    })
    .await?;
    let bytes = bytes.ok_or_else(|| ApiError::not_found("that image isn't in this version of the file"))?;
    let mime = crate::blobs::sniff(&bytes).unwrap_or("application/octet-stream");
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "private, max-age=31536000, immutable"),
        ],
        bytes,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CompareParams {
    /// A version id, or `live`; default: the version's parent.
    against: Option<String>,
}

/// The document of a file in a version, if the file is in it.
pub(crate) fn read_document(store: &Versions, version: &VersionId, path: &str) -> ApiResult<Option<Document>> {
    let Some(bytes) = store.read(version, path)? else { return Ok(None) };
    let text = String::from_utf8(bytes).map_err(|_| ApiError::internal("a version holds a file that isn't text"))?;
    Ok(Some(vangogh_io::parse_document(&text, path)?.into_document()))
}

/// [`read_document`], with an empty document (no layers) for a file that isn't in the version.
fn document_at(store: &Versions, version: Option<&VersionId>, path: &str) -> ApiResult<Document> {
    let doc = match version {
        Some(v) => read_document(store, v, path)?,
        None => None,
    };
    Ok(doc.unwrap_or_else(|| Document { nodes: Default::default(), ..Document::new_with_page("") }))
}

pub async fn compare(
    State(app): State<AppState>,
    Path((file_id, vid)): Path<(String, String)>,
    Query(q): Query<CompareParams>,
) -> ApiResult<Json<VersionCompare>> {
    let (_, store) = store_of_file(&app, &file_id).await?;
    let live = match q.against.as_deref() {
        Some("live") => Some(app.hub.peek_document(&file_id).await?),
        _ => None,
    };
    let path = file_path(&file_id);
    let version = VersionId(vid);
    blocking(move || -> ApiResult<VersionCompare> {
        let to = document_at(&store, Some(&version), &path)?;
        if let Some(live) = live {
            let layers = LayerChanges::between(&live, &to);
            return Ok(VersionCompare { against: Some("live".into()), files: vec![], layers });
        }
        let against = match q.against {
            Some(a) => Some(VersionId(a)),
            None => store.get(&version)?.parent,
        };
        let files = store.diff(against.as_ref(), &version)?;
        let layers = LayerChanges::between(&document_at(&store, against.as_ref(), &path)?, &to);
        Ok(VersionCompare { against: against.map(|a| a.0), files, layers })
    })
    .await
    .map(Json)
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct SaveBody {
    /// Also name it (a named version).
    name: Option<String>,
    #[serde(default)]
    description: String,
}

/// Save version: record the file as it is now; with a name, also name it.
pub async fn save(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    body: Option<Json<SaveBody>>,
) -> ApiResult<(StatusCode, Json<SavedVersion>)> {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let name = body.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
    let (project_id, store) = store_of_file(&app, &file_id).await?;
    let d = app.hub.open(&file_id).await?;
    let summary = name.clone().unwrap_or_else(|| "Saved version".into());
    let rx = {
        let st = d.state.lock().await;
        app.hub.versions.record(&d, &st.doc, Made::Manual { summary })
    };
    let outcome = rx.done().await?;
    let person = app.hub.versions.person();
    let (version, created) = blocking(move || -> ApiResult<_> {
        let (id, created) = match outcome {
            Recorded::Created(version) => (version.id, true),
            Recorded::Unchanged { latest } => (latest.ok_or_else(|| ApiError::internal("no latest version"))?, false),
        };
        if let Some(name) = name {
            store.create_tag(&id, &name, &body.description, &person)?;
        }
        Ok((store.get(&id)?, created))
    })
    .await?;
    if !created {
        app.hub.versions.changed(&project_id, Some(&file_id)).await;
    }
    let status = if created { StatusCode::CREATED } else { StatusCode::OK };
    Ok((status, Json(SavedVersion { version, created })))
}

/// The version a restore recorded. The restore itself is already applied, broadcast and on the
/// session's undo history by then: failing to record its version is logged, never reported as
/// a failed restore (the canvas did change).
pub(crate) async fn restore_version(rx: Recording) -> Option<VersionInfo> {
    match rx.done().await {
        Ok(Recorded::Created(version)) => Some(*version),
        Ok(Recorded::Unchanged { .. }) => None,
        Err(e) => {
            tracing::error!("a restore was applied but its version could not be recorded: {}", e.message);
            None
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestoreBody {
    /// The editing session (`welcome.sessionId`) whose undo history gets the restore.
    session: u32,
}

/// Reading a historical snapshot or a preview never publishes images.
pub(crate) async fn version_document(app: &AppState, file_id: &str, vid: String) -> ApiResult<(VersionInfo, Document)> {
    let (_, store) = store_of_file(app, file_id).await?;
    let (path, version) = (file_path(file_id), VersionId(vid));
    blocking(move || -> ApiResult<_> {
        let info = store.get(&version)?;
        let target = read_document(&store, &version, &path)?
            .ok_or_else(|| ApiError::not_found("this file isn't in that version"))?;
        Ok((info, target))
    })
    .await
}

/// Check every paint the restore will introduce, including missing images
/// that the original checkpoint could not archive. Materialize one verified
/// revision at a time, before changing the live file or recording an undo.
async fn restore_images(app: &AppState, d: &OpenDoc, version: &VersionId, hashes: HashSet<String>) -> ApiResult<()> {
    if hashes.is_empty() {
        return Ok(());
    }
    let dir = app.ws.blobs_dir(&d.file_id).await?;
    let missing = blocking(move || crate::blobs::missing_images(&dir, hashes)).await?;
    if missing.is_empty() {
        return Ok(());
    }
    d.check_write().await?;
    let store = app.hub.versions.store(&d.project_id).await?;
    for hash in missing {
        let (store, path, version) = (store.clone(), file_path(&d.file_id), version.clone());
        let bytes = blocking(move || checked_version_image(&store, &version, &path, &hash))
            .await?
            .ok_or_else(|| ApiError::new(
                StatusCode::CONFLICT,
                "missing_revision",
                "An image is missing from both this project and its version. Locate the original image before restoring.",
            ))?;
        crate::blobs::put(&*app.storage.blobs, &d.project_id, &bytes).await?;
    }
    Ok(())
}

/// Restore a version: one undoable change that makes the live file what it was then. Images the
/// version uses that are gone from the project's image store are put back first. People's edits
/// not in a version yet are recorded first, so restoring loses nothing.
pub async fn restore(
    State(app): State<AppState>,
    Path((file_id, vid)): Path<(String, String)>,
    Json(body): Json<RestoreBody>,
) -> ApiResult<Json<Restored>> {
    let (info, target) = version_document(&app, &file_id, vid).await?;
    let d = app.hub.open(&file_id).await?;
    let label = format!("Restore version: {}", title(&info));
    let (mut guard, (layers, ops)) = plan_current(&app, &d, &info.id, body.session, move |live| {
        let layers = LayerChanges::between(live.document(), &target);
        let ops = vangogh_doc::diff_ops(&live, &target).map_err(|e| {
            ApiError::new(StatusCode::CONFLICT, "conflict", format!("this version can't be restored: {e}"))
        })?;
        Ok(((layers, ops), image_refs(&target)))
    })
    .await?;
    let st: &mut DocState = &mut guard;
    if !st.sessions.contains_key(&body.session) {
        return Err(vangogh_commands::CommandError::new("no_session", "session has ended").into());
    }
    if ops.is_empty() {
        let s = &st.sessions[&body.session];
        let (can_undo, can_redo) = (s.history.can_undo(), s.history.can_redo());
        return Ok(Json(Restored { tx_id: None, layers, version: None, can_undo, can_redo }));
    }
    // What people did since the last version becomes a version of its own first.
    let _ = app.hub.versions.record_pending(&d, &st.doc, CheckpointReason::Idle);
    let committed = crate::docs::apply_ops_locked(&d, st, body.session, ops, &label).await?;
    let summary = format!("Restored “{}”", title(&info));
    let rx = app.hub.versions.record(&d, &st.doc, Made::Restore { from: info.id.clone(), summary });
    drop(guard);
    let version = restore_version(rx).await;
    Ok(Json(Restored {
        tx_id: committed.event.map(|e| e.tx.id.clone()),
        layers,
        version,
        can_undo: committed.can_undo,
        can_redo: committed.can_redo,
    }))
}

/// How many times [`plan_current`] works a plan out off the document's lock before it works it
/// out under the lock.
const PLAN_TRIES: usize = 3;

/// `plan` worked out on the live document, returned with the document's lock held so that it is
/// current when applied. It reads the whole file, so it runs on a snapshot off the lock; an edit
/// in between means working it out again — at most [`PLAN_TRIES`] times, then under the lock
/// (people editing on and on never starve a restore).
pub(crate) async fn plan_current<'a, T: Send + 'static>(
    app: &AppState,
    d: &'a OpenDoc,
    version: &VersionId,
    session: u32,
    plan: impl Fn(Doc) -> ApiResult<(T, HashSet<String>)> + Send + Sync + 'static,
) -> ApiResult<(tokio::sync::MutexGuard<'a, DocState>, T)> {
    d.check_write().await?;
    let plan = Arc::new(plan);
    let prepare = async |live: Doc| -> ApiResult<T> {
        let p = plan.clone();
        let (out, images) = blocking(move || p(live)).await?;
        restore_images(app, d, version, images).await?;
        Ok(out)
    };
    for _ in 0..PLAN_TRIES {
        let (live, at) = {
            let st = d.state.lock().await;
            if !st.sessions.contains_key(&session) {
                return Err(vangogh_commands::CommandError::new("no_session", "session has ended").into());
            }
            (st.doc.clone(), st.doc.version())
        };
        let out = prepare(live).await?;
        let guard = d.state.lock().await;
        if guard.doc.version() == at {
            return Ok((guard, out));
        }
    }
    let guard = d.state.lock().await;
    let out = prepare(guard.doc.clone()).await?;
    Ok((guard, out))
}

/// How a version is called in a sentence: its name, else its summary.
pub(crate) fn title(v: &VersionInfo) -> String {
    v.tags.first().map(|t| t.name.clone()).unwrap_or_else(|| v.summary.lines().next().unwrap_or("").to_string())
}

/// Named versions that hold this file.
pub async fn file_names(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
) -> ApiResult<Json<Vec<NamedVersion>>> {
    let (_, store) = store_of_file(&app, &file_id).await?;
    let path = file_path(&file_id);
    let names = blocking(move || -> ApiResult<_> {
        let mut out = vec![];
        for t in store.tags()? {
            if store.files(&t.version)?.contains(&path) {
                out.push(t);
            }
        }
        Ok(out)
    })
    .await?;
    Ok(Json(names))
}

pub async fn project_names(
    State(app): State<AppState>,
    Path(project_id): Path<String>,
) -> ApiResult<Json<Vec<NamedVersion>>> {
    let store = app.hub.versions.store(&project_id).await?;
    Ok(Json(blocking(move || store.tags()).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NameBody {
    version: String,
    name: String,
    #[serde(default)]
    description: String,
}

/// Name a version.
pub async fn create_name(
    State(app): State<AppState>,
    Path(project_id): Path<String>,
    Json(body): Json<NameBody>,
) -> ApiResult<(StatusCode, Json<NamedVersion>)> {
    let store = app.hub.versions.store(&project_id).await?;
    let person = app.hub.versions.person();
    let named =
        blocking(move || store.create_tag(&VersionId(body.version), &body.name, &body.description, &person)).await?;
    app.hub.versions.changed(&project_id, None).await;
    Ok((StatusCode::CREATED, Json(named)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenameBody {
    name: String,
    description: Option<String>,
}

pub async fn rename_name(
    State(app): State<AppState>,
    Path((project_id, tag)): Path<(String, String)>,
    Json(body): Json<RenameBody>,
) -> ApiResult<Json<NamedVersion>> {
    let store = app.hub.versions.store(&project_id).await?;
    let person = app.hub.versions.person();
    let named = blocking(move || store.rename_tag(&tag, &body.name, body.description.as_deref(), &person)).await?;
    app.hub.versions.changed(&project_id, None).await;
    Ok(Json(named))
}

pub async fn delete_name(
    State(app): State<AppState>,
    Path((project_id, tag)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let store = app.hub.versions.store(&project_id).await?;
    blocking(move || store.delete_tag(&tag)).await?;
    app.hub.versions.changed(&project_id, None).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Purge a version from the history for good (README § Purge guarantees: what it does and
/// doesn't cover).
pub async fn purge(
    State(app): State<AppState>,
    Path((project_id, vid)): Path<(String, String)>,
) -> ApiResult<Json<Purged>> {
    let store = app.hub.versions.store(&project_id).await?;
    // Versions asked for before the purge are recorded first (and rewritten with the rest).
    app.hub.versions.flush().await;
    let report = blocking(move || store.purge(&VersionId(vid))).await?;
    tracing::info!(
        project = project_id,
        version = %report.removed,
        rewritten = report.rewritten.len(),
        objects_deleted = report.gc.objects_deleted,
        "purged a version"
    );
    app.hub.versions.changed(&project_id, None).await;
    Ok(Json(Purged { removed: report.removed, rewritten: report.rewritten, names_removed: report.tags_removed }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// The history's bytes, built one layer at a time, are exactly what parsing the saved file
    /// gave, so versions recorded before and after share their unchanged chunks.
    #[test]
    fn canonical_document_matches_the_parsed_file() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/ds/reference-ds.vangogh");
        let doc = vangogh_io::load(std::path::Path::new(path)).unwrap();
        assert!(doc.len() > 1000, "a real design, not a blank page");
        let parsed = vangogh_versions::canonical_json(&vangogh_io::to_bytes(doc.document())).unwrap();
        assert!(canonical_document(doc.document()) == parsed);
        let blank = vangogh_doc::Doc::new_with_page("Page");
        let parsed = vangogh_versions::canonical_json(&vangogh_io::to_bytes(blank.document())).unwrap();
        assert!(canonical_document(blank.document()) == parsed);
    }

    /// Peak memory of one version's bytes for a large file, old way or new:
    /// `VANGOGH_MEASURE=<file.vangogh> VANGOGH_MEASURE_WAY=parsed|streamed cargo test --release
    /// -p vangogh-server measure_version_bytes -- --ignored --nocapture` (one way per process).
    #[test]
    #[ignore]
    fn measure_version_bytes() {
        let path = std::env::var("VANGOGH_MEASURE").unwrap();
        let doc = vangogh_io::load(std::path::Path::new(&path)).unwrap();
        let rss = |k: &str| {
            let status = std::fs::read_to_string("/proc/self/status").unwrap();
            let line = status.lines().find(|l| l.starts_with(k)).unwrap().to_string();
            line.split_whitespace().nth(1).unwrap().parse::<u64>().unwrap() / 1024
        };
        let before = rss("VmRSS:");
        // Reset the peak to now, so it shows this step's, not loading's.
        std::fs::write("/proc/self/clear_refs", "5").unwrap();
        let start = std::time::Instant::now();
        let bytes = match std::env::var("VANGOGH_MEASURE_WAY").as_deref() {
            Ok("parsed") => vangogh_versions::canonical_json(&vangogh_io::to_bytes(doc.document())).unwrap(),
            _ => canonical_document(doc.document()),
        };
        println!(
            "{} layers: {} MB of history bytes in {:?}; RSS {} MB after loading, peak while making them {} MB",
            doc.len(),
            bytes.len() >> 20,
            start.elapsed(),
            before,
            rss("VmHWM:")
        );
    }

    /// Review fix #4: a file edited while every snapshot plan is worked out still gets its
    /// restore — planned under the lock after [`PLAN_TRIES`] tries (it used to try for ever).
    #[tokio::test]
    async fn a_plan_outlasts_people_editing_on() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::open(dir.path()).await.unwrap();
        let p = state.ws.create_project("P", "").await.unwrap();
        let f = state.ws.create_file(&p.id, Some("F")).await.unwrap();
        let d = state.hub.open(&f.id).await.unwrap();
        let calls = Arc::new(AtomicUsize::new(0));
        let (doc, seen) = (d.clone(), calls.clone());
        // Each plan worked out off the lock sees someone edit the file meanwhile.
        let plan = move |live: Doc| {
            seen.fetch_add(1, Ordering::SeqCst);
            if let Ok(mut st) = doc.state.try_lock() {
                let page = st.doc.pages()[0];
                let n = st.doc.version();
                let op = vangogh_doc::Op::set(page, "name", format!("Edit {n}"));
                st.doc.apply(vangogh_doc::Transaction::new(vec![op], vangogh_doc::Actor::System, "edit")).unwrap();
            }
            Ok((live.version(), HashSet::new()))
        };
        let session = state.hub.join(&d).await.session;
        let (guard, planned) = tokio::time::timeout(
            Duration::from_secs(60),
            plan_current(&state, &d, &VersionId("test".into()), session, plan),
        )
        .await
        .expect("a plan")
        .unwrap();
        assert_eq!(planned, guard.doc.version(), "planned on the document as it is");
        assert_eq!(calls.load(Ordering::SeqCst), PLAN_TRIES + 1);
    }
}
