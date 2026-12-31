//! Simulate power loss by reopening disposable workspaces at each publication boundary.
use std::fs;
use std::path::PathBuf;
use vangogh_server::workspace::Workspace;

async fn project() -> (tempfile::TempDir, Workspace, String, PathBuf, PathBuf) {
    let home = tempfile::tempdir().unwrap();
    let ws = Workspace::open(home.path()).await.unwrap();
    let project = ws.create_project("Shop", "").await.unwrap();
    let file = ws.create_file(&project.id, Some("Payment")).await.unwrap();
    let from = ws.file_paths(&file.id).await.unwrap().0;
    let trash = from.parent().unwrap().join(".vangogh/trash");
    fs::create_dir_all(&trash).unwrap();
    let to = trash.join(format!("{} Payment.vangogh", file.id));
    (home, ws, file.id, from, to)
}

#[tokio::test]
async fn trash_resumes_after_copy_without_publishing_the_manifest() {
    let (home, ws, id, from, to) = project().await;
    let manifest = from.parent().unwrap().join("vangogh.project.json");
    let before = fs::read(&manifest).unwrap();
    let expected = fs::read(&from).unwrap();
    ws.trash_file(&id).await.unwrap();
    drop(ws);
    fs::copy(&to, &from).unwrap();
    fs::write(manifest, before).unwrap();
    let ws = Workspace::open(home.path()).await.unwrap();
    assert!(ws.list_trash().await.files.is_empty());
    ws.trash_file(&id).await.unwrap();
    assert!(!from.exists());
    assert_eq!(fs::read(&to).unwrap(), expected);
    drop(ws);
    let ws = Workspace::open(home.path()).await.unwrap();
    assert_eq!(ws.list_trash().await.files[0].id, id);
    ws.restore_file(&id).await.unwrap();
    assert_eq!(fs::read(ws.file_paths(&id).await.unwrap().0).unwrap(), expected);
}

#[tokio::test]
async fn trash_preserves_a_conflicting_copy_and_its_record() {
    let (_home, ws, id, from, to) = project().await;
    let sidecar = to.parent().unwrap().join(format!("{id}.json"));
    let before = fs::read(&from).unwrap();
    let mut other = before.clone();
    *other.last_mut().unwrap() ^= 1;
    fs::write(&to, &other).unwrap();
    fs::write(&sidecar, "preserved metadata").unwrap();
    for path in [&to, &to.with_file_name(format!("{id} Earlier.vangogh"))] {
        if path != &to {
            fs::rename(&to, path).unwrap();
        }
        assert_eq!(ws.trash_file(&id).await.unwrap_err().code, "move_conflict");
        assert_eq!(ws.file_paths(&id).await.unwrap().0, from);
        assert_eq!(fs::read(&from).unwrap(), before);
        assert_eq!(fs::read(path).unwrap(), other);
        assert_eq!(fs::read_to_string(&sidecar).unwrap(), "preserved metadata");
    }
}

#[tokio::test]
async fn failed_publication_rolls_back_only_a_new_destination() {
    let (_home, ws, id, from, to) = project().await;
    // A directory at the sidecar path deterministically fails its rename,
    // after the destination has been created and before manifest commit.
    let blocked = to.parent().unwrap().join(format!("{id}.json"));
    fs::create_dir(&blocked).unwrap();
    let bytes = fs::read(&from).unwrap();
    assert!(ws.trash_file(&id).await.is_err());
    assert!(!to.exists());
    assert_eq!(fs::read(&from).unwrap(), bytes);
    fs::copy(&from, &to).unwrap();
    assert!(ws.trash_file(&id).await.is_err());
    assert_eq!(fs::read(&to).unwrap(), bytes);
    assert_eq!(fs::read(&from).unwrap(), bytes);
    fs::remove_dir(blocked).unwrap();
    ws.trash_file(&id).await.unwrap();
    assert!(!from.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn rename_and_restore_reuse_only_their_distinct_unregistered_hard_link() {
    let (home, ws, id, from, _) = project().await;
    let named = from.with_file_name("Receipt.vangogh");
    let expected = fs::read(&from).unwrap();
    fs::hard_link(&from, &named).unwrap();
    drop(ws);
    let ws = Workspace::open(home.path()).await.unwrap();
    ws.update_file(&id, Some("Receipt"), None).await.unwrap();
    assert_eq!(ws.file_paths(&id).await.unwrap().0, named);
    assert!(!from.exists());
    ws.trash_file(&id).await.unwrap();
    let payload = named.parent().unwrap().join(format!(".vangogh/trash/{id} Receipt.vangogh"));
    fs::hard_link(&payload, &named).unwrap();
    drop(ws);
    let ws = Workspace::open(home.path()).await.unwrap();
    ws.restore_file(&id).await.unwrap();
    assert_eq!(ws.file_paths(&id).await.unwrap().0, named);
    assert_eq!(fs::read(&named).unwrap(), expected);
    assert!(!payload.exists());
    // A distinct file with identical bytes belongs to the user.
    fs::copy(&named, &from).unwrap();
    ws.update_file(&id, Some("Payment"), None).await.unwrap();
    assert_ne!(ws.file_paths(&id).await.unwrap().0, from);
    assert_eq!(fs::read(from).unwrap(), expected);
}

#[cfg(unix)]
#[tokio::test]
async fn trash_never_reuses_a_redirected_payload() {
    let (_home, ws, id, from, to) = project().await;
    std::os::unix::fs::symlink(&from, &to).unwrap();
    assert_eq!(ws.trash_file(&id).await.unwrap_err().code, "move_conflict");
    assert!(to.is_symlink());
    assert_eq!(ws.file_paths(&id).await.unwrap().0, from);
}
