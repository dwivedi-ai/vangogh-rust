//! Selection lives in the user's settings. A damaged preference never grants
//! access to the default workspace or causes a different project to be opened.
use super::{ApiError, ApiResult, mount};
use crate::model::valid_id;
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use vangogh_store::fs::open_regular;

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preference {
    pub(super) root: PathBuf,
    /// Existing preferences without this field remain readable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) workspace_id: Option<String>,
}

const PREFERENCE: &str = "workspace.json";

fn previous(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let file = match open_regular(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    // Only a folder path and an optional ULID belong here. A device or
    // arbitrary large file must not hold up the local settings screen.
    const LIMIT: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT as usize {
        return Err(std::io::Error::other("workspace preference is too large"));
    }
    Ok(Some(bytes))
}

fn parse(bytes: &[u8]) -> Result<Preference> {
    let p: Preference = serde_json::from_slice(bytes)?;
    if !p.root.is_absolute() || p.workspace_id.as_ref().is_some_and(|id| !valid_id(id)) {
        bail!("Invalid workspace path or identity");
    }
    Ok(p)
}

pub(super) fn saved(user: Option<&Path>) -> Result<Option<Preference>> {
    let Some(user) = user else { return Ok(None) };
    let path = user.join(PREFERENCE);
    previous(&path)?.as_deref().map(parse).transpose().with_context(|| format!("reading {}", path.display()))
}

/// Preserve a broken regular preference only when the user explicitly chooses
/// a replacement. Check for concurrent changes before replacing the original.
pub(super) fn save(user: &Path, root: PathBuf) -> ApiResult<()> {
    let path = user.join(PREFERENCE);
    let original = previous(&path).map_err(|e| {
        ApiError::bad_request(format!(
            "Unable to preserve {}. Check that it is a regular settings file. {e}",
            path.display()
        ))
    })?;
    mount::require_writable(&path)?;
    if let Some(bytes) = original.as_ref().filter(|bytes| parse(bytes).is_err()) {
        let archive = user.join(format!("workspace.corrupt-{}.json", crate::model::new_id()));
        vangogh_io::stage_existing(&archive, bytes)?.commit_new(&archive)?;
        tracing::warn!(path = %archive.display(), "Preserved a broken workspace preference");
    }
    let workspace_id = Some(bind(&root)?);
    let bytes = serde_json::to_vec_pretty(&Preference { root, workspace_id })
        .map_err(|e| ApiError::bad_request(e.to_string()))?;
    let next = vangogh_io::stage(&path, &bytes)?;
    if original.is_none() {
        next.commit_new(&path)?;
    } else if previous(&path)? == original {
        next.commit(&path)?;
    } else {
        return Err(ApiError::bad_request("The workspace preference changed. Refresh settings and try again."));
    }
    Ok(())
}

/// Clap resolves --workspace before VANGOGH_WORKSPACE. Only a development
/// sandbox or a new default root may be created during startup.
pub fn launch_root(explicit: Option<&Path>, dev: bool, home: Option<&Path>, user: Option<&Path>) -> Result<PathBuf> {
    let root = if let Some(path) = explicit {
        path.to_owned()
    } else if dev {
        let dir = PathBuf::from(".dev-workspace");
        fs::create_dir_all(&dir)?;
        dir
    } else {
        match saved(user) {
            Ok(Some(preference)) => return Ok(preference.root),
            Ok(None) => {}
            Err(e) => {
                // Nothing selected. Workspace::launch leaves the lease empty,
                // keeping only settings and independent services available.
                tracing::warn!(%e, "No workspace selected, choose one in settings");
                return Ok(PathBuf::new());
            }
        }
        let home = home.context("no home directory, pass --workspace")?;
        let legacy = home.join("vanGogh");
        if legacy.try_exists()? || legacy.is_symlink() {
            legacy
        } else {
            let dir = home.join("vangogh-workspace");
            if !dir.try_exists()? {
                fs::create_dir(&dir)?;
            }
            dir
        }
    };
    Ok(if root.is_dir() { root.canonicalize()? } else { std::path::absolute(root)? })
}

pub(super) fn expected_identity(user: Option<&Path>, root: &Path) -> Result<Option<String>> {
    Ok(saved(user)?.filter(|p| p.root == root).and_then(|p| p.workspace_id))
}

const ID: &str = ".vangogh-workspace/id";

pub(super) fn identity(root: &Path) -> Result<Option<String>> {
    let file = root.join(ID);
    if file.is_symlink() || root.join(".vangogh-workspace").is_symlink() {
        bail!("Workspace settings must be stored inside the workspace folder.");
    }
    match open_regular(&file).and_then(|file| std::io::read_to_string(file.take(27))) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
        Ok(id) if crate::model::valid_id(&id) => Ok(Some(id)),
        Ok(_) => bail!("Invalid workspace identity in {}", file.display()),
    }
}

/// Bind only an explicit preference to the selected volume. Legacy and
/// development roots never need a write just to be opened.
fn bind(root: &Path) -> ApiResult<String> {
    if let Some(id) = identity(root).map_err(|e| ApiError::bad_request(e.to_string()))? {
        return Ok(id);
    }
    let id = crate::model::new_id();
    let dir = root.join(".vangogh-workspace");
    if !dir.is_dir() {
        fs::create_dir(&dir)?;
    }
    let file = root.join(ID);
    vangogh_io::stage_existing(&file, id.as_bytes())?.commit_new(&file)?;
    Ok(id)
}
