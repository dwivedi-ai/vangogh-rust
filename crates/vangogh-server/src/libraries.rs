//! Local libraries (PLAN 5.9, D31). A file publishes its components, styles and variables as a
//! numbered version, `<project>/.vangogh/libraries/<fileId>/<version>.json`; every file of the
//! workspace can then use them. A file that uses a library item keeps its own copy (tagged with
//! the library, key and version: `vangogh_commands::library`), so it renders without the library;
//! newer versions show as per-item updates, taken in one undoable step.
//!
//! - `POST /api/files/:id/library/publish` — publish the file's library (a new version);
//! - `GET /api/libraries` — the workspace's libraries, latest versions, with their items;
//! - `GET /api/libraries/:fileId/definitions?keys=…` — items (and what they use) to copy in:
//!   `library.import`'s / `instance.create`'s `from`;
//! - `GET /api/files/:id/library/updates` — items the file uses that a newer version changed;
//! - `POST /api/files/:id/library/update` — take them (`library.update`), one undo step;
//! - `GET /api/files/:id/library/swap?from=&to=` — Swap library's preview: what the file has
//!   from one library and its match by name in another ("None found" when none);
//! - `POST /api/files/:id/library/swap` — swap it (`library.swap`), one undo step;
//! - `POST /api/files/:id/definitions` — what layers of this file use, for a paste into another
//!   file (`node.paste`'s `from`).

use crate::AppState;
use crate::docs::ImageSource;
use crate::error::{ApiError, ApiResult, Json};
use crate::workspace::{Workspace, ensure_child};
use axum::extract::{Path, Query, State};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path as FsPath, PathBuf};
use ts_rs::TS;
use vangogh_commands::CommandCtx;
use vangogh_commands::library::{self, LibraryItem, LibraryItemKind};
use vangogh_commands::library_swap;
use vangogh_doc::Doc;
use vangogh_schema::{Color, Document, Node, NodeId, NodeKind, Paint, ROOT_ID};

/// The routes (under `/api`).
pub fn routes() -> axum::Router<AppState> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/files/{id}/library/preview", get(preview))
        .route("/files/{id}/library/publish", post(publish))
        .route("/libraries", get(list))
        .route("/libraries/{file}/definitions", get(definitions))
        .route("/libraries/{file}/thumbnail", get(thumbnail))
        .route("/files/{id}/library/updates", get(updates))
        .route("/files/{id}/library/update", post(update))
        .route("/files/{id}/library/swap", get(swap_preview).post(swap))
        .route("/files/{id}/definitions", post(file_definitions))
}

/// One published version of a file's library, as saved.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Published {
    pub file_id: String,
    pub file_name: String,
    pub version: u32,
    pub published_at: String,
    #[serde(default)]
    pub description: String,
    pub items: Vec<LibraryItem>,
    /// The items and what they use, under `Definitions` (ids as in the library file).
    pub document: Document,
    /// What each component (or set) sat on in the library file — the nearest opaque fill of its
    /// ancestors, else its page's background — by key: its thumbnail is drawn on it, as the
    /// file's own Assets tiles are (`backdropOf` in the web app).
    #[serde(default)]
    pub backdrops: BTreeMap<String, Color>,
}

/// The colour a layer sits on: the topmost fully opaque solid fill of its nearest ancestor that
/// has one, else its page's canvas colour. `None` under `Definitions` (nothing is drawn behind) and
/// on a page without a colour of its own (the viewer's theme shows).
pub fn backdrop_of(doc: &Doc, id: NodeId) -> Option<Color> {
    for a in doc.ancestors(id) {
        let n = doc.get(a)?;
        if let Some(page) = &n.page {
            return page.background;
        }
        if matches!(n.kind, NodeKind::Definitions | NodeKind::Document) {
            return None;
        }
        if let Some(c) = opaque_fill(n) {
            return Some(c);
        }
    }
    None
}

fn opaque_fill(n: &Node) -> Option<Color> {
    n.fills.iter().rev().find_map(|p| match p {
        Paint::Solid { color, opacity, visible: true } if opacity * color.a >= 0.999 => Some(*color),
        _ => None,
    })
}

/// A library as the workspace lists it: its latest version and items.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibrarySummary {
    pub file_id: String,
    pub file_name: String,
    pub project_id: String,
    pub project_name: String,
    pub version: u32,
    pub published_at: String,
    pub description: String,
    pub items: Vec<LibraryItem>,
}

/// `POST /api/files/:id/library/publish`.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PublishResult {
    pub version: u32,
    pub published_at: String,
    /// Items the version has.
    pub items: usize,
    /// Changes it published.
    pub published: usize,
}

/// Definitions to copy into a file: the `from` of `library.import`, `instance.create` and
/// `node.paste`.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Definitions {
    pub file: String,
    pub version: String,
    pub definitions: Vec<Node>,
}

/// An item the file uses that the library's latest version changed or removed.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ItemUpdate {
    pub key: String,
    pub name: String,
    pub kind: LibraryItemKind,
    /// The version the file has.
    pub from: String,
    /// Changed (`changed`), or no longer in the library (`removed`).
    pub change: ItemChange,
}

/// The updates of one library a file uses.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibraryUpdates {
    pub file: String,
    pub file_name: String,
    pub version: u32,
    pub items: Vec<ItemUpdate>,
}

/// `<project>/.vangogh/libraries/<fileId>/` of a file.
async fn library_dir(ws: &Workspace, file_id: &str) -> ApiResult<PathBuf> {
    let project = ws.project_of_file(file_id).await?;
    let meta = ws.project_meta_dir(&project).await?;
    let root = meta.join("libraries");
    let dir = root.join(crate::workspace::safe_component(file_id, "file"));
    for path in [&meta, &root, &dir] {
        match path.symlink_metadata() {
            Ok(m) if m.is_dir() => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            _ => return Err(ApiError::bad_request("Expected a regular library directory.")),
        }
    }
    Ok(dir)
}

/// Check the referenced publication without loading its document or scanning
/// other projects. The receipt describes the cached definitions the draft used.
/// An inaccessible source is a warning, never a reason to detach the cache.
pub(crate) async fn source_present(ws: &Workspace, file: &str, version: u32) -> bool {
    let Ok(dir) = library_dir(ws, file).await else { return false };
    let path = dir.join(format!("{version}.json"));
    vangogh_store::fs::open_regular(&path).and_then(|f| f.metadata()).is_ok_and(|m| m.len() > 0)
}

