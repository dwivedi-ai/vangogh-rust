//! The workspace: a folder whose sub-folders are projects. Each project folder is
//! self-contained (`vangogh.project.json`, `.vangogh` files, and `.vangogh/` for oplogs, trash, etc.).

use crate::error::{ApiError, ApiResult};
use crate::model::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;
use vangogh_doc::Doc;

pub mod backup;
mod files;
mod links;
mod manifest;
mod mount;
mod preferences;
pub mod settings;
mod trash;
mod usage;

use links::Links;
use manifest::{Manifest, PendingWrite};
pub(crate) use mount::{ensure_child, require_writable};

pub struct Workspace {
    pub(crate) user_dir: Option<PathBuf>,
    launch_override: bool,
    lock_projects: bool,
    busy_projects: std::sync::Mutex<Vec<PathBuf>>,
    root: PathBuf,
    root_identity: Option<String>,
    root_writer: std::sync::Mutex<Option<std::fs::File>>,
    projects: Mutex<BTreeMap<String, ProjectEntry>>,
    /// Acquire before `projects`. The read guard stays with the blocking
    /// metadata writer, even when its caller disconnects.
    metadata_writes: Arc<tokio::sync::RwLock<()>>,
    /// Per file: held while its snapshot is written or it is renamed, so a save never lands
    /// under the old name (`FsLayout::hold`).
    file_guards: KeyLocks,
}

#[derive(Debug, Clone)]
struct ProjectEntry {
    dir: PathBuf,
    writer: Option<Arc<std::fs::File>>,
    config: ProjectConfig,
    manifest: Arc<Manifest>,
    /// Lives outside the workspace folder (listed in `.vangogh-workspace/linked-projects.json`).
    linked: bool,
}

/// Keep the original location and lease across long-running work without
/// retaining a snapshot of the entire file index or holding the project lock.
pub(crate) struct ProjectBinding {
    pub dir: PathBuf,
    writer: Option<Arc<std::fs::File>>,
    manifest: Arc<Manifest>,
    linked: bool,
}

fn connected(dir: &Path, linked: bool, writer: Option<&std::fs::File>, manifest: &Manifest) -> ApiResult<()> {
    if (linked && !mount::canonical(dir))
        || dir.is_symlink()
        || dir.join(".vangogh").is_symlink()
        || writer.is_some_and(|lease| !mount::same_directory(dir, lease))
    {
        return Err(ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "project_disconnected",
            format!("Reconnect the original project folder at {}.", dir.display()),
        ));
    }
    manifest.verify(dir)
}

impl ProjectEntry {
    fn connected(&self) -> ApiResult<()> {
        connected(&self.dir, self.linked, self.writer.as_deref(), &self.manifest)
    }

    fn project(&self) -> Project {
        let updated_at = self
            .config
            .files
            .values()
            .map(|f| f.updated_at.as_str())
            .chain(std::iter::once(self.config.created_at.as_str()))
            .max()
            .unwrap_or_default()
            .to_string();
        Project {
            id: self.config.id.clone(),
            name: self.config.name.clone(),
            description: self.config.description.clone(),
            path: self.dir.display().to_string(),
            created_at: self.config.created_at.clone(),
            updated_at,
            file_count: self.config.files.len(),
            linked: self.linked,
        }
    }

    fn file_meta(&self, id: &str, f: &FileEntry) -> FileMeta {
        FileMeta {
            id: id.to_string(),
            project_id: self.config.id.clone(),
            project_name: self.config.name.clone(),
            name: f.name.clone(),
            created_at: f.created_at.clone(),
            updated_at: f.updated_at.clone(),
            last_opened_at: f.last_opened_at.clone(),
            starred: f.starred,
            page_count: f.page_count,
            screen_count: f.screen_count,
            // A file edit or a font replacement changes the thumbnail URL (`thumbs.rs`).
            // Omit the request entirely when the file is known to be empty.
            thumbnail_url: f.has_content.then(|| {
                format!(
                    "/api/files/{id}/thumbnail?v={}-{}",
                    f.updated_at.chars().filter(char::is_ascii_alphanumeric).collect::<String>(),
                    vangogh_ai::fonts::revision()
                )
            }),
        }
    }

    fn meta_dir(&self) -> PathBuf {
        self.dir.join(".vangogh")
    }
}

/// Make a user-supplied name safe as a single path component.
pub fn safe_component(name: &str, fallback: &str) -> String {
    let cleaned: String =
        name.trim().chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { '-' } else { c }).collect();
    let cleaned = cleaned.trim_start_matches('.').trim();
    let cleaned: String = cleaned.chars().take(100).collect();
    if cleaned.is_empty() { fallback.to_string() } else { cleaned }
}

/// `base`, or `base 2`, `base 3`, … — whichever is not taken.
pub(crate) fn dedupe(base: &str, taken: impl Fn(&str) -> bool) -> String {
    if !taken(base) {
        return base.to_string();
    }
    (2..).map(|i| format!("{base} {i}")).find(|c| !taken(c)).expect("infinite range")
}

/// What a file's entry records about its document: pages, screens, and whether its first page
/// shows anything (the thumbnail's subject, `thumbs.rs`).
pub(crate) fn file_stats(doc: &Doc) -> (usize, usize, bool) {
    let screens = doc.document().nodes.keys().filter(|id| doc.is_screen(**id)).count();
    let first = doc.pages().first().copied();
    let shows = first.is_some_and(|p| doc.children(p).iter().any(|id| doc.get(*id).is_some_and(|n| n.visible)));
    (doc.pages().len(), screens, shows)
}

