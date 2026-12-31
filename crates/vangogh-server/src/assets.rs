//! On-demand reconciliation of visible originals against immutable project blobs.
//! The index is an additional GC root, including missing originals and previous revisions.
mod credit;
pub use credit::{Credit, credit};
pub(crate) mod history;
pub(crate) mod index;
mod original;
mod picture;
mod portable;
mod reference;
pub(crate) use portable::import_carried;
pub mod reveal;
pub use original::{original, preview, restore};

use crate::error::{ApiError, ApiResult};
use crate::{AppState, blobs, model, workspace::blocking};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    io::ErrorKind,
    path::{Component, PathBuf},
};
use tokio::fs;

pub const INDEX: &str = "assets.json";

/// The stable project ID covers all linked paths and file aliases. Keep its
/// scan, upload and collection mutually exclusive without blocking other drives.
pub(crate) async fn lock_project(id: &str) -> tokio::sync::OwnedMutexGuard<()> {
    use std::sync::LazyLock;
    static ACTIVE: LazyLock<crate::workspace::KeyLocks> = LazyLock::new(Default::default);
    ACTIVE.get(id).lock_owned().await
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Asset {
    id: String,
    path: String,
    hash: String,
    missing: bool,
    revisions: Vec<String>,
    #[serde(flatten)]
    current: Revision,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    history: BTreeMap<String, Revision>,
}

#[derive(Serialize, Deserialize, PartialEq, Clone)]
#[serde(rename_all = "camelCase")]
struct Revision {
    bytes: usize,
    mime: String,
    width: Option<u32>,
    height: Option<u32>,
    origin: String,
    retrieved_at: String,
    attribution: String,
    license: String,
}

#[derive(Serialize)]
pub struct Inventory {
    assets: Vec<Asset>,
    skipped: usize,
    /// Current originals could not be reconciled against the saved revisions.
    #[serde(rename = "recordedOnly", skip_serializing_if = "std::ops::Not::not")]
    recorded_only: bool,
}

#[derive(Deserialize)]
pub struct Import {
    name: String,
}

struct Folder {
    root: PathBuf,
    index: PathBuf,
    records: Vec<Asset>,
    fingerprint: Option<String>,
}

fn conflict(why: &str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "asset_conflict", why)
}

/// An external edit or I/O error can still race publication. The original
/// belongs to the user once published. Never delete it to hide a failed save.
fn saved(location: &str, cause: ApiError) -> ApiError {
    ApiError::new(
        cause.status,
        "asset_saved_unindexed",
        format!(
            "Saved {location}. Could not confirm the index update. Refresh Project assets before retrying. {}",
            cause.message
        ),
    )
    .with("committed", true)
    .with("cause", cause.code)
}

// Paths recovered from a portable project index are just as untrusted as request data.
fn safe(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && !path.chars().any(char::is_control)
        && path.split('/').all(|part| {
            !part.starts_with('.')
                && matches!(std::path::Path::new(part).components().next(), Some(Component::Normal(_)))
        })
}

async fn check_dir(path: &std::path::Path, create: bool) -> ApiResult<bool> {
    match fs::symlink_metadata(path).await {
        Ok(m) if m.is_dir() => Ok(true),
        Ok(_) => Err(conflict("Asset folders must be directories, not symbolic links")),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if create {
                crate::workspace::require_writable(path.parent().expect("asset directory"))?;
                fs::create_dir(path).await?;
            }
            Ok(create)
        }
        Err(e) => Err(e.into()),
    }
}