/// The versions published in `dir`, ascending.
fn versions(dir: &FsPath) -> Vec<u32> {
    let mut out: Vec<u32> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json")?.parse().ok())
        .collect();
    out.sort_unstable();
    out
}

pub(crate) fn read_version(dir: &FsPath, version: u32) -> Result<Published, ApiError> {
    let path = dir.join(format!("{version}.json"));
    let file = vangogh_store::fs::open_regular(&path)
        .map_err(|_| ApiError::not_found(format!("version {version} isn't published")))?;
    let published: Published = serde_json::from_reader(std::io::BufReader::new(file))
        .map_err(|e| ApiError::internal(format!("{} can't be read: {e}", path.display())))?;
    if published.version != version
        || dir.file_name() != Some(crate::workspace::safe_component(&published.file_id, "file").as_ref())
    {
        return Err(ApiError::bad_request("The published library does not match this file and version."));
    }
    Ok(published)
}

/// Authorize a cross-project copy against this specific publication, even when the live
/// design has since replaced the image. Never authorize from a stale thumbnail cache.
pub(crate) async fn published_images(
    ws: &Workspace,
    file: &str,
    version: u32,
) -> ApiResult<std::collections::HashSet<String>> {
    let dir = library_dir(ws, file).await?;
    let file = file.to_owned();
    crate::workspace::blocking(move || -> ApiResult<_> {
        let published = read_version(&dir, version)?;
        if published.file_id != file {
            return Err(ApiError::bad_request("The published library belongs to a different file."));
        }
        Ok(crate::blobs::node_images(published.document.nodes.values().map(AsRef::as_ref)))
    })
    .await
}

/// A published version, read and indexed once: versions never change, so a few are kept for
/// the thumbnails, definitions and updates that read them (an Assets grid asks for dozens of
/// pictures of one version; each used to read and index the whole library).
struct Loaded {
    file_id: String,
    file_name: String,
    version: u32,
    published_at: String,
    description: String,
    items: Vec<LibraryItem>,
    backdrops: BTreeMap<String, Color>,
    doc: Doc,
    preview: std::sync::Mutex<Option<(u64, std::sync::Arc<Doc>)>>,
}

impl Loaded {
    /// One layout per font generation for the whole grid. Publishing and
    /// importing still compare the exact definitions that were published.
    fn preview(&self) -> ApiResult<std::sync::Arc<Doc>> {
        let mut cache = self.preview.lock().unwrap_or_else(|e| e.into_inner());
        let generation = vangogh_render::fonts::generation();
        if let Some((old, doc)) = &*cache
            && *old == generation
        {
            return Ok(doc.clone());
        }
        let mut view = self.doc.clone();
        view.remeasure_text(None).map_err(|e| ApiError::internal(e.message))?;
        let view = std::sync::Arc::new(view);
        *cache = Some((generation, view.clone()));
        Ok(view)
    }
}

/// How many published versions stay loaded.
const LOADED_VERSIONS: usize = 16;

/// Version `version` of the library in `dir`, from memory if it was read lately.
fn load_version(dir: &FsPath, version: u32) -> ApiResult<std::sync::Arc<Loaded>> {
    type Cache = std::sync::Mutex<Vec<((PathBuf, u32), std::sync::Arc<Loaded>)>>;
    static CACHE: std::sync::LazyLock<Cache> = std::sync::LazyLock::new(Default::default);
    let key = (dir.to_path_buf(), version);
    {
        let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = cache.iter().position(|(k, _)| *k == key) {
            let hit = cache.remove(i);
            let loaded = hit.1.clone();
            cache.push(hit); // most recently used last
            return Ok(loaded);
        }
    }
    let p = read_version(dir, version)?;
    let doc = Doc::from_document(p.document).map_err(|e| ApiError::internal(e.message))?;
    let loaded = std::sync::Arc::new(Loaded {
        file_id: p.file_id,
        file_name: p.file_name,
        version,
        published_at: p.published_at,
        description: p.description,
        items: p.items,
        backdrops: p.backdrops,
        doc,
        preview: Default::default(),
    });
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if !cache.iter().any(|(k, _)| *k == key) {
        if cache.len() >= LOADED_VERSIONS {
            cache.remove(0);
        }
        cache.push((key, loaded.clone()));
    }
    Ok(loaded)
}

/// The latest version of the library in `dir`, loaded.
fn load_latest(dir: &FsPath) -> ApiResult<std::sync::Arc<Loaded>> {
    latest(dir)?.ok_or_else(|| ApiError::not_found("that file hasn't published a library"))
}

/// The latest version of the library in `dir`, loaded; none before the first publish.
fn latest(dir: &FsPath) -> ApiResult<Option<std::sync::Arc<Loaded>>> {
    versions(dir).last().map(|v| load_version(dir, *v)).transpose()
}

// --- Publishing --------------------------------------------------------------------------------

/// How an item differs from the latest published version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ItemChange {
    Added,
    Changed,
    Removed,
}

/// A change the file would publish (Figma's publish dialog: added / modified / removed).
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PublishChange {
    pub key: String,
    pub kind: LibraryItemKind,
    pub name: String,
    pub change: ItemChange,
    /// Other changes (keys) that must publish with this one: what it uses, and the other
    /// variables of a collection whose modes changed.
    pub requires: Vec<String>,
    /// Why they go together, in plain words (one sentence each); empty when nothing is required.
    pub why: Vec<String>,
    /// The change as the person reviews it: a hash of the item and of what it publishes with it
    /// as they are now (a removed item: its published hash). A publish names the changes with
    /// these, and is refused when one has moved on since (`changed_since_preview`).
    pub hash: String,
}

/// An item of the file that isn't published, and why.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct HiddenItem {
    pub key: String,
    pub kind: LibraryItemKind,
    pub name: String,
    pub reason: String,
}

/// `GET /api/files/:id/library/preview`: what publishing would change.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PublishPreview {
    /// The latest published version; none before the first publish.
    pub published: Option<u32>,
    /// The latest version's description.
    pub description: String,
    pub changes: Vec<PublishChange>,
    /// Items published already and unchanged.
    pub unchanged: usize,
    pub hidden: Vec<HiddenItem>,
    /// Why nothing can be published, when `changes` is empty.
    pub reason: Option<String>,
}