impl Workspace {
    /// Open (creating if needed) a workspace folder and index its projects.
    pub async fn open(root: impl Into<PathBuf>) -> anyhow::Result<Workspace> {
        let root = root.into();
        if backup::inside_backup(&root) {
            anyhow::bail!("Choose a workspace outside the backup folder.");
        }
        std::fs::create_dir_all(&root)?;
        // In-process embedders manage their own writer lifecycle.
        let ws = Self::unindexed(root.canonicalize()?, true, false);
        ws.rescan().await?;
        Ok(ws)
    }

    fn project_writer(&self, dir: &Path) -> ApiResult<Option<Arc<std::fs::File>>> {
        if !self.lock_projects {
            return Ok(None);
        }
        settings::writer_lock(dir).map(|file| Some(Arc::new(file))).map_err(|e| {
            ApiError::new(
                axum::http::StatusCode::CONFLICT,
                "project_busy",
                format!("Cannot lock {}. Check access or close the other server and reconnect ({e}).", dir.display()),
            )
        })
    }

    fn unindexed(root: PathBuf, launch_override: bool, lock_projects: bool) -> Workspace {
        Workspace {
            user_dir: None,
            launch_override,
            lock_projects,
            busy_projects: Default::default(),
            root,
            root_identity: None,
            root_writer: Default::default(),
            projects: Mutex::new(BTreeMap::new()),
            metadata_writes: Default::default(),
            file_guards: Default::default(),
        }
    }

