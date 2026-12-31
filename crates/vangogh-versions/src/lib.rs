//! Version history of a vanGogh project, kept in a git repository private to the project:
//! `<project>/.vangogh/versions.git` (bare), written with [`gix`] — no `git` binary, never the
//! user's own repository, never driven by the AI agent (only the server calls this crate).
//!
//! - [`Versions::commit`] records a version of some design files (canonical JSON, see
//!   [`canonical_json`]) plus the images they reference; a commit that changes nothing is skipped.
//! - [`Versions::list`], [`Versions::read`], [`Versions::read_image`], [`Versions::diff`] browse it.
//! - Named versions are git tags ([`Versions::create_tag`], rename, delete).
//! - [`Versions::purge`] removes a version so its unique content is unrecoverable from the repo.
//!
//! The README has the storage layout, the guarantees and the integration plan.

mod canonical;
mod chunk;
mod gc;
mod images;
mod lock;
mod meta;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use gix::ObjectId;
use gix::bstr::{BString, ByteSlice};
use gix::objs::tree::{Entry, EntryKind, EntryMode};
use gix::refs::Target;
use gix::refs::transaction::{Change as RefChange, LogChange, PreviousValue, RefEdit, RefLog};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use ts_rs::TS;

pub use canonical::{canonical_json, canonical_streamed, canonical_value, erased};
pub use gc::{GcReport, PurgeReport};
pub use images::unavailable_images;
pub use meta::{CheckpointReason, CommitMeta, Person, VersionKind};

/// The repository's directory inside a project's `.vangogh/`.
pub const REPO_DIR: &str = "versions.git";
/// The writer lock file inside a project's `.vangogh/`.
pub const LOCK_FILE: &str = "versions.lock";
/// The branch that holds the history.
pub const MAIN: &str = "refs/heads/main";
const TAGS: &str = "refs/tags/";
const FILES: &str = "files";
const CONTENT: &str = "content";
const IMAGES: &str = "images";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("not valid JSON: {0}")]
    InvalidJson(String),
    #[error("invalid file path {0:?} (relative, `/`-separated, no empty, `.` or `..` parts)")]
    InvalidPath(String),
    #[error("no version {0}")]
    UnknownVersion(String),
    #[error("no named version {0}")]
    UnknownTag(String),
    #[error("invalid name: {0}")]
    InvalidName(String),
    #[error("history changed while writing (another writer?); try again")]
    Conflict,
    #[error("git: {0}")]
    Git(String),
    #[error("{path}: {source}")]
    Io { path: String, source: std::io::Error },
}

impl Error {
    pub(crate) fn io(path: &Path, source: std::io::Error) -> Error {
        Error::Io { path: path.display().to_string(), source }
    }
}

pub(crate) fn git(e: impl std::fmt::Display) -> Error {
    Error::Git(e.to_string())
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A version: the id of its git commit (40 lowercase hex characters).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct VersionId(pub String);

impl VersionId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub(crate) fn from_oid(id: ObjectId) -> VersionId {
        VersionId(id.to_string())
    }
    pub(crate) fn oid(&self) -> Result<ObjectId> {
        ObjectId::from_hex(self.0.as_bytes()).map_err(|_| Error::UnknownVersion(self.0.clone()))
    }
}

impl std::fmt::Display for VersionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// One change in a [`Versions::commit`].
#[derive(Debug, Clone)]
pub enum Change {
    /// A design file (JSON, e.g. a `.vangogh` file's bytes): stored canonically, with every image it
    /// references (each 64-hex run that the commit's image loader resolves to matching bytes).
    Design { path: String, json: Vec<u8> },
    /// A design file already in canonical form ([`canonical_streamed`]): stored as given, so a
    /// large file is not parsed into memory again.
    CanonicalDesign { path: String, canonical: Vec<u8> },
    /// Any other file, stored byte for byte (no images).
    Raw { path: String, bytes: Vec<u8> },
    /// The file no longer exists (deleted, or renamed away: a rename is `Remove` + `Design`).
    Remove { path: String },
}

impl Change {
    pub fn design(path: impl Into<String>, json: impl Into<Vec<u8>>) -> Change {
        Change::Design { path: path.into(), json: json.into() }
    }
    /// `canonical` must be canonical bytes ([`canonical_streamed`] or [`canonical_value`]).
    pub fn canonical_design(path: impl Into<String>, canonical: Vec<u8>) -> Change {
        Change::CanonicalDesign { path: path.into(), canonical }
    }
    pub fn raw(path: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Change {
        Change::Raw { path: path.into(), bytes: bytes.into() }
    }
    pub fn remove(path: impl Into<String>) -> Change {
        Change::Remove { path: path.into() }
    }
}

/// What [`Versions::commit`] did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CommitOutcome {
    /// A new version.
    Created { version: Box<VersionInfo>, missing_images: Vec<String> },
    /// The files are the same as in the latest version: nothing was recorded.
    Unchanged,
}

/// How a file differs between two versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ChangeKind {
    Added,
    Modified,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileChange {
    pub path: String,
    pub change: ChangeKind,
}

