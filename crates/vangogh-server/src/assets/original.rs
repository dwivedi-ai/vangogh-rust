//! Project-level previews and explicit writes to visible originals.
//! Documents keep their immutable revision until a designer changes a fill.
use super::{Asset, Folder, UsageQuery, check_dir, conflict, saved};
use crate::error::{ApiError, ApiResult};
use crate::{AppState, blobs, workspace::blocking};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, Query, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use serde::Deserialize;
use std::{io::ErrorKind, path::PathBuf};
use tokio::{fs, io::AsyncReadExt};
use vangogh_store::sha256_hex;

impl Folder {
    fn asset(&self, id: &str) -> ApiResult<&Asset> {
        self.records.iter().find(|a| a.id == id).ok_or_else(|| ApiError::not_found("No such asset"))
    }

    async fn target(&self, asset: &Asset, create: bool) -> ApiResult<PathBuf> {
        let mut target = self.root.clone();
        for part in asset.path.split('/') {
            if !check_dir(&target, create).await? {
                return Err(conflict("Original unavailable. Refresh the asset list."));
            }
            target.push(part);
        }
        Ok(target)
    }

    async fn retained(&self, app: &AppState, project: &str, hash: &str) -> ApiResult<Vec<u8>> {
        let path = self.index.with_file_name("blobs").join(hash);
        let m = fs::symlink_metadata(path).await.map_err(|_| conflict("The retained revision is unavailable"))?;
        if !m.is_file() || m.len() > blobs::MAX_BLOB_BYTES as u64 {
            return Err(conflict("Invalid retained revision"));
        }
        let (bytes, _) = blobs::get(&*app.storage.blobs, project, hash).await?;
        Ok(bytes)
    }
}

pub async fn preview(
    State(app): State<AppState>,
    Path((project, id)): Path<(String, String)>,
    Query(query): Query<UsageQuery>,
) -> ApiResult<impl IntoResponse> {
    let folder = Folder::open(&app.ws, &project).await?;
    let asset = folder.asset(&id)?;
    let hash = query.hash.as_ref().unwrap_or(&asset.hash);
    if !asset.revisions.contains(hash) {
        return Err(ApiError::not_found("No such asset revision"));
    }
    let bytes = folder.retained(&app, &project, hash).await?;
    let details = if *hash == asset.hash { Some(&asset.current) } else { asset.history.get(hash) };
    let text = details.is_some_and(|r| matches!(r.mime.as_str(), "text/plain" | "text/markdown"));
    let mime = if text && super::reference::plain(&bytes) || super::reference::text_mime(&asset.path, &bytes).is_some()
    {
        // Markdown and untrusted HTML-like snippets always remain plain text.
        "text/plain; charset=utf-8"
    } else {
        blobs::dimensions(&bytes)?.0
    };
    Ok((
        [
            (header::CONTENT_TYPE, mime),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    ))
}

pub(super) async fn read_original(path: &std::path::Path) -> ApiResult<Vec<u8>> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let mut bytes = vec![];
    options.open(path).await?.take(blobs::MAX_BLOB_BYTES as u64 + 1).read_to_end(&mut bytes).await?;
    Ok(bytes)
}

fn unconfirmed(path: &std::path::Path, error: vangogh_io::IoError) -> ApiError {
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "asset_save_unconfirmed",
        format!("Could not confirm the save at {}. Refresh Project assets before retrying ({error}).", path.display()),
    )
}

pub(super) async fn write_new(path: PathBuf, data: Bytes) -> ApiResult<bool> {
    blocking(move || {
        crate::workspace::require_writable(path.parent().expect("asset folder"))?;
        let staged = vangogh_io::stage_existing(&path, &data)?;
        match staged.commit_new(&path) {
            Ok(()) => Ok(true),
            Err(vangogh_io::IoError::Write { source, .. }) if source.kind() == ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(unconfirmed(&path, e)),
        }
    })
    .await
}