    async fn file_meta_dir(&self, file_id: &str) -> ApiResult<PathBuf> {
        let projects = self.projects.lock().await;
        let (p, _) = find_file(&projects, file_id)?;
        self.ensure_root()?;
        p.connected()?;
        Ok(p.meta_dir())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn name(&self) -> String {
        self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Workspace".into())
    }

    /// Re-read every project folder (sub-folders of the workspace, then linked folders). Folders
    /// without a valid manifest are ignored. A backup copy keeps its original
    /// IDs and is never rewritten or addressed by another project's file IDs.
    pub async fn rescan(&self) -> anyhow::Result<()> {
        self.ensure_root()?;
        self.scan().await
    }

    async fn scan(&self) -> anyhow::Result<()> {
        let _barrier = self.metadata_writes.write().await;
        let mut projects = self.projects.lock().await;
        let mut busy = vec![];
        let mut found: BTreeMap<String, ProjectEntry> = BTreeMap::new();
        let mut entries: Vec<_> = std::fs::read_dir(&self.root)?.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        let local = entries
            .into_iter()
            .filter(|e| !e.file_name().to_string_lossy().starts_with('.') && e.path().is_dir())
            .map(|e| (e.path(), false));
        // A broken link file must never hide healthy local projects. Link
        // edits still require a successful load so they cannot replace it.
        let links = Links::load(self).unwrap_or_else(|error| {
            tracing::warn!(%error, "External project links are unavailable");
            Links::default()
        });
        let linked = links.paths.iter().cloned().map(|p| (p, true));
        for (dir, is_linked) in local.chain(linked) {
            // Keep legacy nested links registered for explicit relocation,
            // without granting their overlapping trees independent writers.
            if is_linked && (!mount::canonical(&dir) || links.separate(&dir, &found).is_err()) {
                busy.push(dir);
                continue;
            }
            if found.values().any(|p| p.dir == dir) || backup::inside_backup(&dir) {
                continue;
            }
            if dir.is_symlink() || dir.join(".vangogh").is_symlink() || !dir.join(PROJECT_CONFIG).is_file() {
                if is_linked {
                    busy.push(dir);
                }
                continue;
            }
            let writer = if let Some(previous) = projects.values().find(|p| p.dir == dir && p.connected().is_ok()) {
                previous.writer.clone()
            } else {
                match self.project_writer(&dir) {
                    Ok(writer) => writer,
                    Err(e) => {
                        tracing::warn!("{e}");
                        busy.push(dir);
                        continue;
                    }
                }
            };
            let Some((config, manifest)) = Manifest::read(&dir) else {
                busy.push(dir);
                continue;
            };
            if links.verify(&dir, &config.id).is_err() || identity_conflict(&found, &config) {
                tracing::warn!("Project identity conflict at {}, keeping the original manifest", dir.display());
                busy.push(dir);
                continue;
            }
            found.insert(config.id.clone(), ProjectEntry { dir, writer, config, manifest, linked: is_linked });
        }
        // A warm rescan can acquire a new lease on the same physical project.
        // Retain failed bookkeeping for that exact manifest, including a link
        // whose media is still away. Its old lease cannot write another folder.
        for (id, old) in projects.iter().filter(|(_, p)| p.manifest.metadata_pending()) {
            if let Some(mounted) = found.get_mut(id) {
                anyhow::ensure!(mounted.dir == old.dir, "pending metadata belongs to {}", old.dir.display());
                old.manifest.verify(&mounted.dir)?;
                mounted.config = old.config.clone();
                mounted.manifest = old.manifest.clone();
            } else {
                anyhow::ensure!(
                    !identity_conflict(&found, &old.config) && !found.values().any(|p| p.dir == old.dir),
                    "pending metadata for {id} conflicts"
                );
                found.insert(id.clone(), old.clone());
            }
        }
        *projects = found;
        *self.busy_projects.lock().unwrap_or_else(|err| err.into_inner()) = busy;
        Ok(())
    }

    /// Activity reads only a connected project's own logs. A missing linked
    /// volume must not hide the rest of a workspace's timeline.
    pub(crate) async fn activity_sources(
        &self,
        project_id: Option<&str>,
        file_id: Option<&str>,
    ) -> ApiResult<Vec<crate::activity::Source>> {
        self.ensure_root()?;
        let projects = self.projects.lock().await;
        let mut sources = vec![];
        for p in projects.values().filter(|p| project_id.is_none_or(|id| p.config.id == id)) {
            let selected = project_id.is_some() || file_id.is_some_and(|id| p.config.files.contains_key(id));
            let writable = match p.writable() {
                Ok(()) => true,
                Err(e) if e.code == "read_only" => false,
                Err(e) if selected => return Err(e),
                Err(e) => {
                    tracing::warn!(project = p.config.id, %e, "Skipped disconnected Activity source");
                    continue;
                }
            };
            let files = p.config.files.iter().map(|(id, f)| (id.clone(), f.name.clone())).collect();
            sources.push(crate::activity::Source {
                project_id: p.config.id.clone(),
                name: p.config.name.clone(),
                meta: p.meta_dir(),
                files,
                writable,
                selected,
            });
        }
        Ok(sources)
    }

    /// The local profile (name shown on comments). Defaults to "You".
    pub fn profile(&self) -> Profile {
        let dir = self.root.join(".vangogh-workspace");
        if self.ensure_root().is_err() || dir.is_symlink() || dir.join("profile.json").is_symlink() {
            return Profile::default();
        }
        mount::read_regular(&dir.join("profile.json"))
            .ok()
            .and_then(|b| serde_json::from_slice::<Profile>(&b).ok())
            .filter(|p| !p.name.trim().is_empty())
            .unwrap_or_default()
    }

    pub fn set_profile(&self, name: &str) -> ApiResult<Profile> {
        self.writable_root()?;
        let name = name.trim();
        if name.is_empty() {
            return Err(ApiError::bad_request("your name can't be empty"));
        }
        if name.chars().count() > 64 {
            return Err(ApiError::bad_request("names are limited to 64 characters"));
        }
        let p = Profile { name: name.to_string() };
        let path = self.settings_dir()?.join("profile.json");
        mount::require_writable(&path)?;
        vangogh_io::stage_existing(&path, &serde_json::to_vec_pretty(&p).expect("serializes"))?.commit(&path)?;
        Ok(p)
    }

    /// "Open folder…": add an existing folder as a project. A folder with a `vangogh.project.json`
    /// opens as is; any other folder becomes a project whose files are the `.vangogh` files in it.
    /// Folders outside the workspace are linked (never moved). Opening an already-open folder
    /// returns that project. A folder that looks like a codebase and holds no vanGogh files is
    /// refused (409 `looks_like_codebase`: open it with Lens) unless `as_folder` (the person chose
    /// to keep vanGogh files in it).
    pub async fn open_folder(&self, path: &str, as_folder: bool) -> ApiResult<Project> {
        self.attach_folder(path, as_folder, false, None).await
    }

    /// Reconnect is never allowed to initialize a new folder.
    pub async fn reconnect_folder(&self, path: &str) -> ApiResult<Project> {
        self.attach_folder(path, false, true, None).await
    }

    /// Only an explicit Open folder confirmation may move an existing registration.
    pub(crate) async fn relink_folder(&self, path: &str, revision: &str) -> ApiResult<Project> {
        self.attach_folder(path, false, false, Some(revision)).await
    }

    async fn attach_folder(
        &self,
        path: &str,
        as_folder: bool,
        reconnect: bool,
        relink: Option<&str>,
    ) -> ApiResult<Project> {
        self.writable_root()?;
        let raw = PathBuf::from(path.trim());
        if path.trim().is_empty() || !raw.is_absolute() {
            return Err(ApiError::bad_request("enter the folder's full path, e.g. /home/you/Designs/My App"));
        }
        let dir = raw.canonicalize().map_err(|_| ApiError::not_found(format!("{} doesn't exist", raw.display())))?;
        if !dir.is_dir() {
            return Err(ApiError::bad_request(format!("{} is not a folder", dir.display())));
        }
        if backup::inside_backup(&dir) {
            return Err(ApiError::bad_request("Restore this backup in Workspace settings to edit a separate copy."));
        }
        if self.root.starts_with(&dir) {
            return Err(ApiError::bad_request("the workspace folder (or a folder containing it) can't be a project"));
        }
        if dir.starts_with(self.root.join(".trash")) || dir.starts_with(self.root.join(".vangogh-workspace")) {
            return Err(ApiError::bad_request("that folder belongs to the workspace's own data"));
        }
        // Only initialization inspects the whole tree. Do this before
        // locking the project list or writing anything into the folder.
        let initialize = !reconnect && relink.is_none() && !dir.join(PROJECT_CONFIG).try_exists()?;
        if initialize {
            links::outside_project(&dir)?;
            // A codebase belongs in Lens unless the person explicitly chose a folder.
            if !as_folder && !holds_vangogh_files(&dir) && crate::lens::looks_like_codebase(&dir) {
                return Err(ApiError::new(
                    axum::http::StatusCode::CONFLICT,
                    "looks_like_codebase",
                    format!("{} looks like a codebase: open it as a codebase to see its screens", dir.display()),
                )
                .with("path", dir.to_string_lossy()));
            }
            links::check_tree(&dir, links::Tree::New).await?;
        }
        let mut projects = self.projects.lock().await;
        self.writable_root()?;
        let mut links = Links::load(self)?;
        if !mount::canonical(&dir)
            || dir.join(".vangogh").is_symlink()
            || dir.join(PROJECT_CONFIG).is_symlink()
            || (raw != dir && (reconnect || relink.is_some() || links.paths.contains(&raw)))
        {
            return Err(ApiError::bad_request("Reconnect the original project folder and manifest."));
        }
        if let Some(p) = projects.values_mut().find(|p| p.dir == dir) {
            if relink.is_some() {
                return Err(duplicate_project());
            }
            if reconnect && p.writer.as_ref().is_some_and(|lease| !mount::same_directory(&dir, lease)) {
                // A remounted volume can have a new device identity. An
                // explicit reconnect may reacquire it only with the exact
                // manifest the editor had open, under a fresh writer lease.
                let writer = self.project_writer(&dir)?;
                p.manifest.verify(&dir)?;
                p.writer = writer;
            }
            p.connected()?;
            return Ok(p.project());
        }
        links.separate(&dir, &projects)?;
        let known =
            links.paths.contains(&dir) || self.busy_projects.lock().unwrap_or_else(|e| e.into_inner()).contains(&dir);
        if reconnect && !known {
            return Err(ApiError::not_found("Reconnect the original project and its manifest."));
        }
        let writer = self.project_writer(&dir).map_err(|error| {
            #[cfg(unix)]
            if projects.values().any(|p| p.writer.as_ref().is_some_and(|lease| mount::same_directory(&dir, lease))) {
                return moved_while_open();
            }
            error
        })?;
        let has_config = dir.join(PROJECT_CONFIG).try_exists()?;
        if !has_config && (known || !initialize) {
            return Err(ApiError::not_found("Reconnect the original project folder with its manifest."));
        }
        let (config, manifest) = if has_config {
            Manifest::read(&dir)
                .ok_or_else(|| ApiError::bad_request(format!("{PROJECT_CONFIG} in that folder is not valid")))?
        } else {
            let config = init_config(&dir)?;
            mount::require_writable(&dir)?;
            if !dir.join("assets").try_exists()? {
                std::fs::create_dir(dir.join("assets"))?;
            }
            let manifest = Manifest::create(&dir, &config)?;
            (config, manifest)
        };
        let linked = dir.parent() != Some(self.root.as_path())
            || dir.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'));
        if projects.get(&config.id).is_some_and(|p| p.connected().is_err()) {
            return Err(moved_while_open());
        }
        if identity_conflict(&projects, &config) {
            return Err(duplicate_project());
        }
        if reconnect || raw != dir {
            links.verify(&dir, &config.id)?;
        }
        if relink.is_some() {
            manifest.require_editable()?;
            manifest.verify(&dir)?;
            if config
                .files
                .values()
                .any(|file| !dir.join(&file.file_name).symlink_metadata().is_ok_and(|m| m.is_file()))
            {
                return Err(ApiError::bad_request("Restore the moved project's files before relinking it."));
            }
        }
        let previous = links.admit(self, &dir, &config, linked, relink)?;
        let entry = ProjectEntry { dir, writer, config, manifest, linked };
        self.busy_projects
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .retain(|p| *p != entry.dir && Some(p) != previous.as_ref());
        let project = entry.project();
        projects.insert(project.id.clone(), entry);
        Ok(project)
    }

    /// Where a project or file lives on disk (for "Reveal in folder").
    pub async fn reveal_path(&self, project_id: Option<&str>, file_id: Option<&str>) -> ApiResult<PathBuf> {
        self.ensure_root()?;
        let projects = self.projects.lock().await;
        if let Some(fid) = file_id {
            let (p, f) = find_file(&projects, fid)?;
            p.connected()?;
            let path = p.dir.join(&f.file_name);
            if !path.symlink_metadata()?.is_file() {
                return Err(ApiError::bad_request("Select a regular project file."));
            }
            return Ok(path);
        }
        let Some(pid) = project_id else { return Ok(self.root.clone()) };
        let p = projects.get(pid).ok_or_else(|| ApiError::not_found(format!("project {pid} not found")))?;
        p.connected()?;
        Ok(p.dir.clone())
    }

    pub async fn list_projects(&self) -> Vec<Project> {
        let projects = self.projects.lock().await;
        let mut list: Vec<Project> = projects.values().map(ProjectEntry::project).collect();
        list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.name.cmp(&b.name)));
        list
    }

    pub async fn create_project(&self, name: &str, description: &str) -> ApiResult<Project> {
        self.writable_root()?;
        let name = name.trim();
        if name.is_empty() {
            return Err(ApiError::bad_request("project name cannot be empty"));
        }
        let mut projects = self.projects.lock().await;
        let links = Links::load(self)?;
        let folder = dedupe(&safe_component(name, "Untitled project"), |c| {
            let candidate = self.root.join(c);
            candidate.symlink_metadata().is_ok() || links.inside(&candidate)
        });
        let dir = self.root.join(folder);
        links::outside_project(&dir)?;
        std::fs::create_dir(&dir)?;
        let writer = self.project_writer(&dir)?;
        std::fs::create_dir(dir.join("assets"))?;
        let config = ProjectConfig {
            version: PROJECT_CONFIG_VERSION,
            id: new_id(),
            name: name.to_string(),
            description: description.trim().to_string(),
            created_at: now(),
            files: BTreeMap::new(),
        };
        let manifest = Manifest::create(&dir, &config)?;
        let entry = ProjectEntry { dir, writer, config, manifest, linked: false };
        let project = entry.project();
        projects.insert(project.id.clone(), entry);
        Ok(project)
    }

    /// Trash and full backup restore must respect the same reservations,
    /// even when a linked volume is offline or another server holds its lease.
    fn restore_links(&self, projects: &BTreeMap<String, ProjectEntry>, config: &ProjectConfig) -> ApiResult<Links> {
        let links = Links::load(self)?;
        if identity_conflict(projects, config)
            || links.reserves(&config.id)
            || self
                .busy_projects
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .filter(|path| mount::canonical(path))
                .filter_map(|path| Manifest::read(path))
                .any(|(busy, _)| same_identity(&busy, config))
        {
            return Err(duplicate_project());
        }
        Ok(links)
    }

    pub async fn project_detail(&self, id: &str) -> ApiResult<ProjectDetail> {
        let projects = self.projects.lock().await;
        let p = projects.get(id).ok_or_else(|| ApiError::not_found(format!("project {id} not found")))?;
        let mut files: Vec<FileMeta> = p.config.files.iter().map(|(fid, f)| p.file_meta(fid, f)).collect();
        files.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.name.cmp(&b.name)));
        Ok(ProjectDetail { project: p.project(), files })
    }

    pub async fn update_project(&self, id: &str, name: Option<&str>, description: Option<&str>) -> ApiResult<Project> {
        let mut projects = self.projects.lock().await;
        let p = projects.get_mut(id).ok_or_else(|| ApiError::not_found(format!("project {id} not found")))?;
        self.ensure_root()?;
        p.writable()?;
        let mut next = p.clone();
        if let Some(name) = name {
            let name = name.trim();
            if name.is_empty() {
                return Err(ApiError::bad_request("project name cannot be empty"));
            }
            next.config.name = name.to_string();
        }
        if let Some(d) = description {
            next.config.description = d.trim().to_string();
        }
        next.save()?;
        *p = next;
        Ok(p.project())
    }

    pub async fn file_meta(&self, file_id: &str) -> ApiResult<FileMeta> {
        let projects = self.projects.lock().await;
        let (p, f) = find_file(&projects, file_id)?;
        Ok(p.file_meta(file_id, f))
    }

    /// Change a file's entry in memory; returns its config write, for the caller to run.
    async fn change_entry(&self, file_id: &str, f: impl FnOnce(&mut FileEntry)) -> ApiResult<(FileMeta, PendingWrite)> {
        let guard = self.metadata_writes.clone().read_owned().await;
        let mut projects = self.projects.lock().await;
        let p = projects
            .values_mut()
            .find(|p| p.config.files.contains_key(file_id))
            .ok_or_else(|| ApiError::not_found(format!("file {file_id} not found")))?;
        f(p.config.files.get_mut(file_id).unwrap());
        let pending = p.queue_metadata(guard);
        Ok((p.file_meta(file_id, &p.config.files[file_id]), pending))
    }

    /// Join background bookkeeping, then retry only revisions not covered by
    /// a successful write. A later project edit already includes these fields.
    pub(crate) async fn flush_metadata(&self, project: Option<&str>) -> ApiResult<()> {
        let barrier = self.metadata_writes.clone().write_owned().await;
        let writes: Vec<_> = self
            .projects
            .lock()
            .await
            .values()
            .filter(|p| project.is_none_or(|id| p.config.id == id) && p.manifest.metadata_pending())
            .map(ProjectEntry::pending)
            .collect();
        if writes.is_empty() {
            return Ok(());
        }
        self.ensure_root()?;
        blocking(move || {
            let _barrier = barrier;
            let mut failure = None;
            for write in writes {
                if let Err(e) = write.commit() {
                    tracing::error!(%e, "Project metadata is still unsaved");
                    failure.get_or_insert(e);
                }
            }
            failure.map_or(Ok(()), Err)
        })
        .await
    }

    /// "Last opened" is bookkeeping: it is current in memory at once (Recent lists the file), and
    /// reaches the disk in the background, so opening a file never waits for a slow disk.
    pub async fn mark_opened(&self, file_id: &str) -> ApiResult<FileMeta> {
        let ts = now();
        let (meta, pending) = self.change_entry(file_id, |f| f.last_opened_at = Some(ts)).await?;
        tokio::task::spawn_blocking(move || {
            if let Err(e) = pending.commit() {
                tracing::warn!(error = e.message, "couldn't save that the file was opened");
            }
        });
        Ok(meta)
    }

    /// Every file in every project (optionally only starred), most recently updated first.
    pub async fn all_files(&self, starred_only: bool) -> Vec<FileMeta> {
        let projects = self.projects.lock().await;
        let mut all: Vec<FileMeta> = projects
            .values()
            .flat_map(|p| p.config.files.iter().map(move |(id, f)| p.file_meta(id, f)))
            .filter(|f| !starred_only || f.starred)
            .collect();
        all.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then(a.name.cmp(&b.name)));
        all
    }

    pub async fn recent_files(&self) -> Vec<FileMeta> {
        let projects = self.projects.lock().await;
        let mut all: Vec<FileMeta> =
            projects.values().flat_map(|p| p.config.files.iter().map(move |(id, f)| p.file_meta(id, f))).collect();
        all.sort_by(|a, b| {
            let ka = a.last_opened_at.as_deref().unwrap_or(&a.updated_at);
            let kb = b.last_opened_at.as_deref().unwrap_or(&b.updated_at);
            kb.cmp(ka).then(a.name.cmp(&b.name))
        });
        all.truncate(50);
        all
    }

    /// (snapshot path, op log path) of a file (`vangogh_store::fs::layout`).
    pub async fn file_paths(&self, file_id: &str) -> ApiResult<(PathBuf, PathBuf)> {
        let projects = self.projects.lock().await;
        let (p, f) = find_file(&projects, file_id)?;
        self.ensure_root()?;
        p.connected()?;
        let meta = p.meta_dir();
        Ok((
            vangogh_store::fs::layout::snapshot(&p.dir, &f.file_name),
            vangogh_store::fs::layout::oplog(&meta, file_id),
        ))
    }

    /// Where a file's AI drafts awaiting review are saved: `<project>/.vangogh/drafts/<fileId>/`.
    pub async fn drafts_dir(&self, file_id: &str) -> ApiResult<PathBuf> {
        Ok(self.file_meta_dir(file_id).await?.join("drafts").join(file_id))
    }

    /// The blob store of a file's project: `<project>/.vangogh/blobs/`.
    pub async fn blobs_dir(&self, file_id: &str) -> ApiResult<PathBuf> {
        Ok(self.file_meta_dir(file_id).await?.join("blobs"))
    }

    /// Every project: (id, its `.vangogh/` folder, its files' ids).
    pub async fn project_files(&self) -> Vec<(String, PathBuf, Vec<String>)> {
        let projects = self.projects.lock().await;
        projects
            .values()
            .map(|p| (p.config.id.clone(), p.meta_dir(), p.config.files.keys().cloned().collect()))
            .collect()
    }

    /// Project-local records that may refer to image bytes, including
    /// sidecars of files that are no longer in the active manifest.
    pub async fn blob_referrers(&self, project_id: &str) -> ApiResult<(PathBuf, Vec<PathBuf>)> {
        let projects = self.projects.lock().await;
        let p =
            projects.get(project_id).ok_or_else(|| ApiError::not_found(format!("project {project_id} not found")))?;
        self.ensure_root()?;
        p.writable()?;
        let meta = p.meta_dir();
        let mut paths: Vec<_> = p.config.files.values().map(|f| p.dir.join(&f.file_name)).collect();
        paths.push(meta.join(crate::assets::INDEX));
        paths.extend(crate::assets::history::ROOTS.iter().map(|d| meta.join(d)));
        Ok((meta, paths))
    }

    /// A file's cached thumbnail: `<project>/.vangogh/thumbs/<fileId>.png` (`thumbs.rs`).
    pub async fn thumb_path(&self, file_id: &str) -> ApiResult<PathBuf> {
        Ok(self.file_meta_dir(file_id).await?.join("thumbs").join(format!("{file_id}.png")))
    }

    /// A file's comment threads: `<project>/.vangogh/comments/<fileId>.json`.
    pub async fn comments_path(&self, file_id: &str) -> ApiResult<PathBuf> {
        let dir = self.file_meta_dir(file_id).await?.join("comments");
        if dir.is_symlink() {
            return Err(ApiError::bad_request("Comments must stay inside the project."));
        }
        Ok(dir.join(format!("{file_id}.json")))
    }

    /// Every (project id, project name, file id) in the workspace.
    pub async fn file_index(&self) -> Vec<(String, String, String)> {
        let projects = self.projects.lock().await;
        projects
            .values()
            .flat_map(|p| p.config.files.keys().map(move |f| (p.config.id.clone(), p.config.name.clone(), f.clone())))
            .collect()
    }

    /// `<project>/.vangogh` of a project.
    pub async fn project_meta_dir(&self, project_id: &str) -> ApiResult<PathBuf> {
        Ok(self.project_folder(project_id).await?.join(".vangogh"))
    }

    pub async fn project_folder(&self, project_id: &str) -> ApiResult<PathBuf> {
        Ok(self.bind_project(project_id).await?.dir)
    }

    pub(crate) async fn bind_project(&self, project_id: &str) -> ApiResult<ProjectBinding> {
        let projects = self.projects.lock().await;
        let p =
            projects.get(project_id).ok_or_else(|| ApiError::not_found(format!("project {project_id} not found")))?;
        self.ensure_root()?;
        p.connected()?;
        Ok(ProjectBinding {
            dir: p.dir.clone(),
            writer: p.writer.clone(),
            manifest: p.manifest.clone(),
            linked: p.linked,
        })
    }

    pub(crate) fn verify_binding(&self, project: &ProjectBinding) -> ApiResult<()> {
        self.ensure_root()?;
        connected(&project.dir, project.linked, project.writer.as_deref(), &project.manifest)
    }

    /// The id of the project that holds `file_id`.
    pub async fn project_of_file(&self, file_id: &str) -> ApiResult<String> {
        let projects = self.projects.lock().await;
        let (p, _) = find_file(&projects, file_id)?;
        Ok(p.config.id.clone())
    }

    /// `<project>/.vangogh/runs/<fileId>.jsonl` — the AI run log for a file.
    pub async fn runs_log_path(&self, file_id: &str) -> ApiResult<PathBuf> {
        Ok(self.file_meta_dir(file_id).await?.join("runs").join(format!("{file_id}.jsonl")))
    }

    /// Record that `doc` was saved as `file_id`'s snapshot (by the `DocStore`): its pages,
    /// screens, whether it shows anything, and when it changed.
    pub async fn note_saved(&self, file_id: &str, doc: &Doc) -> ApiResult<()> {
        let (pages, screens, shows) = file_stats(doc);
        let (_, pending) = self
            .change_entry(file_id, |f| {
                f.page_count = pages;
                f.screen_count = screens;
                f.has_content = shows;
                f.updated_at = now();
            })
            .await?;
        blocking(move || pending.commit()).await
    }
}

