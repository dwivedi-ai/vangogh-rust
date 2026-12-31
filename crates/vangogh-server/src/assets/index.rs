//! An invalid inventory must block both reconciliation and garbage collection.
//! In particular, a truncated file may still contain some recognizable hashes.
use super::{Asset, Folder, INDEX, conflict, safe};
use crate::error::{ApiError, ApiResult};
use crate::workspace::{Workspace, blocking, require_writable};
use std::collections::HashSet;
use std::io::{self, Read};
use std::path::Path;
use vangogh_store::sha256_hex;

const MAX_INDEX_BYTES: u64 = 64 * 1024 * 1024;

fn raw(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
        Ok(m) if m.is_file() && m.len() <= MAX_INDEX_BYTES => (),
        Ok(_) => return Err(io::Error::other("Expected a regular asset index up to 64 MB")),
    }
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut bytes = vec![];
    options.open(path)?.take(MAX_INDEX_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_INDEX_BYTES {
        return Err(io::Error::other("Asset index exceeds 64 MB"));
    }
    Ok(Some(bytes))
}

fn decode(bytes: &[u8]) -> io::Result<Vec<Asset>> {
    let assets = serde_json::from_slice::<Vec<Asset>>(bytes)?;
    let mut ids = HashSet::new();
    let mut paths = HashSet::new();
    for asset in &assets {
        let mut revisions = HashSet::new();
        if !crate::model::valid_id(&asset.id)
            || !ids.insert(&asset.id)
            || !safe(&asset.path)
            || !paths.insert(&asset.path)
            || !asset.revisions.iter().all(|h| vangogh_schema::is_blob_hash(h) && revisions.insert(h))
            || !revisions.contains(&asset.hash)
            || asset.history.keys().any(|h| h == &asset.hash || !revisions.contains(h))
        {
            return Err(io::Error::other("Invalid asset identity, path or revision history"));
        }
    }
    Ok(assets)
}

pub(crate) fn retain_revisions(meta: &Path, mut keep: impl FnMut(String)) -> io::Result<()> {
    if let Some(bytes) = raw(&meta.join(INDEX))? {
        for asset in decode(&bytes)? {
            for hash in asset.revisions {
                keep(hash);
            }
        }
    }
    Ok(())
}

impl Folder {
    /// Mutations must not touch a visible original or store a new blob when
    /// the index is already known to be read-only.
    pub(super) async fn editable(ws: &Workspace, project: &str) -> ApiResult<Self> {
        ws.ensure_project_writable(project).await?;
        let folder = Self::open(ws, project).await?;
        folder.index_writable()?;
        Ok(folder)
    }

    pub(super) fn index_writable(&self) -> ApiResult<()> {
        writable(&self.index)
    }

    pub(super) async fn check_current(&self) -> ApiResult<()> {
        let path = self.index.clone();
        let expected = self.fingerprint.clone();
        blocking(move || check_index(&path, expected.as_deref())).await
    }

    pub(super) async fn load(index: &Path) -> ApiResult<(Vec<Asset>, Option<String>)> {
        let path = index.to_path_buf();
        blocking(move || {
            let Some(bytes) = raw(&path)? else { return Ok::<_, io::Error>((vec![], None)) };
            Ok((decode(&bytes)?, Some(sha256_hex(&bytes))))
        })
        .await
        .map_err(|_| conflict("Cannot read the project asset index. Its original contents were preserved."))
    }

    pub(super) async fn save(&mut self, assets: &[Asset]) -> ApiResult<()> {
        self.index_writable()?;
        let bytes = serde_json::to_vec(assets).map_err(|e| ApiError::internal(e.to_string()))?;
        if bytes.len() as u64 > MAX_INDEX_BYTES {
            return Err(conflict("Asset index exceeds 64 MB. The previous index was preserved."));
        }
        let path = self.index.clone();
        let expected = self.fingerprint.clone();
        self.fingerprint = Some(
            blocking(move || {
                let staged = vangogh_io::stage_existing(&path, &bytes)?;
                check_index(&path, expected.as_deref())?;
                if expected.is_none() {
                    staged.commit_new(&path)?;
                } else {
                    staged.commit(&path)?;
                }
                Ok::<_, ApiError>(sha256_hex(&bytes))
            })
            .await?,
        );
        Ok(())
    }
}

fn writable(path: &Path) -> ApiResult<()> {
    require_writable(path.parent().expect("project metadata"))?;
    require_writable(path)
}

fn check_index(path: &Path, expected: Option<&str>) -> ApiResult<()> {
    writable(path)?;
    if raw(path)?.as_deref().map(sha256_hex).as_deref() != expected {
        return Err(conflict("Asset index changed. Refresh before saving."));
    }
    Ok(())
}
