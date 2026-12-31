//! Ordered manifest writes. Every revision belongs to a particular mounted
//! project, never to a pathname that can outlive a project. Check the bytes
//! we actually opened before publishing edits or background bookkeeping.
use super::{ApiError, ApiResult, PROJECT_CONFIG, PROJECT_CONFIG_VERSION, ProjectConfig, ProjectEntry, mount};
use crate::model::{valid_file_name, valid_id};
use axum::http::StatusCode;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::OwnedRwLockReadGuard;

#[derive(Debug)]
struct Revision {
    seq: u64,
    digest: [u8; 32],
}

#[derive(Debug)]
pub(super) struct Manifest {
    next: AtomicU64,
    // Only bookkeeping updates change the live config before their write.
    // A failed import, rename or other staged change must never be replayed.
    metadata: AtomicU64,
    current: Mutex<Revision>,
    // Invalid file entries are never used as paths. Allow inspection of
    // intact files, but do not rewrite the manifest with entries omitted.
    pub protected: bool,
}

pub(super) struct PendingWrite {
    dir: PathBuf,
    writer: Option<Arc<fs::File>>,
    manifest: Arc<Manifest>,
    seq: u64,
    json: Vec<u8>,
    _in_flight: Option<OwnedRwLockReadGuard<()>>,
}

fn changed(dir: &Path) -> ApiError {
    ApiError::new(
        StatusCode::CONFLICT,
        "project_disconnected",
        format!(
            "The project folder or manifest changed at {}. Reconnect the original or restart to review it.",
            dir.display()
        ),
    )
}

fn bytes(dir: &Path) -> ApiResult<Vec<u8>> {
    let path = dir.join(PROJECT_CONFIG);
    if dir.is_symlink() {
        return Err(changed(dir));
    }
    mount::read_regular(&path).map_err(|_| changed(dir))
}

impl Manifest {
    pub fn new(bytes: &[u8], protected: bool) -> Arc<Self> {
        Arc::new(Self {
            next: AtomicU64::new(1),
            metadata: AtomicU64::new(0),
            current: Mutex::new(Revision { seq: 0, digest: Sha256::digest(bytes).into() }),
            protected,
        })
    }

    pub fn create(dir: &Path, config: &ProjectConfig) -> ApiResult<Arc<Self>> {
        let path = dir.join(PROJECT_CONFIG);
        let data = serde_json::to_vec_pretty(config).expect("config serializes");
        vangogh_io::stage_existing(&path, &data)?.commit_new(&path)?;
        Ok(Self::new(&data, false))
    }

    pub fn read(dir: &Path) -> Option<(ProjectConfig, Arc<Self>)> {
        let data = bytes(dir).ok()?;
        let mut config: ProjectConfig = serde_json::from_slice(&data)
            .map_err(|e| {
                tracing::warn!("skipping {}: invalid {PROJECT_CONFIG}: {e}", dir.display());
            })
            .ok()?;
        if config.version > PROJECT_CONFIG_VERSION || !valid_id(&config.id) {
            tracing::warn!("skipping {}: unsupported project version or invalid identity", dir.display());
            return None;
        }
        let count = config.files.len();
        let mut names = std::collections::HashSet::new();
        config.files.retain(|id, file| {
            valid_id(id) && valid_file_name(&file.file_name) && names.insert(file.file_name.clone())
        });
        let protected = count != config.files.len();
        if protected {
            tracing::warn!(
                "{}: invalid or duplicate entries in {PROJECT_CONFIG}, keeping the project read-only",
                dir.display()
            );
        }
        Some((config, Self::new(&data, protected)))
    }

    pub fn verify(&self, dir: &Path) -> ApiResult<()> {
        self.current.lock().unwrap_or_else(|e| e.into_inner()).verify(dir)
    }

    pub(super) fn metadata_pending(&self) -> bool {
        let queued = self.metadata.load(Ordering::Relaxed);
        queued != 0 && queued > self.current.lock().unwrap_or_else(|e| e.into_inner()).seq
    }

    pub fn require_editable(&self) -> ApiResult<()> {
        if self.protected {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "read_only",
                "Repair invalid or duplicate file entries in the project manifest before editing.",
            ));
        }
        Ok(())
    }
}

impl Revision {
    fn verify(&self, dir: &Path) -> ApiResult<()> {
        let digest: [u8; 32] = Sha256::digest(bytes(dir)?).into();
        if digest != self.digest {
            return Err(changed(dir));
        }
        Ok(())
    }
}

impl ProjectEntry {
    /// Allocate the sequence under the projects lock. A queued write retains
    /// the lease until it completes, even if the project is unlinked.
    pub(super) fn pending(&self) -> PendingWrite {
        PendingWrite {
            dir: self.dir.clone(),
            writer: self.writer.clone(),
            manifest: self.manifest.clone(),
            seq: self.manifest.next.fetch_add(1, Ordering::Relaxed),
            json: serde_json::to_vec_pretty(&self.config).expect("config serializes"),
            _in_flight: None,
        }
    }