impl Workspace {
    fn file_guard(&self, file_id: &str) -> Arc<Mutex<()>> {
        self.file_guards.get(file_id)
    }
}

/// Each independent storage domain owns its own locks. A waiter retains a
/// strong reference before the map lock is released, including across awaits.
#[derive(Default)]
pub(crate) struct KeyLocks(std::sync::Mutex<BTreeMap<String, Arc<Mutex<()>>>>);

impl KeyLocks {
    pub(crate) fn get(&self, id: &str) -> Arc<Mutex<()>> {
        let mut guards = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(lock) = guards.get(id) {
            return lock.clone();
        }
        // Lookups also cover missing IDs and purged files. Keep locks with
        // holders or waiters and periodically reclaim unused ones.
        if guards.len() >= 64 {
            guards.retain(|_, lock| Arc::strong_count(lock) > 1);
        }
        guards.entry(id.to_owned()).or_default().clone()
    }
}

/// The project index, as the file store (`vangogh_store::fs`) needs it: where each file's
/// snapshot, op log and session counter are.
#[async_trait::async_trait]
impl vangogh_store::fs::FsLayout for Workspace {
    async fn hold(&self, file_id: &str) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        Some(self.file_guard(file_id).lock_owned().await)
    }

    async fn file(&self, file_id: &str) -> Option<vangogh_store::fs::FsFile> {
        let projects = self.projects.lock().await;
        let (p, f) = find_file(&projects, file_id).ok()?;
        self.ensure_root().ok()?;
        p.connected().ok()?;
        if p.dir.join(&f.file_name).is_symlink() {
            return None;
        }
        Some(vangogh_store::fs::FsFile { project_dir: p.dir.clone(), file_name: f.file_name.clone() })
    }

    async fn project_dir(&self, project_id: &str) -> Option<PathBuf> {
        self.project_folder(project_id).await.ok()
    }

    async fn writable_file(&self, file_id: &str) -> vangogh_store::Result<vangogh_store::fs::FsFile> {
        self.write_location(file_id).await.map_err(store_error)
    }

    async fn writable_project(&self, project_id: &str) -> vangogh_store::Result<PathBuf> {
        self.write_directory(project_id).await.map_err(store_error)
    }
}

