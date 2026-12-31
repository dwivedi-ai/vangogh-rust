//! Project homes remain independent even on disconnected drives and in Trash.
use super::*;

const MANIFEST: &str = "vangogh.project.json";

#[tokio::test]
async fn open_folder_never_initializes_inside_another_project_or_above_a_child() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let ws = Workspace::open(home.join("workspace")).await.unwrap();
    let local = ws.create_project("Shop", "").await.unwrap();
    let shop = Path::new(&local.path);
    fs::create_dir_all(shop.join(".vangogh")).unwrap();
    for nested in [shop.join("assets"), shop.join(".vangogh")] {
        let err = ws.open_folder(nested.to_str().unwrap(), true).await.unwrap_err();
        assert_eq!(err.code, "nested_project");
        assert_eq!(fs::read_dir(&nested).unwrap().count(), 0, "no initialization before refusal");
    }
    let outside = home.join("external");
    let child = outside.join("src/client/Design");
    fs::create_dir_all(&child).unwrap();
    let peer = Workspace::open(home.join("other")).await.unwrap();
    let foreign = peer.open_folder(child.to_str().unwrap(), false).await.unwrap();
    assert_eq!(ws.open_folder(outside.to_str().unwrap(), true).await.unwrap_err().code, "nested_project");
    assert!(!outside.join(MANIFEST).exists());
    assert!(!outside.join("assets").exists());
    // The parent isn't registered in this workspace.
    assert_eq!(ws.open_folder(child.join("assets").to_str().unwrap(), true).await.unwrap_err().code, "nested_project");
    let linked = ws.open_folder(child.to_str().unwrap(), false).await.unwrap();
    assert_eq!(linked.id, foreign.id);
    ws.trash_project(&linked.id).await.unwrap();
    assert!(child.join(MANIFEST).exists(), "unlinking never moves a linked folder");
}

#[tokio::test]
async fn trash_and_purge_preserve_an_independently_leased_legacy_child() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let ws = Workspace::open(&root).await.unwrap();
    let parent = ws.create_project("Shop", "").await.unwrap();
    let foreign = Workspace::open(home.join("other")).await.unwrap();
    let child = foreign.create_project("Unrelated", "").await.unwrap();
    let nested = root.join("Shop/assets/Unrelated");
    fs::rename(&child.path, &nested).unwrap();
    let before = fs::read(nested.join(MANIFEST)).unwrap();
    {
        let _lease = settings::writer_lock(&nested).unwrap();
        assert_eq!(ws.trash_project(&parent.id).await.unwrap_err().code, "nested_project");
        assert_eq!(fs::read(nested.join(MANIFEST)).unwrap(), before);
        assert!(ws.list_trash().await.projects.is_empty());
    }
    fs::rename(&nested, &child.path).unwrap();
    ws.trash_project(&parent.id).await.unwrap();
    let trash = fs::read_dir(root.join(".trash")).unwrap().next().unwrap().unwrap().path();
    let nested = trash.join(".vangogh/Unrelated");
    fs::rename(&child.path, &nested).unwrap();
    let _lease = settings::writer_lock(&nested).unwrap();
    assert_eq!(ws.empty_trash().await.unwrap_err().code, "nested_project");
    assert_eq!(fs::read(nested.join(MANIFEST)).unwrap(), before);
    assert_eq!(ws.list_trash().await.projects[0].id, parent.id);
}

#[tokio::test]
async fn startup_preserves_legacy_nested_links_without_mounting_two_writers() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let ws = Workspace::open(&root).await.unwrap();
    let parent = ws.create_project("Shop", "").await.unwrap();
    let peer = Workspace::open(home.join("other")).await.unwrap();
    let child = peer.create_project("Unrelated", "").await.unwrap();
    let nested = root.join("Shop/assets/Unrelated");
    fs::rename(&child.path, &nested).unwrap();
    drop(ws);
    let links = root.join(".vangogh-workspace/linked-projects.json");
    fs::create_dir_all(links.parent().unwrap()).unwrap();
    let legacy = serde_json::to_vec(&[&nested]).unwrap();
    fs::write(&links, &legacy).unwrap();
    let reopened = crate::support::open_workspace(&root, true).await;
    assert_eq!(reopened.list_projects().await.len(), 1);
    assert!(reopened.project_detail(&parent.id).await.is_ok());
    assert_eq!(reopened.reconnect_folder(nested.to_str().unwrap()).await.unwrap_err().code, "nested_project");
    // Even when the nested drive disappears its registered location is protected.
    fs::rename(&nested, &child.path).unwrap();
    assert_eq!(reopened.trash_project(&parent.id).await.unwrap_err().code, "nested_project");
    assert_eq!(fs::read(links).unwrap(), legacy);
}

