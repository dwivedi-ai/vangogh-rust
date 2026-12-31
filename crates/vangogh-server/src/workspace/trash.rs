//! Project and file Trash. Restore keeps original IDs and journals. Purge
//! removes only the selected file's records from a verified project.
use super::*;
use std::fs;
use vangogh_store::fs::layout;

/// Inside a trashed project folder: when and from where it was deleted.
const TRASHED_PROJECT_INFO: &str = ".vangogh/trashed.json";

/// A file found in a project's `.vangogh/trash/`.
pub(super) struct TrashEntry {
    pub id: String,
    /// The `.vangogh` file in the trash folder (absent if only the sidecar is left).
    pub path: Option<PathBuf>,
    pub info: TrashedFileInfo,
}

/// Files in `<project>/.vangogh/trash/`: `<fileId> <fileName>.vangogh` plus a `<fileId>.json` sidecar
/// (files trashed before sidecars existed are described from their name and mtime).
pub(super) fn entries(meta_dir: &Path) -> Vec<TrashEntry> {
    let dir = meta_dir.join("trash");
    if meta_dir.is_symlink() || dir.is_symlink() {
        return vec![];
    }
    let Ok(read) = fs::read_dir(&dir) else { return vec![] };
    let mut files: BTreeMap<String, PathBuf> = BTreeMap::new();
    let mut infos: BTreeMap<String, TrashedFileInfo> = BTreeMap::new();
    for e in read.filter_map(Result::ok) {
        if !e.file_type().is_ok_and(|kind| kind.is_file()) {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        // Ids come from file names here; only ours (ULIDs) are used in paths later (H1 S3).
        let id_ok = |id: &str| crate::model::valid_id(id);
        if let Some(id) = name.strip_suffix(".json").filter(|id| id_ok(id)) {
            if let Ok(info) =
                mount::read_regular(&e.path()).map_err(|_| ()).and_then(|b| serde_json::from_slice(&b).map_err(|_| ()))
            {
                infos.insert(id.to_string(), info);
            }
        } else if name.ends_with(".vangogh")
            && let Some((id, _)) = name.split_once(' ')
            && id_ok(id)
        {
            files.insert(id.to_string(), e.path());
        }
    }
    let ids: std::collections::BTreeSet<String> = files.keys().chain(infos.keys()).cloned().collect();
    ids.into_iter()
        .filter_map(|id| {
            let path = files.remove(&id);
            let info = match infos.remove(&id) {
                Some(i) => i,
                None => {
                    let p = path.as_ref()?;
                    let file_name = p.file_name()?.to_string_lossy().split_once(' ')?.1.to_string();
                    let name = file_name.strip_suffix(".vangogh").unwrap_or(&file_name).to_string();
                    let (page_count, screen_count, shows) =
                        vangogh_io::load(p).ok().map(|d| file_stats(&d)).unwrap_or((1, 0, false));
                    let ts = mtime_rfc3339(p);
                    TrashedFileInfo {
                        entry: FileEntry {
                            name,
                            file_name,
                            created_at: ts.clone(),
                            updated_at: ts.clone(),
                            last_opened_at: None,
                            starred: false,
                            page_count,
                            screen_count,
                            has_content: shows,
                        },
                        deleted_at: ts,
                    }
                }
            };
            Some(TrashEntry { id, path, info })
        })
        .collect()
}

/// Project folders in `<workspace>/.trash/` with their config.
fn trashed_projects(root: &Path) -> Vec<(PathBuf, ProjectConfig, String)> {
    if root.join(".trash").is_symlink() {
        return vec![];
    }
    let Ok(read) = fs::read_dir(root.join(".trash")) else { return vec![] };
    let mut out = vec![];
    for e in read.filter_map(Result::ok) {
        let dir = e.path();
        if dir.is_symlink() || dir.join(".vangogh").is_symlink() {
            continue;
        }
        let Some((config, _)) = Manifest::read(&dir) else { continue };
        let deleted_at = mount::read_regular(&dir.join(TRASHED_PROJECT_INFO))
            .ok()
            .and_then(|b| serde_json::from_slice::<TrashedProjectInfo>(&b).ok())
            .map(|i| i.deleted_at)
            .unwrap_or_else(|| mtime_rfc3339(&dir));
        out.push((dir, config, deleted_at));
    }
    out
}

fn remove_optional(path: &Path) -> ApiResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.into()),
    }
}