/// A file's items against its latest published version.
struct Prepared {
    /// The publishable items as they are now (hidden ones left out), with their ids.
    items: Vec<(NodeId, LibraryItem)>,
    hidden: Vec<HiddenItem>,
    changes: Vec<PublishChange>,
}

fn prepare(doc: &Doc, latest: Option<&Loaded>) -> ApiResult<Prepared> {
    // The core's rule for what is published and what is hidden (`.`/`_`, Hide when publishing).
    let all = library::items(doc);
    let items = all.published;
    let hidden: Vec<HiddenItem> = all
        .hidden
        .into_iter()
        .map(|(i, reason)| HiddenItem { key: i.key, kind: i.kind, name: i.name, reason: reason.into() })
        .collect();
    let before: HashMap<&str, &LibraryItem> =
        latest.map(|l| l.items.iter().map(|i| (i.key.as_str(), i)).collect()).unwrap_or_default();
    let mut changes: Vec<PublishChange> = vec![];
    for (_, i) in &items {
        let change = match before.get(i.key.as_str()) {
            None => ItemChange::Added,
            Some(b) if b.hash != i.hash => ItemChange::Changed,
            Some(_) => continue,
        };
        changes.push(PublishChange {
            key: i.key.clone(),
            kind: i.kind,
            name: i.name.clone(),
            change,
            requires: vec![],
            why: vec![],
            hash: String::new(),
        });
    }
    let now: BTreeSet<&str> = items.iter().map(|(_, i)| i.key.as_str()).collect();
    for b in latest.map(|l| l.items.as_slice()).unwrap_or_default() {
        if !now.contains(b.key.as_str()) {
            changes.push(PublishChange {
                key: b.key.clone(),
                kind: b.kind,
                name: b.name.clone(),
                change: ItemChange::Removed,
                requires: vec![],
                why: vec![],
                hash: b.hash.clone(),
            });
        }
    }
    // What must publish with each new or changed item: an item kept as published can't stand
    // beside it. (A change not chosen stays as the latest version has it: `build`.)
    let pending: HashMap<NodeId, String> =
        changes.iter().filter_map(|c| Some((c.key.parse().ok()?, c.key.clone()))).collect();
    let old = latest.map(|l| &l.doc);
    let name_of = |key: &str| changes.iter().find(|c| c.key == key).map_or(key.to_string(), |c| c.name.clone());
    let mut found: Vec<(Vec<String>, Vec<String>, String)> = vec![];
    for c in &changes {
        let Some(id) = c.key.parse().ok().filter(|_| c.change != ItemChange::Removed) else {
            found.push((vec![], vec![], c.hash.clone()));
            continue;
        };
        let closure = doc.definitions_of(&[id]);
        let mut requires: BTreeSet<String> = BTreeSet::new();
        let mut why = vec![];
        // What it uses: a changed one as it is now, a removed one (hidden now) carried along.
        let uses: BTreeSet<String> =
            closure.iter().filter(|n| n.id != id).filter_map(|n| pending.get(&n.id).cloned()).collect();
        if !uses.is_empty() {
            let names: Vec<String> = uses.iter().map(|k| name_of(k)).collect();
            why.push(format!("Uses {}, so they publish together.", names.join(", ")));
            requires.extend(uses);
        }
        // A collection it brings whose modes changed: its variables have a value per mode, so
        // none of them can stay as published (with the old modes).
        for col in closure.iter().filter(|n| n.kind == NodeKind::VariableCollection) {
            let Some(old) = old.filter(|o| modes(o, col.id).is_some_and(|m| Some(m) != modes(doc, col.id))) else {
                continue;
            };
            let held: Vec<String> = old
                .children(col.id)
                .iter()
                .filter(|v| **v != id)
                .filter_map(|v| pending.get(v).cloned())
                .filter(|k| changes.iter().any(|x| x.key == *k && x.change != ItemChange::Added))
                .collect();
            if !held.is_empty() {
                why.push(format!("{}'s modes changed, so its variables publish together.", col.name));
                requires.extend(held);
            }
        }
        found.push((requires.into_iter().collect(), why, library::content_hash(&closure.iter().collect::<Vec<_>>())));
    }
    for (c, (requires, why, hash)) in changes.iter_mut().zip(found) {
        (c.requires, c.why, c.hash) = (requires, why, hash);
    }
    changes.sort_by(|a, b| (a.change as u8, a.kind as u8, &a.name).cmp(&(b.change as u8, b.kind as u8, &b.name)));
    Ok(Prepared { items, hidden, changes })
}

/// The modes of collection `id` in `doc`, if it is one (in any order: its variables' values are
/// by mode).
fn modes(doc: &Doc, id: NodeId) -> Option<BTreeSet<NodeId>> {
    doc.get(id)?.variable_collection.as_ref().map(|c| c.modes.iter().map(|m| m.mode_id).collect())
}

/// Why nothing can be published, if nothing can.
fn nothing_reason(p: &Prepared, latest: Option<&Loaded>) -> Option<String> {
    if !p.changes.is_empty() {
        return None;
    }
    Some(match latest {
        Some(l) => format!("No changes since version {}.", l.version),
        None if !p.hidden.is_empty() => {
            "Everything this file could publish is hidden (names starting with . or _, or hidden from publishing)."
                .into()
        }
        None => "This file has no components, styles or variables of its own to publish.".into(),
    })
}

