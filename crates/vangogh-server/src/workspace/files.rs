//! File identity and manifest transitions. Never remove the old copy before
//! publishing the destination and its manifest. The same per-file lock also
//! serializes snapshots and edits by the document store.
use super::*;
use std::fs;
use std::io::{self, Read};
use vangogh_schema::Document;
use vangogh_store::fs::open_regular;

impl Workspace {
    pub async fn create_file(&self, project_id: &str, name: Option<&str>) -> ApiResult<FileMeta> {
        self.insert_file(project_id, name.unwrap_or("Untitled"), &Doc::new_with_page("Page 1")).await
    }

    /// Validate first, then publish a single snapshot and manifest, without
    /// exposing an intermediate blank document during duplicate or import.
    pub async fn create_file_from(&self, project_id: &str, name: &str, doc: &Document) -> ApiResult<FileMeta> {
        let parsed = Doc::from_document(doc.clone()).map_err(|e| ApiError::internal(e.message))?;
        self.insert_file(project_id, name, &parsed).await
    }

    async fn insert_file(&self, project_id: &str, name: &str, doc: &Doc) -> ApiResult<FileMeta> {
        let mut projects = self.projects.lock().await;
        let p = projects
            .get_mut(project_id)
            .ok_or_else(|| ApiError::not_found(format!("project {project_id} not found")))?;
        self.ensure_root()?;
        p.writable()?;
        let display = name.trim();
        let display = if display.is_empty() { "Untitled" } else { display };
        let display = dedupe(display, |c| p.config.files.values().any(|f| f.name == c));
        let id = new_id();
        let file_name = unique_file_name(&p.dir, &display);
        let path = p.dir.join(&file_name);
        let ts = now();
        let (page_count, screen_count, has_content) = file_stats(doc);
        let entry = FileEntry {
            name: display,
            file_name,
            created_at: ts.clone(),
            updated_at: ts,
            last_opened_at: None,
            starred: false,
            page_count,
            screen_count,
            has_content,
        };
        let meta = p.file_meta(&id, &entry);
        let mut next = p.clone();
        next.config.files.insert(id, entry);
        vangogh_io::stage_existing(&path, &vangogh_io::to_bytes(doc.document()))?.commit_new(&path)?;
        next.save()?;
        *p = next;
        Ok(meta)
    }

    pub async fn update_file(&self, file_id: &str, name: Option<&str>, starred: Option<bool>) -> ApiResult<FileMeta> {
        let _held = self.file_guard(file_id).lock_owned().await;
        self.ensure_file_writable(file_id).await?;
        let mut projects = self.projects.lock().await;
        let p = project_for_edit(&mut projects, file_id)?;
        let mut next = p.clone();
        let old = &p.config.files[file_id].file_name;
        let entry = next.config.files.get_mut(file_id).expect("located file");
        if let Some(name) = name {
            let name = name.trim();
            if name.is_empty() {
                return Err(ApiError::bad_request("file name cannot be empty"));
            }
            if p.config.files.iter().any(|(id, f)| id != file_id && f.name == name) {
                return Err(ApiError::new(
                    axum::http::StatusCode::CONFLICT,
                    "name_taken",
                    format!("a file named {name:?} already exists in this project"),
                ));
            }
            entry.name = name.to_string();
            entry.file_name = move_name(p, &p.dir.join(old), name, old);
        }
        if let Some(s) = starred {
            entry.starred = s;
        }
        let meta = p.file_meta(file_id, entry);
        if entry.file_name != *old {
            let (from, to) = (p.dir.join(old), p.dir.join(&entry.file_name));
            move_file(p, next, &from, &to, None)?;
        } else {
            next.save()?;
            *p = next;
        }
        Ok(meta)
    }

    pub async fn trash_file(&self, file_id: &str) -> ApiResult<()> {
        let _held = self.file_guard(file_id).lock_owned().await;
        self.ensure_file_writable(file_id).await?;
        let mut projects = self.projects.lock().await;
        let p = project_for_edit(&mut projects, file_id)?;
        let mut next = p.clone();
        let entry = next.config.files.remove(file_id).expect("located file");
        let trash = p.meta_dir().join("trash");
        mount::ensure_child(&p.meta_dir())?;
        mount::ensure_child(&trash)?;
        let src = p.dir.join(&entry.file_name);
        let dst = trash.join(format!("{file_id} {}", entry.file_name));
        let info = TrashedFileInfo { entry, deleted_at: now() };
        let path = trash.join(format!("{file_id}.json"));
        mount::require_writable(&path)?;
        // Never let a second payload for one ID win an arbitrary directory
        // iteration order. A previous attempt may predate a file rename.
        let prefix = format!("{file_id} ");
        for item in fs::read_dir(&trash)? {
            let item = item?;
            let name = item.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(&prefix) && name.ends_with(".vangogh") && item.path() != dst {
                return Err(collision(&item.path()));
            }
        }
        move_file(p, next, &src, &dst, Some((&path, &info)))?;
        // Preserve journals through Trash. They may contain the only copy of
        // edits awaiting reconciliation with an external disk revision.
        Ok(())
    }

