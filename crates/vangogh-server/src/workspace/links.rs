//! The original link list remains a JSON array of paths. Its companion stores
//! the manifest IDs we observed when the user chose those folders, so a new
//! drive mounted at an old path cannot silently replace a linked project.
use super::{ApiError, ApiResult, PROJECT_CONFIG, ProjectEntry, Workspace, backup, blocking, mount};
use axum::http::StatusCode;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

const PATHS: &str = "linked-projects.json";
const IDENTITIES: &str = "linked-identities.json";

fn nested() -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "nested_project",
        "Keep projects and backups in separate folders. Move the nested folder out before continuing.",
    )
}

/// A parent can belong to another workspace. A malformed or redirected
/// manifest still marks that boundary, even if it cannot be opened here.
pub(super) fn outside_project(dir: &Path) -> ApiResult<()> {
    for parent in dir.ancestors().skip(1) {
        match parent.join(PROJECT_CONFIG).symlink_metadata() {
            Ok(_) => return Err(nested()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub(super) enum Tree {
    New,
    Move,
    Purge,
    Drafts,
}

/// Only when initializing or moving/removing a tree. A legacy child can
/// have a separate writer, or belong to an entirely different workspace.
/// One directory handle per level, no file reads or symlink traversal.
pub(super) async fn check_tree(dir: &Path, operation: Tree) -> ApiResult<()> {
    let root = dir.to_owned();
    blocking(move || {
        let project_root = matches!(operation, Tree::Move | Tree::Purge);
        let inspect = |path: &Path| -> ApiResult<_> {
            if !mount::canonical(path) {
                return Err(nested());
            }
            if matches!(operation, Tree::Drafts | Tree::Purge) {
                mount::require_writable(path)?;
            }
            fs::read_dir(path).map_err(|e| {
                ApiError::new(
                    StatusCode::FORBIDDEN,
                    "unreadable_project",
                    format!("Cannot inspect {}. Check its permissions before continuing ({e}).", path.display()),
                )
            })
        };
        let mut stack = vec![inspect(&root)?];
        while let Some(entries) = stack.last_mut() {
            let Some(entry) = entries.next() else {
                stack.pop();
                continue;
            };
            let entry = entry?;
            let name = entry.file_name();
            if name == backup::CHECKSUM || (name == PROJECT_CONFIG && (!project_root || stack.len() > 1)) {
                return Err(nested());
            }
            if entry.file_type()?.is_dir() {
                stack.push(inspect(&entry.path())?);
            }
        }
        Ok(())
    })
    .await
}

#[derive(Default)]
pub(super) struct Links {
    pub paths: Vec<PathBuf>,
    ids: BTreeMap<PathBuf, String>,
}

fn read<T: serde::de::DeserializeOwned + Default>(path: &Path) -> ApiResult<T> {
    if path.is_symlink() {
        return Err(ApiError::bad_request("Workspace links must be stored inside this workspace."));
    }
    match mount::read_regular(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| {
            ApiError::new(
                StatusCode::CONFLICT,
                "invalid_links",
                format!("Preserved unreadable {}. Restore the file from backup. {e}", path.display()),
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.into()),
    }
}

fn write(path: &Path, value: &impl serde::Serialize) -> ApiResult<()> {
    mount::require_writable(path)?;
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| ApiError::bad_request(e.to_string()))?;
    vangogh_io::stage_existing(path, &bytes)?.commit(path)?;
    Ok(())
}

impl Links {
    /// A missing volume still owns its path. Never create a new parent
    /// project above it, or move an existing parent to Trash.
    pub(super) fn inside(&self, dir: &Path) -> bool {
        self.paths.iter().any(|path| path.starts_with(dir))
    }

    pub(super) fn guard_move(&self, dir: &Path) -> ApiResult<()> {
        if self.inside(dir) { Err(nested()) } else { Ok(()) }
    }

    pub(super) fn separate(&self, dir: &Path, projects: &BTreeMap<String, ProjectEntry>) -> ApiResult<()> {
        if self
            .paths
            .iter()
            .chain(projects.values().map(|p| &p.dir))
            .any(|p| p != dir && (p.starts_with(dir) || dir.starts_with(p)))
        {
            return Err(nested());
        }
        outside_project(dir)
    }

    pub(super) fn load(ws: &Workspace) -> ApiResult<Self> {
        let dir = ws.root.join(".vangogh-workspace");
        if dir.is_symlink() {
            return Err(ApiError::bad_request("Workspace settings must be stored inside this workspace."));
        }
        let paths: Vec<PathBuf> = read(&dir.join(PATHS))?;
        let mut ids: BTreeMap<PathBuf, String> = read(&dir.join(IDENTITIES))?;
        ids.retain(|path, _| paths.contains(path));
        if paths.iter().any(|path| !path.is_absolute() || ws.root.starts_with(path))
            || ids.values().any(|id| !crate::model::valid_id(id))
        {
            return Err(ApiError::bad_request("Invalid linked folder or project ID. Restore the workspace link list."));
        }
        Ok(Self { paths, ids })
    }

    pub(super) fn verify(&self, dir: &Path, id: &str) -> ApiResult<()> {
        if self.ids.get(dir).is_some_and(|expected| expected != id) {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "project_disconnected",
                format!("Reconnect the original linked project at {}.", dir.display()),
            ));
        }
        if self.owner_elsewhere(dir, id).is_some() {
            return Err(super::duplicate_project());
        }
        Ok(())
    }

    /// An existing link owns both its location and its project ID. In particular, a
    /// copied project under the workspace must not win a scan before its external link.
    fn owner_elsewhere(&self, dir: &Path, id: &str) -> Option<PathBuf> {
        // Older builds could register a second copy while the first was
        // unavailable. Keep the original path order authoritative.
        self.paths
            .iter()
            .find(|path| self.ids.get(*path).is_some_and(|saved| saved == id))
            .filter(|owner| owner.as_path() != dir)
            .cloned()
    }

    /// Open folder can explicitly reconnect a project that moved. The confirmation
    /// names both locations and is invalidated if the selected manifest changes.
    pub(super) fn admit(
        &mut self,
        ws: &Workspace,
        dir: &Path,
        config: &super::ProjectConfig,
        linked: bool,
        confirmation: Option<&str>,
    ) -> ApiResult<Option<PathBuf>> {
        let Some(previous) = self.owner_elsewhere(dir, &config.id) else {
            if confirmation.is_some() {
                return Err(super::duplicate_project());
            }
            self.verify(dir, &config.id)?;
            if linked {
                self.link(ws, dir, &config.id)?;
            }
            return Ok(None);
        };
        // A volume mountpoint can still exist as an empty directory when
        // unmounted. Never replace an existing project or follow a redirect.
        let unavailable = match previous.symlink_metadata() {
            Ok(m) => {
                m.is_dir()
                    && mount::canonical(&previous)
                    && fs::read_dir(&previous).is_ok_and(|mut d| d.next().is_none())
            }
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        };
        if !unavailable || self.paths.iter().any(|path| path == dir) {
            return Err(super::duplicate_project());
        }
        let data = serde_json::to_vec(&(&previous, dir, config)).map_err(|e| ApiError::bad_request(e.to_string()))?;
        let revision = vangogh_store::sha256_hex(&data);
        if confirmation != Some(revision.as_str()) {
            let message = format!(
                "The project at {} is unavailable. Use {} for this project from now on? Both folders keep their files.",
                previous.display(),
                dir.display()
            );
            return Err(ApiError::new(StatusCode::CONFLICT, "moved_project", message).with("relink", revision));
        }
        // Local projects are found by scanning. Do not retire the reservation
        // if a competing copy could win the next startup scan.
        if !linked {
            for entry in fs::read_dir(&ws.root)? {
                let entry = entry?;
                let path = entry.path();
                if path != dir
                    && !entry.file_name().to_string_lossy().starts_with('.')
                    && entry.file_type()?.is_dir()
                    && super::Manifest::read(&path).is_some_and(|(other, _)| super::same_identity(config, &other))
                {
                    return Err(super::duplicate_project());
                }
            }
        }
        // Keep the old ID until the path list commits. A crash before that point
        // leaves the old registration effective. After it, load ignores the old ID.
        let settings = ws.settings_dir()?;
        self.paths.retain(|p| p != &previous && p != dir);
        if linked {
            self.paths.push(dir.to_owned());
            self.ids.insert(dir.to_owned(), config.id.clone());
            write(&settings.join(IDENTITIES), &self.ids)?;
        }
        write(&settings.join(PATHS), &self.paths)?;
        Ok(Some(previous))
    }

    /// An offline linked volume still owns its project ID. A restore must
    /// not take that ID and then prevent the real volume from reconnecting.
    pub(super) fn reserves(&self, id: &str) -> bool {
        self.ids.values().any(|saved| saved == id)
    }

    fn link(&mut self, ws: &Workspace, path: &Path, id: &str) -> ApiResult<()> {
        if self.ids.contains_key(path) {
            return Ok(());
        }
        let dir = ws.settings_dir()?;
        // Commit the ID before publishing a new link. Unreferenced IDs are
        // ignored when loading after a crash.
        self.ids.insert(path.to_owned(), id.to_owned());
        write(&dir.join(IDENTITIES), &self.ids)?;
        if !self.paths.iter().any(|p| p == path) {
            self.paths.push(path.to_owned());
            write(&dir.join(PATHS), &self.paths)?;
        }
        Ok(())
    }

    pub(super) fn unlink(&mut self, ws: &Workspace, path: &Path) -> ApiResult<()> {
        let dir = ws.settings_dir()?;
        self.paths.retain(|p| p != path);
        write(&dir.join(PATHS), &self.paths)?;
        // The path list is authoritative. Once unlinked, an interrupted
        // cleanup cannot bring the project back.
        self.ids.remove(path);
        if let Err(e) = write(&dir.join(IDENTITIES), &self.ids) {
            tracing::warn!(%e, "could not compact the workspace link identities");
        }
        Ok(())
    }
}

impl Workspace {
    pub(super) fn settings_dir(&self) -> ApiResult<PathBuf> {
        self.writable_root()?;
        let dir = self.root.join(".vangogh-workspace");
        if !dir.is_dir() {
            fs::create_dir(&dir)?;
        }
        Ok(dir)
    }
}