/// The next version: the changes `chosen` (keys) as they are now; everything else as the latest
/// version has it, with what it used there — an unchanged item too (what it uses may have changes
/// nobody chose), a change not chosen stays unpublished (Figma's per-item publish: an added one
/// stays out, a changed or removed one stays as published). Returns the library document and its
/// items.
fn build(
    doc: &Doc,
    latest: Option<&Loaded>,
    p: &Prepared,
    chosen: &BTreeSet<String>,
) -> ApiResult<(Document, Vec<LibraryItem>)> {
    let change: HashMap<&str, ItemChange> = p.changes.iter().map(|c| (c.key.as_str(), c.change)).collect();
    let before: HashMap<&str, &LibraryItem> =
        latest.map(|l| l.items.iter().map(|i| (i.key.as_str(), i)).collect()).unwrap_or_default();
    let mut items: Vec<LibraryItem> = vec![];
    let mut now: Vec<NodeId> = vec![];
    // Items as published (their ids there), and those of them that are unpublished changes.
    let mut kept: Vec<NodeId> = vec![];
    let mut held: Vec<NodeId> = vec![];
    for (id, i) in &p.items {
        match change.get(i.key.as_str()) {
            Some(_) if chosen.contains(&i.key) => {
                now.push(*id);
                items.push(i.clone());
            }
            Some(ItemChange::Added) => {}
            c => {
                kept.push(*id);
                held.extend(c.map(|_| *id));
                items.push((*before[i.key.as_str()]).clone());
            }
        }
    }
    for c in p.changes.iter().filter(|c| c.change == ItemChange::Removed && !chosen.contains(&c.key)) {
        let id = c.key.parse::<NodeId>().map_err(|_| ApiError::internal(format!("{} isn't an item key", c.key)))?;
        kept.push(id);
        held.push(id);
        items.push((*before[c.key.as_str()]).clone());
    }
    let mut nodes = doc.definitions_of(&now);
    if !kept.is_empty() {
        let old = &latest.expect("kept items come from the latest version").doc;
        let have: BTreeSet<NodeId> = nodes.iter().map(|n| n.id).collect();
        // A held change that a chosen one uses can't stay as published (`requires` makes the
        // client choose it; a removed item still in use is one).
        if let Some(h) = held.iter().find(|h| old.subtree(**h).iter().any(|d| have.contains(d))) {
            let name = old.get(*h).map(|i| i.name.clone()).unwrap_or_default();
            return Err(ApiError::bad_request(format!(
                "{name:?} is used by a change being published: publish its changes too"
            )));
        }
        // What the kept items use, as published — but a main published now comes whole from
        // the file (not its old layers beside its new ones).
        let mains: BTreeSet<NodeId> = nodes
            .iter()
            .filter(|n| matches!(n.kind, NodeKind::Component | NodeKind::ComponentSet))
            .map(|n| n.id)
            .collect();
        let replaced =
            |id: NodeId| have.contains(&id) || std::iter::once(id).chain(old.ancestors(id)).any(|a| mains.contains(&a));
        nodes.extend(old.definitions_of(&kept).into_iter().filter(|n| !replaced(n.id)));
    }
    // A document of its own: one page, and the definitions under Definitions (ids as in the file).
    let mut lib = Doc::new_with_page("Library");
    let defs_id = doc.definitions().unwrap_or_else(|| vangogh_doc::IdGen::for_session(0, &lib).next_id());
    let listed: BTreeSet<NodeId> = nodes.iter().map(|n| n.id).collect();
    if listed.contains(&defs_id) || lib.get(defs_id).is_some() {
        return Err(ApiError::internal(format!("{defs_id} can't be published (its id is taken)")));
    }
    let defs = Node::new(defs_id, NodeKind::Definitions, Some(ROOT_ID), lib.index_for_append(ROOT_ID), "Definitions");
    let mut ops = vec![vangogh_doc::Op::create(defs)];
    for mut n in nodes {
        if lib.get(n.id).is_some() {
            return Err(ApiError::internal(format!("{} can't be published (its id is taken)", n.id)));
        }
        if n.parent.is_none_or(|p| !listed.contains(&p)) {
            n.parent = Some(defs_id);
            n.transform = vangogh_schema::Affine::IDENTITY;
            n.screen = None;
        }
        ops.push(vangogh_doc::Op::create(n));
    }
    lib.apply(vangogh_doc::Transaction::new(ops, vangogh_doc::Actor::System, "publish"))
        .map_err(|e| ApiError::internal(format!("the library can't be published: {}", e.message)))?;
    items.sort_by(|a, b| (a.kind as u8, &a.name).cmp(&(b.kind as u8, &b.name)));
    Ok((lib.into_document(), items))
}

/// The file's document and its library's latest version.
async fn file_and_latest(app: &AppState, file_id: &str) -> ApiResult<(Doc, PathBuf, Option<std::sync::Arc<Loaded>>)> {
    let dir = library_dir(&app.ws, file_id).await?;
    let d = app.hub.open(file_id).await?;
    let doc = d.state.lock().await.doc.clone();
    let read = dir.clone();
    let latest = crate::workspace::blocking(move || latest(&read)).await?;
    Ok((doc, dir, latest))
}

/// The lock that serializes publishes of the library in `dir`.
fn publish_lock(dir: &FsPath) -> std::sync::Arc<tokio::sync::Mutex<()>> {
    type Locks = std::sync::Mutex<HashMap<PathBuf, std::sync::Arc<tokio::sync::Mutex<()>>>>;
    static LOCKS: std::sync::LazyLock<Locks> = std::sync::LazyLock::new(Default::default);
    LOCKS.lock().unwrap_or_else(|e| e.into_inner()).entry(dir.to_path_buf()).or_default().clone()
}

/// Save version `version` in `dir`, never over an existing one (e.g. one another server process
/// just published): the bytes go to a temporary file, linked as `<version>.json` (which fails if
/// that exists), so readers only ever see whole versions.
fn save_new(dir: &FsPath, version: u32, bytes: &[u8]) -> ApiResult<()> {
    save_new_with(dir, version, bytes, |from, to| std::fs::hard_link(from, to))
}

/// [`save_new`], linking with `link`. Where a file system has no hard links (FAT, exFAT, some
/// network shares), the version is created only if it doesn't exist and written in place.
fn save_new_with(
    dir: &FsPath,
    version: u32,
    bytes: &[u8],
    link: impl Fn(&FsPath, &FsPath) -> std::io::Result<()>,
) -> ApiResult<()> {
    use std::io::{ErrorKind, Write};
    let failed = |e: std::io::Error| ApiError::internal(format!("can't save the library: {e}"));
    let taken = || {
        ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "conflict",
            format!("version {version} was just published elsewhere; publish again"),
        )
    };
    let write = |f: &mut std::fs::File| -> std::io::Result<()> {
        f.write_all(bytes)?;
        f.sync_all()
    };
    let at = dir.join(format!("{version}.json"));
    let mut tmp = tempfile::NamedTempFile::new_in(dir).map_err(failed)?;
    write(tmp.as_file_mut()).map_err(failed)?;
    match link(tmp.path(), &at) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(taken()),
        // No hard links here: create it only if it's new.
        Err(_) => match std::fs::File::create_new(&at) {
            Ok(mut destination) => write(&mut destination).map_err(|e| {
                drop(destination);
                let _ = std::fs::remove_file(&at);
                failed(e)
            }),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(taken()),
            Err(e) => Err(failed(e)),
        },
    }?;
    drop(tmp);
    #[cfg(unix)]
    std::fs::File::open(dir)?.sync_all()?;
    Ok(())
}