    pub async fn restore_file(&self, file_id: &str) -> ApiResult<FileMeta> {
        let _held = self.file_guard(file_id).lock_owned().await;
        self.ensure_root()?;
        let mut projects = self.projects.lock().await;
        let active = find_file(&projects, file_id).is_ok();
        let (p, t) = projects
            .values_mut()
            .filter(|p| p.connected().is_ok())
            .find_map(|p| {
                let t = trash::entries(&p.meta_dir()).into_iter().find(|t| t.id == file_id && t.path.is_some())?;
                Some((p, t))
            })
            .ok_or_else(|| ApiError::not_found(format!("file {file_id} is not in the trash")))?;
        if active {
            return Err(duplicate_project());
        }
        p.writable()?;
        let mut entry = t.info.entry;
        entry.name = dedupe(&entry.name, |c| p.config.files.values().any(|f| f.name == c));
        let from = t.path.as_deref().expect("located file");
        entry.file_name = move_name(p, from, &entry.name, "");
        let path = p.dir.join(&entry.file_name);
        let meta = p.file_meta(file_id, &entry);
        let mut next = p.clone();
        next.config.files.insert(file_id.to_owned(), entry);
        move_file(p, next, from, &path, None)?;
        let sidecar = p.meta_dir().join("trash").join(format!("{file_id}.json"));
        if let Err(e) = fs::remove_file(&sidecar)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(cleanup_error(&sidecar, &path, &e));
        }
        Ok(meta)
    }
}

fn project_for_edit<'a>(projects: &'a mut BTreeMap<String, ProjectEntry>, id: &str) -> ApiResult<&'a mut ProjectEntry> {
    projects
        .values_mut()
        .find(|p| p.config.files.contains_key(id))
        .ok_or_else(|| ApiError::not_found(format!("file {id} not found")))
}

fn collision(path: &Path) -> ApiError {
    ApiError::new(
        axum::http::StatusCode::CONFLICT,
        "move_conflict",
        format!(
            "Another copy exists at {}. Both files are preserved. Review that copy before retrying.",
            path.display()
        ),
    )
}

fn cleanup_error(from: &Path, to: &Path, error: &io::Error) -> ApiError {
    ApiError::new(
        axum::http::StatusCode::CONFLICT,
        "move_cleanup_pending",
        format!(
            "Move saved to {}. Refresh before continuing. Check {} for a leftover copy ({error}).",
            to.display(),
            from.display()
        ),
    )
    .with("committed", true)
}

#[cfg(unix)]
fn linked(from: &Path, to: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let (Ok(a), Ok(b)) = (from.symlink_metadata(), to.symlink_metadata()) else { return false };
    a.is_file() && b.is_file() && a.nlink() > 1 && (a.dev(), a.ino()) == (b.dev(), b.ino())
}

/// Recover an interrupted rename/restore only with a distinct, unregistered
/// directory entry for the original inode. Unrelated files keep their names.
fn move_name(p: &ProjectEntry, from: &Path, name: &str, current: &str) -> String {
    #[cfg(unix)]
    {
        let candidate = format!("{}.vangogh", safe_component(name, "Untitled"));
        if candidate != current
            && linked(from, &p.dir.join(&candidate))
            && !p.config.files.values().any(|f| f.file_name == candidate)
            && fs::read_dir(&p.dir).is_ok_and(|items| {
                let (mut source, mut target) = (current.is_empty(), false);
                for item in items.flatten() {
                    let actual = item.file_name();
                    source |= actual == current;
                    target |= actual == candidate.as_str();
                    if source && target {
                        return true;
                    }
                }
                false
            })
        {
            return candidate;
        }
    }
    #[cfg(not(unix))]
    let _ = from;
    unique_file_name_except(&p.dir, name, current)
}