fn store_error(err: ApiError) -> vangogh_store::Error {
    if err.status == axum::http::StatusCode::NOT_FOUND {
        vangogh_store::Error::NotFound(err.message)
    } else {
        vangogh_store::Error::Unavailable(err.message)
    }
}

/// Initialize metadata directories one level at a time. Never recreate a missing project.
pub(crate) fn prepare_records(path: &Path) -> ApiResult<()> {
    let dir = path.parent().ok_or_else(|| ApiError::internal("Missing records directory"))?;
    if let Some(meta) = dir.ancestors().find(|p| p.ends_with(".vangogh")) {
        if !meta.parent().is_some_and(|p| p.symlink_metadata().is_ok_and(|m| m.is_dir())) {
            return Err(ApiError::bad_request("Reconnect the original project folder before saving records."));
        }
        mount::ensure_child(meta)?;
        let mut current = meta.to_owned();
        for segment in dir.strip_prefix(meta).expect("metadata ancestor").components() {
            let std::path::Component::Normal(child) = segment else {
                return Err(ApiError::bad_request("Invalid records path."));
            };
            current.push(child);
            mount::ensure_child(&current)?;
        }
    } else if !dir.symlink_metadata()?.is_dir() {
        return Err(ApiError::bad_request("Expected a regular records directory."));
    }
    mount::require_writable(path)
}

