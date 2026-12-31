//! A full backup is an independent directory, including hidden project data.
//! Re-read both trees before publishing the manifest. Concurrent work aborts
//! the copy and keeps the originals, pending proposals and identities intact.
use super::{ProjectEntry, blocking, mount, safe_component, settings};
use crate::AppState;
use crate::error::{ApiError, ApiResult, Json};
use crate::model::{PROJECT_CONFIG, PROJECT_CONFIG_VERSION, Project, ProjectConfig, valid_file_name, valid_id};
use axum::extract::{Path as Param, State};
use axum::http::StatusCode;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

mod revisions;

pub(super) const CHECKSUM: &str = ".vangogh-backup.sha256";

pub(super) fn inside_backup(dir: &Path) -> bool {
    dir.ancestors().any(|p| p.join(CHECKSUM).symlink_metadata().is_ok())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Location {
    directory: PathBuf,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    path: PathBuf,
    files: u64,
    bytes: u64,
    missing_blobs: u64,
    corrupt_blobs: u64,
}

fn conflict(reason: &str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "backup_conflict", reason)
}

fn directory(raw: &Path) -> ApiResult<PathBuf> {
    if !raw.is_absolute() || !raw.is_dir() {
        return Err(ApiError::bad_request("Choose an existing folder using its full path."));
    }
    Ok(raw.canonicalize()?)
}

/// Save a new, verified child of the chosen folder. Never merge into a
/// pre-existing backup, an indexed workspace, or another project's files.
pub async fn create(
    State(app): State<AppState>,
    Param(id): Param<String>,
    Json(location): Json<Location>,
) -> ApiResult<Json<Report>> {
    let source = app.ws.project_folder(&id).await?;
    let parent = directory(&location.directory)?;
    if parent.starts_with(app.ws.root())
        || inside_backup(&parent)
        || parent.ancestors().any(|p| p.join(PROJECT_CONFIG).exists())
        || app.ws.user_dir.as_ref().is_some_and(|user| parent.starts_with(user))
    {
        return Err(ApiError::bad_request("Choose a backup folder outside projects, workspace and personal settings."));
    }
    mount::require_writable(&parent)?;
    settings::ensure_idle(&app, Some(&id), true).await?;
    let expected = id.clone();
    let from = source.clone();
    let staged = blocking(move || Transfer::stage(&from, &parent, Some(&expected))).await?;
    settings::ensure_idle(&app, Some(&id), false).await?;
    if source != app.ws.project_folder(&id).await? {
        return Err(conflict("The project moved while saving the backup. Try again."));
    }
    blocking(move || {
        let (missing_blobs, corrupt_blobs) = staged.issues;
        let report = Report {
            path: staged.dir.path().into(),
            files: staged.files,
            bytes: staged.bytes,
            missing_blobs,
            corrupt_blobs,
        };
        staged.publish()?;
        let _ = staged.dir.keep();
        Ok::<_, ApiError>(Json(report))
    })
    .await
}

/// Restore a separate copy into this workspace. Keep the backup itself
/// untouched and never substitute a new ID for an active document.
pub async fn restore(State(app): State<AppState>, Json(location): Json<Location>) -> ApiResult<Json<Project>> {
    app.ws.writable_root()?;
    let source = directory(&location.directory)?;
    if source.starts_with(app.ws.root())
        || app.ws.root().starts_with(&source)
        || source.ancestors().skip(1).any(|p| p.join(PROJECT_CONFIG).exists())
    {
        return Err(ApiError::bad_request("Choose a standalone backup folder outside this workspace."));
    }
    let root = app.ws.root().to_owned();
    let staged = blocking(move || {
        let _lease =
            settings::writer_lock(&source).map_err(|_| conflict("Close the backup in any other server first."))?;
        Transfer::stage(&source, &root, None)
    })
    .await?;
    let mut projects = app.ws.projects.lock().await;
    app.ws.writable_root()?;
    let links = app.ws.restore_links(&projects, &staged.config)?;
    links.separate(staged.dir.path(), &projects)?;
    let writer = app.ws.project_writer(staged.dir.path())?;
    staged.publish()?;
    let entry = ProjectEntry {
        dir: staged.dir.keep(),
        writer,
        config: staged.config,
        manifest: super::Manifest::new(&staged.manifest, false),
        linked: false,
    };
    let project = entry.project();
    projects.insert(project.id.clone(), entry);
    Ok(Json(project))
}

struct Transfer {
    dir: TempDir,
    config: ProjectConfig,
    manifest: Vec<u8>,
    files: u64,
    bytes: u64,
    issues: (u64, u64),
    #[cfg(unix)]
    modes: Vec<(PathBuf, u32)>,
}