/// A version as the Versions panel lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct VersionInfo {
    pub id: VersionId,
    pub parent: Option<VersionId>,
    /// Seconds since the Unix epoch.
    #[ts(type = "number")]
    pub time: i64,
    pub kind: VersionKind,
    pub summary: String,
    pub author: Person,
    pub co_authors: Vec<Person>,
    /// The files this version changed (vs. its parent).
    pub changes: Vec<FileChange>,
    /// Named versions pointing here.
    pub tags: Vec<NamedVersion>,
}

/// A named version ("Before client review"): a git tag `refs/tags/<id>` on a version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NamedVersion {
    /// Stable id (the tag's ref name); renaming keeps it.
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: VersionId,
    pub author: Person,
    /// When it was named or last renamed (seconds since the Unix epoch).
    #[ts(type = "number")]
    pub time: i64,
}

/// A page of [`Versions::list`].
#[derive(Debug, Clone, Default)]
pub struct ListQuery {
    /// Only versions that changed this file.
    pub file: Option<String>,
    /// At most this many (0 = 50).
    pub limit: usize,
    /// Continue after this version (the previous page's `next`).
    pub after: Option<VersionId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "VersionPage")]
pub struct Page {
    /// Newest first.
    pub versions: Vec<VersionInfo>,
    /// Pass as [`ListQuery::after`] for the next page; `None` = this was the last.
    pub next: Option<VersionId>,
}

/// A project's version history. `Send + Sync`; every method takes the locks it needs.
pub struct Versions {
    git_dir: PathBuf,
    lock_path: PathBuf,
    repo: RwLock<gix::ThreadSafeRepository>,
}

impl Versions {
    /// Open the history of the project whose metadata folder is `meta_dir` (`<project>/.vangogh`),
    /// creating `versions.git` on first use.
    pub fn open(meta_dir: &Path) -> Result<Versions> {
        std::fs::create_dir_all(meta_dir).map_err(|e| Error::io(meta_dir, e))?;
        let git_dir = meta_dir.join(REPO_DIR);
        let lock_path = meta_dir.join(LOCK_FILE);
        if !git_dir.join("HEAD").exists() {
            let _w = lock::exclusive(&lock_path)?;
            if !git_dir.join("HEAD").exists() {
                init(meta_dir, &git_dir)?;
            }
        }
        let repo = open_repo(&git_dir)?;
        Ok(Versions { git_dir, lock_path, repo: RwLock::new(repo) })
    }

    /// The repository's directory.
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    fn local(&self) -> gix::Repository {
        self.repo.read().unwrap_or_else(|e| e.into_inner()).to_thread_local()
    }

    /// The latest version, if any.
    pub fn head(&self) -> Result<Option<VersionId>> {
        let _r = lock::shared(&self.lock_path)?;
        Ok(head(&self.local())?.map(VersionId::from_oid))
    }

    /// Record a version. `load_image(hash)` returns the bytes of a project image (from
    /// `.vangogh/blobs/<hash>`) for a design file's references the history doesn't hold yet; hashes
    /// it can't resolve (or whose bytes don't hash to them) are reported in `missing_images`.
    pub fn commit(
        &self,
        changes: &[Change],
        meta: &CommitMeta,
        load_image: impl Fn(&str) -> Option<Vec<u8>>,
    ) -> Result<CommitOutcome> {
        let _w = lock::exclusive(&self.lock_path)?;
        gc::clear_stale(&self.git_dir)?;
        let repo = self.local();
        let mut w = Writer { repo: &repo, new: Vec::new() };
        let parent = head(&repo)?;
        let mut files = match parent {
            Some(p) => w.files_of_commit(p)?,
            None => BTreeMap::new(),
        };
        let mut known_images: Option<HashMap<String, ObjectId>> = None;
        let mut missing = Vec::new();
        for change in changes {
            match change {
                Change::Remove { path } => {
                    files.remove(&encode_path(path)?);
                }
                Change::Raw { path, bytes } => {
                    let name = encode_path(path)?;
                    let tree = w.file_tree(bytes, &BTreeMap::new())?;
                    files.insert(name, tree);
                }
                Change::Design { .. } | Change::CanonicalDesign { .. } => {
                    let parsed;
                    let (name, canonical): (_, &[u8]) = match change {
                        Change::Design { path, json } => {
                            parsed = canonical_json(json)?;
                            (encode_path(path)?, &parsed)
                        }
                        Change::CanonicalDesign { path, canonical } => (encode_path(path)?, canonical),
                        _ => unreachable!("matched above"),
                    };
                    let mut images = BTreeMap::new();
                    for hash in image_hashes_in(canonical) {
                        if known_images.is_none() {
                            known_images = Some(w.all_images(&files)?);
                        }
                        let known = known_images.as_mut().expect("just filled");
                        if let Some(oid) = known.get(&hash) {
                            images.insert(hash, *oid);
                        } else if let Some(bytes) = load_image(&hash).filter(|b| sha256_hex(b) == hash) {
                            let oid = w.blob(&bytes)?;
                            known.insert(hash.clone(), oid);
                            images.insert(hash, oid);
                        } else {
                            missing.push(hash);
                        }
                    }
                    let tree = w.file_tree(canonical, &images)?;
                    files.insert(name, tree);
                }
            }
        }
        let files_tree = w.tree(files.iter().map(|(n, id)| tree_entry(n.as_bstr(), *id)).collect())?;
        let root = w.tree(vec![tree_entry(FILES.into(), files_tree)])?;
        if let Some(p) = parent
            && commit_of(&repo, p)?.tree == root
        {
            return Ok(CommitOutcome::Unchanged);
        }
        let time = meta.time.unwrap_or_else(now);
        let commit = gix::objs::Commit {
            tree: root,
            parents: parent.into_iter().collect(),
            author: signature(&meta.author.sanitized(), time),
            committer: signature(&vangogh_committer(), time),
            encoding: None,
            message: meta::encode_message(meta).into(),
            extra_headers: Vec::new(),
        };
        let id = w.object(&commit)?;
        w.sync_new_objects(&self.git_dir)?;
        update_ref(&repo, MAIN, parent, Some(id), "commit")?;
        sync_ref(&self.git_dir, MAIN)?;
        let info = version_info(&repo, id, &HashMap::new())?;
        Ok(CommitOutcome::Created { version: Box::new(info), missing_images: missing })
    }