async fn recover(folder: &mut Folder, asset: &Asset, bytes: Bytes) -> ApiResult<()> {
    if !asset.missing {
        return Err(conflict("The original is still present"));
    }
    folder.check_current().await?;
    let target = folder.target(asset, true).await?;
    if !write_new(target, bytes).await? {
        return Err(conflict("Another file is using that name"));
    }
    let mut records = std::mem::take(&mut folder.records);
    records.iter_mut().find(|a| a.id == asset.id).expect("indexed asset").missing = false;
    folder.save(&records).await.map_err(|e| saved(&format!("assets/{}", asset.path), e))
}

pub async fn restore(
    State(app): State<AppState>,
    Path((project, id)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    let _guard = super::lock_project(&project).await;
    let mut folder = Folder::editable(&app.ws, &project).await?;
    let asset = folder.asset(&id)?.clone();
    let bytes = folder.retained(&app, &project, &asset.hash).await?;
    recover(&mut folder, &asset, bytes.into()).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Action {
    Locate,
    Replace,
}

#[derive(Deserialize)]
pub struct Original {
    hash: String,
    action: Action,
}

pub async fn original(
    State(app): State<AppState>,
    Path((project, id)): Path<(String, String)>,
    Query(query): Query<Original>,
    bytes: Bytes,
) -> ApiResult<Json<Asset>> {
    let _guard = super::lock_project(&project).await;
    let mut folder = Folder::editable(&app.ws, &project).await?;
    let mut asset = folder.asset(&id)?.clone();
    if query.hash != asset.hash {
        return Err(conflict("The original changed. Refresh before continuing."));
    }
    if matches!(query.action, Action::Locate) {
        if sha256_hex(&bytes) != asset.hash {
            return Err(conflict("This file does not match the missing revision. Choose its exact original."));
        }
        // An exact copy can also restore a missing blob after moving a project.
        app.storage.blobs.put(&project, bytes.to_vec()).await.map_err(crate::docs::store_err)?;
        recover(&mut folder, &asset, bytes).await?;
        asset.missing = false;
        return Ok(Json(asset));
    }

    let expected = blobs::inspect(&bytes)?;
    if asset.missing || expected.hash == asset.hash {
        return Err(conflict("Choose a different image to replace an available original."));
    }
    let target = folder.target(&asset, false).await?;
    crate::workspace::require_writable(target.parent().expect("asset folder"))?;
    let changed = || conflict("The original was moved, changed or made read-only. Refresh before replacing it.");
    let m = fs::symlink_metadata(&target).await.map_err(|_| changed())?;
    if !m.is_file() || m.permissions().readonly() || m.len() != asset.current.bytes as u64 {
        return Err(changed());
    }
    crate::workspace::require_writable(&target)?;
    let old = read_original(&target).await?;
    if sha256_hex(&old) != asset.hash {
        return Err(changed());
    }
    blobs::dimensions(&old)?;
    // Make both revisions durable before touching a designer's original.
    for content in [old, bytes.to_vec()] {
        app.storage.blobs.put(&project, content).await.map_err(crate::docs::store_err)?;
    }
    let path = target.clone();
    let staged = blocking(move || vangogh_io::stage_existing(&path, &bytes)).await?;
    app.ws.ensure_project_writable(&project).await?;
    folder.check_current().await?;
    let path = folder.target(&asset, false).await?;
    if !fs::symlink_metadata(&path).await.is_ok_and(|m| m.is_file() && !m.permissions().readonly())
        || sha256_hex(&read_original(&path).await?) != asset.hash
    {
        return Err(changed());
    }
    blocking(move || staged.commit(&path).map_err(|e| unconfirmed(&path, e))).await?;
    let partial = |e| saved(&format!("assets/{}", asset.path), e);
    let inventory = folder.reconcile(&app.storage, &project, Some(&asset.path)).await.map_err(partial)?;
    inventory
        .assets
        .into_iter()
        .find(|a| a.id == id && a.hash == expected.hash)
        .map(Json)
        .ok_or_else(|| partial(changed()))
}
