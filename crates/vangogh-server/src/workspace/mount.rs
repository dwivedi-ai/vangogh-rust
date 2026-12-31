//! A chosen workspace does not need to be mounted for the local settings UI
//! to run. Indexing and writes require the original folder and its lease.
use super::{ApiError, ApiResult, PROJECT_CONFIG, ProjectEntry, Workspace, find_file, preferences, settings};
use axum::http::StatusCode;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn read_regular(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read;
    let mut bytes = Vec::new();
    vangogh_store::fs::open_regular(path)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Existing mount paths are stored canonically. A new symlink in any
/// component must not retarget a saved root or a linked project on restart.
pub(super) fn canonical(dir: &Path) -> bool {
    dir.canonicalize().is_ok_and(|current| current == dir)
}

pub(super) fn same_directory(dir: &Path, lease: &fs::File) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (Ok(now), Ok(held)) = (dir.symlink_metadata(), lease.metadata()) else { return false };
        now.is_dir() && now.dev() == held.dev() && now.ino() == held.ino()
    }
    #[cfg(not(unix))]
    {
        // Windows leases are keyed by canonical path. Manifest and saved
        // workspace IDs provide the additional check for replacement media.
        let _ = lease;
        canonical(dir) && dir.is_dir()
    }
}

pub(super) fn read_only(path: &Path) -> bool {
    let meta = match path.symlink_metadata() {
        Ok(meta) => meta,
        Err(e) => return e.kind() != std::io::ErrorKind::NotFound,
    };
    if meta.is_symlink() || meta.permissions().readonly() {
        return true;
    }
    #[cfg(unix)]
    {
        // Permission bits alone miss read-only mounts and ACLs. This probe
        // only informs availability. Every real write still checks its error.
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return true };
        // SAFETY: the NUL-terminated path remains valid for the system call.
        unsafe { libc::access(path.as_ptr(), libc::W_OK) != 0 }
    }
    #[cfg(not(unix))]
    false
}

pub(crate) fn require_writable(path: &Path) -> ApiResult<()> {
    if read_only(path) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "read_only",
            format!("{} is read-only. Restore write access before saving.", path.display()),
        ));
    }
    Ok(())
}

impl ProjectEntry {
    pub(super) fn writable(&self) -> ApiResult<()> {
        self.connected()?;
        self.manifest.require_editable()?;
        require_writable(&self.dir)?;
        require_writable(&self.dir.join(PROJECT_CONFIG))?;
        require_writable(&self.meta_dir())
    }
}

impl Workspace {
    /// For server startup. Unlike the strict embedding constructor, a missing
    /// configured path keeps the settings API available until Reconnect.
    pub async fn launch(root: PathBuf, launch_override: bool, user: Option<&Path>) -> anyhow::Result<Self> {
        let identity = if launch_override || root.as_os_str().is_empty() {
            None
        } else {
            preferences::expected_identity(user, &root)?
        };
        let mut ws = Self::unindexed(root, launch_override, true);
        ws.root_identity = identity;
        if ws.original_root() {
            let lease = settings::writer_lock(&ws.root)?;
            ws.scan().await?;
            *ws.root_writer.get_mut().unwrap() = Some(lease);
        }
        Ok(ws)
    }

    fn original_root(&self) -> bool {
        self.root.is_absolute()
            && self.root.is_dir()
            && canonical(&self.root)
            && !super::backup::inside_backup(&self.root)
            && self
                .root_identity
                .as_ref()
                .is_none_or(|id| preferences::identity(&self.root).is_ok_and(|current| current.as_ref() == Some(id)))
    }

    fn disconnected(&self) -> ApiError {
        if self.root.as_os_str().is_empty() {
            return ApiError::new(
                StatusCode::CONFLICT,
                "workspace_disconnected",
                "No workspace selected. Save a workspace in Settings and restart vanGogh.",
            );
        }
        ApiError::new(
            StatusCode::CONFLICT,
            "workspace_disconnected",
            format!(
                "Reconnect the original workspace at {}. You can also choose a different workspace for next launch.",
                self.root.display()
            ),
        )
    }

    pub(super) fn ensure_root(&self) -> ApiResult<()> {
        if self.lock_projects {
            let current = self.root_writer.lock().unwrap_or_else(|e| e.into_inner());
            if current.as_ref().is_none_or(|file| !same_directory(&self.root, file)) {
                return Err(self.disconnected());
            }
            #[cfg(not(unix))]
            if !self.original_root() {
                return Err(self.disconnected());
            }
        } else if !self.root.is_dir() || self.root.is_symlink() {
            return Err(self.disconnected());
        }
        Ok(())
    }

    pub(super) fn writable_root(&self) -> ApiResult<()> {
        self.ensure_root()?;
        require_writable(&self.root)?;
        require_writable(&self.root.join(".vangogh-workspace"))
    }

    pub(super) async fn reconnect_root(&self) -> ApiResult<()> {
        if self.ensure_root().is_ok() {
            return Ok(());
        }
        if !self.original_root() {
            return Err(self.disconnected());
        }
        let lease = settings::writer_lock(&self.root)
            .map_err(|err| ApiError::new(StatusCode::CONFLICT, "workspace_busy", err.to_string()))?;
        // A warm disconnect must not redirect open documents to a different
        // project at the old mount point, even for pre-identity workspaces.
        {
            let projects = self.projects.lock().await;
            for p in projects.values().filter(|p| !p.linked) {
                p.manifest.verify(&p.dir).map_err(|_| self.disconnected())?;
            }
        }
        self.scan().await.map_err(|e| ApiError::new(StatusCode::CONFLICT, "workspace_disconnected", e.to_string()))?;
        *self.root_writer.lock().unwrap_or_else(|e| e.into_inner()) = Some(lease);
        Ok(())
    }

    /// Admission check for edits, including sockets opened before a disconnect.
    pub async fn ensure_file_writable(&self, file_id: &str) -> ApiResult<()> {
        self.write_location(file_id).await.map(drop)
    }

    pub(super) async fn write_location(&self, file_id: &str) -> ApiResult<vangogh_store::fs::FsFile> {
        self.ensure_root()?;
        let projects = self.projects.lock().await;
        let (project, file) = find_file(&projects, file_id)?;
        project.writable()?;
        require_writable(&project.dir.join(&file.file_name))?;
        Ok(vangogh_store::fs::FsFile { project_dir: project.dir.clone(), file_name: file.file_name.clone() })
    }

    pub(crate) async fn ensure_project_writable(&self, project_id: &str) -> ApiResult<()> {
        self.write_directory(project_id).await.map(drop)
    }

    pub(super) async fn write_directory(&self, project_id: &str) -> ApiResult<PathBuf> {
        self.ensure_root()?;
        let projects = self.projects.lock().await;
        let project =
            projects.get(project_id).ok_or_else(|| ApiError::not_found(format!("project {project_id} not found")))?;
        project.writable()?;
        Ok(project.dir.clone())
    }
}

/// Create a single child under an existing volume. Never make missing ancestors.
pub(crate) fn ensure_child(path: &Path) -> ApiResult<()> {
    require_writable(path)?;
    if !path.is_dir() {
        match fs::create_dir(path) {
            Ok(()) => {
                #[cfg(unix)]
                fs::File::open(path.parent().expect("child directory"))?.sync_all()?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && path.symlink_metadata()?.is_dir() => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}