    /// Versions, newest first, optionally only those that changed `query.file`.
    pub fn list(&self, query: &ListQuery) -> Result<Page> {
        let _r = lock::shared(&self.lock_path)?;
        let repo = self.local();
        let limit = if query.limit == 0 { 50 } else { query.limit };
        let file = query.file.as_deref().map(encode_path).transpose()?;
        let mut cursor = match &query.after {
            Some(after) => commit_of(&repo, resolve(&repo, after)?)?.parents.first().copied(),
            None => head(&repo)?,
        };
        let tags = tags_by_commit(&repo)?;
        let mut out: Vec<VersionInfo> = Vec::new();
        while let Some(id) = cursor {
            let c = commit_of(&repo, id)?;
            cursor = c.parents.first().copied();
            if let Some(name) = &file {
                let mine = files_of_tree(&repo, c.tree)?.get(name).copied();
                let before = match c.parents.first() {
                    Some(p) => files_of_tree(&repo, commit_of(&repo, *p)?.tree)?.get(name).copied(),
                    None => None,
                };
                if mine == before {
                    continue;
                }
            }
            if out.len() == limit {
                let next = out.last().map(|v| v.id.clone());
                return Ok(Page { versions: out, next });
            }
            out.push(version_info(&repo, id, &tags)?);
        }
        Ok(Page { versions: out, next: None })
    }

    /// One version's details.
    pub fn get(&self, version: &VersionId) -> Result<VersionInfo> {
        let _r = lock::shared(&self.lock_path)?;
        let repo = self.local();
        let id = resolve(&repo, version)?;
        version_info(&repo, id, &tags_by_commit(&repo)?)
    }

    /// The files in a version.
    pub fn files(&self, version: &VersionId) -> Result<Vec<String>> {
        let _r = lock::shared(&self.lock_path)?;
        let repo = self.local();
        let id = resolve(&repo, version)?;
        files_of_tree(&repo, commit_of(&repo, id)?.tree)?.keys().map(decode_path).collect()
    }

    /// A file's bytes in a version (a design file's canonical JSON), or `None` if the version
    /// doesn't have it.
    pub fn read(&self, version: &VersionId, path: &str) -> Result<Option<Vec<u8>>> {
        let _r = lock::shared(&self.lock_path)?;
        let repo = self.local();
        let Some(file) = file_tree_at(&repo, version, path)? else { return Ok(None) };
        let parts = tree_entries(&repo, file)?;
        let Some((_, content)) = parts.get(CONTENT.as_bytes()) else { return Ok(Some(Vec::new())) };
        let mut out = Vec::new();
        concat_tree(&repo, *content, &mut out)?;
        Ok(Some(out))
    }

    /// The image hashes a design file had in a version.
    pub fn images(&self, version: &VersionId, path: &str) -> Result<Vec<String>> {
        let _r = lock::shared(&self.lock_path)?;
        let repo = self.local();
        let Some(file) = file_tree_at(&repo, version, path)? else { return Ok(Vec::new()) };
        Ok(match tree_entries(&repo, file)?.get(IMAGES.as_bytes()) {
            Some((_, images)) => tree_entries(&repo, *images)?.keys().map(|k| k.to_str_lossy().into_owned()).collect(),
            None => Vec::new(),
        })
    }

    /// An image's bytes as a design file had it in a version (restore writes it back to
    /// `.vangogh/blobs/` if it is gone).
    pub fn read_image(&self, version: &VersionId, path: &str, hash: &str) -> Result<Option<Vec<u8>>> {
        let _r = lock::shared(&self.lock_path)?;
        let repo = self.local();
        let Some(file) = file_tree_at(&repo, version, path)? else { return Ok(None) };
        let Some((_, images)) = tree_entries(&repo, file)?.get(IMAGES.as_bytes()).copied() else { return Ok(None) };
        match tree_entries(&repo, images)?.get(hash.as_bytes()) {
            Some((_, blob)) => Ok(Some(repo.find_object(*blob).map_err(git)?.data.clone())),
            None => Ok(None),
        }
    }

