//! Open documents. One [`OpenDoc`] per file serializes every change to that file:
//! apply → append to the op log (durable: `vangogh_store::DocStore`) → broadcast → schedule a
//! snapshot.

use crate::error::{ApiError, ApiResult};
use crate::runs::{RunEntry, RunInfo};
use crate::workspace::{Workspace, blocking};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, Notify, OnceCell, broadcast};
use vangogh_commands::{CommandError, Registry};
use vangogh_doc::{Actor, Applied, Doc, Draft, History, IdGen, Op, Transaction};
use vangogh_schema::NodeId;
use vangogh_store::fs::layout;
use vangogh_store::{DocStore, Record, Snapshot};

mod editing;
mod images;
mod sessions;

use editing::remeasure;
pub(crate) use editing::{accept_draft, apply_ops_locked, apply_review_ops, person};
pub(crate) use images::ImageSource;

/// Quiet period before a snapshot is written.
pub const SNAPSHOT_DEBOUNCE: Duration = Duration::from_secs(2);
/// The longest steady edits can postpone a snapshot (the edit log replays everything since).
pub const SNAPSHOT_MAX_DELAY: Duration = Duration::from_secs(30);
/// How long autosave waits for a moment without edits before it saves under the lock anyway
/// (see [`DocHub::save_snapshot`]). Until then the op log holds every edit durably.
const SNAPSHOT_DEFER_LIMIT: Duration = Duration::from_secs(120);
/// A file nobody has used for this long is unloaded from memory (P0.7.13).
pub const IDLE_UNLOAD: Duration = Duration::from_secs(10 * 60);
/// How often idle files are looked for.
const IDLE_SWEEP: Duration = Duration::from_secs(60);
const UNDO_LIMIT: usize = 500;
/// How long an editing session outlives its last socket: a client that reconnects within it
/// (`?resume=<session>`) gets its undo history and id counter back (H1 W10).
pub const RESUME_WINDOW: Duration = Duration::from_secs(10 * 60);
const EVENT_BUFFER: usize = 1024;

/// A committed change, as broadcast to every connected client.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "type", rename = "applied")]
pub struct AppliedEvent {
    pub version: u64,
    pub session: u32,
    pub tx: Transaction,
}

/// Everything broadcast to a document's clients.
#[derive(Debug)]
pub enum DocEvent {
    Applied {
        event: Arc<AppliedEvent>,
        /// Serialize once for all open tabs.
        wire: std::sync::OnceLock<axum::extract::ws::Utf8Bytes>,
    },
    /// Any other server message (AI progress, drafts, run status), already in wire form.
    Message(serde_json::Value),
    /// The file was closed (trashed): clients get `{"type":"closed"}` and are disconnected.
    Closed,
    /// This copy of the file is stale (another writer got ahead in the store): clients are
    /// disconnected without a word and reconnect to a freshly loaded copy.
    Reload,
}

pub(crate) struct Session {
    pub history: History,
    pub ids: IdGen,
    /// Sockets attached to it (a reconnecting client may attach before its old socket is gone).
    sockets: usize,
    /// When its last socket left; it is forgotten [`RESUME_WINDOW`] later.
    left: Option<std::time::Instant>,
}

impl Session {
    fn new(session: u32, doc: &Doc) -> Session {
        Session { history: History::new(UNDO_LIMIT), ids: IdGen::for_session(session, doc), sockets: 0, left: None }
    }
}

pub(crate) struct DocState {
    pub doc: Doc,
    pub sessions: HashMap<u32, Session>,
    next_session: u32,
    /// Session numbers below this may have been handed out, in this process or an earlier one:
    /// saved as the file's session counter (`DocStore::set_session_counter`) before any of them
    /// is used, so a reload never repeats a session (and with it the ids of layers since
    /// deleted, which comments and history still name).
    session_lease: u32,
    /// The lease grew and isn't saved yet: [`DocState::save_lease`] runs before the next write.
    /// A session number is used only once something with its ids is written (a commit, or saved
    /// AI drafts, which `first_session` counts too), so saving it then is in time.
    lease_unsaved: bool,
    pub clients: usize,
    pub dirty: bool,
    /// Exact snapshot the open canvas started from, independent of peeks at the store.
    disk_base: String,
    pub(crate) disk_conflict: Option<String>,
    // The open canvas contains edits whose on-disk journal no longer matches.
    // Keep them available for export until a guarded snapshot can finish.
    journal_issue: Option<String>,
    /// The last op-log record's lsn (`DocStore`): the next append continues it.
    lsn: u64,
    /// Per-layer change history (`history.rs`), never truncated by snapshots.
    pub history: PathBuf,
    pub runs_log: PathBuf,
    /// Neither Activity nor its durable retry queue could accept these receipts.
    pub unsaved_receipts: std::collections::BTreeSet<String>,
    /// The project's `.vangogh/` folder (its lint and design-sense settings).
    pub meta_dir: PathBuf,
    /// AI drafts awaiting review, saved so they survive restarts (`drafts.rs`).
    pub drafts_dir: PathBuf,
    /// AI runs on this file, oldest first (ULID order).
    pub runs: BTreeMap<String, RunEntry>,
}

/// Session numbers reserved per save of the counter (P0.7.14).
const SESSION_LEASE: u32 = 32;

impl DocState {
    fn save_pending_drafts(&mut self) -> ApiResult<()> {
        crate::drafts::retry_unsaved(self);
        if self.runs.values().any(|r| r.draft.is_some()) {
            return Err(ApiError::new(
                axum::http::StatusCode::CONFLICT,
                "draft_unsaved",
                "Save pending suggestions before closing the design.",
            ));
        }
        Ok(())
    }

    /// Settled runs can retain large tool inputs and inverse operations.
    /// Their durable receipts support lookup, Undo and lost-ack retries.
    /// Keep the most recent transitions plus all unresolved work in memory.
    pub(crate) fn trim_receipts(&mut self, current: &str) {
        const RECENT: usize = 16;
        if self.runs.len() <= RECENT {
            return;
        }
        let old: Vec<_> = self
            .runs
            .iter()
            .rev()
            .filter(|(id, r)| {
                id.as_str() != current
                    && !matches!(
                        r.info.status,
                        crate::runs::RunStatus::Running | crate::runs::RunStatus::AwaitingReview
                    )
                    && !self.unsaved_receipts.contains(*id)
                    && r.draft.is_none()
                    && r.pending.is_none()
            })
            .skip(RECENT - 1)
            .map(|(id, _)| id.clone())
            .collect();
        for id in old {
            self.runs.remove(&id);
        }
    }

    /// A session number no editor or AI run of this file has ever used.
    pub fn allocate_session(&mut self) -> u32 {
        let s = self.next_session;
        self.next_session += 1;
        if s >= self.session_lease {
            self.session_lease = s.saturating_add(SESSION_LEASE);
            self.lease_unsaved = true;
        }
        s
    }

    fn set_disk_conflict(&mut self, d: &OpenDoc, revision: Option<String>, journal_issue: Option<String>) {
        if self.disk_conflict != revision || self.journal_issue != journal_issue {
            self.disk_conflict = revision.clone();
            self.journal_issue = journal_issue.clone();
            d.publish(crate::wire::ServerMessage::DiskConflict { revision, journal_issue }.json());
        }
    }

    fn note_storage_conflict(&mut self, d: &OpenDoc, error: &vangogh_store::Error) {
        match error {
            vangogh_store::Error::ExternalChange(revision) => self.set_disk_conflict(d, Some(revision.clone()), None),
            // A refused first edit has no pending snapshot to retry. Its
            // command rejection still explains how to restore the journal.
            vangogh_store::Error::JournalChanged if self.dirty => {
                self.set_disk_conflict(d, self.disk_conflict.clone(), Some(error.to_string()));
            }
            _ => {}
        }
    }