impl Folder {
    async fn open(ws: &crate::workspace::Workspace, project: &str) -> ApiResult<Self> {
        let dir = ws.project_folder(project).await?;
        let meta = dir.join(".vangogh");
        check_dir(&meta, false).await?;
        check_dir(&meta.join("blobs"), false).await?;
        let index = meta.join(INDEX);
        let (mut records, fingerprint) = Self::load(&index).await?;
        // A portable index may predate URL redaction or have been edited outside
        // the app. Never forward credentials to the UI or an agent.
        for asset in &mut records {
            for revision in std::iter::once(&mut asset.current).chain(asset.history.values_mut()) {
                revision.attribution = credit::public_field(&revision.attribution);
                revision.license = credit::public_field(&revision.license);
                if !matches!(revision.origin.as_str(), "filesystem" | "import" | "unknown" | "generated") {
                    revision.origin =
                        vangogh_ai::research::source_url(&revision.origin).unwrap_or_else(|| "unknown".into());
                }
            }
        }
        Ok(Self { root: dir.join("assets"), index, records, fingerprint })
    }

    async fn reconcile(
        &mut self,
        storage: &crate::storage::Storage,
        project: &str,
        imported: Option<&str>,
    ) -> ApiResult<Inventory> {
        self.reconcile_imports(storage, project, |name| imported == Some(name)).await
    }

    async fn reconcile_imports(
        &mut self,
        storage: &crate::storage::Storage,
        project: &str,
        imported: impl Fn(&str) -> bool,
    ) -> ApiResult<Inventory> {
        let mut skipped = 0;
        let mut pending = Vec::new();
        if check_dir(&self.root, false).await? {
            pending.push(self.root.clone());
        }
        let mut found = BTreeMap::new();
        while let Some(dir) = pending.pop() {
            let mut entries = fs::read_dir(dir).await?;
            while let Some(entry) = entries.next_entry().await? {
                let path = entry.path();
                let relative = path.strip_prefix(&self.root).expect("under assets");
                let Some(name) = relative.to_str() else {
                    skipped += 1;
                    continue;
                };
                // The portable index always uses '/'. Only translate native
                // separators on Windows, never a literal backslash on Unix.
                #[cfg(windows)]
                let normalized = name.replace('\\', "/");
                #[cfg(windows)]
                let name = normalized.as_str();
                if !safe(name) {
                    skipped += 1;
                    continue;
                }
                let kind = entry.file_type().await?;
                if kind.is_dir() {
                    pending.push(path);
                    continue;
                }
                if !kind.is_file() || entry.metadata().await?.len() > blobs::MAX_BLOB_BYTES as u64 {
                    skipped += 1;
                    continue;
                }
                let bytes = original::read_original(&path).await?;
                if bytes.len() > blobs::MAX_BLOB_BYTES {
                    skipped += 1;
                    continue;
                }
                let info = blobs::dimensions(&bytes).ok();
                let text = info.is_none().then(|| reference::text_mime(name, &bytes)).flatten();
                let size = bytes.len();
                let hash = storage.blobs.put(project, bytes).await.map_err(crate::docs::store_err)?;
                found.insert(name.to_owned(), (hash, size, info, text));
            }
        }
        let mut assets = self.records.clone();
        let mut existing = HashMap::new();
        let mut candidates: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, a) in assets.iter_mut().enumerate() {
            a.missing = !found.contains_key(&a.path);
            if a.missing {
                candidates.entry(a.hash.clone()).or_default().push(i);
            }
            existing.insert(a.path.clone(), i);
        }
        let mut counts = HashMap::new();
        for (name, (hash, ..)) in &found {
            if !existing.contains_key(name) {
                *counts.entry(hash.clone()).or_insert(0usize) += 1;
            }
        }
        for (name, (hash, bytes, info, text)) in found {
            // Reuse a missing identity only for one unambiguous rename.
            let previous = existing.get(&name).copied().or_else(|| match candidates.get(&hash)?.as_slice() {
                [i] if counts.get(&hash) == Some(&1) && !imported(&name) => Some(*i),
                _ => None,
            });
            if let Some(i) = previous
                && assets[i].hash == hash
            {
                if let Some(mime) = text
                    && assets[i].current.mime == "application/octet-stream"
                {
                    assets[i].current.mime = mime.into();
                }
                assets[i].path = name;
                assets[i].missing = false;
                continue;
            }
            let mut revisions = previous.map(|i| assets[i].revisions.clone()).unwrap_or_default();
            if !revisions.contains(&hash) {
                revisions.push(hash.clone());
            }
            let mut history = BTreeMap::new();
            if let Some(i) = previous {
                let old = &mut assets[i];
                history = std::mem::take(&mut old.history);
                history.insert(old.hash.clone(), old.current.clone());
            }
            let current = history.remove(&hash).unwrap_or_else(|| Revision {
                origin: if imported(&name) { "import" } else { "filesystem" }.into(),
                bytes,
                retrieved_at: model::now(),
                mime: info.map(|(mime, ..)| mime).or(text).unwrap_or("application/octet-stream").into(),
                width: info.map(|(_, w, _)| w),
                height: info.map(|(_, _, h)| h),
                attribution: "unknown".into(),
                license: "unknown".into(),
            });
            let asset = Asset {
                id: previous.map_or_else(model::new_id, |i| assets[i].id.clone()),
                path: name,
                hash,
                missing: false,
                revisions,
                current,
                history,
            };
            if let Some(i) = previous {
                assets[i] = asset;
            } else {
                assets.push(asset);
            }
        }
        assets.sort_by(|a, b| a.path.cmp(&b.path));
        if assets != self.records {
            self.save(&assets).await?;
        }
        Ok(Inventory { assets, skipped, recorded_only: false })
    }
}

