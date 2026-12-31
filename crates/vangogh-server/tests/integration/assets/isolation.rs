//! Pause a real inventory scan at the immutable-store boundary. Another
//! project must stay usable while writes to that same inventory line up.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Notify;
use tokio::time::timeout;
use vangogh_render::skia_safe::Color;
use vangogh_store::{BlobMeta, BlobStore, Result};

struct PausedScan {
    inner: Arc<dyn BlobStore>,
    project: String,
    entered: Notify,
    release: Notify,
    uploaded: AtomicBool,
}

#[async_trait::async_trait]
impl BlobStore for PausedScan {
    async fn put(&self, project: &str, bytes: Vec<u8>) -> Result<String> {
        if project == self.project {
            self.entered.notify_one();
            self.release.notified().await;
        }
        self.inner.put(project, bytes).await
    }

    async fn put_upload(&self, project: &str, bytes: Vec<u8>) -> Result<String> {
        if project == self.project {
            self.uploaded.store(true, Ordering::SeqCst);
        }
        self.inner.put_upload(project, bytes).await
    }

    async fn get(&self, project: &str, hash: &str) -> Result<Option<Vec<u8>>> {
        self.inner.get(project, hash).await
    }

    async fn exists(&self, project: &str, hash: &str) -> Result<bool> {
        self.inner.exists(project, hash).await
    }

    async fn list(&self, project: &str) -> Result<Vec<BlobMeta>> {
        self.inner.list(project).await
    }

    async fn delete(&self, project: &str, hash: &str) -> Result<()> {
        self.inner.delete(project, hash).await
    }
}

#[tokio::test]
async fn a_blocked_linked_inventory_only_serializes_its_own_project() {
    let tmp = tempfile::tempdir().unwrap();
    let linked = tmp.path().join("External");
    fs::create_dir(&linked).unwrap();
    let mut state = AppState::open(tmp.path().join("Workspace")).await.unwrap();
    let a = state.ws.open_folder(linked.to_str().unwrap(), false).await.unwrap();
    let b = state.ws.create_project("Local", "").await.unwrap();
    let alias = tmp.path().join("Alias");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&linked, &alias).unwrap();
    #[cfg(not(unix))]
    let alias = linked.join(".");
    let reopened = state.ws.open_folder(alias.to_str().unwrap(), false).await.unwrap();
    assert_eq!(a.id, reopened.id);
    let image = swatch(Color::RED);
    fs::write(linked.join("assets/source.png"), &image).unwrap();
    let gate = Arc::new(PausedScan {
        inner: state.storage.blobs.clone(),
        project: a.id.clone(),
        entered: Notify::new(),
        release: Notify::new(),
        uploaded: AtomicBool::new(false),
    });
    state.storage.blobs = gate.clone();
    let app = router(state);
    let blocked = app.clone();
    let first =
        tokio::spawn(
            async move { json_request(&blocked, "GET", &format!("/api/projects/{}/assets", a.id), None).await },
        );
    let limit = crate::support::HANG;
    timeout(limit, gate.entered.notified()).await.expect("inventory entered");
    // A bounded deadline detects deadlock. The actual rendezvous is a Notify.
    let independent = timeout(limit, async {
        let url = format!("/api/projects/{}/assets", b.id);
        assert_eq!(json_request(&app, "GET", &url, None).await.0, 200);
        blobs::put(&*gate, &b.id, &image).await.unwrap();
        // Exercise lock reclamation before probing a second alias of A.
        for n in 0..70 {
            assert!(blobs::put(&*gate, &format!("absent-{n}"), &image).await.is_err());
        }
    })
    .await;
    let same_project = blobs::put(&*gate, &reopened.id, &image);
    tokio::pin!(same_project);
    tokio::select! {
        biased;
        _ = &mut same_project => panic!("upload overtook its own inventory"),
        () = std::future::ready(()) => {}
    }
    assert!(!gate.uploaded.load(Ordering::SeqCst));
    gate.release.notify_one();
    assert_eq!(timeout(limit, first).await.unwrap().unwrap().0, 200);
    timeout(limit, same_project).await.unwrap().unwrap();
    assert!(gate.uploaded.load(Ordering::SeqCst));
    independent.expect("unrelated inventory and upload were blocked by another project's scan");
}