    /// Which files differ between `from` (`None` = before the first version) and `to`.
    pub fn diff(&self, from: Option<&VersionId>, to: &VersionId) -> Result<Vec<FileChange>> {
        let _r = lock::shared(&self.lock_path)?;
        let repo = self.local();
        let a = match from {
            Some(v) => files_of_tree(&repo, commit_of(&repo, resolve(&repo, v)?)?.tree)?,
            None => BTreeMap::new(),
        };
        let b = files_of_tree(&repo, commit_of(&repo, resolve(&repo, to)?)?.tree)?;
        diff_files(&a, &b)
    }

    /// Named versions, newest first.
    pub fn tags(&self) -> Result<Vec<NamedVersion>> {
        let _r = lock::shared(&self.lock_path)?;
        let mut all: Vec<NamedVersion> = tags_by_commit(&self.local())?.into_values().flatten().collect();
        all.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| a.id.cmp(&b.id)));
        Ok(all)
    }

    /// Name a version.
    pub fn create_tag(
        &self,
        version: &VersionId,
        name: &str,
        description: &str,
        author: &Person,
    ) -> Result<NamedVersion> {
        let _w = lock::exclusive(&self.lock_path)?;
        gc::clear_stale(&self.git_dir)?;
        let repo = self.local();
        let target = resolve(&repo, version)?;
        let id = new_tag_id(name);
        let (oid, named) = write_tag(&repo, &self.git_dir, &id, target, name, description, author, now())?;
        update_ref(&repo, &format!("{TAGS}{id}"), None, Some(oid), "tag")?;
        sync_ref(&self.git_dir, &format!("{TAGS}{id}"))?;
        Ok(named)
    }

    /// Rename a named version (and optionally change its description). Its id stays.
    pub fn rename_tag(&self, id: &str, name: &str, description: Option<&str>, author: &Person) -> Result<NamedVersion> {
        let _w = lock::exclusive(&self.lock_path)?;
        gc::clear_stale(&self.git_dir)?;
        let repo = self.local();
        let (tag_oid, old) = find_tag(&repo, id)?;
        let description = description.unwrap_or(&old.description).to_owned();
        let target = old.version.oid()?;
        let (new_oid, named) = write_tag(&repo, &self.git_dir, id, target, name, &description, author, now())?;
        update_ref(&repo, &format!("{TAGS}{id}"), Some(tag_oid), Some(new_oid), "rename tag")?;
        sync_ref(&self.git_dir, &format!("{TAGS}{id}"))?;
        Ok(named)
    }

    /// Remove a name (the version itself stays).
    pub fn delete_tag(&self, id: &str) -> Result<()> {
        let _w = lock::exclusive(&self.lock_path)?;
        gc::clear_stale(&self.git_dir)?;
        let repo = self.local();
        let (tag_oid, _) = find_tag(&repo, id)?;
        update_ref(&repo, &format!("{TAGS}{id}"), Some(tag_oid), None, "delete tag")
    }

    /// Delete everything unreachable from the history (objects of interrupted commits, old
    /// names, purged versions) and unpack any packs.
    pub fn gc(&self) -> Result<GcReport> {
        let _w = lock::exclusive(&self.lock_path)?;
        gc::clear_stale(&self.git_dir)?;
        let mut repo = self.repo.write().unwrap_or_else(|e| e.into_inner());
        let report = gc::collect(&repo.to_thread_local(), &self.git_dir);
        *repo = open_repo(&self.git_dir)?;
        report
    }

    /// Remove a version from the history for good: later versions are rewritten onto its parent
    /// (their ids change: see [`PurgeReport::rewritten`]), names on it are deleted, and every
    /// object only it used is deleted from disk (loose and packed). See the README's
    /// "Purge guarantees" for what this does and doesn't cover.
    pub fn purge(&self, version: &VersionId) -> Result<PurgeReport> {
        let _w = lock::exclusive(&self.lock_path)?;
        gc::clear_stale(&self.git_dir)?;
        let mut repo = self.repo.write().unwrap_or_else(|e| e.into_inner());
        let report = gc::purge(&repo.to_thread_local(), &self.git_dir, version);
        *repo = open_repo(&self.git_dir)?;
        report
    }
}

// ---------------------------------------------------------------------------------------------
// Repository plumbing

