//! The local layout, byte for byte what the server writes today:
//!
//! ```text
//! <project>/
//!   vangogh.project.json            the project index (the server's Workspace)
//!   <File name>.vangogh             a file's snapshot: `vangogh_io::to_bytes(document)`
//!   .vangogh/
//!     oplog/<fileId>.log         records after the snapshot, one JSON line each (fsync'd)
//!     oplog/<fileId>.base        local replay base while a checked log is nonempty
//!     recovery/<hash>.vangogh    external snapshot preserved on explicit reconciliation
//!     ids/<fileId>.json          the session counter: {"nextSession":N}
//!     blobs/<sha256>             images
//!     comments/<fileId>.json  history/<fileId>.jsonl  runs/<fileId>.jsonl  drafts/<fileId>/
//!     thumbs/<fileId>.png  trash/  versions.git/
//! ```
//!
//! A file's folder and name come from the project index, which the server keeps in the folder
//! tree (renames move the `.vangogh` file): the store asks the server through [`FsLayout`].
//! [`layout`] names every path, so the server and the store agree on one map.

mod blobs;
mod generation;
mod revision;
use crate::{DocStore, Error, Loaded, Record, Result, Snapshot, StagedForm, StagedSnapshot};
use async_trait::async_trait;
pub use blobs::{MAX_BLOB_BYTES, read_checked, read_image};
use generation::Generation;
use revision::{Revisions, Stamp};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Where a file lives in a local project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsFile {
    /// The project folder.
    pub project_dir: PathBuf,
    /// The `.vangogh` file's name in it (follows renames).
    pub file_name: String,
}

impl FsFile {
    pub fn meta_dir(&self) -> PathBuf {
        layout::meta_dir(&self.project_dir)
    }
}

/// The local project index, as the store needs it (implemented by the server's `Workspace`).
#[async_trait]
pub trait FsLayout: Send + Sync {
    async fn file(&self, file_id: &str) -> Option<FsFile>;
    async fn project_dir(&self, project_id: &str) -> Option<PathBuf>;

    /// Plain filesystem clients may initialize their own project directories.
    /// A mounted workspace overrides these methods to verify its existing
    /// project lease and write access, without recreating a missing volume.
    async fn writable_file(&self, file_id: &str) -> Result<FsFile> {
        let loc = self.file(file_id).await.ok_or_else(|| Error::NotFound(format!("file {file_id}")))?;
        tokio::fs::create_dir_all(&loc.project_dir).await?;
        Ok(loc)
    }

    async fn writable_project(&self, project_id: &str) -> Result<PathBuf> {
        let dir = self.project_dir(project_id).await.ok_or_else(|| Error::NotFound(format!("project {project_id}")))?;
        tokio::fs::create_dir_all(&dir).await?;
        Ok(dir)
    }

    /// Held while the store writes a file's snapshot, from finding its name to the rename into
    /// place: the index must not move or rename the file meanwhile (its own moves take the same
    /// guard), or the write would land under the old name.
    async fn hold(&self, _file_id: &str) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        None
    }
}

/// Every path of the local layout.
pub mod layout {
    use std::path::{Path, PathBuf};

    pub const PROJECT_CONFIG: &str = "vangogh.project.json";

