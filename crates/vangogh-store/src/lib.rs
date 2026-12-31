//! Local project persistence. [`fs::FsStore`] stores document snapshots, operation
//! logs and editing session counters through [`DocStore`], and images through [`BlobStore`].
//! The server resolves the current folder and filename through [`fs::FsLayout`].

pub mod fs;

use async_trait::async_trait;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("not found: {0}")]
    NotFound(String),
    /// The write conflicts with the log sequence. Nothing was written.
    #[error("conflict: {0}")]
    Conflict(String),
    /// An independent program changed the visible snapshot. Keep the open document and log.
    #[error("the design changed on disk. Resolve the file conflict before saving")]
    ExternalChange(String),
    /// An external journal edit cannot establish a newer usable document.
    /// Keep the open design available while the original log is recovered.
    #[error(
        "The edit journal changed on disk. Keep the design open and save a local copy. Restore the original journal before retrying."
    )]
    JournalChanged,
    /// A file operation failed.
    #[error("storage unavailable: {0}")]
    Unavailable(String),
    /// Stored data that can't be read back as written.
    #[error("corrupt data: {0}")]
    Corrupt(String),
    /// A caller error (an invalid id or hash).
    #[error("invalid: {0}")]
    Invalid(String),
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        match e.kind() {
            std::io::ErrorKind::NotFound => Error::NotFound(e.to_string()),
            _ => Error::Unavailable(e.to_string()),
        }
    }
}

impl From<vangogh_io::IoError> for Error {
    fn from(e: vangogh_io::IoError) -> Error {
        Error::Unavailable(e.to_string())
    }
}

/// One op-log record: a log sequence number (+1 per record, never reused for a file) and the
/// record's bytes (one JSON value, without a line break).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub lsn: u64,
    pub data: Vec<u8>,
}

impl Record {
    pub fn new(lsn: u64, data: impl Into<Vec<u8>>) -> Record {
        Record { lsn, data: data.into() }
    }
}

/// A file's document as of `lsn`: it includes every record up to `lsn`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub lsn: u64,
    pub data: Vec<u8>,
}

/// A snapshot's bytes prepared by [`DocStore::stage_snapshot`] for [`DocStore::put_staged`].
#[derive(Debug)]
pub struct StagedSnapshot {
    revision: String,
    form: StagedForm,
}

#[derive(Debug)]
enum StagedForm {
    /// Kept in memory, for a store that has nothing to prepare.
    Bytes(Vec<u8>),
    /// Written and synced next to the file (`fs`).
    File(vangogh_io::Staged),
}

impl StagedSnapshot {
    /// The SHA-256 of its bytes.
    pub fn revision(&self) -> &str {
        &self.revision
    }
}

/// What [`DocStore::load`] read.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Loaded {
    /// The latest snapshot; `None` for a file that has none yet.
    pub snapshot: Option<Snapshot>,
    /// Every record after the snapshot, in lsn order, contiguous from `snapshot.lsn + 1` (or 1).
    pub tail: Vec<Record>,
    /// A final append torn mid-token is skipped. A bad complete record fails
    /// the load and leaves the journal intact for recovery.
    pub dropped: usize,
}

impl Loaded {
    /// The lsn the next append must start at.
    pub fn next_lsn(&self) -> u64 {
        self.tail.last().map(|r| r.lsn).or(self.snapshot.as_ref().map(|s| s.lsn)).unwrap_or(0) + 1
    }
}

/// A design file's durable state. Each file has one writer. Different files can be written concurrently.
///
/// Lsns: a file's log starts at 1 and rises by exactly 1 per record. [`DocStore::append`]
/// refuses a batch that doesn't start right after the last stored record (`Conflict`), so a
/// stale or doubled writer can't interleave. Sequence numbers live in memory. After a
/// restart the snapshot is numbered 0 and the remaining log lines start at 1.
#[async_trait]
pub trait DocStore: Send + Sync {
    /// The file's latest snapshot and the records after it.
    async fn load(&self, file: &str) -> Result<Loaded>;

    /// A read-only preview. Stores that bind a writer to the loaded log
    /// must leave that writer's expected generation untouched.
    async fn inspect(&self, file: &str) -> Result<Loaded> {
        self.load(file).await
    }