    /// Save the session lease if it grew (see `lease_unsaved`).
    async fn save_lease(&mut self, d: &OpenDoc) {
        if !self.lease_unsaved {
            return;
        }
        match d.store.set_session_counter(&d.file_id, self.session_lease).await {
            Ok(()) => self.lease_unsaved = false,
            Err(e) => tracing::error!(file_id = d.file_id, "could not save the session counter: {e}"),
        }
    }
}

/// The first session number a file's editors may use: past every saved lease (`saved`), every
/// session in its layer ids and in its saved AI drafts (older files have no counter yet; copies
/// and imports start from what they contain).
fn first_session(saved: Option<u32>, doc: &Doc, drafts: &[RunEntry]) -> u32 {
    // Library and instance children use hash-derived ids in reserved ranges. They
    // can approach u32::MAX and must never advance the editing session counter.
    let seen = doc
        .document()
        .nodes
        .keys()
        .map(|id| id.session)
        .chain(drafts.iter().map(RunEntry::highest_session))
        .filter(|&session| session < vangogh_doc::LIBRARY_SESSIONS)
        .max()
        .unwrap_or(0);
    saved.unwrap_or(0).max(seen.saturating_add(1)).max(1)
}

/// A storage failure as the API reports it.
pub(crate) fn store_err(e: vangogh_store::Error) -> ApiError {
    match e {
        vangogh_store::Error::ExternalChange(_) => {
            ApiError::new(axum::http::StatusCode::CONFLICT, "disk_conflict", e.to_string())
        }
        vangogh_store::Error::JournalChanged => {
            ApiError::new(axum::http::StatusCode::CONFLICT, "journal_changed", e.to_string())
        }
        vangogh_store::Error::NotFound(what) => ApiError::not_found(format!("{what} not found")),
        e => {
            tracing::error!("storage: {e}");
            ApiError::internal(e.to_string())
        }
    }
}

pub struct OpenDoc {
    pub file_id: String,
    pub(crate) project_id: String,
    /// The file's own original payload. Never lose an embedded revision on
    /// autosave, including an image temporarily unreferenced after deletion.
    pub(crate) carried: Arc<vangogh_io::CarriedImages>,
    /// Opening a read-only design must never compact or repair its journals.
    /// Retire that view before resuming writes and recover from disk first.
    read_only: bool,
    pub(crate) workspace: Arc<Workspace>,
    /// Shared with the hub so native registration can exclude retirement
    /// without holding a document lock during session I/O.
    pub(crate) lifecycle: Arc<tokio::sync::RwLock<()>>,
    /// Where its snapshot, op log and session counter live.
    store: Arc<dyn DocStore>,
    pub(crate) state: Mutex<DocState>,
    events: broadcast::Sender<Arc<DocEvent>>,
    /// Signalled on every commit (and on close) to drive the snapshot debouncer.
    changed: Arc<Notify>,
    /// The file was closed (moved to the trash): no more changes, clients are told to leave (H1 S5).
    closed: std::sync::atomic::AtomicBool,
    /// See [`OpenDoc::is_stale`].
    stale: std::sync::atomic::AtomicBool,
    /// When the hub last handed it out or a client left it: the start of its idle time.
    last_used: std::sync::Mutex<std::time::Instant>,
    /// People's edits not in a version yet, and the idle timer that records them (`versions.rs`).
    pub(crate) versioning: crate::versions::FileVersioning,
    pub(crate) versions: Arc<crate::versions::VersionHistory>,
}

impl Drop for OpenDoc {
    fn drop(&mut self) {
        // A document can disappear when the whole application is closed,
        // without an explicit unload or Trash operation.
        self.changed.notify_one();
        self.versioning.wake();
    }
}