    /// `<project>/.vangogh`
    pub fn meta_dir(project_dir: &Path) -> PathBuf {
        project_dir.join(".vangogh")
    }
    pub fn snapshot(project_dir: &Path, file_name: &str) -> PathBuf {
        project_dir.join(file_name)
    }
    pub fn oplog(meta: &Path, file_id: &str) -> PathBuf {
        meta.join("oplog").join(format!("{file_id}.log"))
    }
    pub fn session_counter(meta: &Path, file_id: &str) -> PathBuf {
        meta.join("ids").join(format!("{file_id}.json"))
    }
    pub fn blobs(meta: &Path) -> PathBuf {
        meta.join("blobs")
    }
    pub fn blob(meta: &Path, hash: &str) -> PathBuf {
        blobs(meta).join(hash)
    }
    pub fn comments(meta: &Path, file_id: &str) -> PathBuf {
        meta.join("comments").join(format!("{file_id}.json"))
    }
    pub fn history(meta: &Path, file_id: &str) -> PathBuf {
        meta.join("history").join(format!("{file_id}.jsonl"))
    }
    pub fn runs(meta: &Path, file_id: &str) -> PathBuf {
        meta.join("runs").join(format!("{file_id}.jsonl"))
    }
    pub fn drafts(meta: &Path, file_id: &str) -> PathBuf {
        meta.join("drafts").join(file_id)
    }
    pub fn thumb(meta: &Path, file_id: &str) -> PathBuf {
        meta.join("thumbs").join(format!("{file_id}.png"))
    }
}

/// The session counter file's JSON (`{"nextSession":N}`).
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionCounter {
    next_session: u32,
}

/// What the store knows about a file's log in this process: lsns aren't on disk, so the
/// snapshot read at the first touch is lsn 0 and the log's lines follow it.
#[derive(Clone)]
struct Head {
    /// The lsn of the snapshot on disk.
    base: u64,
    /// The last record's lsn (`base` + lines in the log).
    last: u64,
    end: LogEnd,
    generation: Generation,
}

/// Most loads end at a newline. An external snapshot conflict can keep a
/// crashed writer's last fragment on disk until the next append.
#[derive(Debug, Clone, Copy)]
enum LogEnd {
    Complete,
    NeedsNewline,
    Torn { valid: usize },
}

/// `DocStore` + `BlobStore` over the local layout.
pub struct FsStore {
    layout: Arc<dyn FsLayout>,
    /// Per file, so one file's fsync never waits for another's (each file has one writer).
    heads: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<Option<Head>>>>>,
    /// Each snapshot's last settled revision, so checks under the editor's lock needn't read it.
    revisions: Arc<Revisions>,
}

/// A snapshot's bytes on their way to [`FsStore::publish`].
enum Source {
    Bytes(Vec<u8>),
    Staged(vangogh_io::Staged),
}

/// The replay base [`append_lines`] pins: the snapshot's bytes, or a copy already staged beside it.
enum Pin {
    Bytes(Vec<u8>),
    Staged(vangogh_io::Staged),
}

impl FsStore {
    pub fn new(layout: Arc<dyn FsLayout>) -> FsStore {
        FsStore { layout, heads: Default::default(), revisions: Default::default() }
    }

    async fn locate(&self, file: &str) -> Result<FsFile> {
        let loc = self.layout.file(file).await.ok_or_else(|| Error::NotFound(format!("file {file}")))?;
        reject_link(&loc.meta_dir())?;
        reject_link(&layout::snapshot(&loc.project_dir, &loc.file_name))?;
        Ok(loc)
    }

    async fn writable(&self, file: &str) -> Result<FsFile> {
        let loc = self.layout.writable_file(file).await?;
        reject_link(&loc.meta_dir())?;
        reject_link(&layout::snapshot(&loc.project_dir, &loc.file_name))?;
        Ok(loc)
    }

    async fn project_meta(&self, project: &str) -> Result<PathBuf> {
        let dir =
            self.layout.project_dir(project).await.ok_or_else(|| Error::NotFound(format!("project {project}")))?;
        let meta = layout::meta_dir(&dir);
        reject_link(&meta)?;
        reject_link(&layout::blobs(&meta))?;
        Ok(meta)
    }

    /// The file's lock, holding its head once known.
    fn slot(&self, file: &str) -> Arc<tokio::sync::Mutex<Option<Head>>> {
        self.heads.lock().unwrap_or_else(|e| e.into_inner()).entry(file.to_string()).or_default().clone()
    }
}