impl Transfer {
    fn stage(source: &Path, parent: &Path, project: Option<&str>) -> ApiResult<Self> {
        let manifest = read_manifest(source)?;
        let config: ProjectConfig = serde_json::from_slice(&manifest)
            .map_err(|_| ApiError::bad_request("Choose a backup with a valid project manifest."))?;
        let mut names = std::collections::HashSet::new();
        if config.version > PROJECT_CONFIG_VERSION
            || !valid_id(&config.id)
            || project.is_some_and(|id| id != config.id)
            || config.files.iter().any(|(id, file)| {
                !valid_id(id)
                    || !valid_file_name(&file.file_name)
                    || !names.insert(file.file_name.as_str())
                    || !source.join(&file.file_name).symlink_metadata().is_ok_and(|m| m.is_file())
            })
        {
            return Err(conflict("The project manifest or its designs are missing, invalid or from a newer version."));
        }
        let checksum = source.join(CHECKSUM);
        let invalid_backup = || conflict("Backup verification failed. Choose an intact backup created by vanGogh.");
        if project.is_none() && !checksum.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() == 64) {
            return Err(invalid_backup());
        }
        if project.is_some() && checksum.symlink_metadata().is_ok() {
            return Err(conflict("Choose an active project to create a new backup."));
        }
        let label = if project.is_some() { "backup" } else { "restored" };
        let name: String = safe_component(&config.name, "Project").chars().take(48).collect();
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let dir = builder.prefix(&format!("{name} {label} ")).tempdir_in(parent)?;
        let mut target = Target {
            dir: dir.path(),
            #[cfg(unix)]
            modes: vec![(
                PathBuf::from(PROJECT_CONFIG),
                source.join(PROJECT_CONFIG).symlink_metadata()?.permissions().mode(),
            )],
        };
        let tree = inventory(source, Some(&mut target), &manifest, &config, None)?;
        #[cfg(unix)]
        let modes = target.modes;
        if project.is_none() {
            let mut digest = Vec::with_capacity(65);
            vangogh_store::fs::open_regular(&checksum)?.take(65).read_to_end(&mut digest)?;
            if digest != tree.digest.as_bytes() {
                return Err(invalid_backup());
            }
        } else {
            let path = dir.path().join(CHECKSUM);
            vangogh_io::stage_existing(&path, tree.digest.as_bytes())?.commit_new(&path)?;
        }
        let mut check = project.map(|_| revisions::Check::new(names));
        let changed = || conflict("Project files changed during the copy. Retry when edits have finished.");
        if inventory(dir.path(), None, &manifest, &config, check.as_mut())? != tree {
            return Err(changed());
        }
        let issues = check.map(|check| check.finish(dir.path())).unwrap_or_default();
        // Include edits made while checking images and version history.
        if read_manifest(source)? != manifest || inventory(source, None, &manifest, &config, None)? != tree {
            return Err(changed());
        }
        Ok(Self {
            dir,
            config,
            manifest,
            files: tree.files,
            bytes: tree.bytes,
            issues,
            #[cfg(unix)]
            modes,
        })
    }

    fn publish(&self) -> ApiResult<()> {
        let result = self.publish_inner();
        #[cfg(unix)]
        if result.is_err() {
            // A read-only child must not strand a failed staging directory.
            for (path, _) in &self.modes {
                if path != Path::new(PROJECT_CONFIG)
                    && let Err(e) = apply_mode(&self.dir.path().join(path), 0o700)
                {
                    tracing::warn!(%e, "Cannot restore private backup staging permissions");
                }
            }
        }
        result
    }

    fn publish_inner(&self) -> ApiResult<()> {
        let path = self.dir.path().join(PROJECT_CONFIG);
        vangogh_io::stage_existing(&path, &self.manifest)?.commit_new(&path)?;
        #[cfg(unix)]
        {
            for (path, mode) in self.modes.iter().rev() {
                apply_mode(&self.dir.path().join(path), *mode)?;
            }
            fs::File::open(self.dir.path().parent().expect("destination folder"))?.sync_all()?;
        }
        Ok(())
    }
}

#[cfg(unix)]
fn apply_mode(path: &Path, mode: u32) -> ApiResult<()> {
    if !mount::canonical(path) {
        return Err(conflict("Backup staging changed. Retry in a private folder."));
    }
    let handle = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
    handle.set_permissions(fs::Permissions::from_mode(mode & 0o777))?;
    handle.sync_all()?;
    Ok(())
}