struct Lookup {
    ws: std::sync::Arc<crate::workspace::Workspace>,
    project: String,
}

impl std::fmt::Debug for Lookup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProjectAssets")
    }
}

pub(crate) fn lookup(
    ws: std::sync::Arc<crate::workspace::Workspace>,
    project: &str,
) -> std::sync::Arc<dyn vangogh_ai::agent::ProjectAssets> {
    std::sync::Arc::new(Lookup { ws, project: project.into() })
}

impl vangogh_ai::agent::ProjectAssets for Lookup {
    fn save_reference(
        &self,
        item: vangogh_ai::research::TextReference,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, String>> + Send + '_>> {
        Box::pin(reference::save(&self.ws, &self.project, item))
    }

    fn save_picture(
        &self,
        file: std::path::PathBuf,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async move { picture::save(&self.ws, &self.project, file).await.map_err(|e| e.message) })
    }

    fn record_source(
        &self,
        credit: vangogh_ai::research::AssetSource,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<String, String>> + Send + '_>> {
        Box::pin(credit::record(&self.ws, &self.project, credit))
    }

    fn verify(
        &self,
        pins: Vec<vangogh_ai::research::AssetReference>,
    ) -> std::pin::Pin<Box<dyn Future<Output = Result<(), String>> + Send + '_>> {
        Box::pin(async move {
            let folder = Folder::open(&self.ws, &self.project).await.map_err(|e| e.message)?;
            let mut hashes = std::collections::HashSet::new();
            for pin in pins {
                if !folder.records.iter().any(|a| a.id == pin.id && a.revisions.contains(&pin.hash)) {
                    return Err("Unknown project asset revision. Check find_project_assets before saving.".into());
                }
                hashes.insert(pin.hash);
            }
            let dir = folder.index.with_file_name("blobs");
            blocking(move || {
                for hash in hashes {
                    blobs::read_checked(&dir, &hash, std::io::sink()).map_err(|_| {
                        conflict("A referenced revision is missing or damaged. Restore the exact bytes before saving.")
                    })?;
                }
                Ok::<_, ApiError>(())
            })
            .await
            .map_err(|e| e.message)
        })
    }

    fn lookup(&self, query: String) -> std::pin::Pin<Box<dyn Future<Output = Result<String, String>> + Send + '_>> {
        Box::pin(async move {
            let storage = crate::storage::Storage::local(&self.ws);
            let inventory = inventory(&self.ws, &storage, &self.project).await.map_err(|e| e.message)?;
            let q = query.to_lowercase();
            // Newest first: what this run just saved comes before the twelve listed run out.
            let mut assets = inventory.assets;
            assets.sort_by(|a, b| b.current.retrieved_at.cmp(&a.current.retrieved_at));
            let mut matches = assets.into_iter().filter(|a| {
                a.path.to_lowercase().contains(&q) || a.id.eq_ignore_ascii_case(&q) || a.revisions.contains(&q)
            });
            let items = matches
                .by_ref()
                .take(12)
                .map(|a| {
                    let selected = if a.revisions.contains(&q) { &q } else { &a.hash };
                    let revision = if *selected == a.hash {
                        &a.current
                    } else if let Some(revision) = a.history.get(selected) {
                        revision
                    } else {
                        // Early indexes kept the original hashes only.
                        return serde_json::json!({"id":a.id,"path":a.path,"hash":selected,"currentHash":a.hash,
                            "missing":a.missing,"origin":"unknown","attribution":"unknown","license":"unknown",
                            "revisionCount":a.revisions.len()});
                    };
                    serde_json::json!({"id":a.id,"path":a.path,"hash":selected,"currentHash":a.hash,
                    "bytes":revision.bytes,"mime":revision.mime,"width":revision.width,"height":revision.height,
                    "missing":a.missing,"origin":revision.origin,"retrievedAt":revision.retrieved_at,
                    "attribution":revision.attribution,"license":revision.license,"revisionCount":a.revisions.len()})
                })
                .collect::<Vec<_>>();
            let mut result =
                serde_json::json!({"assets":items,"more":matches.next().is_some(),"skipped":inventory.skipped});
            if inventory.recorded_only {
                result["recordedOnly"] = true.into();
            }
            Ok(result.to_string())
        })
    }
}