/// `GET /api/files/:id/library/preview`: what publishing the file's library would change.
pub async fn preview(State(app): State<AppState>, Path(file_id): Path<String>) -> ApiResult<Json<PublishPreview>> {
    let (doc, _, latest) = file_and_latest(&app, &file_id).await?;
    let out = crate::workspace::blocking(move || -> ApiResult<PublishPreview> {
        let latest = latest.as_deref();
        let p = prepare(&doc, latest)?;
        Ok(PublishPreview {
            published: latest.map(|l| l.version),
            description: latest.map(|l| l.description.clone()).unwrap_or_default(),
            unchanged: p.items.len() - p.changes.iter().filter(|c| c.change != ItemChange::Removed).count(),
            reason: nothing_reason(&p, latest),
            changes: p.changes,
            hidden: p.hidden,
        })
    })
    .await?;
    Ok(Json(out))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublishBody {
    #[serde(default)]
    description: String,
    /// The changes to publish, as the person reviewed them in the preview: nothing else is
    /// published, and a change that isn't as reviewed any more refuses the publish.
    items: Vec<Reviewed>,
}

/// A change chosen in the preview: its key and its hash there.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Reviewed {
    key: String,
    hash: String,
}

/// The changes `items` (as reviewed) if they are still the changes there are, as they were
/// (Decision Kit: a person publishes only what they reviewed). A chosen change's requirements
/// must be chosen too: the preview checks them along.
fn chosen_as_reviewed(p: &Prepared, items: &[Reviewed]) -> ApiResult<BTreeSet<String>> {
    if items.is_empty() {
        return Err(ApiError::bad_request("choose at least one change to publish"));
    }
    let moved = |name: &str| {
        ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "changed_since_preview",
            format!("{name} changed since you looked — review the changes again"),
        )
    };
    let chosen: BTreeSet<String> = items.iter().map(|r| r.key.clone()).collect();
    for r in items {
        let Some(c) = p.changes.iter().find(|c| c.key == r.key) else {
            return Err(moved(&format!("{} (no longer a change)", r.key)));
        };
        if c.hash != r.hash {
            return Err(moved(&format!("“{}”", c.name)));
        }
        if let Some(k) = c.requires.iter().find(|k| !chosen.contains(*k)) {
            let name = p.changes.iter().find(|x| &x.key == k).map_or(k.as_str(), |x| x.name.as_str());
            return Err(ApiError::new(
                axum::http::StatusCode::CONFLICT,
                "changed_since_preview",
                format!("“{}” now goes with “{name}”: {} Review the changes again.", c.name, c.why.join(" ")),
            ));
        }
    }
    Ok(chosen)
}

/// `POST /api/files/:id/library/publish` `{description?, items: [{key, hash}]}`: the changes the
/// person reviewed and chose of the file's components, styles and variables, in its library's
/// next version.
pub async fn publish(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Json(body): Json<PublishBody>,
) -> ApiResult<Json<PublishResult>> {
    let name = app.ws.file_meta(&file_id).await?.name;
    // One publish of a library at a time: each reads the latest version and writes the next.
    let lock = publish_lock(&library_dir(&app.ws, &file_id).await?);
    let _held = lock.lock().await;
    app.ws.ensure_file_writable(&file_id).await?;
    let blobs = app.ws.blobs_dir(&file_id).await?;
    let (doc, dir, latest) = file_and_latest(&app, &file_id).await?;
    let publisher = file_id.clone();
    let result = crate::workspace::blocking(move || -> ApiResult<PublishResult> {
        let latest = latest.as_deref();
        let p = prepare(&doc, latest)?;
        if let Some(reason) = nothing_reason(&p, latest) {
            return Err(ApiError::new(axum::http::StatusCode::BAD_REQUEST, "nothing_to_publish", reason));
        }
        let chosen = chosen_as_reviewed(&p, &body.items)?;
        let (document, items) = build(&doc, latest, &p, &chosen)?;
        let hashes = crate::blobs::node_images(document.nodes.values().map(AsRef::as_ref));
        if !crate::blobs::missing_images(&blobs, hashes)?.is_empty() {
            return Err(ApiError::new(
                axum::http::StatusCode::CONFLICT,
                "missing_revision",
                "Restore the missing images before publishing this library.",
            ));
        }
        let backdrops = items
            .iter()
            .filter(|i| matches!(i.kind, LibraryItemKind::Component | LibraryItemKind::ComponentSet))
            .filter_map(|i| {
                let here = i.key.parse().ok().and_then(|id| backdrop_of(&doc, id));
                let then = || latest.and_then(|l| l.backdrops.get(&i.key).copied());
                Some((i.key.clone(), here.or_else(then)?))
            })
            .collect();
        let version = versions(&dir).last().copied().unwrap_or(0) + 1;
        let published_at = crate::model::now();
        let n = items.len();
        let published = Published {
            file_id,
            file_name: name,
            version,
            published_at: published_at.clone(),
            description: body.description.trim().to_string(),
            items,
            document,
            backdrops,
        };
        let root = dir.parent().expect("library folder");
        ensure_child(root.parent().expect("project metadata"))?;
        ensure_child(root)?;
        ensure_child(&dir)?;
        let bytes = serde_json::to_vec(&published).expect("a library serializes");
        save_new(&dir, version, &bytes)?;
        Ok(PublishResult { version, published_at, items: n, published: chosen.len() })
    })
    .await?;
    app.hub.library_published(&publisher, result.version).await;
    Ok(Json(result))
}