struct Target<'a> {
    dir: &'a Path,
    // Publish directory modes last. Restrictive permissions would otherwise
    // prevent copying or cleaning children. Internal metadata stays private.
    #[cfg(unix)]
    modes: Vec<(PathBuf, u32)>,
}

fn read_manifest(source: &Path) -> ApiResult<Vec<u8>> {
    let path = source.join(PROJECT_CONFIG);
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(ApiError::bad_request("Choose a full project folder containing vangogh.project.json."));
    }
    Ok(mount::read_regular(&path)?)
}

#[derive(PartialEq)]
struct Inventory {
    files: u64,
    bytes: u64,
    digest: String,
}

/// Hash relative paths, entry kinds and content in deterministic order. The
/// manifest is supplied separately because it makes a project discoverable.
/// Never follow symlinks or copy an arbitrary device into a local backup.
fn inventory(
    root: &Path,
    mut destination: Option<&mut Target<'_>>,
    manifest: &[u8],
    config: &ProjectConfig,
    mut check: Option<&mut revisions::Check<'_>>,
) -> ApiResult<Inventory> {
    let mut hash = Sha256::new();
    hash.update(Sha256::digest(manifest));
    let (mut files, mut bytes) = (1, manifest.len() as u64);
    let mut todo = vec![PathBuf::new()];
    let mut buffer = vec![0; 128 * 1024];
    while let Some(relative) = todo.pop() {
        let dir = root.join(&relative);
        if dir.canonicalize()? != dir {
            return Err(conflict("A directory changed during backup. Check project links and retry."));
        }
        let mut entries = fs::read_dir(dir)?.collect::<Result<Vec<_>, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let path = relative.join(entry.file_name());
            if path == Path::new(PROJECT_CONFIG) || path == Path::new(CHECKSUM) {
                continue;
            }
            if entry.file_name() == PROJECT_CONFIG || entry.file_name() == CHECKSUM {
                return Err(conflict("Move the nested project or backup outside this project before copying."));
            }
            let kind = entry.file_type()?;
            if !kind.is_dir() && !kind.is_file() {
                return Err(conflict(
                    "The project contains a symbolic link or special file. Keep regular files in the project.",
                ));
            }
            if kind.is_file() && super::usage::generated(root, config, &path) {
                continue;
            }
            let name = path
                .to_str()
                .ok_or_else(|| conflict("Project filenames must use valid Unicode."))?
                .replace(std::path::MAIN_SEPARATOR, "/");
            hash.update([u8::from(kind.is_dir())]);
            hash.update((name.len() as u64).to_be_bytes());
            hash.update(name.as_bytes());
            if kind.is_dir() {
                if let Some(target) = &mut destination {
                    #[cfg(unix)]
                    {
                        let mode = entry.metadata()?.permissions().mode() & 0o777;
                        if !path.starts_with(".vangogh") && mode != 0o700 {
                            target.modes.push((path.clone(), mode));
                        }
                        fs::DirBuilder::new().mode(0o700).create(target.dir.join(&path))?;
                    }
                    #[cfg(not(unix))]
                    fs::create_dir(target.dir.join(&path))?;
                }
                todo.push(path);
                continue;
            }
            let mut source = vangogh_store::fs::open_regular(&entry.path())?;
            let mut target = destination
                .as_ref()
                .map(|d| {
                    let mut options = fs::OpenOptions::new();
                    options.write(true).create_new(true);
                    #[cfg(unix)]
                    options.mode(0o600);
                    options.open(d.dir.join(&path))
                })
                .transpose()?;
            let mut digest = Sha256::new();
            let start = bytes;
            loop {
                let n = source.read(&mut buffer)?;
                if n == 0 {
                    break;
                }
                digest.update(&buffer[..n]);
                if let Some(out) = &mut target {
                    out.write_all(&buffer[..n])?;
                }
                bytes += n as u64;
            }
            if let Some(out) = target {
                #[cfg(unix)]
                out.set_permissions(fs::Permissions::from_mode(source.metadata()?.permissions().mode() & 0o777))?;
                out.sync_all()?;
            }
            let digest = digest.finalize();
            if let Some(check) = &mut check {
                check.file(root, &name, bytes - start, &digest);
            }
            hash.update(digest);
            files += 1;
        }
        #[cfg(unix)]
        if let Some(dest) = &destination {
            fs::File::open(dest.dir.join(relative))?.sync_all()?;
        }
    }
    Ok(Inventory { files, bytes, digest: format!("{:x}", hash.finalize()) })
}