fn file_options() -> std::fs::OpenOptions {
    let options = std::fs::OpenOptions::new();
    #[cfg(unix)]
    let options = {
        use std::os::unix::fs::OpenOptionsExt;
        let mut options = options;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        options
    };
    options
}

/// Reject named pipes and devices before opening. On Unix, a replacement
/// between metadata and open must not block a worker or follow a symlink.
/// The caller checks that the parent is the intended project directory.
pub fn open_regular(path: &Path) -> io::Result<std::fs::File> {
    open_for_read(path, false)
}

fn open_for_read(path: &Path, refresh: bool) -> io::Result<std::fs::File> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Expected a regular project file");
    if !path.symlink_metadata()?.is_file() {
        return Err(invalid());
    }
    // Setting mtime needs a writable handle on Windows.
    let file = file_options().read(true).write(cfg!(windows) && refresh).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(invalid());
    }
    Ok(file)
}

/// A verified immutable copy can share its inode. Modifying bytes or the
/// upload timestamp in place requires a private file still at this path.
fn mutable_metadata(path: &Path, file: &std::fs::File) -> Result<std::fs::Metadata> {
    let opened = file.metadata()?;
    if !opened.is_file() {
        return Err(Error::Corrupt(format!("{} is not a regular project file", path.display())));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let current = path.symlink_metadata()?;
        if opened.nlink() != 1 || (opened.dev(), opened.ino()) != (current.dev(), current.ino()) {
            return Err(Error::Invalid(format!("{} was replaced or has additional hard links", path.display())));
        }
    }
    Ok(opened)
}

fn reject_link(path: &Path) -> Result<()> {
    if path.is_symlink() {
        return Err(Error::Invalid(format!("{} must stay inside the project", path.display())));
    }
    Ok(())
}