fn init(meta_dir: &Path, git_dir: &Path) -> Result<()> {
    // Build it next door and rename it into place, so a crash never leaves a half-made repo.
    let prefix = format!("{REPO_DIR}.init-");
    if let Ok(entries) = std::fs::read_dir(meta_dir) {
        for e in entries.flatten() {
            if e.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    let tmp = meta_dir.join(format!("{prefix}{}", std::process::id()));
    gix::ThreadSafeRepository::init_opts(
        &tmp,
        gix::create::Kind::Bare,
        gix::create::Options::default(),
        gix::open::Options::isolated(),
    )
    .map_err(git)?;
    let w = |p: &Path, s: &str| std::fs::write(p, s).map_err(|e| Error::io(p, e));
    w(&tmp.join("HEAD"), &format!("ref: {MAIN}\n"))?;
    w(&tmp.join("description"), "vanGogh's version history of this project. Written by vanGogh only.\n")?;
    let hooks = tmp.join("hooks");
    if hooks.exists() {
        std::fs::remove_dir_all(&hooks).map_err(|e| Error::io(&hooks, e))?;
    }
    if git_dir.exists() {
        // A directory without HEAD is not a repository vanGogh made; replace it.
        std::fs::remove_dir_all(git_dir).map_err(|e| Error::io(git_dir, e))?;
    }
    // Durable before it becomes the repository: after a power loss `HEAD` and `config` are whole,
    // or the repository isn't there and is made again.
    sync_tree(&tmp)?;
    std::fs::rename(&tmp, git_dir).map_err(|e| Error::io(git_dir, e))?;
    sync_dir(meta_dir)
}

/// Flush every file and folder under `dir` (a freshly made repository: a few small entries).
fn sync_tree(dir: &Path) -> Result<()> {
    for e in std::fs::read_dir(dir).map_err(|e| Error::io(dir, e))? {
        let path = e.map_err(|e| Error::io(dir, e))?.path();
        let kind = std::fs::symlink_metadata(&path).map_err(|e| Error::io(&path, e))?.file_type();
        if kind.is_dir() {
            sync_tree(&path)?;
        } else if kind.is_file() {
            std::fs::File::open(&path).and_then(|f| f.sync_all()).map_err(|e| Error::io(&path, e))?;
        }
    }
    sync_dir(dir)
}

pub(crate) fn open_repo(git_dir: &Path) -> Result<gix::ThreadSafeRepository> {
    Ok(gix::open_opts(git_dir, gix::open::Options::isolated()).map_err(git)?.into_sync())
}

/// Writes objects and remembers the new ones, so they can be made durable before a ref moves.
pub(crate) struct Writer<'r> {
    pub(crate) repo: &'r gix::Repository,
    pub(crate) new: Vec<ObjectId>,
}

impl Writer<'_> {
    fn blob(&mut self, bytes: &[u8]) -> Result<ObjectId> {
        let id = gix::objs::compute_hash(self.repo.object_hash(), gix::objs::Kind::Blob, bytes).map_err(git)?;
        if !self.repo.has_object(id) {
            self.repo.write_blob(bytes).map_err(git)?;
            self.new.push(id);
        }
        Ok(id)
    }

    pub(crate) fn object(&mut self, object: &impl gix::objs::WriteTo) -> Result<ObjectId> {
        let mut buf = Vec::new();
        object.write_to(&mut buf).map_err(git)?;
        let id = gix::objs::compute_hash(self.repo.object_hash(), object.kind(), &buf).map_err(git)?;
        if !self.repo.has_object(id) {
            self.repo.write_object(object).map_err(git)?;
            self.new.push(id);
        }
        Ok(id)
    }

    fn tree(&mut self, mut entries: Vec<Entry>) -> Result<ObjectId> {
        entries.sort();
        self.object(&gix::objs::Tree { entries })
    }

    /// `content/<group>/<chunk>` (both numbered in order) + `images/<sha256>`.
    fn file_tree(&mut self, bytes: &[u8], images: &BTreeMap<String, ObjectId>) -> Result<ObjectId> {
        // Chunks go into groups whose ends depend on the chunks' own ids, one subtree per group:
        // an edit rewrites its chunk, its group and the small top tree, not a tree listing every
        // chunk of the file (that alone would be ~40 KB per version of a 10 MB file).
        let mut groups = Vec::new();
        let mut group = Vec::new();
        for c in chunk::chunks(bytes) {
            let id = self.blob(c)?;
            group.push(blob_entry(format!("{:06}", group.len()).as_str().into(), id));
            if id.as_bytes()[0] % chunk::GROUP_ODDS == 0 || group.len() >= chunk::MAX_GROUP {
                let t = self.tree(std::mem::take(&mut group))?;
                groups.push(tree_entry(format!("{:06}", groups.len()).as_str().into(), t));
            }
        }
        if !group.is_empty() {
            let t = self.tree(group)?;
            groups.push(tree_entry(format!("{:06}", groups.len()).as_str().into(), t));
        }
        let mut entries = vec![tree_entry(CONTENT.into(), self.tree(groups)?)];
        if !images.is_empty() {
            let imgs = images.iter().map(|(h, id)| blob_entry(h.as_str().into(), *id)).collect();
            entries.push(tree_entry(IMAGES.into(), self.tree(imgs)?));
        }
        self.tree(entries)
    }

    fn files_of_commit(&self, commit: ObjectId) -> Result<BTreeMap<BString, ObjectId>> {
        files_of_tree(self.repo, commit_of(self.repo, commit)?.tree)
    }

    /// Every image any file in `files` holds (so re-adding one needs no loading or hashing).
    fn all_images(&self, files: &BTreeMap<BString, ObjectId>) -> Result<HashMap<String, ObjectId>> {
        let mut out = HashMap::new();
        for file in files.values() {
            if let Some((_, images)) = tree_entries(self.repo, *file)?.get(IMAGES.as_bytes()) {
                for (name, (_, id)) in tree_entries(self.repo, *images)? {
                    out.insert(name.to_str_lossy().into_owned(), id);
                }
            }
        }
        Ok(out)
    }

    /// fsync every object this writer created (gix persists loose objects by rename, without
    /// fsync), then their directories, so after a power loss a ref never points at a missing or
    /// empty object. Files are synced from a few threads: one by one, a first commit of a 10 MB
    /// file (~1 300 objects) spends seconds waiting on the disk.
    pub(crate) fn sync_new_objects(&self, git_dir: &Path) -> Result<()> {
        if self.new.is_empty() {
            return Ok(());
        }
        let objects = git_dir.join("objects");
        let mut files = Vec::with_capacity(self.new.len());
        let mut dirs = HashSet::new();
        for id in &self.new {
            let hex = id.to_string();
            let dir = objects.join(&hex[..2]);
            files.push(dir.join(&hex[2..]));
            dirs.insert(dir);
        }
        sync_all_parallel(&files)?;
        sync_all_parallel(&dirs.into_iter().collect::<Vec<_>>())?;
        sync_dir(&objects)
    }
}