/// Run blocking file work off the async threads.
pub(crate) async fn blocking<T: Send + 'static, E: Into<ApiError> + Send + 'static>(
    f: impl FnOnce() -> Result<T, E> + Send + 'static,
) -> ApiResult<T> {
    match tokio::task::spawn_blocking(f).await {
        Ok(r) => r.map_err(Into::into),
        Err(e) => Err(ApiError::internal(format!("file task failed: {e}"))),
    }
}

/// Whether a folder holds `.vangogh` files: at its top or in its folders, at most three levels down
/// (dependency, VCS and hidden folders not entered; at most 5,000 entries read).
fn holds_vangogh_files(dir: &Path) -> bool {
    let mut budget = 5_000usize;
    let mut queue = std::collections::VecDeque::from([(dir.to_path_buf(), 0)]);
    while let Some((d, depth)) = queue.pop_front() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if budget == 0 {
                return false;
            }
            budget -= 1;
            let path = e.path();
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_file() && path.extension().is_some_and(|x| x == "vangogh") {
                return true;
            }
            let name = e.file_name();
            let skip = name.to_str().is_none_or(|n| n.starts_with('.') || n == "node_modules" || n == "vendor");
            if kind.is_dir() && depth < 3 && !skip {
                queue.push_back((path, depth + 1));
            }
        }
    }
    false
}

