//! A partial scan never authorizes deletion. Active files protect in-memory
//! undo, including files opened while an expensive history scan was running.
use super::GRACE;
use crate::assets::history;
use crate::{docs::DocHub, workspace::Workspace};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use std::{fs, io};

struct Candidate {
    path: PathBuf,
    modified: SystemTime,
}

fn is_temporary(name: &str) -> bool {
    name.strip_prefix('.').and_then(|n| n.split_once(".tmp-")).is_some_and(|(base, suffix)| {
        (base == "vangogh" || vangogh_schema::is_blob_hash(base))
            && !suffix.is_empty()
            && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

fn scan(meta: &Path, referrers: &[PathBuf], grace: Duration) -> io::Result<Vec<Candidate>> {
    let dir = meta.join("blobs");
    match fs::symlink_metadata(meta) {
        // A fresh project has no hidden metadata until its first asset,
        // edit or agent run. A disconnected project is a different case.
        Err(e) if e.kind() == io::ErrorKind::NotFound && meta.parent().is_some_and(Path::is_dir) => return Ok(vec![]),
        Err(e) => return Err(e),
        Ok(m) if !m.is_dir() || dir.is_symlink() => {
            return Err(io::Error::other("Cannot collect images through a symbolic link"));
        }
        Ok(_) => {}
    }
    if !dir.try_exists()? {
        return Ok(vec![]);
    }
    let mut candidates = HashMap::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        if (vangogh_schema::is_blob_hash(&name) || is_temporary(&name)) && entry.file_type()?.is_file() {
            let modified = entry.metadata()?.modified()?;
            if modified.elapsed().is_ok_and(|age| age >= grace) {
                candidates.insert(name.into_bytes(), Candidate { path: entry.path(), modified });
            }
        }
    }
    if candidates.is_empty() {
        return Ok(vec![]);
    }
    crate::assets::index::retain_revisions(meta, |hash| {
        candidates.remove(hash.as_bytes());
    })?;
    // Files copied next to an indexed design may refer to these bytes before
    // they appear in the manifest. Scan those documents too.
    let mut records: std::collections::BTreeSet<_> = referrers.iter().cloned().collect();
    if let Some(folder) = meta.parent() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "vangogh") {
                records.insert(path);
            }
        }
    }
    for path in &records {
        if candidates.is_empty() {
            return Ok(vec![]);
        }
        if path != &meta.join(crate::assets::INDEX) {
            history::records(path, |_, hash| {
                candidates.remove(hash);
            })?;
        }
    }
    if !candidates.is_empty() {
        history::versions(meta, |_, _, images| {
            for image in images {
                candidates.remove(image.as_bytes());
            }
        })?;
    }
    Ok(candidates.into_values().collect())
}

fn remove(meta: &Path, candidates: Vec<Candidate>) -> io::Result<usize> {
    let mut removed = 0;
    let dir = meta.join("blobs");
    for entry in candidates {
        if !meta.symlink_metadata()?.is_dir() || !dir.symlink_metadata()?.is_dir() {
            return Err(io::Error::other("Image store changed before collection"));
        }
        let current = entry.path.symlink_metadata()?;
        if current.is_file() && current.modified()? == entry.modified && !current.permissions().readonly() {
            fs::remove_file(entry.path)?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Delete old, unreferenced images. The caller must hold the project idle.
pub fn collect(meta: &Path, referrers: &[PathBuf], grace: Duration) -> io::Result<usize> {
    remove(meta, scan(meta, referrers, grace)?)
}

/// Collect images only for idle projects whose original volume is still writable.
pub async fn sweep(app: &crate::AppState, project_id: &str) -> usize {
    sweep_project(&app.ws, &app.hub, project_id).await
}

async fn active(ws: &Workspace, hub: &DocHub, project_id: &str) -> bool {
    let open = hub.loaded_file_ids().await;
    ws.project_files().await.iter().any(|(id, _, files)| id == project_id && files.iter().any(|f| open.contains(f)))
}

async fn idle_sweep(ws: &Workspace, hub: &DocHub, project_id: &str) -> crate::error::ApiResult<usize> {
    // Includes uploads which reuse previously unreferenced bytes before a
    // design edit and asset scans which have not yet committed their index.
    let _guard = crate::assets::lock_project(project_id).await;
    if active(ws, hub, project_id).await {
        return Ok(0);
    }
    let Ok((meta, refs)) = ws.blob_referrers(project_id).await else { return Ok(0) };
    let (meta, refs, candidates) = crate::workspace::blocking(move || {
        let candidates = scan(&meta, &refs, GRACE)?;
        Ok::<_, io::Error>((meta, refs, candidates))
    })
    .await?;
    if candidates.is_empty() || active(ws, hub, project_id).await {
        return Ok(0);
    }
    let (now, current) = ws.blob_referrers(project_id).await?;
    if now != meta || refs != current {
        return Ok(0);
    }
    crate::workspace::blocking(move || remove(&meta, candidates)).await
}

pub(crate) async fn sweep_project(ws: &Workspace, hub: &DocHub, project_id: &str) -> usize {
    match idle_sweep(ws, hub, project_id).await {
        Ok(n) => {
            if n > 0 {
                tracing::info!(project = project_id, removed = n, "collected unused images");
            }
            n
        }
        Err(e) => {
            tracing::warn!(project = project_id, "collecting unused images failed: {}", e.message);
            0
        }
    }
}