fn sync_all_parallel(paths: &[PathBuf]) -> Result<()> {
    let sync = |p: &PathBuf| match std::fs::File::open(p) {
        Ok(f) => f.sync_all().map_err(|e| Error::io(p, e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(Error::io(p, e)),
    };
    let threads = (paths.len() / 32).clamp(1, 8);
    if threads == 1 {
        return paths.iter().try_for_each(sync);
    }
    let per = paths.len().div_ceil(threads);
    std::thread::scope(|s| {
        let handles: Vec<_> = paths.chunks(per).map(|part| s.spawn(move || part.iter().try_for_each(sync))).collect();
        handles
            .into_iter()
            .try_for_each(|h| h.join().unwrap_or_else(|_| Err(Error::Git("fsync thread panicked".into()))))
    })
}

pub(crate) fn sync_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    std::fs::File::open(dir).and_then(|d| d.sync_all()).map_err(|e| Error::io(dir, e))?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

pub(crate) fn sync_ref(git_dir: &Path, name: &str) -> Result<()> {
    let path = git_dir.join(name);
    if let Ok(f) = std::fs::File::open(&path) {
        f.sync_all().map_err(|e| Error::io(&path, e))?;
    }
    sync_dir(path.parent().expect("refs have a directory"))
}

fn tree_entry(name: &gix::bstr::BStr, id: ObjectId) -> Entry {
    Entry { mode: EntryMode::from(EntryKind::Tree), filename: name.to_owned(), oid: id }
}

fn blob_entry(name: &gix::bstr::BStr, id: ObjectId) -> Entry {
    Entry { mode: EntryMode::from(EntryKind::Blob), filename: name.to_owned(), oid: id }
}

pub(crate) fn tree_entries(repo: &gix::Repository, tree: ObjectId) -> Result<BTreeMap<BString, (EntryMode, ObjectId)>> {
    let obj = repo.find_object(tree).map_err(git)?;
    let t = gix::objs::TreeRef::from_bytes(&obj.data, repo.object_hash()).map_err(git)?;
    Ok(t.entries.iter().map(|e| (e.filename.to_owned(), (e.mode, e.oid.to_owned()))).collect())
}

fn files_of_tree(repo: &gix::Repository, root: ObjectId) -> Result<BTreeMap<BString, ObjectId>> {
    match tree_entries(repo, root)?.get(FILES.as_bytes()) {
        Some((_, files)) => Ok(tree_entries(repo, *files)?.into_iter().map(|(k, (_, id))| (k, id)).collect()),
        None => Ok(BTreeMap::new()),
    }
}

/// The blobs under `tree`, depth first in name order, concatenated.
fn concat_tree(repo: &gix::Repository, tree: ObjectId, out: &mut Vec<u8>) -> Result<()> {
    for (_, (mode, id)) in tree_entries(repo, tree)? {
        if mode.is_tree() {
            concat_tree(repo, id, out)?;
        } else {
            out.extend_from_slice(&repo.find_object(id).map_err(git)?.data);
        }
    }
    Ok(())
}

fn file_tree_at(repo: &gix::Repository, version: &VersionId, path: &str) -> Result<Option<ObjectId>> {
    let id = resolve(repo, version)?;
    Ok(files_of_tree(repo, commit_of(repo, id)?.tree)?.get(&encode_path(path)?).copied())
}

pub(crate) fn commit_of(repo: &gix::Repository, id: ObjectId) -> Result<gix::objs::Commit> {
    let obj = repo.find_object(id).map_err(git)?;
    if obj.kind != gix::objs::Kind::Commit {
        return Err(Error::UnknownVersion(id.to_string()));
    }
    let c = gix::objs::CommitRef::from_bytes(&obj.data, repo.object_hash()).map_err(git)?;
    gix::objs::Commit::try_from(c).map_err(git)
}

/// A version id that exists and is a commit.
pub(crate) fn resolve(repo: &gix::Repository, v: &VersionId) -> Result<ObjectId> {
    let id = v.oid()?;
    match repo.try_find_object(id) {
        Ok(Some(o)) if o.kind == gix::objs::Kind::Commit => Ok(id),
        _ => Err(Error::UnknownVersion(v.0.clone())),
    }
}

pub(crate) fn head(repo: &gix::Repository) -> Result<Option<ObjectId>> {
    ref_target(repo, MAIN)
}

pub(crate) fn ref_target(repo: &gix::Repository, name: &str) -> Result<Option<ObjectId>> {
    match repo.try_find_reference(name).map_err(git)? {
        Some(r) => Ok(r.target().try_id().map(|id| id.to_owned())),
        None => Ok(None),
    }
}

/// Compare-and-swap a ref: it must still be `expected` (`None` = must not exist); `new: None`
/// deletes it.
pub(crate) fn update_ref(
    repo: &gix::Repository,
    name: &str,
    expected: Option<ObjectId>,
    new: Option<ObjectId>,
    why: &str,
) -> Result<()> {
    let full: gix::refs::FullName = name.try_into().map_err(git)?;
    let expected = match expected {
        Some(e) => PreviousValue::MustExistAndMatch(Target::Object(e)),
        None if new.is_some() => PreviousValue::MustNotExist,
        None => PreviousValue::Any,
    };
    let change = match new {
        Some(id) => RefChange::Update {
            log: LogChange { mode: RefLog::AndReference, force_create_reflog: false, message: why.into() },
            expected,
            new: Target::Object(id),
        },
        None => RefChange::Delete { expected, log: RefLog::AndReference },
    };
    let committer = signature(&vangogh_committer(), now());
    let mut buf = gix::date::parse::TimeBuf::default();
    repo.edit_references_as([RefEdit::new(full, change)], Some(committer.to_ref(&mut buf))).map_err(|e| {
        let msg = format!("{e:?}");
        if msg.contains("xpected") || msg.contains("MustNotExist") || msg.contains("must not exist") {
            Error::Conflict
        } else {
            Error::Git(e.to_string())
        }
    })?;
    Ok(())
}

fn diff_files(a: &BTreeMap<BString, ObjectId>, b: &BTreeMap<BString, ObjectId>) -> Result<Vec<FileChange>> {
    let mut out = Vec::new();
    for (name, id) in b {
        match a.get(name) {
            None => out.push(FileChange { path: decode_path(name)?, change: ChangeKind::Added }),
            Some(old) if old != id => out.push(FileChange { path: decode_path(name)?, change: ChangeKind::Modified }),
            Some(_) => {}
        }
    }
    for name in a.keys().filter(|n| !b.contains_key(*n)) {
        out.push(FileChange { path: decode_path(name)?, change: ChangeKind::Removed });
    }
    out.sort_by(|x, y| x.path.cmp(&y.path));
    Ok(out)
}

fn version_info(
    repo: &gix::Repository,
    id: ObjectId,
    tags: &HashMap<ObjectId, Vec<NamedVersion>>,
) -> Result<VersionInfo> {
    let c = commit_of(repo, id)?;
    let parent = c.parents.first().copied();
    let before = match parent {
        Some(p) => files_of_tree(repo, commit_of(repo, p)?.tree)?,
        None => BTreeMap::new(),
    };
    let changes = diff_files(&before, &files_of_tree(repo, c.tree)?)?;
    let (kind, summary, co_authors) = meta::decode_message(&c.message.to_str_lossy());
    Ok(VersionInfo {
        id: VersionId::from_oid(id),
        parent: parent.map(VersionId::from_oid),
        time: c.author.time.seconds,
        kind,
        summary,
        author: person(&c.author),
        co_authors,
        changes,
        tags: tags.get(&id).cloned().unwrap_or_default(),
    })
}

// ---------------------------------------------------------------------------------------------
// Named versions (annotated tags)

fn new_tag_id(name: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let seed = format!("{name}\0{nanos}\0{}\0{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed));
    format!("v-{}", &sha256_hex(seed.as_bytes())[..16])
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn write_tag(
    repo: &gix::Repository,
    git_dir: &Path,
    id: &str,
    target: ObjectId,
    name: &str,
    description: &str,
    author: &Person,
    time: i64,
) -> Result<(ObjectId, NamedVersion)> {
    let name = name.trim();
    if name.is_empty() || name.contains(['\n', '\r']) {
        return Err(Error::InvalidName("a name is one non-empty line".into()));
    }
    let description = description.trim();
    let message = if description.is_empty() { format!("{name}\n") } else { format!("{name}\n\n{description}\n") };
    let author = author.sanitized();
    let tag = gix::objs::Tag {
        target,
        target_kind: gix::objs::Kind::Commit,
        name: id.into(),
        tagger: Some(signature(&author, time)),
        message: message.into(),
        signature: None,
    };
    let mut w = Writer { repo, new: Vec::new() };
    let oid = w.object(&tag)?;
    w.sync_new_objects(git_dir)?;
    let named = NamedVersion {
        id: id.to_owned(),
        name: name.to_owned(),
        description: description.to_owned(),
        version: VersionId::from_oid(target),
        author,
        time,
    };
    Ok((oid, named))
}

pub(crate) fn read_tag(repo: &gix::Repository, id: &str, tag_oid: ObjectId) -> Result<Option<NamedVersion>> {
    let obj = repo.find_object(tag_oid).map_err(git)?;
    if obj.kind != gix::objs::Kind::Tag {
        return Ok(None); // a lightweight tag vanGogh didn't write
    }
    let t = gix::objs::TagRef::from_bytes(&obj.data, repo.object_hash()).map_err(git)?;
    let msg = t.message.to_str_lossy();
    let (name, description) = match msg.split_once("\n\n") {
        Some((n, d)) => (n.trim().to_owned(), d.trim().to_owned()),
        None => (msg.trim().to_owned(), String::new()),
    };
    let tag = gix::objs::Tag::try_from(t).map_err(git)?;
    let (author, time) = match &tag.tagger {
        Some(s) => (person(s), s.time.seconds),
        None => (Person::new("Unknown", ""), 0),
    };
    Ok(Some(NamedVersion {
        id: id.to_owned(),
        name,
        description,
        version: VersionId::from_oid(tag.target),
        author,
        time,
    }))
}

pub(crate) fn tags_by_commit(repo: &gix::Repository) -> Result<HashMap<ObjectId, Vec<NamedVersion>>> {
    let mut out: HashMap<ObjectId, Vec<NamedVersion>> = HashMap::new();
    for (id, oid) in tag_refs(repo)? {
        if let Some(t) = read_tag(repo, &id, oid)? {
            out.entry(t.version.oid()?).or_default().push(t);
        }
    }
    Ok(out)
}

/// `(tag id, object the ref points at)` for every `refs/tags/*`.
pub(crate) fn tag_refs(repo: &gix::Repository) -> Result<Vec<(String, ObjectId)>> {
    let platform = repo.references().map_err(git)?;
    let mut out = Vec::new();
    for r in platform.tags().map_err(git)? {
        let r = r.map_err(git)?;
        let name = r.name().as_bstr().to_str_lossy().into_owned();
        if let (Some(id), Some(oid)) = (name.strip_prefix(TAGS), r.target().try_id()) {
            out.push((id.to_owned(), oid.to_owned()));
        }
    }
    Ok(out)
}

fn find_tag(repo: &gix::Repository, id: &str) -> Result<(ObjectId, NamedVersion)> {
    if id.is_empty() || id.contains(['/', '.', ' ', '\\']) {
        return Err(Error::UnknownTag(id.to_owned()));
    }
    let oid = ref_target(repo, &format!("{TAGS}{id}"))?.ok_or_else(|| Error::UnknownTag(id.to_owned()))?;
    let named = read_tag(repo, id, oid)?.ok_or_else(|| Error::UnknownTag(id.to_owned()))?;
    Ok((oid, named))
}

// ---------------------------------------------------------------------------------------------
// Helpers

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn vangogh_committer() -> Person {
    Person::new("vanGogh", "versions@vangogh.local")
}

fn signature(p: &Person, time: i64) -> gix::actor::Signature {
    gix::actor::Signature {
        name: p.name.as_str().into(),
        email: p.email.as_str().into(),
        time: gix::date::Time { seconds: time, offset: 0 },
    }
}

fn person(s: &gix::actor::Signature) -> Person {
    Person::new(s.name.to_str_lossy(), s.email.to_str_lossy())
}

/// Lowercase hex SHA-256 (the hash vanGogh names images by).
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Every 64-character lowercase hex run in `bytes` (where a design file can name an image),
/// sorted and deduplicated: the rule the server's image collector uses.
pub fn image_hashes_in(bytes: &[u8]) -> Vec<String> {
    let mut out: Vec<String> = bytes
        .split(|b| !(b.is_ascii_digit() || (b'a'..=b'f').contains(b)))
        .filter(|run| run.len() == 64)
        .map(|run| String::from_utf8_lossy(run).into_owned())
        .collect();
    out.sort();
    out.dedup();
    out
}

/// A project-relative path as one tree entry name: `%` → `%25`, `/` → `%2F`.
fn encode_path(path: &str) -> Result<BString> {
    let bad = path.is_empty()
        || path.contains(['\0', '\\'])
        || path.split('/').any(|p| p.is_empty() || p == "." || p == "..");
    if bad {
        return Err(Error::InvalidPath(path.to_owned()));
    }
    Ok(path.replace('%', "%25").replace('/', "%2F").into())
}

fn decode_path(name: &BString) -> Result<String> {
    let s = name.to_str().map_err(|_| Error::InvalidPath(name.to_str_lossy().into_owned()))?;
    Ok(s.replace("%2F", "/").replace("%25", "%"))
}

#[cfg(test)]
mod tests;