/// `GET /api/libraries`: every library published in the workspace (latest versions), by name.
pub async fn list(State(app): State<AppState>) -> ApiResult<Json<Vec<LibrarySummary>>> {
    let mut found = vec![];
    for (project_id, project_name, file_id) in app.ws.file_index().await {
        let Ok(dir) = library_dir(&app.ws, &file_id).await else { continue };
        found.push((project_id, project_name, dir));
    }
    let mut out = crate::workspace::blocking(move || -> ApiResult<Vec<LibrarySummary>> {
        let mut out = vec![];
        for (project_id, project_name, dir) in found {
            let Some(p) = latest(&dir)? else { continue };
            out.push(LibrarySummary {
                file_id: p.file_id.clone(),
                file_name: p.file_name.clone(),
                project_id,
                project_name,
                version: p.version,
                published_at: p.published_at.clone(),
                description: p.description.clone(),
                items: p.items.clone(),
            });
        }
        Ok(out)
    })
    .await?;
    out.sort_by(|a, b| (&a.file_name, &a.file_id).cmp(&(&b.file_name, &b.file_id)));
    Ok(Json(out))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeysQuery {
    /// Item keys, comma-separated.
    keys: String,
}

/// `GET /api/libraries/:file/definitions?keys=…`: those items of the latest version and what
/// they use, to copy into a file.
pub async fn definitions(
    State(app): State<AppState>,
    Path(file): Path<String>,
    Query(q): Query<KeysQuery>,
) -> ApiResult<Json<Definitions>> {
    let keys: Vec<NodeId> = q
        .keys
        .split(',')
        .map(str::trim)
        .filter(|k| !k.is_empty())
        .map(|k| k.parse().map_err(|_| ApiError::bad_request(format!("{k:?} isn't an item key"))))
        .collect::<ApiResult<_>>()?;
    let dir = library_dir(&app.ws, &file).await?;
    let (version, defs) = crate::workspace::blocking(move || -> ApiResult<(String, Vec<Node>)> {
        let lib = load_latest(&dir)?;
        let unknown: Vec<String> =
            keys.iter().map(NodeId::to_string).filter(|k| !lib.items.iter().any(|i| i.key == *k)).collect();
        if !unknown.is_empty() {
            return Err(ApiError::not_found(format!("the library has no items {}", unknown.join(", "))));
        }
        Ok((lib.version.to_string(), lib.doc.definitions_of(&keys)))
    })
    .await?;
    Ok(Json(Definitions { file, version, definitions: defs }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThumbQuery {
    /// A layer of the published library (an item, or a variant of a set).
    node: NodeId,
    /// The version the client expects (a cache key; the latest is drawn).
    #[serde(default)]
    v: Option<String>,
}

/// `GET /api/libraries/:file/thumbnail?node=&v=`: a picture of a layer of the library's latest
/// version (Assets tiles of an enabled library). 204 when it draws nothing.
pub async fn thumbnail(
    State(app): State<AppState>,
    Path(file): Path<String>,
    Query(q): Query<ThumbQuery>,
) -> ApiResult<axum::response::Response> {
    use axum::http::{StatusCode, header};
    use axum::response::IntoResponse;
    let dir = library_dir(&app.ws, &file).await?;
    let blobs = app.ws.blobs_dir(&file).await?;
    let fonts = vangogh_ai::fonts::revision();
    let (version, png) = crate::workspace::blocking(move || -> ApiResult<(u32, Option<Vec<u8>>)> {
        let lib = load_latest(&dir)?;
        let doc = lib.preview()?;
        if doc.get(q.node).is_none_or(|n| !n.kind.is_scene()) {
            return Err(ApiError::not_found(format!("no layer {} in that library", q.node)));
        }
        // Drawn on what it sits on: an opaque fill above it in the library (a variant's set),
        // else what its item sat on in the library file.
        let above: Vec<NodeId> = doc
            .ancestors(q.node)
            .take_while(|a| doc.get(*a).is_some_and(|n| n.kind != NodeKind::Definitions))
            .collect();
        let item = above.last().copied().unwrap_or(q.node);
        let backdrop = above
            .iter()
            .find_map(|a| doc.get(*a).and_then(opaque_fill))
            .or_else(|| lib.backdrops.get(&item.to_string()).copied());
        Ok((lib.version, crate::thumbs::render_layers_on(&doc, &[q.node], &blobs, backdrop)))
    })
    .await?;
    let current = q.v.as_deref() == Some(&format!("{version}-{fonts}")) && fonts == vangogh_ai::fonts::revision();
    let cache = if current { "private, max-age=31536000, immutable" } else { "private, no-cache" };
    Ok(match png {
        Some(png) => ([(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, cache)], png).into_response(),
        None => (StatusCode::NO_CONTENT, [(header::CACHE_CONTROL, cache)]).into_response(),
    })
}

/// The library items a document has copies of, by library file: (key, version, name, kind).
fn used_items(doc: &Doc) -> BTreeMap<String, Vec<(String, String, String, LibraryItemKind)>> {
    let mut out: BTreeMap<String, Vec<_>> = BTreeMap::new();
    for n in doc.document().nodes.values() {
        let Some(l) = n.library.as_deref() else { continue };
        let in_set = n.parent.and_then(|p| doc.get(p)).is_some_and(|p| p.kind == NodeKind::ComponentSet);
        let kind = match n.kind {
            NodeKind::ComponentSet => LibraryItemKind::ComponentSet,
            NodeKind::Component if !in_set => LibraryItemKind::Component,
            NodeKind::Variable => LibraryItemKind::Variable,
            NodeKind::Style => LibraryItemKind::Style,
            _ => continue,
        };
        out.entry(l.file_key.clone()).or_default().push((l.key.clone(), l.version.clone(), n.name.clone(), kind));
    }
    out
}

/// What a file's copies of `items` (key, version, name, kind) miss of `latest`, given the
/// versions they came from (`read`: a published version, if it can be read).
fn item_updates(
    items: &[(String, String, String, LibraryItemKind)],
    (latest, latest_items): (u32, &[LibraryItem]),
    read: &mut dyn FnMut(u32) -> Option<Vec<LibraryItem>>,
) -> Vec<ItemUpdate> {
    let mut cache: HashMap<u32, Option<HashMap<String, String>>> = HashMap::new();
    let now: HashMap<&str, &str> = latest_items.iter().map(|i| (i.key.as_str(), i.hash.as_str())).collect();
    let mut out = vec![];
    for (key, version, name, kind) in items {
        if version.parse::<u32>().ok() == Some(latest) {
            continue;
        }
        let change = match now.get(key.as_str()) {
            None => ItemChange::Removed,
            Some(hash) => {
                let then = version.parse::<u32>().ok().and_then(|v| {
                    cache
                        .entry(v)
                        .or_insert_with(|| read(v).map(|items| items.into_iter().map(|i| (i.key, i.hash)).collect()))
                        .as_ref()
                        .and_then(|h| h.get(key).cloned())
                });
                // A copy from a version that can't be read (or from a paste) may differ.
                if then.as_deref() == Some(*hash) {
                    continue;
                }
                ItemChange::Changed
            }
        };
        out.push(ItemUpdate { key: key.clone(), name: name.clone(), kind: *kind, from: version.clone(), change });
    }
    out
}

/// `GET /api/files/:id/library/updates`: per library the file uses, the items a newer version
/// changed or removed.
pub async fn updates(State(app): State<AppState>, Path(file_id): Path<String>) -> ApiResult<Json<Vec<LibraryUpdates>>> {
    let d = app.hub.open(&file_id).await?;
    let used = used_items(&d.state.lock().await.doc);
    let mut out = vec![];
    for (file, items) in used {
        // A library that's gone (or never published) has no updates.
        let Ok(dir) = library_dir(&app.ws, &file).await else { continue };
        let list = crate::workspace::blocking(move || -> ApiResult<Option<LibraryUpdates>> {
            let Some(latest) = latest(&dir)? else { return Ok(None) };
            let found = item_updates(&items, (latest.version, &latest.items), &mut |v| {
                Some(load_version(&dir, v).ok()?.items.clone())
            });
            Ok((!found.is_empty()).then(|| LibraryUpdates {
                file: latest.file_id.clone(),
                file_name: latest.file_name.clone(),
                version: latest.version,
                items: found,
            }))
        })
        .await?;
        out.extend(list);
    }
    Ok(Json(out))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateBody {
    /// The editing session (`welcome.sessionId`) whose undo history gets the update.
    session: u32,
    /// The libraries to take updates of (Update all: every library with updates).
    updates: Vec<LibraryPick>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LibraryPick {
    /// The library's file id.
    file: String,
    /// Only these items (keys); default: every item of the library the file has.
    #[serde(default)]
    items: Option<Vec<String>>,
}

/// `POST /api/files/:id/library/update`.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UpdateResult {
    pub tx_id: String,
    pub label: String,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// `POST /api/files/:id/library/update` `{session, updates: [{file, items?}]}`: the file's copies
/// of those libraries' items brought to their latest versions — all of it one undoable change of
/// that session.
pub async fn update(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Json(body): Json<UpdateBody>,
) -> ApiResult<Json<UpdateResult>> {
    if body.updates.is_empty() {
        return Err(ApiError::bad_request("updates names no library"));
    }
    let mut picks = vec![];
    for pick in body.updates {
        let (version, defs) = all_definitions(&app, &pick.file).await?;
        picks.push(
            json!({ "file": pick.file, "version": version.to_string(), "definitions": defs, "items": pick.items }),
        );
    }
    let d = app.hub.open(&file_id).await?;
    let mut guard = d.state.lock().await;
    let st = &mut *guard;
    let actor = crate::docs::person(body.session);
    let s = st
        .sessions
        .get_mut(&body.session)
        .ok_or_else(|| vangogh_commands::CommandError::new("no_session", "session has ended"))?;
    // Each library's update is planned on the document as the ones before it leave it.
    let mut scratch = (picks.len() > 1).then(|| st.doc.clone());
    let (mut ops, mut labels) = (vec![], vec![]);
    let mut transfers = vec![];
    let several = picks.len() > 1;
    for args in picks {
        let source = ImageSource::for_command("library.update", &args);
        let doc = scratch.as_ref().unwrap_or(&st.doc);
        let planned =
            match app.registry.plan(&mut CommandCtx::new(doc, &mut s.ids, actor.clone()), "library.update", args) {
                // Update all: a library whose items are up to date already adds nothing.
                Err(e) if several && e.code == "no_op" => continue,
                r => r?,
            };
        if let Some(doc) = scratch.as_mut() {
            doc.apply(vangogh_doc::Transaction::new(planned.tx.ops.clone(), actor.clone(), planned.tx.label.clone()))
                .map_err(|e| ApiError::internal(e.message))?;
        }
        if let Some(transfer) = source.and_then(|src| src.requested(&planned.tx.ops)) {
            transfers.push(transfer);
        }
        labels.push(planned.tx.label);
        ops.extend(planned.tx.ops);
    }
    if ops.is_empty() {
        return Err(vangogh_commands::CommandError::new("no_op", "these items are up to date").into());
    }
    let label = if labels.len() == 1 { labels.remove(0) } else { "Update library items".to_string() };
    let mut guard = app.hub.transfer_images(&d, guard, body.session, transfers).await?;
    let committed = crate::docs::apply_ops_locked(&d, &mut guard, body.session, ops, &label).await?;
    Ok(Json(UpdateResult {
        tx_id: committed.event.map(|e| e.tx.id.clone()).unwrap_or_default(),
        label,
        can_undo: committed.can_undo,
        can_redo: committed.can_redo,
    }))
}

// --- Swap library ------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwapQuery {
    /// The library the file uses now.
    from: String,
    /// The library to use instead.
    to: String,
}

/// `GET /api/files/:id/library/swap?from=&to=`: Swap library's preview.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LibrarySwapPreview {
    /// The library swapped to, and its latest version.
    pub to: String,
    pub version: u32,
    /// Every item the file has from `from` and its match in `to` (none: "None found").
    pub items: Vec<library_swap::LibrarySwapItem>,
}

/// The latest version of library `file`: its number and all its definitions.
async fn all_definitions(app: &AppState, file: &str) -> ApiResult<(u32, Vec<Node>)> {
    let dir = library_dir(&app.ws, file).await?;
    crate::workspace::blocking(move || -> ApiResult<(u32, Vec<Node>)> {
        let lib = load_latest(&dir)?;
        let all: Vec<NodeId> = lib.items.iter().filter_map(|i| i.key.parse().ok()).collect();
        Ok((lib.version, lib.doc.definitions_of(&all)))
    })
    .await
}

pub async fn swap_preview(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Query(q): Query<SwapQuery>,
) -> ApiResult<Json<LibrarySwapPreview>> {
    let (version, defs) = all_definitions(&app, &q.to).await?;
    let d = app.hub.open(&file_id).await?;
    let doc = d.state.lock().await.doc.clone();
    let from = q.from;
    let items =
        crate::workspace::blocking(move || -> ApiResult<_> { Ok(library_swap::swap_plan(&doc, &from, &defs)) }).await?;
    Ok(Json(LibrarySwapPreview { to: q.to, version, items }))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SwapBody {
    /// The editing session (`welcome.sessionId`) whose undo history gets the swap.
    session: u32,
    from: String,
    to: String,
    /// Also swap the styles instances have from their main components.
    #[serde(default)]
    styles_in_instances: bool,
}

/// `POST /api/files/:id/library/swap`.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SwapResult {
    pub tx_id: String,
    pub label: String,
    /// "None found: …" for each item that kept its old library.
    pub warnings: Vec<String>,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// `POST /api/files/:id/library/swap` `{session, from, to, stylesInInstances?}`: what the file
/// uses from `from` comes from `to`'s latest version instead (`library.swap`), one undoable
/// change of that session.
pub async fn swap(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Json(body): Json<SwapBody>,
) -> ApiResult<Json<SwapResult>> {
    let (version, definitions) = all_definitions(&app, &body.to).await?;
    let name = app.ws.file_meta(&body.to).await?.name;
    let args = json!({
        "from": body.from,
        "to": { "file": body.to, "version": version.to_string(), "definitions": definitions },
        "name": name,
        "stylesInInstances": body.styles_in_instances,
    });
    let d = app.hub.open(&file_id).await?;
    let mut guard = d.state.lock().await;
    let st = &mut *guard;
    let actor = crate::docs::person(body.session);
    let s = st
        .sessions
        .get_mut(&body.session)
        .ok_or_else(|| vangogh_commands::CommandError::new("no_session", "session has ended"))?;
    let source = ImageSource::for_command("library.swap", &args);
    let planned = app.registry.plan(&mut CommandCtx::new(&st.doc, &mut s.ids, actor), "library.swap", args)?;
    if let Some(transfer) = source.and_then(|src| src.requested(&planned.tx.ops)) {
        guard = app.hub.transfer_images(&d, guard, body.session, vec![transfer]).await?;
    }
    let label = planned.tx.label.clone();
    let committed = crate::docs::apply_ops_locked(&d, &mut guard, body.session, planned.tx.ops, &label).await?;
    Ok(Json(SwapResult {
        tx_id: committed.event.map(|e| e.tx.id.clone()).unwrap_or_default(),
        label,
        warnings: planned.warnings,
        can_undo: committed.can_undo,
        can_redo: committed.can_redo,
    }))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IdsBody {
    ids: Vec<NodeId>,
}

/// `POST /api/files/:id/definitions` `{ids}`: what the layers `ids` use of this file's design
/// system, for pasting them into another file (`node.paste`'s `from`). The copies take version
/// "0": they come from the file as it is, not from a published version.
pub async fn file_definitions(
    State(app): State<AppState>,
    Path(file_id): Path<String>,
    Json(body): Json<IdsBody>,
) -> ApiResult<Json<Definitions>> {
    let d = app.hub.open(&file_id).await?;
    let definitions = d.state.lock().await.doc.definitions_closure(&body.ids);
    Ok(Json(Definitions { file: file_id, version: "0".into(), definitions }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, hash: &str) -> LibraryItem {
        LibraryItem {
            key: key.into(),
            kind: LibraryItemKind::Component,
            name: key.into(),
            description: String::new(),
            hash: hash.into(),
            page: None,
            frame: None,
        }
    }

    fn published(version: u32, items: Vec<LibraryItem>) -> Published {
        Published {
            file_id: "lib".into(),
            file_name: "Lib".into(),
            version,
            published_at: String::new(),
            description: String::new(),
            items,
            document: Document::new_with_page("P"),
            backdrops: BTreeMap::new(),
        }
    }

    /// Review-4 #9: where the file system has no hard links, a version is still saved — never
    /// over an existing one (it was a 500 on every publish).
    #[test]
    fn a_version_saves_without_hard_links_and_never_over_another() {
        let dir = tempfile::tempdir().unwrap();
        let unsupported = |_: &FsPath, _: &FsPath| Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
        save_new_with(dir.path(), 1, b"one", unsupported).unwrap();
        assert_eq!(std::fs::read(dir.path().join("1.json")).unwrap(), b"one");
        let e = save_new_with(dir.path(), 1, b"other", unsupported).unwrap_err();
        assert_eq!(e.status, axum::http::StatusCode::CONFLICT);
        assert_eq!(std::fs::read(dir.path().join("1.json")).unwrap(), b"one", "the first stays");
        let e = save_new(dir.path(), 1, b"other").unwrap_err();
        assert_eq!(e.status, axum::http::StatusCode::CONFLICT);
        save_new(dir.path(), 2, b"two").unwrap();
        let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 2, "no temporary files left: {left:?}");
    }

    #[test]
    fn updates_are_items_whose_content_changed_or_went() {
        let v1 = published(1, vec![item("1:1", "a"), item("1:2", "b"), item("1:3", "c")]);
        let v3 = published(3, vec![item("1:1", "a"), item("1:2", "B")]);
        let used = |k: &str, v: &str| (k.to_string(), v.to_string(), k.to_string(), LibraryItemKind::Component);
        let have = [used("1:1", "1"), used("1:2", "1"), used("1:3", "1"), used("1:4", "0"), used("1:1", "3")];
        let mut read = |v: u32| (v == 1).then(|| v1.items.clone());
        let got: Vec<(String, ItemChange)> =
            item_updates(&have, (v3.version, &v3.items), &mut read).into_iter().map(|u| (u.key, u.change)).collect();
        assert_eq!(
            got,
            [
                ("1:2".to_string(), ItemChange::Changed),
                ("1:3".into(), ItemChange::Removed),
                ("1:4".into(), ItemChange::Removed)
            ]
        );
    }
}