async fn inventory(
    ws: &crate::workspace::Workspace,
    storage: &crate::storage::Storage,
    project: &str,
) -> ApiResult<Inventory> {
    let _guard = lock_project(project).await;
    let mut folder = Folder::open(ws, project).await?;
    match ws.ensure_project_writable(project).await.and_then(|()| folder.index_writable()) {
        Ok(()) => folder.reconcile(storage, project, None).await,
        Err(e) if e.code == "read_only" => Ok(Inventory { assets: folder.records, skipped: 0, recorded_only: true }),
        Err(e) => Err(e),
    }
}

pub async fn list(State(app): State<AppState>, Path(project): Path<String>) -> ApiResult<Json<Inventory>> {
    Ok(Json(inventory(&app.ws, &app.storage, &project).await?))
}

pub async fn import(
    State(app): State<AppState>,
    Path(project): Path<String>,
    Query(Import { name }): Query<Import>,
    bytes: Bytes,
) -> ApiResult<Json<Asset>> {
    if !safe(&name) || name.contains('/') {
        return Err(ApiError::bad_request("Choose an image filename without folders"));
    }
    let expected = blobs::inspect(&bytes)?;
    let _guard = lock_project(&project).await;
    let mut folder = Folder::editable(&app.ws, &project).await?;
    app.storage.blobs.put(&project, bytes.to_vec()).await.map_err(crate::docs::store_err)?;
    folder.check_current().await?;
    let candidate = folder.write_import(&name, bytes).await?;
    let partial = |e| saved(&format!("assets/{candidate}"), e);
    let inventory = folder.reconcile(&app.storage, &project, Some(&candidate)).await.map_err(partial)?;
    inventory
        .assets
        .into_iter()
        .find(|a| a.path == candidate && a.hash == expected.hash)
        .map(Json)
        .ok_or_else(|| partial(conflict("Imported image changed during reconciliation")))
}