impl OpenDoc {
    pub fn is_closed(&self) -> bool {
        self.closed.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Stale: the store refused a write as out of sequence — a writer we can't see got there
    /// first (an earlier server process whose last commit landed after this one loaded the file).
    /// This copy takes no more writes; the next open loads the file again.
    pub fn is_stale(&self) -> bool {
        self.stale.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(crate) async fn check_write(&self) -> ApiResult<()> {
        self.workspace.ensure_file_writable(&self.file_id).await?;
        if self.read_only {
            self.retire();
            return Err(ApiError::bad_request("Write access restored. Reopening to recover any pending changes."));
        }
        Ok(())
    }

    fn retire(&self) {
        if !self.stale.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let _ = self.events.send(Arc::new(DocEvent::Reload));
        }
    }

    /// A write failed; if the store said it was out of sequence, retire this copy.
    fn note_write_error(&self, e: &vangogh_store::Error) {
        if matches!(e, vangogh_store::Error::Conflict(_)) {
            tracing::warn!(file_id = self.file_id, "another writer is ahead in the store; reloading the file");
            self.retire();
        }
    }

    /// Why this copy can't take a change now, if it can't.
    pub(crate) fn refuses(&self) -> Option<CommandError> {
        if self.is_closed() {
            Some(CommandError::new("file_closed", "this file was moved to the trash"))
        } else if self.read_only {
            Some(CommandError::new("read_only", "The design is open read-only."))
        } else if self.is_stale() {
            Some(CommandError::new("storage_error", "the file is being reloaded; try again"))
        } else {
            None
        }
    }

    fn touch(&self) {
        *self.last_used.lock().unwrap() = std::time::Instant::now();
    }
}

/// How a change joins its session's undo history.
#[derive(Debug, Clone, Copy)]
pub enum UndoStep<'a> {
    /// A step of its own.
    Own,
    /// Folded into the previous step with the same key within a second (arrow-key nudges).
    Merge(&'a str),
    /// Folded into the open step of the same group, whatever the time (one gesture made of
    /// several commands: creating a text layer and typing into it).
    Group(&'a str),
}

/// Outcome of a command or undo/redo for the requesting session.
#[derive(Debug, Clone)]
pub struct Committed {
    /// The committed change; None for undoing or redoing a selection step (no layer changes).
    pub event: Option<Arc<AppliedEvent>>,
    pub select: Option<Vec<NodeId>>,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Folded into the previous undo step (same `mergeKey`, within the merge window).
    pub merged: bool,
    /// Undo/redo: the selection to put back (the one the client sent with that step).
    pub restore: Option<Vec<NodeId>>,
}

pub struct Joined {
    pub session: u32,
    pub version: u64,
    pub document: vangogh_schema::Document,
    pub can_undo: bool,
    pub can_redo: bool,
    pub runs: Vec<RunInfo>,
    pub disk_conflict: Option<String>,
    pub journal_issue: Option<String>,
    /// Staged suggestions: a running or loaded draft's ops, or a saved one's summary.
    pub drafts: Vec<crate::wire::WelcomeDraft>,
    pub events: broadcast::Receiver<Arc<DocEvent>>,
    /// The file was closed (trashed) before this client joined, so no `closed` event will come.
    pub closed: bool,
}

impl OpenDoc {
    /// Native tools can change even an idle canvas, which has no autosave scheduled.
    /// Check on run exit without holding up gestures. The save path always checks again.
    pub(crate) async fn check_disk_revision(&self) {
        let base = self.state.lock().await.disk_base.clone();
        match self.store.snapshot_revision(&self.file_id).await {
            Ok(revision) => {
                let mut st = self.state.lock().await;
                if !self.is_closed() && !self.is_stale() && st.disk_base == base {
                    let issue = st.journal_issue.clone();
                    st.set_disk_conflict(self, (revision != base).then_some(revision), issue);
                }
            }
            Err(e) => tracing::warn!(file_id = self.file_id, "could not check the design on disk: {e}"),
        }
    }

    /// Broadcast a wire message to every client of this document.
    pub fn publish(&self, message: serde_json::Value) {
        let _ = self.events.send(Arc::new(DocEvent::Message(message)));
    }
}

pub struct DocHub {
    ws: Arc<Workspace>,
    store: Arc<dyn DocStore>,
    blobs: Arc<dyn vangogh_store::BlobStore>,
    registry: Arc<Registry>,
    /// Every project's version history (`versions.rs`).
    pub versions: Arc<crate::versions::VersionHistory>,
    /// Open and register concurrently. Moving files has exclusive access until
    /// the workspace index and open slots agree again.
    pub(crate) lifecycle: Arc<tokio::sync::RwLock<()>>,
    /// One slot per file being opened or open; a slot fills once its load finishes.
    docs: Mutex<HashMap<String, Arc<OnceCell<Arc<OpenDoc>>>>>,
    /// Dropping the hub wakes its periodic maintenance task immediately.
    _lifetime: tokio::sync::oneshot::Sender<()>,
}

impl DocHub {
    pub fn new(ws: Arc<Workspace>, storage: &crate::storage::Storage, registry: Arc<Registry>) -> Arc<DocHub> {
        let (lifetime, mut closed) = tokio::sync::oneshot::channel();
        let hub = Arc::new_cyclic(|hub| DocHub {
            versions: crate::versions::VersionHistory::new(ws.clone(), hub.clone()),
            ws,
            store: storage.docs.clone(),
            blobs: storage.blobs.clone(),
            registry,
            lifecycle: Default::default(),
            docs: Mutex::new(HashMap::new()),
            _lifetime: lifetime,
        });
        // Timers must never retain an editor, a provider process or its
        // workspace leases while waiting for the next maintenance interval.
        let weak = Arc::downgrade(&hub);
        tokio::spawn(async move {
            let mut sweep = tokio::time::interval(IDLE_SWEEP);
            let mut images = tokio::time::interval(crate::blobs::SWEEP_EVERY);
            sweep.tick().await; // the first tick is immediate
            loop {
                tokio::select! {
                    _ = &mut closed => return,
                    _ = sweep.tick() => {
                        let Some(hub) = weak.upgrade() else { return };
                        let n = hub.unload_idle(IDLE_UNLOAD).await;
                        if n > 0 {
                            tracing::debug!(files = n, "unloaded idle files");
                            tokio::task::spawn_blocking(crate::memory::give_back);
                        }
                    }
                    _ = images.tick() => {
                        let Some(hub) = weak.upgrade() else { return };
                        for (id, _, _) in hub.ws.project_files().await {
                            crate::blobs::sweep_project(&hub.ws, &hub, &id).await;
                        }
                    }
                }
            }
        });
        hub
    }

    /// Forget the files nobody has used for `idle` (P0.7.13): no client connected, nothing
    /// unsaved, no run working, and nothing but the hub holding them. The next open loads the
    /// saved file again (with its drafts and session counter), and since nothing else holds the
    /// old copy, there is never a second live copy of a file. Returns how many were unloaded.
    pub async fn unload_idle(&self, idle: Duration) -> usize {
        let now = std::time::Instant::now();
        let mut docs = self.docs.lock().await;
        let idle_files: Vec<String> = docs
            .iter()
            .filter(|(_, slot)| {
                // Held by the map alone (no load waiting on the slot, no run, no request, no socket).
                let Some(d) = slot.get().filter(|d| Arc::strong_count(slot) == 1 && Arc::strong_count(d) == 1) else {
                    return false;
                };
                let Ok(st) = d.state.try_lock() else { return false };
                now.duration_since(*d.last_used.lock().unwrap()) >= idle
                    && st.clients == 0
                    && st.unsaved_receipts.is_empty()
                    && !st.dirty
                    && st.disk_conflict.is_none()
                    && !st.runs.values().any(|r| r.info.status == crate::runs::RunStatus::Running || r.draft.is_some())
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in &idle_files {
            if let Some(d) = docs.remove(id).and_then(|slot| slot.get().cloned()) {
                d.changed.notify_one(); // its snapshot and version tasks notice and exit
                d.versioning.wake();
            }
        }
        idle_files.len()
    }

    /// Get the open document, loading it (snapshot + op-log replay) if needed. The load runs
    /// outside the map lock, so a big file no longer stalls every other file's lookups, and
    /// concurrent opens of one file share a single load (H1 S11).
    ///
    /// A load that has started always finishes, even when nobody waits for it any more (a tab
    /// closed or reloaded while a large file opens). The next open joins it, and the file is
    /// unloaded like any other. Abandoned half-way, the file was read again from the start and its
    /// memory never went back to the system (2026-12-20: 430 MB after a 61 MB file).
    pub async fn open(self: &Arc<Self>, file_id: &str) -> ApiResult<Arc<OpenDoc>> {
        let (hub, file_id) = (self.clone(), file_id.to_string());
        match tokio::spawn(async move { hub.open_or_load(&file_id).await }).await {
            Ok(opened) => opened,
            Err(e) => Err(ApiError::internal(format!("opening the file failed: {e}"))),
        }
    }

    async fn open_or_load(self: &Arc<Self>, file_id: &str) -> ApiResult<Arc<OpenDoc>> {
        let _open = self.lifecycle.read().await;
        if let Some(d) = self.loaded(file_id).await
            && d.read_only
            && self.ws.ensure_file_writable(file_id).await.is_ok()
        {
            d.retire();
        }
        let slot = {
            let mut docs = self.docs.lock().await;
            // A stale copy is replaced by a fresh load (its clients reconnect to that).
            if docs.get(file_id).and_then(|s| s.get()).is_some_and(|d| d.is_stale() || d.is_closed()) {
                docs.remove(file_id);
            }
            docs.entry(file_id.to_string()).or_default().clone()
        };
        let result = slot.get_or_try_init(|| self.load(file_id)).await.cloned();
        if let Ok(d) = &result {
            d.touch();
        }
        if result.is_err() {
            // Forget the empty slot unless someone else is about to retry it, so unknown ids
            // don't pile up.
            let mut docs = self.docs.lock().await;
            if docs.get(file_id).is_some_and(|s| Arc::ptr_eq(s, &slot) && Arc::strong_count(s) == 2) {
                docs.remove(file_id);
            }
        }
        result
    }

    /// Read a file for editing: its snapshot with the op log replayed (recovering from a crash)
    /// and its AI drafts awaiting review. The parsing runs on a blocking thread.
    async fn load(self: &Arc<Self>, file_id: &str) -> ApiResult<Arc<OpenDoc>> {
        let project_id = self.ws.project_of_file(file_id).await?;
        let meta = self.ws.project_meta_dir(&project_id).await?;
        let meta_dir = meta.clone();
        let (runs_log, drafts_dir) = (layout::runs(&meta, file_id), layout::drafts(&meta, file_id));
        let writable = match self.ws.ensure_file_writable(file_id).await {
            Ok(()) => true,
            Err(e) if e.code == "read_only" => false,
            Err(e) => return Err(e),
        };
        let loaded = self.store.load(file_id).await.map_err(|e| load_error(file_id, e))?;
        let counter = match self.store.session_counter(file_id).await {
            Ok(c) => c,
            Err(vangogh_store::Error::Corrupt(e)) => {
                tracing::warn!(file_id, "ignoring the unreadable session counter: {e}");
                None
            }
            Err(e) => return Err(store_err(e)),
        };
        let lsn = loaded.next_lsn() - 1;
        let (id, dir, runs) = (file_id.to_string(), drafts_dir.clone(), runs_log.clone());
        let project = project_id.clone();
        let (doc, carried, recovered, restored, next_session, mut disk_base) = blocking(move || -> ApiResult<_> {
            let disk_base = loaded.snapshot.as_ref().map(|s| vangogh_store::sha256_hex(&s.data)).unwrap_or_default();
            let (doc, carried, replayed, skipped) = recover(&project, &id, loaded, writable.then_some((&dir, &runs)))?;
            if replayed > 0 {
                tracing::info!(file_id = id, replayed, "recovered unsaved changes from the op log");
            }
            let (restored, lost) = crate::drafts::restore_with_history(&dir, &doc, &runs, &project, writable);
            if writable {
                for mut entry in lost {
                    crate::runs::append_record(&runs, &mut entry);
                }
            }
            if !restored.is_empty() {
                tracing::info!(file_id = id, count = restored.len(), "restored AI suggestions awaiting review");
            }
            let first = first_session(counter, &doc, &restored);
            crate::memory::give_back(); // what parsing used; the document stays
            Ok((doc, carried, replayed > 0 || skipped, restored, first, disk_base))
        })
        .await?;
        if writable && !carried.is_empty() {
            crate::blobs::pin_carried(&*self.blobs, &project_id, doc.document(), &carried).await?;
        }
        // Recovered from a crash: write the recovered state now and start a clean op log, so the
        // next transaction isn't appended after a torn line (H1 S2).
        let mut disk_conflict = None;
        if recovered && writable {
            let data = vangogh_io::snapshot(doc.document(), &carried);
            let hash = vangogh_store::sha256_hex(&data);
            match self.store.put_snapshot_checked(file_id, Snapshot { lsn, data }, Some((&disk_base, false))).await {
                Ok(()) => {
                    disk_base = hash;
                    self.ws.note_saved(file_id, &doc).await?;
                }
                Err(vangogh_store::Error::ExternalChange(revision)) => disk_conflict = Some(revision),
                Err(e) => return Err(store_err(e)),
            }
        }
        let runs: BTreeMap<String, RunEntry> = restored.into_iter().map(|e| (e.info.run_id.clone(), e)).collect();
        let (events, _) = broadcast::channel(EVENT_BUFFER);
        let open = Arc::new(OpenDoc {
            file_id: file_id.to_string(),
            project_id,
            carried: carried.into(),
            read_only: !writable,
            workspace: self.ws.clone(),
            lifecycle: self.lifecycle.clone(),
            store: self.store.clone(),
            state: Mutex::new(DocState {
                doc,
                sessions: HashMap::new(),
                next_session,
                // Nothing is reserved yet: the first session handed out saves a lease.
                session_lease: next_session,
                lease_unsaved: false,
                clients: 0,
                dirty: disk_conflict.is_some(),
                disk_conflict,
                journal_issue: None,
                disk_base,
                lsn,
                history: layout::history(&meta, file_id),
                runs_log,
                unsaved_receipts: Default::default(),
                meta_dir,
                drafts_dir,
                runs,
            }),
            events,
            changed: Arc::new(Notify::new()),
            closed: std::sync::atomic::AtomicBool::new(false),
            stale: std::sync::atomic::AtomicBool::new(false),
            last_used: std::sync::Mutex::new(std::time::Instant::now()),
            versioning: Default::default(),
            versions: self.versions.clone(),
        });
        if !writable {
            return Ok(open);
        }
        tokio::spawn(Self::snapshot_loop(Arc::downgrade(self), Arc::downgrade(&open), open.changed.clone()));
        tokio::spawn(crate::versions::idle_checkpoints(Arc::downgrade(&open)));
        {
            // Text in system fonts was measured with the fonts of the machine and moment it was
            // edited; this one may have others (installed or removed since). Measure it again now,
            // once, rather than letting the next edit nearby move it (UF1.2). The bundled font
            // never changes, so files set only in it cost nothing.
            let mut st = open.state.lock().await;
            let families: Vec<String> = st
                .doc
                .refs()
                .filter_map(|(r, _)| match r {
                    vangogh_doc::Ref::Font(f) if f != vangogh_render::fonts::BUNDLED_FAMILY => Some(f.clone()),
                    _ => None,
                })
                .collect();
            if remeasure(&open, &mut st, Some(&families)).await {
                tracing::info!(file_id, "measured text in other fonts again on open");
            }
        }
        Ok(open)
    }

    /// The open document of a file, if it is loaded.
    pub(crate) async fn loaded(&self, file_id: &str) -> Option<Arc<OpenDoc>> {
        let d = self.docs.lock().await.get(file_id).and_then(|s| s.get().cloned());
        d.inspect(|d| d.touch())
    }

    /// The ids of the files loaded now.
    pub async fn loaded_file_ids(&self) -> std::collections::HashSet<String> {
        self.docs.lock().await.iter().filter(|(_, s)| s.get().is_some()).map(|(id, _)| id.clone()).collect()
    }

    /// Every loaded document.
    pub(crate) async fn all_loaded(&self) -> Vec<Arc<OpenDoc>> {
        self.docs.lock().await.values().filter_map(|s| s.get().cloned()).collect()
    }

    /// Debounced snapshot writer; ends when the document is closed.
    async fn snapshot_loop(hub: std::sync::Weak<Self>, doc: std::sync::Weak<OpenDoc>, changed: Arc<Notify>) {
        let mut deferred_since: Option<tokio::time::Instant> = None;
        loop {
            changed.notified().await;
            if doc.strong_count() == 0 {
                return;
            }
            if !quiet_period(&changed, SNAPSHOT_DEBOUNCE, SNAPSHOT_MAX_DELAY, || doc.strong_count() > 0).await {
                return;
            }
            let (Some(hub), Some(d)) = (hub.upgrade(), doc.upgrade()) else { return };
            let may_defer = deferred_since.is_none_or(|since| since.elapsed() < SNAPSHOT_DEFER_LIMIT);
            match hub.save_snapshot(&d, None, may_defer).await {
                // The edit that made it stale woke `changed`: this loop comes back once it's quiet.
                Ok(Saved::Deferred) => {
                    deferred_since.get_or_insert_with(tokio::time::Instant::now);
                }
                Ok(Saved::Done) => deferred_since = None,
                Err(e) => tracing::error!(file_id = d.file_id, "snapshot failed: {}", e.message),
            }
        }
    }

    /// Write a snapshot if there are unsaved changes, then truncate the op log.
    pub async fn snapshot(&self, d: &OpenDoc) -> ApiResult<()> {
        self.save_snapshot(d, None, false).await.map(drop)
    }

    /// Preserve the exact revision the user agreed to set aside before resuming writes.
    pub(crate) async fn keep_both(&self, d: &OpenDoc, revision: &str) -> ApiResult<()> {
        self.save_snapshot(d, Some(revision), false).await.map(drop)
    }

    /// Serializing and writing a large file takes seconds (Atelier, 118,000 layers: a 230 MB
    /// snapshot). Both happen off the document's lock, so edits and accepts don't wait; the
    /// staged file is published (a rename) only if the document is still the one it was made
    /// from. If people kept editing through every try, autosave (`may_defer`) leaves the save for
    /// the next quiet moment, for up to [`SNAPSHOT_DEFER_LIMIT`]; an explicit save does it under
    /// the lock instead.
    async fn save_snapshot(&self, d: &OpenDoc, approved: Option<&str>, may_defer: bool) -> ApiResult<Saved> {
        let mut tries = 0;
        let (mut st, prepared) = loop {
            let prepared = prepare_snapshot(d, approved.is_some()).await?;
            let st = d.state.lock().await;
            tries += 1;
            let current = prepared.as_ref().is_none_or(|p| p.0 == (st.doc.version(), st.lsn));
            if current {
                break (st, prepared);
            }
            if tries >= SNAPSHOT_UNLOCKED_TRIES {
                if may_defer {
                    return Ok(Saved::Deferred);
                }
                break (st, prepared);
            }
        };
        if approved.is_some() && (approved != st.disk_conflict.as_deref() || d.refuses().is_some()) {
            return Err(ApiError::bad_request("The file has changed again. Check its latest status."));
        }
        if d.is_closed() || d.is_stale() {
            return Ok(Saved::Done);
        }
        if d.read_only {
            return Ok(Saved::Done);
        }
        if st.dirty
            || !st.unsaved_receipts.is_empty()
            || st.runs.values().any(|r| r.draft.is_some())
            || approved.is_some()
        {
            d.check_write().await?;
        }
        crate::drafts::journal::before_snapshot(&mut st)?;
        if !st.dirty && approved.is_none() {
            return Ok(Saved::Done);
        }
        let guard = (approved.unwrap_or(&st.disk_base), approved.is_some());
        let (written, hash) = match prepared {
            // Written and synced already: publishing it is a rename.
            Some((made_from, staged)) if made_from == (st.doc.version(), st.lsn) => {
                let hash = staged.revision().to_owned();
                (self.store.put_staged(&d.file_id, st.lsn, staged, Some(guard)).await, hash)
            }
            // Edited while it was being prepared (each try): serialize and write here, under the lock.
            _ => {
                let data = vangogh_io::snapshot(st.doc.document(), &d.carried);
                let hash = vangogh_store::sha256_hex(&data);
                let snapshot = Snapshot { lsn: st.lsn, data };
                (self.store.put_snapshot_checked(&d.file_id, snapshot, Some(guard)).await, hash)
            }
        };
        if let Err(e) = written {
            st.note_storage_conflict(d, &e);
            d.note_write_error(&e);
            return Err(store_err(e));
        }
        st.disk_base = hash;
        st.dirty = false;
        st.set_disk_conflict(d, None, None);
        self.ws.note_saved(&d.file_id, &st.doc).await?;
        tracing::debug!(file_id = d.file_id, version = st.doc.version(), "snapshot written");
        drop(st);
        crate::memory::give_back();
        Ok(Saved::Done)
    }

    /// The current document of a file without opening it for editing: the live one if it is
    /// open, else the snapshot with its op log replayed.
    pub async fn peek_document(&self, file_id: &str) -> ApiResult<vangogh_schema::Document> {
        self.inspect_document(file_id, |doc| doc.document().clone()).await
    }

    /// Read an index or a snapshot without opening an editor, advancing the
    /// session counter or materializing a second document for a small query.
    pub(crate) async fn inspect_document<T: Send + 'static>(
        &self,
        file_id: &str,
        inspect: impl FnOnce(&Doc) -> T + Send + 'static,
    ) -> ApiResult<T> {
        self.inspect_saved(file_id, move |doc, _| inspect(doc)).await
    }

    /// The snapshot and its own images must come from the same disk revision.
    pub(crate) async fn inspect_saved<T: Send + 'static>(
        &self,
        file_id: &str,
        inspect: impl FnOnce(&Doc, Arc<vangogh_io::CarriedImages>) -> T + Send + 'static,
    ) -> ApiResult<T> {
        if let Some(d) = self.loaded(file_id).await {
            return Ok(inspect(&d.state.lock().await.doc, d.carried.clone()));
        }
        // An editor may already have read the journal while its document
        // is still opening. A late preview must not rebind that writer.
        let loaded = self.store.inspect(file_id).await.map_err(|e| load_error(file_id, e))?;
        let project = self.ws.project_of_file(file_id).await?;
        let id = file_id.to_string();
        blocking(move || -> ApiResult<_> {
            let (doc, carried, ..) = recover(&project, &id, loaded, None)?;
            let found = inspect(&doc, carried.into());
            drop(doc);
            crate::memory::give_back();
            Ok(found)
        })
        .await
    }

    /// Fonts were installed or removed: measure the text that uses `families` again in every open
    /// document, and lay out what depends on it — once, as one system change per file, rather than
    /// whenever a later edit happens to touch that text (UF1.2: an AI colour change moved text
    /// set in a font installed mid-session). Files whose sizes come out the same get no change.
    /// Returns how many files changed.
    pub async fn remeasure_text(&self, families: &[String]) -> usize {
        let mut changed = 0;
        for d in self.all_loaded().await {
            if d.read_only {
                continue;
            }
            let mut guard = d.state.lock().await;
            changed += usize::from(remeasure(&d, &mut guard, Some(families)).await);
        }
        changed
    }

    /// A font file can change without a change of family, style or metadata.
    /// Explicit refreshes also remeasure those cases, including fallback runs.
    pub(crate) async fn fonts_changed(&self, revision: &str, families: Option<&[String]>) {
        let message = crate::wire::ServerMessage::FontsChanged { revision: revision.to_owned() }.json();
        for d in self.all_loaded().await {
            if !d.read_only {
                let mut st = d.state.lock().await;
                remeasure(&d, &mut st, families).await;
            }
            d.publish(message.clone());
        }
    }

    /// (open document, run id) of every run that is still working.
    pub async fn running_run_ids(&self) -> Vec<(Arc<OpenDoc>, String)> {
        let docs = self.all_loaded().await;
        let mut out = vec![];
        for d in docs {
            let ids: Vec<String> = {
                let st = d.state.lock().await;
                st.runs
                    .values()
                    .filter(|r| r.info.status == crate::runs::RunStatus::Running)
                    .map(|r| r.info.run_id.clone())
                    .collect()
            };
            out.extend(ids.into_iter().map(|id| (d.clone(), id)));
        }
        out
    }

    /// Runs still working, per open file.
    pub async fn running_runs(&self) -> HashMap<String, usize> {
        let docs = self.all_loaded().await;
        let mut out = HashMap::new();
        for d in docs {
            let st = d.state.lock().await;
            let n = st.runs.values().filter(|r| r.info.status == crate::runs::RunStatus::Running).count();
            if n > 0 {
                out.insert(d.file_id.clone(), n);
            }
        }
        out
    }

    /// Send a wire message to a file's clients, if anyone has it open.
    pub async fn publish(&self, file_id: &str, message: serde_json::Value) {
        if let Some(d) = self.loaded(file_id).await {
            d.publish(message);
        }
    }

    /// Library `file` published `version`: tell the clients of the library file itself and of
    /// every open file that enabled it or keeps copies of its items (they re-read; nothing polls).
    pub async fn library_published(&self, file: &str, version: u32) {
        let message = crate::wire::ServerMessage::LibraryPublished { file: file.to_string(), version }.json();
        for d in self.all_loaded().await {
            if d.file_id == file || uses_library(&d.state.lock().await.doc, file) {
                d.publish(message.clone());
            }
        }
    }

    /// Close a single slot without moving its storage.
    pub async fn close(&self, file_id: &str) -> ApiResult<()> {
        let _move = self.lifecycle.write().await;
        self.close_for_move(&[file_id], async { Ok(()) }).await
    }

    /// Called under the lifecycle write lock. Do not evict any tab until the
    /// move succeeds. A second file can still have a pending save or a run.
    pub(crate) async fn close_for_move<T>(
        &self,
        files: &[&str],
        move_on_disk: impl Future<Output = ApiResult<T>>,
    ) -> ApiResult<T> {
        let mut open = Vec::new();
        for id in files {
            let slot = self.docs.lock().await.get(*id).cloned();
            if let Some(slot) = slot
                && let Ok(d) = slot.get_or_try_init(|| async { Err(()) }).await
            {
                self.snapshot(d).await?;
                self.versions.checkpoint(d, vangogh_versions::CheckpointReason::Close).await;
                open.push(d.clone());
            }
        }
        // Stop edits and run registration between the final check and the
        // rename. Keep all clients and their approval channels on failure.
        open.sort_unstable_by(|a, b| a.file_id.cmp(&b.file_id));
        open.dedup_by(|a, b| a.file_id == b.file_id);
        let mut states = Vec::with_capacity(open.len());
        for d in &open {
            let mut st = d.state.lock().await;
            if st.runs.values().any(|r| r.info.status == crate::runs::RunStatus::Running) {
                return Err(ApiError::new(
                    axum::http::StatusCode::CONFLICT,
                    "run_active",
                    "Finish or stop the active agent before moving this design.",
                ));
            }
            st.save_pending_drafts()?;
            if st.dirty || st.disk_conflict.is_some() || !st.unsaved_receipts.is_empty() {
                return Err(ApiError::new(
                    axum::http::StatusCode::CONFLICT,
                    "conflict",
                    "The design changed. Resolve pending saves or file conflicts and try again.",
                ));
            }
            states.push(st);
        }
        let result = move_on_disk.await;
        // A cleanup warning can follow a successful manifest commit. Once
        // the file actually moved, the old slot must not accept any edits.
        if let Err(error) = &result
            && error.details.get("committed").and_then(|v| v.as_bool()) != Some(true)
        {
            return result;
        }
        for d in &open {
            d.closed.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = d.events.send(Arc::new(DocEvent::Closed));
            d.changed.notify_one();
            d.versioning.wake();
        }
        drop(states);
        let mut docs = self.docs.lock().await;
        for d in open {
            docs.remove(&d.file_id);
        }
        result
    }

    /// Reconnect can be the first successful write after a drive went away
    /// during a native run. Retry independent files even if one stays offline.
    pub(crate) async fn retry_pending(&self, sessions: &crate::sessions::Sessions) -> ApiResult<()> {
        let mut failure = None;
        for d in self.all_loaded().await {
            if let Err(e) = self.retry_file(&d, sessions).await {
                failure.get_or_insert(e);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    pub(crate) async fn retry_file(&self, d: &OpenDoc, sessions: &crate::sessions::Sessions) -> ApiResult<()> {
        let mut st = d.state.lock().await;
        let mut retry = st.unsaved_receipts.clone();
        retry.extend(st.runs.iter().filter(|(_, e)| e.draft.is_some()).map(|(id, _)| id.clone()));
        if !retry.is_empty() {
            d.check_write().await?;
            crate::drafts::retry_unsaved(&mut st);
            crate::drafts::journal::before_snapshot(&mut st)?;
            for id in retry {
                if let Some(e) = st.runs.get_mut(&id) {
                    if e.draft.is_some() {
                        return Err(ApiError::internal("Unable to save a pending proposal. Check project storage."));
                    }
                    crate::ai::announce(sessions, d, e);
                    e.release_proposal();
                }
            }
        }
        let snapshot = st.dirty && st.disk_conflict.is_none();
        drop(st);
        if snapshot {
            self.snapshot(d).await?;
        }
        Ok(())
    }

    /// Finish every snapshot, checkpoint and queued manifest update on
    /// shutdown. One unavailable project must not strand edits to another.
    pub async fn flush_all(&self) -> ApiResult<()> {
        let mut failure = None;
        let mut checkpoints = Vec::new();
        let docs = self.all_loaded().await;
        for d in docs {
            if let Err(e) = self.snapshot(&d).await {
                tracing::error!(file_id = d.file_id, "flush failed: {}", e.message);
                failure.get_or_insert(e);
            }
            if d.check_write().await.is_err() {
                continue;
            }
            let mut st = d.state.lock().await;
            if let Err(e) = st.save_pending_drafts() {
                tracing::error!(file_id = d.file_id, "pending suggestions on shutdown: {}", e.message);
                failure.get_or_insert(e);
            }
            if let Some(checkpoint) =
                self.versions.record_pending(&d, &st.doc, vangogh_versions::CheckpointReason::Close)
            {
                checkpoints.push(checkpoint);
            }
        }
        for checkpoint in checkpoints {
            if let Err(e) = checkpoint.done().await {
                tracing::error!(%e, "checkpoint on shutdown failed");
                failure.get_or_insert(e);
            }
        }
        self.versions.flush().await;
        let metadata = self.ws.flush_metadata(None).await;
        failure.map_or(metadata, Err)
    }

    pub async fn document(&self, d: &OpenDoc) -> vangogh_schema::Document {
        d.state.lock().await.doc.document().clone()
    }
}
/// A change is durable: mark the file unsaved, journal it, announce it.
fn committed(d: &OpenDoc, st: &mut DocState, event: &Arc<AppliedEvent>) {
    st.dirty = true;
    if matches!(event.tx.actor, Actor::User { .. }) {
        d.versioning.note_edit(); // a person's change: restarts the idle checkpoint timer
    }
    let mut history = crate::history::HistoryEntry::of(&event.tx, event.version);
    // Only agent entries dereference a private run. Preserve the exact
    // existing record shape for ordinary offline editing.
    if matches!(event.tx.actor, Actor::Agent { .. }) {
        history.project_id = Some(d.project_id.clone());
        history.file_id = Some(d.file_id.clone());
    }
    if let Err(e) = crate::history::append(&st.history, &history) {
        tracing::warn!(file_id = d.file_id, "history write failed: {e}");
    }
    let _ = d.events.send(Arc::new(DocEvent::Applied { event: event.clone(), wire: Default::default() })); // no receivers is fine
    d.changed.notify_one();
}

fn load_error(file: &str, error: vangogh_store::Error) -> ApiError {
    match error {
        vangogh_store::Error::Corrupt(reason) => damaged_journal(file, &reason),
        other => store_err(other),
    }
}

fn damaged_journal(file: &str, reason: &str) -> ApiError {
    ApiError::new(
        axum::http::StatusCode::CONFLICT,
        "damaged_journal",
        format!(
            "Could not replay edits. {reason}. The saved design and journal are unchanged. \
             Keep a copy of the project including .vangogh/oplog/{file}.log and its .base file. \
             To continue separately, import a copy of the last saved design into another project or restore a backup."
        ),
    )
}

/// Only an incomplete, unterminated final record is recoverable by skipping.
/// Never apply a later edit to a different base or compact a damaged log.
fn recover(
    project: &str,
    file_id: &str,
    loaded: vangogh_store::Loaded,
    review: Option<(&std::path::Path, &std::path::Path)>,
) -> ApiResult<(Doc, vangogh_io::CarriedImages, usize, bool)> {
    let snapshot = loaded.snapshot.ok_or_else(|| ApiError::not_found(format!("file {file_id} has no document")))?;
    let text = String::from_utf8(snapshot.data).map_err(|e| ApiError::internal(format!("file {file_id}: {e}")))?;
    let (mut doc, carried) = vangogh_io::checked_unbundle(&text, file_id)?;
    let marker = |r: &Record| crate::drafts::journal::marker(&r.data, project, file_id);
    let replay = |doc: &mut Doc, publish: bool| -> ApiResult<()> {
        for record in &loaded.tail {
            let invalid = |reason| damaged_journal(file_id, &format!("Record {}: {reason}", record.lsn));
            let tx: Transaction = serde_json::from_slice(&record.data).map_err(|e| invalid(e.to_string()))?;
            let tag = marker(record).map_err(|e| invalid(e.to_string()))?;
            let change = doc.apply(tx).map_err(|e| invalid(e.to_string()))?;
            if publish && let (Some((dir, runs)), Some(tag)) = (review, tag) {
                crate::drafts::journal::recover(dir, runs, project, doc, change, tag)?;
            }
        }
        Ok(())
    };
    // A review can publish a receipt or revise a pending draft. Validate the
    // remainder first, only for crash recovery containing review metadata.
    if review.is_some() && loaded.tail.iter().any(|record| !matches!(marker(record), Ok(None))) {
        replay(&mut doc.clone(), false)?;
    }
    replay(&mut doc, true)?;
    Ok((doc, carried, loaded.tail.len(), loaded.dropped > 0))
}

/// Whether `doc` enabled library `file` or keeps copies of its items.
fn uses_library(doc: &Doc, file: &str) -> bool {
    let enabled = doc
        .get(vangogh_schema::ROOT_ID)
        .and_then(|r| r.document.as_ref())
        .is_some_and(|d| d.libraries.iter().any(|l| l.file_key == file));
    enabled || doc.document().nodes.values().any(|n| n.library.as_ref().is_some_and(|l| l.file_key == file))
}

/// What [`DocHub::save_snapshot`] did.
#[derive(Debug, PartialEq, Eq)]
enum Saved {
    /// Saved, or there was nothing to save.
    Done,
    /// Edited through every try: left for autosave's next pass.
    Deferred,
}

/// How often a save prepares its snapshot off the lock before it gives up and does it under the lock.
const SNAPSHOT_UNLOCKED_TRIES: usize = 2;

/// A snapshot serialized, hashed and staged by the store (written and synced beside the file)
/// off the document's lock, with the (version, journal position) it was made from; `None` when
/// there is nothing to save. The caller checks both again under the lock: an edit applied
/// meanwhile is journaled (the position moves), and one that fails is reverted before the lock
/// is released, so equal values mean the same document.
async fn prepare_snapshot(d: &OpenDoc, forced: bool) -> ApiResult<Option<((u64, u64), vangogh_store::StagedSnapshot)>> {
    let (doc, made_from) = {
        let st = d.state.lock().await;
        if d.read_only || d.is_closed() || d.is_stale() || !(st.dirty || forced) {
            return Ok(None);
        }
        // A copy-on-write clone: it shares every node with the live document.
        (st.doc.document().clone(), (st.doc.version(), st.lsn))
    };
    let carried = d.carried.clone();
    let (data, hash) = blocking(move || -> ApiResult<_> {
        let data = vangogh_io::snapshot(&doc, &carried);
        let hash = vangogh_store::sha256_hex(&data);
        Ok((data, hash))
    })
    .await?;
    // The bytes are freed once written, before the lock is taken again. If they can't be staged,
    // the save goes the whole way under the lock, which reports why (no access, a full disk).
    match d.store.stage_snapshot(&d.file_id, data, hash).await {
        Ok(staged) => Ok(Some((made_from, staged))),
        Err(e) => {
            tracing::debug!(file_id = d.file_id, "could not stage a snapshot ahead of saving: {e}");
            Ok(None)
        }
    }
}

/// Wait for edits to pause: each change restarts `debounce`, but no longer than `max` after the
/// first, so steady edits (an AI run applying, a long Lens capture) still get saved and the edit
/// log stays short. False: `open()` said the document closed meanwhile.
async fn quiet_period(changed: &Notify, debounce: Duration, max: Duration, open: impl Fn() -> bool) -> bool {
    let latest = tokio::time::Instant::now() + max;
    loop {
        let wait = debounce.min(latest.saturating_duration_since(tokio::time::Instant::now()));
        if wait.is_zero() || tokio::time::timeout(wait, changed.notified()).await.is_err() {
            return true;
        }
        if !open() {
            return false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Edits that land all through a save never wait for the file to be written: autosave
    /// leaves the save for a quiet moment, an explicit save still completes, and nothing is lost.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn saving_steps_aside_for_steady_edits_and_loses_none() {
        let dir = tempfile::tempdir().unwrap();
        let state = crate::AppState::open(dir.path()).await.unwrap();
        let p = state.ws.create_project("P", "").await.unwrap();
        let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/ds/reference-ds.vangogh");
        let design = vangogh_io::load(std::path::Path::new(fixture)).unwrap();
        let f = state.ws.create_file_from(&p.id, "DS", design.document()).await.unwrap();
        let d = state.hub.open(&f.id).await.unwrap();
        let session = state.hub.join(&d).await.session;
        let page = d.state.lock().await.doc.pages()[0];
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let editing = {
            let (d, stop) = (d.clone(), stop.clone());
            tokio::spawn(async move {
                let mut n = 0;
                while !stop.load(std::sync::atomic::Ordering::SeqCst) {
                    let mut st = d.state.lock().await;
                    let op = vangogh_doc::Op::set(page, "name", format!("Edit {n}"));
                    apply_ops_locked(&d, &mut st, session, vec![op], "rename").await.unwrap();
                    drop(st);
                    n += 1;
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
                n
            })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(state.hub.save_snapshot(&d, None, true).await.unwrap(), Saved::Deferred);
        // An explicit save is never deferred.
        assert_eq!(state.hub.save_snapshot(&d, None, false).await.unwrap(), Saved::Done);
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let edits = editing.await.unwrap();
        assert_eq!(state.hub.save_snapshot(&d, None, true).await.unwrap(), Saved::Done);
        let (path, _) = state.ws.file_paths(&f.id).await.unwrap();
        let saved = vangogh_io::load(&path).unwrap();
        let st = d.state.lock().await;
        assert!(saved.document() == st.doc.document(), "the file holds every edit");
        assert_eq!(saved.get(page).unwrap().name, format!("Edit {}", edits - 1));
        assert!(!st.dirty);
    }

    /// On a clock that only moves when every task waits, so the machine's speed doesn't count.
    #[tokio::test(start_paused = true)]
    async fn steady_edits_postpone_a_snapshot_only_up_to_the_limit() {
        use tokio::time::Instant;
        let changed = Arc::new(Notify::new());
        let edits = changed.clone();
        // An edit every 10 ms, for longer than the limit: the quiet period alone never ends.
        let editing = tokio::spawn(async move {
            for _ in 0..200 {
                edits.notify_one();
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        });
        let start = Instant::now();
        assert!(quiet_period(&changed, Duration::from_millis(50), Duration::from_millis(300), || true).await);
        let waited = start.elapsed();
        assert!(waited >= Duration::from_millis(300) && waited < Duration::from_millis(320), "{waited:?}");
        editing.abort();
        // A pause longer than the quiet period ends it right away.
        let start = Instant::now();
        assert!(quiet_period(&Notify::new(), Duration::from_millis(50), Duration::from_secs(30), || true).await);
        assert!(start.elapsed() < Duration::from_millis(60), "{:?}", start.elapsed());
        // A document that closes meanwhile: no snapshot.
        let closing = Arc::new(Notify::new());
        closing.notify_one();
        assert!(!quiet_period(&closing, Duration::from_millis(50), Duration::from_secs(30), || false).await);
    }

    #[test]
    fn generated_layers_do_not_reserve_editing_sessions() {
        use vangogh_schema::{FractionalIndex, Node, NodeKind};
        let mut doc = Doc::new_with_page("Page");
        let page = doc.pages()[0];
        let ops = [12, vangogh_doc::LIBRARY_SESSIONS, u32::MAX]
            .into_iter()
            .map(|session| {
                Op::create(Node::new(
                    NodeId::new(session, 1),
                    NodeKind::Rectangle,
                    Some(page),
                    FractionalIndex::first(),
                    "R",
                ))
            })
            .collect();
        doc.apply(Transaction::new(ops, Actor::System, "import")).unwrap();
        assert_eq!(first_session(None, &doc, &[]), 13);
        assert_eq!(first_session(Some(289), &doc, &[]), 289);
    }

    async fn hub() -> (tempfile::TempDir, Arc<DocHub>, String) {
        let dir = tempfile::tempdir().unwrap();
        let ws = Arc::new(Workspace::open(dir.path()).await.unwrap());
        let project = ws.create_project("P", "").await.unwrap();
        let file = ws.create_file(&project.id, Some("F")).await.unwrap();
        let storage = crate::storage::Storage::local(&ws);
        (dir, DocHub::new(ws, &storage, Arc::new(Registry::standard())), file.id)
    }

    #[tokio::test]
    async fn failed_move_keeps_clients_unless_the_manifest_already_committed() {
        let (_dir, hub, id) = hub().await;
        let d = hub.open(&id).await.unwrap();
        let session = hub.join(&d).await.session;
        {
            let _move = hub.lifecycle.write().await;
            let refusal = async { Err::<(), _>(ApiError::bad_request("read only")) };
            assert!(hub.close_for_move(&[&id], refusal).await.is_err());
        }
        assert!(Arc::ptr_eq(&d, &hub.open(&id).await.unwrap()));
        hub.exec(&d, session, "frame.create", serde_json::json!({"device":"phone"}), None).await.unwrap();
        {
            let _move = hub.lifecycle.write().await;
            let warning = async { Err::<(), _>(ApiError::internal("leftover").with("committed", true)) };
            assert!(hub.close_for_move(&[&id], warning).await.is_err());
        }
        assert!(d.refuses().is_some());
        assert!(hub.loaded(&id).await.is_none());
    }

    /// A change that can't be made durable is taken back whole: no undo step, and the version is
    /// as before, so the next change follows without a gap (H1 S13, S19).
    #[tokio::test]
    async fn a_failed_write_leaves_no_trace() {
        let (_dir, hub, id) = hub().await;
        let d = hub.open(&id).await.unwrap();
        let s = hub.join(&d).await.session;
        let frame = json_args(r#"{"device":"phone"}"#);
        let first = hub.exec(&d, s, "frame.create", frame.clone(), None).await.unwrap();
        let oplog = layout::oplog(&hub.ws.project_meta_dir(&d.project_id).await.unwrap(), &id);
        let original = oplog.with_extension("saved");
        std::fs::rename(&oplog, &original).unwrap();
        std::fs::create_dir(&oplog).unwrap(); // appending to it now fails
        let e = hub.exec(&d, s, "frame.create", frame.clone(), None).await.unwrap_err();
        assert_eq!(e.code, "storage_error");
        assert_eq!(d.state.lock().await.doc.version(), first.event.as_ref().unwrap().version);
        std::fs::remove_dir(&oplog).unwrap();
        // Preserve the journal identity and its first edit across the injected fault.
        std::fs::rename(&original, &oplog).unwrap();
        let next = hub.exec(&d, s, "frame.create", frame.clone(), None).await.unwrap();
        assert_eq!(next.event.unwrap().version, first.event.unwrap().version + 1, "no version gap");
        // Two frames, two undo steps: the failed change left none.
        for _ in 0..2 {
            hub.undo_redo_with(&d, s, false, None).await.unwrap();
        }
        assert_eq!(hub.undo_redo_with(&d, s, false, None).await.unwrap_err().code, "nothing_to_undo");
        // The same on a trashed file.
        let version = d.state.lock().await.doc.version();
        hub.close(&id).await.unwrap();
        let e = hub.exec(&d, s, "frame.create", frame, None).await.unwrap_err();
        assert_eq!((e.code.as_str(), d.state.lock().await.doc.version()), ("file_closed", version));
    }

    #[tokio::test]
    async fn local_editing_needs_only_a_transaction_log_and_a_session_counter() {
        let (_dir, hub, id) = hub().await;
        let d = hub.open(&id).await.unwrap();
        let session = hub.join(&d).await.session;
        let (system, _) = hub.system_session(&d).await;
        assert_ne!(session, system);
        hub.exec(&d, session, "frame.create", serde_json::json!({"device":"phone"}), None).await.unwrap();
        let stored = d.store.load(&id).await.unwrap();
        assert_eq!(stored.tail.len(), 1, "session joins should never enter the local file log");
        let tx: Transaction = serde_json::from_slice(&stored.tail[0].data).unwrap();
        assert!(!tx.ops.is_empty());
        let resumed = hub.join_resuming(&d, Some(session)).await;
        assert_eq!(resumed.session, session);
        assert!(resumed.can_undo);
        assert!(d.store.session_counter(&id).await.unwrap().unwrap() > system);
    }

    #[tokio::test]
    async fn history_steps_can_be_retried_after_a_failed_write() {
        let (_dir, hub, id) = hub().await;
        let d = hub.open(&id).await.unwrap();
        let session = hub.join(&d).await.session;
        let log = layout::oplog(&hub.ws.project_meta_dir(&d.project_id).await.unwrap(), &id);
        let saved = log.with_extension("saved");
        let create = async || {
            hub.exec_step(
                &d,
                session,
                "frame.create",
                serde_json::json!({"device":"phone"}),
                UndoStep::Group("gesture"),
                None,
            )
            .await
            .unwrap();
        };
        create().await;
        for action in ["undo", "redo", "discard"] {
            if action == "discard" {
                create().await; // redo closes the previous group
            }
            let attempt = async || match action {
                "discard" => hub.discard_group(&d, session, "gesture").await,
                _ => hub.undo_redo_with(&d, session, action == "redo", None).await,
            };
            let snapshot = async || {
                let st = d.state.lock().await;
                (st.doc.version(), st.doc.document().clone(), st.sessions[&session].history.clone())
            };
            let before = snapshot().await;
            std::fs::rename(&log, &saved).unwrap();
            std::fs::create_dir(&log).unwrap();
            assert_eq!(attempt().await.unwrap_err().code, "storage_error");
            assert!(snapshot().await == before, "{action} changed the document or history despite failing");
            std::fs::remove_dir(&log).unwrap();
            std::fs::rename(&saved, &log).unwrap();
            assert_eq!(attempt().await.unwrap().event.unwrap().version, before.0 + 1);
        }
    }

    fn json_args(s: &str) -> serde_json::Value {
        serde_json::from_str(s).unwrap()
    }

    /// H1 S11: concurrent opens of one file share a single load, done outside the map lock.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_opens_share_one_load() {
        let (_dir, hub, id) = hub().await;
        let opens: Vec<_> = (0..8)
            .map(|_| {
                let (hub, id) = (hub.clone(), id.clone());
                tokio::spawn(async move { hub.open(&id).await.unwrap() })
            })
            .collect();
        let mut docs = vec![];
        for o in opens {
            docs.push(o.await.unwrap());
        }
        assert!(docs.iter().all(|d| Arc::ptr_eq(d, &docs[0])));
        assert!(Arc::ptr_eq(&hub.loaded(&id).await.unwrap(), &docs[0]));
    }

    #[tokio::test]
    async fn a_load_finishes_when_its_tab_is_gone() {
        let (_dir, hub, id) = hub().await;
        let mut tab = Box::pin(hub.open(&id));
        assert!(futures::poll!(&mut tab).is_pending(), "the load has started");
        drop(tab);
        let opened = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(d) = hub.loaded(&id).await {
                    return d;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        let opened = opened.await.expect("the load went on without the tab");
        assert!(Arc::ptr_eq(&opened, &hub.open(&id).await.unwrap()));
        drop(opened);
        assert_eq!(hub.unload_idle(Duration::ZERO).await, 1, "nothing holds the file once it is idle");
    }

    #[tokio::test]
    async fn a_failed_open_leaves_no_slot_behind() {
        let (_dir, hub, _) = hub().await;
        let missing = ulid::Ulid::generate().to_string();
        assert_eq!(hub.open(&missing).await.err().unwrap().status, axum::http::StatusCode::NOT_FOUND);
        assert!(hub.docs.lock().await.is_empty());
    }

    /// Trashing a file while it loads waits for the load and closes the result: nobody keeps
    /// editing a document that is no longer in the hub.
    #[tokio::test]
    async fn closing_during_a_load_closes_what_it_loads() {
        let (_dir, hub, id) = hub().await;
        let slot = hub.docs.lock().await.entry(id.clone()).or_default().clone();
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        let loading = tokio::spawn({
            let (hub, id, slot) = (hub.clone(), id.clone(), slot.clone());
            async move {
                slot.get_or_try_init(|| async {
                    wait.await.unwrap();
                    hub.load(&id).await
                })
                .await
                .cloned()
            }
        });
        tokio::task::yield_now().await; // the load starts and waits
        let closing = tokio::spawn({
            let (hub, id) = (hub.clone(), id.clone());
            async move { hub.close(&id).await }
        });
        tokio::task::yield_now().await;
        assert!(!closing.is_finished(), "close waits for the load in progress");
        go.send(()).unwrap();
        let doc = loading.await.unwrap().unwrap();
        closing.await.unwrap().unwrap();
        assert!(doc.is_closed());
        // A client that joins it now learns it is closed (the `Closed` event went out before).
        assert!(hub.join(&doc).await.closed);
        // The file itself still opens afresh.
        assert!(!hub.open(&id).await.unwrap().is_closed());
    }
}