fn init_config(dir: &Path) -> ApiResult<ProjectConfig> {
    let mut files = BTreeMap::new();
    let mut names = vec![];
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file() && entry.path().extension().is_some_and(|x| x == "vangogh") {
            names.push(entry.path());
        }
    }
    names.sort();
    for path in names {
        let Ok(doc) = vangogh_io::load(&path) else {
            tracing::warn!("not adding {}: it isn't a valid vanGogh file", path.display());
            continue;
        };
        let file_name = path.file_name().unwrap().to_string_lossy().into_owned();
        let name = file_name.strip_suffix(".vangogh").unwrap_or(&file_name).to_string();
        let ts = mtime_rfc3339(&path);
        let (page_count, screen_count, shows) = file_stats(&doc);
        files.insert(
            new_id(),
            FileEntry {
                name,
                file_name,
                created_at: ts.clone(),
                updated_at: ts,
                last_opened_at: None,
                starred: false,
                page_count,
                screen_count,
                has_content: shows,
            },
        );
    }
    Ok(ProjectConfig {
        version: PROJECT_CONFIG_VERSION,
        id: new_id(),
        name: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Project".into()),
        description: String::new(),
        created_at: now(),
        files,
    })
}

/// File IDs address documents globally. Rewriting a copied project's ID
/// alone would route its edits, comments, assets and journals to the original.
fn identity_conflict(projects: &BTreeMap<String, ProjectEntry>, config: &ProjectConfig) -> bool {
    projects.values().any(|p| same_identity(&p.config, config))
}