/// Only create .vangogh and a direct child. Recursive directory creation
/// here would also replace a project that disappeared during an operation.
fn prepare_dir(dir: &Path) -> Result<()> {
    let meta = dir.parent().ok_or_else(|| Error::Invalid("missing metadata directory".into()))?;
    for path in [meta, dir] {
        reject_link(path)?;
        if !path.is_dir() {
            match std::fs::create_dir(path) {
                Ok(()) => {
                    #[cfg(unix)]
                    std::fs::File::open(path.parent().unwrap())?.sync_all()?;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && path.symlink_metadata()?.is_dir() => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
    Ok(())
}

/// The file's head, read from disk at its first touch in this process.
async fn head(slot: &mut Option<Head>, log: &Path) -> Result<Head> {
    if let Some(h) = slot {
        return Ok(h.clone());
    }
    let log = log.to_path_buf();
    let (records, end, generation) = blocking(move || read_log(&log)).await?;
    Ok(slot.insert(Head { base: 0, last: records.len() as u64, end, generation }).clone())
}

/// Whether an unterminated final fragment holds NUL bytes. A record never does (JSON forbids raw
/// control characters), so they are the zeros some file systems (FAT/exFAT, ext4 `data=writeback`)
/// show for an append whose size reached the disk before its data: a torn append, not damage.
fn zero_filled(fragment: &[u8]) -> bool {
    fragment.contains(&0)
}

/// A torn final append has no delimiter and ends inside a JSON token (or in zeros, see
/// [`zero_filled`]). Never skip a damaged complete record and apply later edits to a different base.
fn read_log(path: &Path) -> Result<(Vec<Vec<u8>>, LogEnd, Generation)> {
    let (bytes, generation) = Generation::read(path)?;
    let mut records = vec![];
    let mut end = LogEnd::Complete;
    for (i, line) in bytes.split_inclusive(|b| *b == b'\n').enumerate() {
        let raw = line.strip_suffix(b"\n").unwrap_or_else(|| {
            end = LogEnd::NeedsNewline;
            line
        });
        if raw.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let utf8 = std::str::from_utf8(raw);
        let json = serde_json::from_slice::<serde::de::IgnoredAny>(raw);
        if utf8.is_ok() && json.is_ok() {
            records.push(raw.to_vec());
        } else if matches!(end, LogEnd::NeedsNewline)
            && (zero_filled(raw) || (!utf8.is_err_and(|e| e.error_len().is_some()) && json.is_err_and(|e| e.is_eof())))
        {
            end = LogEnd::Torn { valid: bytes.len() - raw.len() };
        } else {
            return Err(Error::Corrupt(format!("Invalid journal record on line {} of {}", i + 1, path.display())));
        }
    }
    Ok((records, end, generation))
}

fn write_at(mut file: &std::fs::File, at: u64, bytes: &[u8]) -> io::Result<()> {
    file.seek(SeekFrom::Start(at))?;
    file.write_all(bytes)
}

/// Append lines and sync once: one batch, one fsync (group commit).
fn append_lines(path: &Path, records: &[Record], head: Head, pin: Option<Pin>) -> Result<Generation> {
    let Head { end, mut generation, .. } = head;
    prepare_dir(path.parent().unwrap())?;
    reject_link(path)?;
    let mut buf = Vec::with_capacity(records.iter().map(|r| r.data.len() + 1).sum());
    if matches!(end, LogEnd::NeedsNewline) {
        buf.push(b'\n');
    }
    for r in records {
        buf.extend_from_slice(&r.data);
        buf.push(b'\n');
    }
    // A handle opened to append can't shorten the file on Windows, so there each write seeks to the end.
    let f = match file_options().create(generation.empty()).write(true).append(cfg!(unix)).open(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(Error::JournalChanged),
        result => result?,
    };
    let mut before = generation.check(path, Some(&f))?;
    if let Some(pin) = pin {
        let pinned = path.with_extension("base");
        reject_link(&pinned)?;
        match pin {
            Pin::Bytes(bytes) => vangogh_io::stage_existing(&pinned, &bytes)?.commit(&pinned)?,
            Pin::Staged(staged) => staged.commit(&pinned)?,
        }
        generation.check(path, Some(&f))?;
    }
    // Make the new directory entry durable before appending. If the directory
    // sync fails, a retry still sees an empty log and cannot repeat a batch.
    #[cfg(unix)]
    if before == 0 {
        std::fs::File::open(path.parent().unwrap())?.sync_all()?;
    }
    // If recovery could not compact, appending a separator after invalid
    // bytes would manufacture a damaged interior line. Remove only the exact
    // unacknowledged fragment seen during load, never any whole record.
    let mut torn = vec![];
    if let LogEnd::Torn { valid } = end {
        let mut bytes = read_optional(path)?.unwrap_or_default();
        generation.trim(&bytes, valid)?;
        torn = bytes.split_off(valid);
        before = valid as u64;
        f.set_len(before)?;
    }
    let written = write_at(&f, before, &buf).and_then(|()| f.metadata()).and_then(|meta| f.sync_data().map(|()| meta));
    match written {
        Ok(meta) => generation.written(meta, before, &buf),
        Err(e) => {
            // A failed batch must never become a duplicate transaction on retry.
            if let Err(rollback) =
                f.set_len(before).and_then(|()| write_at(&f, before, &torn)).and_then(|()| f.sync_all())
            {
                return Err(Error::Unavailable(format!(
                    "append failed ({e}); preserving the journal for recovery ({rollback})"
                )));
            }
            Err(e.into())
        }
    }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| Error::Unavailable(format!("file task failed: {e}")))?
}

fn check_records(file: &str, last: u64, records: &[Record]) -> Result<()> {
    for (i, r) in records.iter().enumerate() {
        if r.lsn != last + 1 + i as u64 {
            return Err(Error::Conflict(format!(
                "{file}: record lsn {} out of sequence (expected {})",
                r.lsn,
                last + 1 + i as u64
            )));
        }
        if r.data.contains(&b'\n') {
            return Err(Error::Invalid(format!("{file}: a record must be one line")));
        }
    }
    Ok(())
}

fn check_snapshot(file: &str, base: u64, last: u64, lsn: u64) -> Result<()> {
    if lsn < base || lsn > last {
        return Err(Error::Conflict(format!(
            "{file}: snapshot lsn {lsn} outside the log (snapshot {base}, last record {last})"
        )));
    }
    Ok(())
}

fn open_optional(path: &Path) -> Result<Option<std::fs::File>> {
    reject_link(path)?;
    if let Some(dir) = path.parent() {
        reject_link(dir)?;
    }
    match open_regular(path) {
        Ok(file) => Ok(Some(file)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    let Some(mut file) = open_optional(path)? else { return Ok(None) };
    let mut data = Vec::new();
    file.read_to_end(&mut data)?;
    Ok(Some(data))
}

/// A normal autosave only needs the digest of the old snapshot. Hash it
/// incrementally while the replacement is staged, without retaining two files.
fn disk_revision(path: &Path) -> Result<String> {
    let Some(mut file) = open_optional(path)? else { return Ok("missing".into()) };
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut digest)?;
    Ok(format!("{:x}", digest.finalize()))
}

/// The replay base the first append after a snapshot pins: the snapshot, which must still be
/// revision `expected`. When its revision is known and settled (`revision`), the snapshot is
/// cloned beside the log (milliseconds on a copy-on-write file system) and its stamp checked
/// again: unchanged, the copy holds exactly those bytes. Otherwise the bytes are read and
/// compared, as before.
fn pin_base(revisions: &Revisions, file: &str, path: &Path, log: &Path, expected: &str) -> Result<Option<Pin>> {
    if let Some((revision, stamp)) = revisions.known(file, path)? {
        if revision != expected {
            return Err(Error::ExternalChange(revision));
        }
        prepare_dir(log.parent().unwrap())?;
        let copy = vangogh_io::stage_copy(path, &log.with_extension("base"))?;
        if Stamp::of(path)?.as_ref() == Some(&stamp) {
            return Ok(Some(Pin::Staged(copy)));
        }
    }
    Ok(checked_bytes(path, expected)?.map(Pin::Bytes))
}

/// Compare the exact bytes, even for same-size in-place writes. A missing snapshot
/// requires explicit permission to recreate, just like replacing a changed one.
fn checked_bytes(path: &Path, expected: &str) -> Result<Option<Vec<u8>>> {
    let bytes = read_optional(path)?;
    let revision = bytes.as_deref().map(crate::sha256_hex).unwrap_or_else(|| "missing".into());
    if revision != expected {
        return Err(Error::ExternalChange(revision));
    }
    Ok(bytes)
}

fn publish_immutable(path: &Path, bytes: &[u8], refresh: bool) -> Result<()> {
    let verify = || {
        let mut file = open_for_read(path, refresh)?;
        let corrupt = || Error::Corrupt(format!("{} has different contents from its digest", path.display()));
        if file.metadata()?.len() != bytes.len() as u64 {
            return Err(corrupt());
        }
        let mut buffer = [0u8; 16 * 1024];
        for expected in bytes.chunks(buffer.len()) {
            let actual = &mut buffer[..expected.len()];
            file.read_exact(actual)?;
            if actual != expected {
                return Err(corrupt());
            }
        }
        if file.read(&mut buffer)? != 0 {
            return Err(corrupt());
        }
        if refresh {
            mutable_metadata(path, &file)?;
            file.set_modified(std::time::SystemTime::now())?;
        }
        Ok(())
    };
    if path.try_exists()? {
        return verify();
    }
    prepare_dir(path.parent().unwrap())?;
    match vangogh_io::stage_existing(path, bytes)?.commit_new(path) {
        Ok(()) => Ok(()),
        Err(vangogh_io::IoError::Write { source, .. }) if source.kind() == std::io::ErrorKind::AlreadyExists => {
            verify()
        }
        Err(e) => Err(e.into()),
    }
}

impl FsStore {
    async fn read_state(&self, file: &str, bind_writer: bool) -> Result<Loaded> {
        let _held = self.layout.hold(file).await;
        let loc = self.locate(file).await?;
        let slot = self.slot(file);
        let mut slot = slot.lock().await;
        let base = slot.as_ref().map_or(0, |h| h.base);
        let (snap_path, log_path) =
            (layout::snapshot(&loc.project_dir, &loc.file_name), layout::oplog(&loc.meta_dir(), file));
        let (snapshot, (records, end, generation)) = blocking(move || {
            // A journal must replay against the file that was edited, even when
            // another program replaced the visible file before this process died.
            let log = read_log(&log_path)?;
            let base = log_path.with_extension("base");
            let dirty = !log.0.is_empty() || matches!(log.1, LogEnd::Torn { .. });
            let path = if dirty && base.try_exists()? { base } else { snap_path };
            let snapshot = read_optional(&path)?;
            Ok((snapshot, log))
        })
        .await?;
        let tail: Vec<Record> =
            records.into_iter().enumerate().map(|(i, data)| Record { lsn: base + 1 + i as u64, data }).collect();
        if bind_writer {
            *slot = Some(Head { base, last: base + tail.len() as u64, end, generation });
            // The editor's first edit checks this revision: have it settled before then.
            self.settle_later(file, layout::snapshot(&loc.project_dir, &loc.file_name));
        }
        let dropped = usize::from(matches!(end, LogEnd::Torn { .. }));
        Ok(Loaded { snapshot: snapshot.map(|data| Snapshot { lsn: base, data }), tail, dropped })
    }

    /// Make a snapshot the file's base: `source` written (or already staged) next to the file, the
    /// guard checked, then renamed into place and the log truncated. `revision` is the bytes'
    /// SHA-256 when the caller has it.
    async fn publish(
        &self,
        file: &str,
        lsn: u64,
        source: Source,
        revision: Option<String>,
        guard: Option<(&str, bool)>,
    ) -> Result<()> {
        let _held = self.layout.hold(file).await;
        let loc = self.writable(file).await?;
        let (path, log) = (layout::snapshot(&loc.project_dir, &loc.file_name), layout::oplog(&loc.meta_dir(), file));
        let slot = self.slot(file);
        let mut slot = slot.lock().await;
        let head = head(&mut slot, &log).await?;
        check_snapshot(file, head.base, head.last, lsn)?;
        let keep_from = (lsn - head.base) as usize; // log lines the snapshot covers
        let whole = lsn == head.last;
        let guard = guard.map(|(hash, backup)| (hash.to_owned(), backup));
        let (revisions, id, published) = (self.revisions.clone(), file.to_owned(), path.clone());
        let generation = blocking(move || {
            let base = log.with_extension("base");
            reject_link(log.parent().unwrap())?;
            reject_link(&log)?;
            reject_link(&base)?;
            if !whole && base.try_exists()? {
                return Err(Error::Invalid("a pinned journal requires a complete snapshot".into()));
            }
            let journal =
                if log.try_exists()? { Some(file_options().read(!whole).write(whole).open(&log)?) } else { None };
            head.generation.check(&log, journal.as_ref())?;
            let tail = if !whole && keep_from > 0 {
                // Prepare both replacements first. Never publish a snapshot
                // covering different bytes from the log we plan to shorten.
                let (records, _, source) = read_log(&log)?;
                if !head.generation.same_bytes(&source) {
                    return Err(Error::JournalChanged);
                }
                let mut rest = Vec::new();
                for r in records.iter().skip(keep_from) {
                    rest.extend_from_slice(r);
                    rest.push(b'\n');
                }
                Some((vangogh_io::stage_existing(&log, &rest)?, rest))
            } else {
                None
            };
            let (staged, data) = match source {
                Source::Bytes(data) => (vangogh_io::stage_existing(&path, &data)?, Some(data)),
                // Staged beside the file it replaces; the file was moved since: stage it there.
                Source::Staged(staged) if staged.path().parent() == path.parent() => (staged, None),
                Source::Staged(staged) => (vangogh_io::stage_copy(staged.path(), &path)?, None),
            };
            if let Some((expected, backup)) = guard {
                if !whole {
                    return Err(Error::Invalid("checked snapshots must cover the log".into()));
                }
                if backup && let Some(bytes) = checked_bytes(&path, &expected)? {
                    let recovery = loc.meta_dir().join("recovery");
                    reject_link(&recovery)?;
                    publish_immutable(&recovery.join(format!("{expected}.vangogh")), &bytes, false)?;
                }
                // A `stat` when the revision on disk is known and settled (see `revision`).
                let actual = revisions.current(&id, &path)?;
                if actual != expected {
                    // A crash after the rename but before log truncation leaves
                    // exactly the replayed bytes on disk. No other version exists.
                    let ours = match (&revision, &data) {
                        (Some(revision), _) => revision.clone(),
                        (None, Some(data)) => crate::sha256_hex(data),
                        (None, None) => disk_revision(staged.path())?,
                    };
                    if backup || actual != ours {
                        return Err(Error::ExternalChange(actual));
                    }
                    let latest = disk_revision(&path)?;
                    if latest != actual {
                        return Err(Error::ExternalChange(latest));
                    }
                }
            }
            head.generation.check(&log, journal.as_ref())?;
            staged.commit(&path)?;
            head.generation.check(&log, journal.as_ref())?;
            if whole {
                // Today's truncation (to an empty file): the snapshot covers the whole log.
                if let Some(journal) = journal {
                    journal.set_len(0)?;
                    journal.sync_all()?;
                }
                let _ = std::fs::remove_file(base);
                Ok(Generation::default())
            } else if let Some((staged, rest)) = tail {
                drop(journal); // Windows doesn't replace a file that is open
                staged.commit(&log)?;
                Generation::default().written(log.symlink_metadata()?, 0, &rest)
            } else {
                Ok(head.generation)
            }
        })
        .await?;
        let end = if !whole && keep_from == 0 { head.end } else { LogEnd::Complete };
        *slot = Some(Head { base: lsn, last: head.last, end, generation });
        self.settle_later(file, published);
        Ok(())
    }

    /// Hash the file off every lock once its stamp is settled, so the next check under the
    /// editor's lock (the first edit's, the next save's) is a `stat` (see `revision`).
    fn settle_later(&self, file: &str, path: PathBuf) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let (revisions, file) = (self.revisions.clone(), file.to_owned());
        tokio::spawn(async move {
            let wait = match Stamp::of(&path) {
                Ok(Some(stamp)) => stamp.unsettled_for(),
                _ => return,
            };
            tokio::time::sleep(wait + Duration::from_millis(5)).await;
            if let Err(e) = blocking(move || revisions.hash(&file, &path)).await {
                tracing::debug!("could not hash a saved design ahead of its next check: {e}");
            }
        });
    }
}

#[async_trait]
impl DocStore for FsStore {
    async fn snapshot_revision(&self, file: &str) -> Result<String> {
        let path = {
            let _held = self.layout.hold(file).await;
            let loc = self.locate(file).await?;
            layout::snapshot(&loc.project_dir, &loc.file_name)
        };
        // Reading the file needs no hold: an open handle reads the same bytes if it is moved.
        let (revisions, file) = (self.revisions.clone(), file.to_owned());
        blocking(move || revisions.current(&file, &path)).await
    }

    async fn load(&self, file: &str) -> Result<Loaded> {
        self.read_state(file, true).await
    }

    async fn inspect(&self, file: &str) -> Result<Loaded> {
        self.read_state(file, false).await
    }

    async fn append_checked(&self, file: &str, records: Vec<Record>, base: Option<&str>) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let _held = self.layout.hold(file).await;
        let loc = self.writable(file).await?;
        let path = layout::snapshot(&loc.project_dir, &loc.file_name);
        let log = layout::oplog(&loc.meta_dir(), file);
        let slot = self.slot(file);
        let mut slot = slot.lock().await;
        let head = head(&mut slot, &log).await?;
        check_records(file, head.last, &records)?;
        let last = records.last().map(|r| r.lsn).unwrap_or(head.last);
        let expected = base.map(str::to_owned);
        let base = head.base;
        let (revisions, id) = (self.revisions.clone(), file.to_owned());
        let generation = blocking(move || {
            let pin = if let Some(expected) = expected {
                if head.base != head.last {
                    return Err(Error::Conflict("a recovery log is already active".into()));
                }
                pin_base(&revisions, &id, &path, &log, &expected)?
            } else {
                None
            };
            append_lines(&log, &records, head, pin)
        })
        .await?;
        *slot = Some(Head { base, last, end: LogEnd::Complete, generation });
        Ok(())
    }

    async fn put_snapshot_checked(&self, file: &str, snapshot: Snapshot, guard: Option<(&str, bool)>) -> Result<()> {
        self.publish(file, snapshot.lsn, Source::Bytes(snapshot.data), None, guard).await
    }

    async fn stage_snapshot(&self, file: &str, data: Vec<u8>, revision: String) -> Result<StagedSnapshot> {
        let loc = self.writable(file).await?;
        let path = layout::snapshot(&loc.project_dir, &loc.file_name);
        let staged = blocking(move || Ok(vangogh_io::stage_existing(&path, &data)?)).await?;
        Ok(StagedSnapshot { revision, form: StagedForm::File(staged) })
    }

    async fn put_staged(
        &self,
        file: &str,
        lsn: u64,
        staged: StagedSnapshot,
        guard: Option<(&str, bool)>,
    ) -> Result<()> {
        let source = match staged.form {
            StagedForm::File(staged) => Source::Staged(staged),
            StagedForm::Bytes(data) => Source::Bytes(data),
        };
        self.publish(file, lsn, source, Some(staged.revision), guard).await
    }

    async fn session_counter(&self, file: &str) -> Result<Option<u32>> {
        let path = layout::session_counter(&self.locate(file).await?.meta_dir(), file);
        blocking(move || match read_optional(&path)? {
            Some(bytes) => match serde_json::from_slice::<SessionCounter>(&bytes) {
                Ok(c) => Ok(Some(c.next_session)),
                Err(e) => Err(Error::Corrupt(format!("{}: {e}", path.display()))),
            },
            None => Ok(None),
        })
        .await
    }

    async fn set_session_counter(&self, file: &str, next_session: u32) -> Result<()> {
        let _held = self.layout.hold(file).await;
        let path = layout::session_counter(&self.writable(file).await?.meta_dir(), file);
        blocking(move || {
            prepare_dir(path.parent().unwrap())?;
            reject_link(&path)?;
            let bytes = serde_json::to_vec(&SessionCounter { next_session }).expect("serializes");
            Ok(vangogh_io::stage_existing(&path, &bytes)?.commit(&path)?)
        })
        .await
    }

    async fn purge(&self, file: &str) -> Result<()> {
        self.revisions.forget(file);
        let _held = self.layout.hold(file).await;
        let loc = self.writable(file).await?;
        let meta = loc.meta_dir();
        let paths = [
            layout::snapshot(&loc.project_dir, &loc.file_name),
            layout::oplog(&meta, file),
            layout::session_counter(&meta, file),
            layout::oplog(&meta, file).with_extension("base"),
        ];
        let slot = self.slot(file);
        let mut slot = slot.lock().await;
        blocking(move || {
            for p in paths {
                reject_link(p.parent().unwrap())?;
                match std::fs::remove_file(&p) {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                    _ => {}
                }
            }
            Ok(())
        })
        .await?;
        *slot = None;
        Ok(())
    }
}