/// Volumes without hard links use an independent copy. Compare it in
/// bounded chunks on recovery. Never read through a link or device.
fn matches_source(from: &Path, to: &Path) -> io::Result<bool> {
    #[cfg(unix)]
    if linked(from, to) {
        return Ok(true);
    }
    let (mut a, mut b) = (open_regular(from)?, open_regular(to)?);
    let mut left = a.metadata()?.len();
    if b.metadata()?.len() != left {
        return Ok(false);
    }
    let (mut x, mut y) = ([0; 8192], [0; 8192]);
    while left > 0 {
        let n = left.min(x.len() as u64) as usize;
        a.read_exact(&mut x[..n])?;
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
        left -= n as u64;
    }
    Ok(a.read(&mut x)? == 0 && b.read(&mut y)? == 0)
}

fn sync_parent(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    fs::File::open(path.parent().expect("file directory"))?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// Return the newly created handle for rollback. A recovered destination
/// always remains on disk if a subsequent step fails.
fn prepare_destination(from: &Path, to: &Path, reserved: bool) -> ApiResult<Option<fs::File>> {
    match to.symlink_metadata() {
        Ok(_) => {
            #[cfg(unix)]
            let reserved = reserved || linked(from, to);
            if !reserved || !matches_source(from, to).unwrap_or(false) {
                return Err(collision(to));
            }
            Ok(None)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut original = open_regular(from)?;
            if let Err(e) = fs::hard_link(from, to) {
                if e.kind() == io::ErrorKind::AlreadyExists {
                    return Err(collision(to));
                }
                // On volumes lacking hard links, sync a private copy first.
                let mut copy =
                    tempfile::Builder::new().prefix(".vangogh.tmp-").tempfile_in(to.parent().expect("destination"))?;
                io::copy(&mut original, copy.as_file_mut())?;
                copy.as_file().sync_all()?;
                return Ok(Some(copy.persist_noclobber(to).map_err(|e| e.error)?));
            }
            Ok(Some(original))
        }
        Err(e) => Err(e.into()),
    }
}

fn still_owned(created: &fs::File, to: &Path) -> bool {
    let (Ok(a), Ok(b)) = (created.metadata(), to.symlink_metadata()) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        b.is_file() && (a.dev(), a.ino()) == (b.dev(), b.ino())
    }
    #[cfg(not(unix))]
    {
        b.is_file() && a.created().is_ok_and(|at| b.created().ok() == Some(at))
    }
}

fn move_file(
    p: &mut ProjectEntry,
    next: ProjectEntry,
    from: &Path,
    to: &Path,
    trash: Option<(&Path, &TrashedFileInfo)>,
) -> ApiResult<()> {
    let canonical = || [from, to].iter().all(|path| path.parent().is_some_and(mount::canonical));
    if !canonical() || !from.symlink_metadata()?.is_file() {
        return Err(ApiError::bad_request("Reconnect the original design file before moving it."));
    }
    mount::require_writable(from.parent().expect("source directory"))?;
    let created = prepare_destination(from, to, trash.is_some())?;
    let unchanged = || canonical() && matches_source(from, to).unwrap_or(false);
    let publish = || -> ApiResult<()> {
        if !unchanged() {
            return Err(collision(to));
        }
        sync_parent(to)?;
        if let Some((path, info)) = trash {
            vangogh_io::stage_existing(path, &serde_json::to_vec_pretty(info).expect("serializes"))?.commit(path)?;
        }
        next.save()
    };
    if let Err(error) = publish() {
        // A rename can succeed even if the following directory fsync fails.
        // Never roll back a file that the active manifest may already need.
        if !canonical() || p.connected().is_err() {
            return Err(ApiError::new(
                axum::http::StatusCode::CONFLICT,
                "move_unconfirmed",
                format!("Could not confirm the file move. Both copies were retained. Reopen the project ({error})."),
            ));
        }
        if created.as_ref().is_some_and(|file| still_owned(file, to))
            && unchanged()
            && let Err(e) = fs::remove_file(to).and_then(|()| sync_parent(to))
        {
            return Err(ApiError::internal(format!(
                "Move failed ({error}). Check {} for a leftover copy ({e}).",
                to.display()
            )));
        }
        return Err(error);
    }
    *p = next;
    if !unchanged() {
        return Err(cleanup_error(from, to, &io::Error::other("The original or its destination changed")));
    }
    fs::remove_file(from).and_then(|()| sync_parent(from)).map_err(|e| cleanup_error(from, to, &e))
}