fn same_identity(a: &ProjectConfig, b: &ProjectConfig) -> bool {
    a.id == b.id || b.files.keys().any(|id| a.files.contains_key(id))
}

fn moved_while_open() -> ApiError {
    ApiError::new(
        axum::http::StatusCode::CONFLICT,
        "project_disconnected",
        "The original project is still open. Reconnect it to save pending work or restart vanGogh before opening its moved folder.",
    )
}

fn duplicate_project() -> ApiError {
    ApiError::new(
        axum::http::StatusCode::CONFLICT,
        "duplicate_project",
        "This project or one of its files is already present. Open the backup in another workspace to preserve both copies.",
    )
}

fn find_file<'a>(
    projects: &'a BTreeMap<String, ProjectEntry>,
    file_id: &str,
) -> ApiResult<(&'a ProjectEntry, &'a FileEntry)> {
    projects
        .values()
        .find_map(|p| p.config.files.get(file_id).map(|f| (p, f)))
        .ok_or_else(|| ApiError::not_found(format!("file {file_id} not found")))
}

fn unique_file_name(dir: &Path, display: &str) -> String {
    let stem = safe_component(display, "Untitled");
    let stem = dedupe(&stem, |c| dir.join(format!("{c}.vangogh")).symlink_metadata().is_ok());
    format!("{stem}.vangogh")
}

fn unique_file_name_except(dir: &Path, display: &str, current: &str) -> String {
    let stem = safe_component(display, "Untitled");
    let stem = dedupe(&stem, |c| {
        let n = format!("{c}.vangogh");
        n != current && dir.join(&n).symlink_metadata().is_ok()
    });
    format!("{stem}.vangogh")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_probes_never_displace_active_locks_or_keep_an_unbounded_map() {
        let dir = tempfile::tempdir().unwrap();
        let ws = Workspace::unindexed(dir.path().into(), true, false);
        let active = ws.file_guard("active");
        for id in 0..2048 {
            let _guard = ws.file_guard(&id.to_string());
        }
        assert!(Arc::ptr_eq(&active, &ws.file_guard("active")));
        assert!(ws.file_guards.0.lock().unwrap().len() <= 64);
    }

    #[test]
    fn safe_names() {
        assert_eq!(safe_component("  My/App: v2  ", "x"), "My-App- v2");
        assert_eq!(safe_component("..hidden", "x"), "hidden");
        assert_eq!(safe_component("   ", "Untitled"), "Untitled");
        assert_eq!(dedupe("A", |c| c == "A" || c == "A 2"), "A 3");
    }

    #[test]
    fn a_config_write_never_replaces_a_newer_one() {
        let dir = tempfile::tempdir().unwrap();
        let config = |name: &str| ProjectConfig {
            version: 1,
            id: "p".into(),
            name: name.into(),
            description: String::new(),
            created_at: String::new(),
            files: BTreeMap::new(),
        };
        let read = || {
            serde_json::from_slice::<ProjectConfig>(&std::fs::read(dir.path().join(PROJECT_CONFIG)).unwrap())
                .unwrap()
                .name
        };
        let mut project = ProjectEntry {
            dir: dir.path().into(),
            writer: None,
            config: config("older"),
            manifest: Manifest::create(dir.path(), &config("initial")).unwrap(),
            linked: false,
        };
        // Made in this order (under the projects lock), written in the other (off it).
        let older = project.pending();
        project.config = config("newer");
        let newer = project.pending();
        newer.commit().unwrap();
        older.commit().unwrap();
        assert_eq!(read(), "newer");
        // A later config still goes through.
        project.config = config("latest");
        project.save().unwrap();
        assert_eq!(read(), "latest");
        // A previously queued "last opened" update must not overwrite a
        // manifest edited outside this server even when its ID is unchanged.
        let pending = project.pending();
        std::fs::write(dir.path().join(PROJECT_CONFIG), serde_json::to_vec(&config("external")).unwrap()).unwrap();
        assert_eq!(pending.commit().unwrap_err().code, "project_disconnected");
        assert_eq!(read(), "external");
    }
}