    pub(super) fn queue_metadata(&self, guard: OwnedRwLockReadGuard<()>) -> PendingWrite {
        let mut pending = self.pending();
        self.manifest.metadata.store(pending.seq, Ordering::Relaxed);
        pending._in_flight = Some(guard);
        pending
    }

    pub(super) fn save(&self) -> ApiResult<()> {
        self.pending().commit()
    }
}

impl PendingWrite {
    fn check(&self, revision: &Revision) -> ApiResult<()> {
        if self.writer.as_ref().is_some_and(|lease| !mount::same_directory(&self.dir, lease)) {
            return Err(changed(&self.dir));
        }
        revision.verify(&self.dir)
    }

    pub fn commit(self) -> ApiResult<()> {
        self.manifest.require_editable()?;
        let path = self.dir.join(PROJECT_CONFIG);
        {
            let current = self.manifest.current.lock().unwrap_or_else(|e| e.into_inner());
            if current.seq >= self.seq {
                return Ok(());
            }
            self.check(&current)?;
        }
        mount::require_writable(&self.dir)?;
        mount::require_writable(&path)?;
        let staged = vangogh_io::stage_existing(&path, &self.json)?;
        let mut current = self.manifest.current.lock().unwrap_or_else(|e| e.into_inner());
        if current.seq >= self.seq {
            return Ok(());
        }
        self.check(&current)?;
        staged.commit(&path)?;
        *current = Revision { seq: self.seq, digest: Sha256::digest(&self.json).into() };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AppState;
    use vangogh_doc::Doc;

    #[tokio::test]
    async fn shutdown_joins_queued_metadata_without_holding_the_projects_lock() {
        let dir = tempfile::tempdir().unwrap();
        let app = AppState::open(dir.path()).await.unwrap();
        let ws = &app.ws;
        let p = ws.create_project("Work", "").await.unwrap();
        let f = ws.create_file(&p.id, None).await.unwrap();
        let (_, pending) = ws.change_entry(&f.id, |f| f.updated_at = "queued".into()).await.unwrap();
        let barrier = ws.flush_metadata(None);
        tokio::pin!(barrier);
        assert!(futures::poll!(&mut barrier).is_pending());
        assert!(ws.projects.try_lock().is_ok());
        pending.commit().unwrap();
        barrier.await.unwrap();

        let opened = ws.mark_opened(&f.id).await.unwrap();
        app.hub.flush_all().await.unwrap();
        let (config, _) = Manifest::read(Path::new(&p.path)).unwrap();
        assert_eq!(config.files[&f.id].updated_at, "queued");
        assert_eq!(config.files[&f.id].last_opened_at, opened.last_opened_at);
    }

    #[tokio::test]
    async fn failed_metadata_retries_are_scoped_and_cannot_replace_an_external_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let app = AppState::open(dir.path()).await.unwrap();
        let ws = &app.ws;
        let a = ws.create_project("A", "").await.unwrap();
        let b = ws.create_project("B", "").await.unwrap();
        let first = ws.create_file(&a.id, None).await.unwrap();
        let second = ws.create_file(&b.id, None).await.unwrap();
        let manifest = Path::new(&a.path).join(PROJECT_CONFIG);
        let original = fs::read(&manifest).unwrap();
        let mut external = original.clone();
        external.push(b'\n');
        fs::write(&manifest, &external).unwrap();
        let error = ws.note_saved(&first.id, &Doc::new_with_page("Page")).await.unwrap_err();
        assert_eq!(error.code, "project_disconnected");
        let timestamp = ws.file_meta(&first.id).await.unwrap().updated_at;
        let (_, cancelled) = ws.change_entry(&second.id, |f| f.updated_at = "retry".into()).await.unwrap();
        drop(cancelled);
        ws.flush_metadata(Some(&b.id)).await.unwrap();
        assert_eq!(Manifest::read(Path::new(&b.path)).unwrap().0.files[&second.id].updated_at, "retry");
        assert_eq!(app.hub.flush_all().await.unwrap_err().code, "project_disconnected");
        assert_eq!(fs::read(&manifest).unwrap(), external);
        fs::write(&manifest, &original).unwrap();
        ws.rescan().await.unwrap();
        app.hub.flush_all().await.unwrap();
        let (saved, _) = Manifest::read(Path::new(&a.path)).unwrap();
        assert_eq!(saved.files[&first.id].updated_at, timestamp);
        assert!(!ws.projects.lock().await[&a.id].manifest.metadata_pending());
    }
}