#[derive(Deserialize)]
pub struct UsageQuery {
    hash: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Placement {
    file_id: String,
    file_name: String,
    node_id: String,
    node_name: String,
}

#[derive(Serialize)]
pub struct Usage {
    hash: String,
    scope: &'static str,
    scanned: usize,
    skipped: usize,
    uses: Vec<Placement>,
    history: history::History,
}

/// Each placement names immutable bytes, so identical originals share their
/// results. Active placements and saved references have different semantics.
/// Neither these examples nor an incomplete scan can authorize collection.
pub async fn usage(
    State(app): State<AppState>,
    Path((project, id)): Path<(String, String)>,
    Query(query): Query<UsageQuery>,
) -> ApiResult<Json<Usage>> {
    // Read the last reconciled inventory. Looking up a pin should work even
    // when the original is gone and must not import or rewrite any bytes.
    let folder = Folder::open(&app.ws, &project).await?;
    let asset = folder.records.iter().find(|a| a.id == id).ok_or_else(|| ApiError::not_found("No such asset"))?;
    let hash = query.hash.unwrap_or_else(|| asset.hash.clone());
    if !vangogh_schema::is_blob_hash(&hash) {
        return Err(ApiError::bad_request("Expected a SHA-256 revision hash"));
    }
    if hash != asset.hash && !asset.revisions.contains(&hash) {
        return Err(ApiError::not_found("No such asset revision"));
    }

    let meta = app.ws.project_meta_dir(&project).await?;
    let target = hash.clone();
    let files = app.ws.project_detail(&project).await?.files;
    let (files, history) = blocking(move || {
        let history = history::scan(&meta, &target, &files);
        Ok::<_, ApiError>((files, history))
    })
    .await?;
    let mut result = Usage { hash, scope: "activeDocuments", scanned: 0, skipped: 0, uses: vec![], history };
    for file in files {
        let image = vangogh_doc::Ref::Image(result.hash.clone());
        let users = app
            .hub
            .inspect_document(&file.id, move |doc| {
                doc.users_of(&image)
                    .filter_map(|id| doc.get(id).map(|node| (id, node.name.clone())))
                    .collect::<Vec<_>>()
            })
            .await;
        let Ok(users) = users else {
            result.skipped += 1;
            continue;
        };
        result.scanned += 1;
        result.uses.extend(users.into_iter().map(|(id, name)| Placement {
            file_id: file.id.clone(),
            file_name: file.name.clone(),
            node_id: id.to_string(),
            node_name: name,
        }));
    }
    Ok(Json(result))
}

#[cfg(test)]
#[tokio::test]
async fn agent_lookup_marks_unchecked_originals_until_the_index_is_writable() {
    use std::{fs, sync::Arc};
    let dir = tempfile::tempdir().unwrap();
    let ws = Arc::new(crate::workspace::Workspace::open(dir.path()).await.unwrap());
    let project = ws.create_project("Shop", "").await.unwrap().id;
    let root = ws.project_folder(&project).await.unwrap();
    let original = root.join("assets/checkout.txt");
    let index = root.join(".vangogh/assets.json");
    fs::write(&original, "reference").unwrap();
    let assets = lookup(ws, &project);
    let search = || async {
        serde_json::from_str::<serde_json::Value>(&assets.lookup("checkout".into()).await.unwrap()).unwrap()
    };
    let current = search().await;
    assert!(current.get("recordedOnly").is_none());
    assert_eq!(current["assets"][0]["missing"], false);
    let normal = fs::metadata(&index).unwrap().permissions();
    let mut locked = normal.clone();
    locked.set_readonly(true);
    fs::set_permissions(&index, locked).unwrap();
    fs::remove_file(original).unwrap();
    let stale = search().await;
    fs::set_permissions(index, normal).unwrap();
    assert_eq!(stale["recordedOnly"], true);
    assert_eq!(stale["assets"], current["assets"]);
    let refreshed = search().await;
    assert!(refreshed.get("recordedOnly").is_none());
    assert_eq!(refreshed["assets"][0]["missing"], true);
}