#[tokio::test]
async fn offline_link_reserves_its_parent_location_and_its_project_in_trash() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let ws = Workspace::open(&root).await.unwrap();
    let project = ws.create_project("Shop", "").await.unwrap();
    let outer = root.join("Drive");
    let linked = outer.join("Checkout");
    fs::create_dir_all(&linked).unwrap();
    fs::copy(Path::new(&project.path).join(MANIFEST), linked.join(MANIFEST)).unwrap();
    ws.trash_project(&project.id).await.unwrap();
    ws.open_folder(linked.to_str().unwrap(), false).await.unwrap();
    drop(ws);
    fs::rename(&linked, home.join("offline")).unwrap();
    let reopened = crate::support::open_workspace(&root, true).await;
    assert_eq!(reopened.restore_project(&project.id).await.unwrap_err().code, "duplicate_project");
    assert_eq!(reopened.list_trash().await.projects[0].id, project.id);
    assert!(!root.join("Shop").exists());
    assert_eq!(reopened.open_folder(outer.to_str().unwrap(), false).await.unwrap_err().code, "nested_project");
    assert!(!outer.join(MANIFEST).exists());
    fs::rename(home.join("offline"), &linked).unwrap();
    assert_eq!(reopened.reconnect_folder(linked.to_str().unwrap()).await.unwrap().id, project.id);
}

#[tokio::test]
async fn a_busy_local_copy_reserves_file_ids_on_trash_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let ws = Workspace::open(&root).await.unwrap();
    let project = ws.create_project("Shop", "").await.unwrap();
    ws.create_file(&project.id, Some("Payment")).await.unwrap();
    let other = ws.create_project("Other", "").await.unwrap();
    let manifest = fs::read(Path::new(&project.path).join(MANIFEST)).unwrap();
    let mut copy: serde_json::Value = serde_json::from_slice(&manifest).unwrap();
    copy["id"] = json!(other.id);
    fs::write(Path::new(&other.path).join(MANIFEST), serde_json::to_vec(&copy).unwrap()).unwrap();
    ws.trash_project(&project.id).await.unwrap();
    drop(ws);
    let lease = settings::writer_lock(Path::new(&other.path)).unwrap();
    let reopened = crate::support::open_workspace(&root, true).await;
    assert_eq!(reopened.restore_project(&project.id).await.unwrap_err().code, "duplicate_project");
    assert!(!root.join("Shop").exists());
    drop(lease);
}

#[cfg(unix)]
#[tokio::test]
async fn symlink_aliases_cannot_evade_nesting_and_unwritable_trash_is_not_partly_removed() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let ws = Workspace::open(&root).await.unwrap();
    let project = ws.create_project("Shop", "").await.unwrap();
    let alias = home.join("alias");
    symlink(root.join("Shop/assets"), &alias).unwrap();
    assert_eq!(ws.open_folder(alias.to_str().unwrap(), true).await.unwrap_err().code, "nested_project");
    assert!(!alias.join(MANIFEST).exists());
    let sibling = ws.create_project("Other", "").await.unwrap();
    symlink(&sibling.path, root.join("Shop/elsewhere")).unwrap();
    ws.trash_project(&project.id).await.unwrap();
    let trash = fs::read_dir(root.join(".trash")).unwrap().next().unwrap().unwrap().path();
    let blocked = trash.join("assets");
    fs::write(blocked.join("notes"), "Private").unwrap();
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o555)).unwrap();
    let failed = ws.empty_trash().await;
    fs::set_permissions(&blocked, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(failed.unwrap_err().code, "read_only");
    assert!(trash.join(MANIFEST).exists());
    assert_eq!(fs::read(blocked.join("notes")).unwrap(), b"Private");
    assert_eq!(ws.empty_trash().await.unwrap(), 1);
    assert!(Path::new(&sibling.path).join(MANIFEST).exists());
}

#[cfg(unix)]
#[tokio::test]
async fn backup_and_restore_keep_private_and_executable_files_without_special_bits() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let backups = home.join("backups");
    fs::create_dir(&backups).unwrap();
    let state = AppState::open(home.join("workspace")).await.unwrap();
    let project = state.ws.create_project("Shop", "").await.unwrap();
    let root = Path::new(&project.path);
    let scripts = root.join("tools");
    fs::create_dir(&scripts).unwrap();
    let files = [
        ("assets/private.txt", 0o600),
        ("tools/run", 0o751),
        ("tools/shared", 0o1755),
        ("assets/read-only.txt", 0o400),
    ];
    for (path, mode) in files {
        fs::write(root.join(path), path).unwrap();
        fs::set_permissions(root.join(path), fs::Permissions::from_mode(mode)).unwrap();
    }
    fs::set_permissions(&scripts, fs::Permissions::from_mode(0o750)).unwrap();
    fs::set_permissions(root.join(MANIFEST), fs::Permissions::from_mode(0o400)).unwrap();
    let endpoint = format!("/api/projects/{}/backup", project.id);
    let (status, saved) = call(&router(state), Method::POST, &endpoint, Some(json!({"directory":backups}))).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let backup = Path::new(saved["path"].as_str().unwrap());
    let other = AppState::open(home.join("receiving")).await.unwrap();
    let (status, restored) =
        call(&router(other.clone()), Method::POST, RESTORE, Some(json!({"directory":backup}))).await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o7777;
    for copy in [backup, Path::new(restored["path"].as_str().unwrap())] {
        assert_eq!(mode(copy), 0o700);
        assert_eq!(mode(&copy.join("tools")), 0o750);
        assert_eq!(mode(&copy.join(MANIFEST)), 0o400);
        for (path, original) in files {
            assert_eq!(mode(&copy.join(path)), original & 0o777, "{path}");
            assert_eq!(fs::read(copy.join(path)).unwrap(), path.as_bytes());
            assert_eq!(mode(&root.join(path)), original);
        }
    }
    assert_eq!(other.ws.create_file(&project.id, None).await.unwrap_err().code, "read_only");
}