/// Preflight every containing directory. If a sidecar cannot be removed,
/// leave the Trash entry available to retry instead of reporting success.
fn remove_file_records(meta: &Path, id: &str) -> ApiResult<()> {
    let log = layout::oplog(meta, id);
    let records = [
        layout::thumb(meta, id),
        layout::session_counter(meta, id),
        layout::history(meta, id),
        layout::comments(meta, id),
        layout::runs(meta, id),
        log.with_extension("base"),
        log,
    ];
    let drafts = layout::drafts(meta, id);
    for path in records.iter().chain([&drafts]) {
        mount::require_writable(path.parent().expect("metadata directory"))?;
    }
    mount::require_writable(&drafts)?;
    let thumbs = meta.join("thumbs");
    if thumbs.try_exists()? {
        let prefix = format!("{id}-");
        for entry in fs::read_dir(&thumbs)? {
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(&prefix) && name.ends_with(".png") {
                remove_optional(&entry.path())?;
            }
        }
    }
    for path in records {
        remove_optional(&path)?;
    }
    if drafts.try_exists()? {
        fs::remove_dir_all(drafts)?;
    }
    Ok(())
}

impl Workspace {
    /// Move the project folder to `<workspace>/.trash/`, or, for a linked folder, just remove it
    /// from the workspace (its folder stays where it is). Returns the ids of its files.
    pub async fn trash_project(&self, id: &str) -> ApiResult<Vec<String>> {
        self.writable_root()?;
        let mut projects = self.projects.lock().await;
        let p = projects.get(id).ok_or_else(|| ApiError::not_found(format!("project {id} not found")))?;
        if p.linked {
            let dir = p.dir.clone();
            let files = p.config.files.keys().cloned().collect();
            Links::load(self)?.unlink(self, &dir)?;
            projects.remove(id);
            return Ok(files);
        }
        p.writable()?;
        let dir = p.dir.clone();
        drop(projects);
        links::check_tree(&dir, links::Tree::Move).await?;
        let mut projects = self.projects.lock().await;
        self.writable_root()?;
        let p = projects.get(id).filter(|p| !p.linked && p.dir == dir).ok_or_else(super::moved_while_open)?;
        Links::load(self)?.guard_move(&dir)?;
        p.writable()?;
        let trash = self.root.join(".trash");
        mount::ensure_child(&trash)?;
        let folder = p.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let info = TrashedProjectInfo { deleted_at: now(), folder: folder.clone() };
        mount::ensure_child(&p.meta_dir())?;
        let sidecar = p.dir.join(TRASHED_PROJECT_INFO);
        mount::require_writable(&sidecar)?;
        vangogh_io::stage_existing(&sidecar, &serde_json::to_vec_pretty(&info).expect("serializes"))?
            .commit(&sidecar)?;
        fs::rename(&p.dir, trash.join(format!("{folder} ({})", new_id())))?;
        let files = p.config.files.keys().cloned().collect();
        projects.remove(id);
        Ok(files)
    }