    /// Revision of the visible design, independent of any private replay base.
    async fn snapshot_revision(&self, file: &str) -> Result<String>;

    /// Append a contiguous batch of records and sync them to disk before returning success.
    async fn append(&self, file: &str, records: Vec<Record>) -> Result<()> {
        self.append_checked(file, records, None).await
    }

    /// Pin the recovery base on the first append, refusing a changed base.
    async fn append_checked(&self, file: &str, records: Vec<Record>, base: Option<&str>) -> Result<()>;

    /// Make `snapshot` the file's base. Its lsn must be at least the current snapshot's and at
    /// most the last appended record's. Records up to it are dropped once the snapshot is
    /// durable; later records are kept.
    async fn put_snapshot(&self, file: &str, snapshot: Snapshot) -> Result<()> {
        self.put_snapshot_checked(file, snapshot, None).await
    }

    /// Check the disk revision immediately before publishing a staged snapshot.
    /// The second field requests a durable backup of the approved external revision.
    async fn put_snapshot_checked(&self, file: &str, snapshot: Snapshot, guard: Option<(&str, bool)>) -> Result<()>;

    /// Do the slow part of a snapshot ahead of [`DocStore::put_staged`]: the local store writes
    /// and syncs the bytes next to the file. It takes none of the file's locks, so an editor can
    /// stage a large file without holding up its writes, then publish it in a moment. `revision`
    /// is the bytes' SHA-256.
    async fn stage_snapshot(&self, _file: &str, data: Vec<u8>, revision: String) -> Result<StagedSnapshot> {
        Ok(StagedSnapshot { revision, form: StagedForm::Bytes(data) })
    }

    /// [`DocStore::put_snapshot_checked`] for a snapshot staged by this store.
    async fn put_staged(
        &self,
        file: &str,
        lsn: u64,
        staged: StagedSnapshot,
        guard: Option<(&str, bool)>,
    ) -> Result<()> {
        match staged.form {
            StagedForm::Bytes(data) => self.put_snapshot_checked(file, Snapshot { lsn, data }, guard).await,
            StagedForm::File(_) => Err(Error::Invalid("the snapshot was staged by another store".into())),
        }
    }

    /// The file's session counter: no editing session at or above it was handed out.
    async fn session_counter(&self, file: &str) -> Result<Option<u32>>;

    async fn set_session_counter(&self, file: &str, next_session: u32) -> Result<()>;

    /// Forget the file's snapshot, op log and session counter: the file was deleted for good.
    /// (Local trash and purge stay the project folder's business: a trashed file is no longer in
    /// the index `fs` resolves through.)
    async fn purge(&self, file: &str) -> Result<()>;
}

/// An image in a project's blob store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlobMeta {
    /// SHA-256 of the bytes, 64 lowercase hex characters.
    pub hash: String,
    pub size: u64,
    /// When it was stored (Unix ms); the GC's grace period counts from here.
    pub stored_at: i64,
}

/// A project's images, content-addressed: a hash always means the same bytes, stored once per
/// project however often it is used. Reference counting (what may be deleted) is the caller's.
#[async_trait]
pub trait BlobStore: Send + Sync {
    /// Store `bytes` (once) and return their hash.
    async fn put(&self, project: &str, bytes: Vec<u8>) -> Result<String>;

    /// A fresh upload needs the full grace period before its first placement,
    /// even when its bytes are already present. Inventory scans use `put`.
    async fn put_upload(&self, project: &str, bytes: Vec<u8>) -> Result<String> {
        self.put(project, bytes).await
    }

    async fn get(&self, project: &str, hash: &str) -> Result<Option<Vec<u8>>>;
    async fn exists(&self, project: &str, hash: &str) -> Result<bool>;
    /// Every blob of the project, by hash.
    async fn list(&self, project: &str) -> Result<Vec<BlobMeta>>;
    /// Delete a blob; deleting one that isn't there is not an error.
    async fn delete(&self, project: &str, hash: &str) -> Result<()>;
}

pub use vangogh_io::sha256_hex;

/// A blob hash: 64 lowercase hex characters (never a path).
pub fn is_blob_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub(crate) fn check_hash(hash: &str) -> Result<()> {
    if is_blob_hash(hash) { Ok(()) } else { Err(Error::Invalid(format!("{hash:?} is not a SHA-256 hash"))) }
}