    /// Everything in the trash: deleted projects and the deleted files of live projects, newest first.
    pub async fn list_trash(&self) -> TrashList {
        let projects = self.projects.lock().await;
        let mut files: Vec<TrashedFile> = projects
            .values()
            .filter(|p| p.connected().is_ok())
            .flat_map(|p| {
                entries(&p.meta_dir())
                    .into_iter()
                    .filter(|t| t.path.is_some() && !p.config.files.contains_key(&t.id))
                    .map(|t| TrashedFile {
                        id: t.id,
                        project_id: p.config.id.clone(),
                        project_name: p.config.name.clone(),
                        name: t.info.entry.name,
                        deleted_at: t.info.deleted_at,
                        page_count: t.info.entry.page_count,
                        screen_count: t.info.entry.screen_count,
                    })
            })
            .collect();
        files.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at).then(a.name.cmp(&b.name)));
        let mut trashed: Vec<TrashedProject> = trashed_projects(&self.root)
            .into_iter()
            .map(|(_, c, deleted_at)| TrashedProject { id: c.id, name: c.name, deleted_at, file_count: c.files.len() })
            .collect();
        trashed.sort_by(|a, b| b.deleted_at.cmp(&a.deleted_at).then(a.name.cmp(&b.name)));
        TrashList { projects: trashed, files }
    }

    /// Delete a trashed file for good, with everything it left in `.vangogh/`. Returns its project's id.
    pub async fn purge_file(&self, file_id: &str) -> ApiResult<String> {
        self.ensure_root()?;
        let projects = self.projects.lock().await;
        let (project_id, meta_dir, t) = projects
            .values()
            .filter(|p| p.connected().is_ok())
            .find_map(|p| {
                if p.config.files.contains_key(file_id) {
                    return None;
                }
                let t = entries(&p.meta_dir()).into_iter().find(|t| t.id == file_id)?;
                Some((p.config.id.clone(), p.meta_dir(), t))
            })
            .ok_or_else(|| ApiError::not_found(format!("file {file_id} is not in the trash")))?;
        projects[&project_id].writable()?;
        let trash = meta_dir.join("trash");
        mount::require_writable(&trash)?;
        let drafts = layout::drafts(&meta_dir, file_id);
        if drafts.try_exists()? {
            Links::load(self)?.guard_move(&drafts)?;
            links::check_tree(&drafts, links::Tree::Drafts).await?;
        }
        remove_file_records(&meta_dir, file_id)?;
        if let Some(path) = &t.path {
            fs::remove_file(path)?;
        }
        remove_optional(&trash.join(format!("{file_id}.json")))?;
        Ok(project_id)
    }

    /// Move a trashed project folder back into the workspace (its folder name deduplicated).
    pub async fn restore_project(&self, project_id: &str) -> ApiResult<Project> {
        self.writable_root()?;
        let (dir, _, _) = trashed_projects(&self.root)
            .into_iter()
            .find(|(_, c, _)| c.id == project_id)
            .ok_or_else(|| ApiError::not_found(format!("project {project_id} is not in the trash")))?;
        links::check_tree(&dir, links::Tree::Move).await?;
        let mut projects = self.projects.lock().await;
        self.writable_root()?;
        if !mount::canonical(&dir) {
            return Err(ApiError::bad_request("The project moved while restoring. Try again."));
        }
        let writer = self.project_writer(&dir)?;
        let (config, manifest) = Manifest::read(&dir)
            .filter(|(c, _)| c.id == project_id)
            .ok_or_else(|| ApiError::bad_request("The project changed while restoring. Try again."))?;
        let links = self.restore_links(&projects, &config)?;
        links.guard_move(&dir)?;
        let folder = mount::read_regular(&dir.join(TRASHED_PROJECT_INFO))
            .ok()
            .and_then(|b| serde_json::from_slice::<TrashedProjectInfo>(&b).ok())
            .map(|i| i.folder)
            .unwrap_or_else(|| safe_component(&config.name, "Untitled project"));
        let folder = dedupe(&safe_component(&folder, "Untitled project"), |c| {
            let candidate = self.root.join(c);
            candidate.symlink_metadata().is_ok() || links.inside(&candidate)
        });
        let target = self.root.join(folder);
        super::links::outside_project(&target)?;
        fs::rename(&dir, &target)?;
        #[cfg(not(unix))]
        let writer = {
            let relocated = self.project_writer(&target)?;
            drop(writer);
            relocated
        };
        if let Err(e) = remove_optional(&target.join(TRASHED_PROJECT_INFO)) {
            tracing::warn!(%e,"Restored project retains a Trash marker");
        }
        let entry = ProjectEntry { dir: target, writer, config, manifest, linked: false };
        let project = entry.project();
        projects.insert(project.id.clone(), entry);
        Ok(project)
    }

    /// Delete a trashed project folder for good.
    pub async fn purge_project(&self, project_id: &str) -> ApiResult<()> {
        self.writable_root()?;
        let (dir, _, _) = trashed_projects(&self.root)
            .into_iter()
            .find(|(_, c, _)| c.id == project_id)
            .ok_or_else(|| ApiError::not_found(format!("project {project_id} is not in the trash")))?;
        // Only ever delete inside <workspace>/.trash.
        if dir.parent() != Some(self.root.join(".trash").as_path()) {
            return Err(ApiError::internal("refusing to delete outside the trash folder"));
        }
        links::check_tree(&dir, links::Tree::Purge).await?;
        let _guard = self.projects.lock().await;
        self.writable_root()?;
        Links::load(self)?.guard_move(&dir)?;
        if !mount::canonical(&dir) {
            return Err(ApiError::bad_request("The project moved while emptying Trash. Try again."));
        }
        let writer = self.project_writer(&dir)?;
        if Manifest::read(&dir).is_none_or(|(config, _)| config.id != project_id) {
            return Err(ApiError::bad_request("The project changed while emptying Trash. Try again."));
        }
        super::blocking(move || {
            let _writer = writer;
            fs::remove_dir_all(dir)
        })
        .await
    }

    /// Empty the trash: every trashed project and file, for good. Returns how many items went.
    pub async fn empty_trash(&self) -> ApiResult<usize> {
        let list = self.list_trash().await;
        let n = list.projects.len() + list.files.len();
        for p in &list.projects {
            self.purge_project(&p.id).await?;
        }
        for f in &list.files {
            self.purge_file(&f.id).await?;
        }
        Ok(n)
    }
}
