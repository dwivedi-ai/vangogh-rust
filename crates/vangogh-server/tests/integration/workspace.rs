//! Disconnected and read-only mounts, exercised through the same HTTP API as the editor.
//! Every folder here is disposable, including the home and preferences directories.
use crate::support::call;
use axum::http::{Method, StatusCode};
use serde_json::json;
use std::fs;
use std::path::Path;
use vangogh_server::ai::AdapterConfig;
use vangogh_server::workspace::{Workspace, settings};
use vangogh_server::{AppState, router};

mod boundaries;
mod recovery;

const SETTINGS: &str = "/api/workspace/settings";
const RECONNECT: &str = "/api/workspace/reconnect";

async fn launch(home: &Path, user: &Path, explicit: Option<&Path>) -> AppState {
    let root = settings::launch_root(explicit, false, Some(home), Some(user)).unwrap();
    let ws = Workspace::launch(root, explicit.is_some(), Some(user)).await.unwrap();
    AppState::from_workspace(ws, AdapterConfig::None, "test".into(), Some(user.to_path_buf())).await.unwrap()
}

#[tokio::test]
async fn cold_missing_preference_serves_reconnect_without_creating_a_workspace_or_accepting_another_drive() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let user = home.join("preferences");
    let mounted = home.join("Design drive");
    let away = home.join("Away");
    let original = Workspace::open(&mounted).await.unwrap();
    let project = original.create_project("Shop", "").await.unwrap();
    let file = original.create_file(&project.id, Some("Checkout")).await.unwrap();
    drop(original);
    let current = Workspace::open(home.join("Existing")).await.unwrap();
    let state =
        AppState::from_workspace(current, AdapterConfig::None, "test".into(), Some(user.clone())).await.unwrap();
    let (status, _) = call(&router(state), Method::PUT, SETTINGS, Some(json!({"root":mounted}))).await;
    assert_eq!(status, StatusCode::OK);
    fs::rename(&mounted, &away).unwrap();
    let state = launch(&home, &user, None).await;
    let app = router(state.clone());
    let (status, info) = call(&app, Method::GET, SETTINGS, None).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["root"], json!(mounted));
    assert_eq!(info["rootDisconnected"], true);
    assert_eq!(info["savedRootMissing"], true);
    assert!(info["storageBytes"].is_null());
    assert_eq!(call(&app, Method::GET, "/api/health", None).await.0, StatusCode::OK);
    assert_eq!(call(&app, Method::GET, "/api/ai/status", None).await.0, StatusCode::OK);
    for (method, url) in [(Method::POST, "/api/projects"), (Method::PATCH, "/api/profile"), (Method::POST, RECONNECT)] {
        let (status, error) = call(&app, method, url, Some(json!({"name":"Wrong drive"}))).await;
        assert_eq!(status, StatusCode::CONFLICT, "{url} {error}");
        assert_eq!(error["error"]["code"], "workspace_disconnected");
    }
    assert!(state.ws.set_profile("Wrong drive").is_err());
    assert!(!mounted.exists() && !home.join("vangogh-workspace").exists());

    fs::create_dir(&mounted).unwrap();
    assert_eq!(call(&app, Method::POST, RECONNECT, None).await.0, StatusCode::CONFLICT);
    assert_eq!(fs::read_dir(&mounted).unwrap().count(), 0);
    fs::remove_dir(&mounted).unwrap();
    fs::rename(&away, &mounted).unwrap();
    let competing_writer = settings::writer_lock(&mounted).unwrap();
    assert_eq!(call(&app, Method::POST, RECONNECT, None).await.0, StatusCode::CONFLICT);
    drop(competing_writer);
    let (status, info) = call(&app, Method::POST, RECONNECT, None).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["rootDisconnected"], false);
    assert_eq!(info["savedRootMissing"], false);
    assert_eq!(state.ws.file_meta(&file.id).await.unwrap().project_id, project.id);
    assert!(settings::writer_lock(&mounted).is_err());
    assert_eq!(call(&app, Method::POST, RECONNECT, None).await.0, StatusCode::OK);
    assert_eq!(state.ws.list_projects().await.len(), 1);
}

#[tokio::test]
async fn missing_override_never_falls_back_or_changes_the_preference() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let user = home.join("preferences");
    let override_path = home.join("Missing");
    let saved = home.join("Saved");
    fs::create_dir(&user).unwrap();
    fs::create_dir(&saved).unwrap();
    let bytes = serde_json::to_vec(&json!({"root":saved})).unwrap();
    fs::write(user.join("workspace.json"), &bytes).unwrap();
    let state = launch(&home, &user, Some(&override_path)).await;
    let app = router(state.clone());
    let (_, info) = call(&app, Method::GET, SETTINGS, None).await;
    assert_eq!(info["rootDisconnected"], true);
    assert_eq!(info["override"], true);
    assert_eq!(info["savedRootMissing"], false);
    assert!(!override_path.exists());
    let ws = Workspace::open(&override_path).await.unwrap();
    let project = ws.create_project("Studio", "").await.unwrap();
    drop(ws);
    assert_eq!(call(&app, Method::POST, RECONNECT, None).await.0, StatusCode::OK);
    assert_eq!(state.ws.list_projects().await[0].id, project.id);
    assert_eq!(fs::read(user.join("workspace.json")).unwrap(), bytes);
    assert_eq!(fs::read_dir(&saved).unwrap().count(), 0);
}

#[tokio::test]
async fn linked_project_replacement_is_detected_across_restart_and_a_copy_is_never_rekeyed() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("root");
    let mounted = home.join("linked");
    let original = home.join("offline");
    let copy = home.join("backup");
    fs::create_dir(&mounted).unwrap();
    let owner = Workspace::open(&root).await.unwrap();
    let project = owner.open_folder(mounted.to_str().unwrap(), false).await.unwrap();
    let file = owner.create_file(&project.id, Some("Design")).await.unwrap();
    drop(owner);
    crate::copy_dir(&mounted, &copy);
    fs::rename(&mounted, &original).unwrap();
    let other = Workspace::open(home.join("other")).await.unwrap();
    fs::create_dir(&mounted).unwrap();
    let unrelated = other.open_folder(mounted.to_str().unwrap(), false).await.unwrap();
    drop(other);
    let manifest = mounted.join("vangogh.project.json");
    let before = fs::read(&manifest).unwrap();
    let state = launch(&home, &home.join("prefs"), Some(&root)).await;
    let app = router(state.clone());
    let (_, info) = call(&app, Method::GET, SETTINGS, None).await;
    assert_eq!(info["disconnected"], json!([mounted]));
    assert!(state.ws.list_projects().await.is_empty());
    assert_eq!(state.ws.open_folder(mounted.to_str().unwrap(), false).await.unwrap_err().code, "project_disconnected");
    assert_eq!(fs::read(&manifest).unwrap(), before);
    assert_ne!(project.id, unrelated.id);
    fs::rename(&mounted, home.join("other-drive")).unwrap();
    fs::rename(&original, &mounted).unwrap();
    assert_eq!(state.ws.open_folder(mounted.to_str().unwrap(), false).await.unwrap().id, project.id);
    let before = fs::read(copy.join("vangogh.project.json")).unwrap();
    assert_eq!(state.ws.open_folder(copy.to_str().unwrap(), false).await.unwrap_err().code, "duplicate_project");
    assert_eq!(fs::read(copy.join("vangogh.project.json")).unwrap(), before);
    assert_eq!(state.ws.file_paths(&file.id).await.unwrap().0.parent().unwrap(), mounted);
}

#[tokio::test]
async fn read_only_document_and_project_flags_are_explicit_and_reversible() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let state = AppState::open(&home).await.unwrap();
    let project = state.ws.create_project("Shop", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    let (path, _) = state.ws.file_paths(&file.id).await.unwrap();
    let folder = path.parent().unwrap();
    let app = router(state.clone());
    let uri = format!("/api/files/{}", file.id);
    let manifest = folder.join("vangogh.project.json");
    let before = fs::read(&manifest).unwrap();
    for blocked in [path.as_path(), folder] {
        let mode = blocked.metadata().unwrap().permissions();
        let mut restricted = mode.clone();
        restricted.set_readonly(true);
        fs::set_permissions(blocked, restricted).unwrap();
        let (_, settings) = call(&app, Method::GET, "/api/workspace/settings?storage=false", None).await;
        assert!(settings["storageBytes"].is_null());
        if blocked == folder {
            assert_eq!(settings["readOnlyProjects"], json!([folder]));
        } else {
            assert_eq!(settings["readOnlyFiles"], json!([file.id]));
        }
        let (status, response) = call(&app, Method::PATCH, &uri, Some(json!({"name":"Rejected"}))).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{response}");
        assert_eq!(response["error"]["code"], "read_only");
        assert_eq!(call(&app, Method::GET, &uri, None).await.0, StatusCode::OK);
        assert!(state.ws.trash_file(&file.id).await.is_err());
        assert!(state.storage.docs.set_session_counter(&file.id, 9).await.is_err());
        assert_eq!(fs::read(&manifest).unwrap(), before);
        fs::set_permissions(blocked, mode).unwrap();
    }
    assert_eq!(call(&app, Method::PATCH, &uri, Some(json!({"name":"New name"}))).await.0, StatusCode::OK);
    assert_eq!(state.ws.file_meta(&file.id).await.unwrap().name, "New name");
}

#[cfg(unix)]
#[tokio::test]
async fn an_open_volume_lease_excludes_an_identical_manifest_on_a_replacement_drive() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("root");
    fs::create_dir(&root).unwrap();
    let state = launch(&home, &home.join("preferences"), Some(&root)).await;
    let project = state.ws.create_project("Shop", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Design")).await.unwrap();
    let dir = root.join("Shop");
    let away = home.join("away");
    fs::rename(&dir, &away).unwrap();
    crate::copy_dir(&away, &dir);
    assert!(state.ws.ensure_file_writable(&file.id).await.is_err());
    assert!(state.storage.docs.set_session_counter(&file.id, 5).await.is_err());
    assert!(!dir.join(".vangogh").exists());
    fs::rename(&dir, home.join("copy")).unwrap();
    fs::rename(&away, &dir).unwrap();
    state.ws.ensure_file_writable(&file.id).await.unwrap();
    fs::rename(&root, home.join("offline")).unwrap();
    fs::create_dir(&root).unwrap();
    assert!(state.ws.create_project("Accidental", "").await.is_err());
    assert!(state.ws.set_profile("Wrong").is_err());
    assert_eq!(call(&router(state), Method::POST, RECONNECT, None).await.0, StatusCode::CONFLICT);
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
}

const RESTORE: &str = "/api/workspace/restore";
const MANIFEST: &str = "vangogh.project.json";
const CHECKSUM: &str = ".vangogh-backup.sha256";

#[tokio::test]
async fn full_backup_round_trip_preserves_hidden_history_file_ids_and_source() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let backups = home.join("archives");
    fs::create_dir(&backups).unwrap();
    let state = AppState::open(&root).await.unwrap();
    let project = state.ws.create_project("Shop", "Test project").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    let other = state.ws.create_file(&project.id, Some("Other")).await.unwrap();
    state.ws.trash_file(&other.id).await.unwrap();
    let source = Path::new(&project.path);
    fs::create_dir_all(source.join(".vangogh/memory/empty")).unwrap();
    fs::write(source.join(".vangogh/memory/decision.md"), "Keep checkout accessible").unwrap();
    fs::write(source.join("assets/ref.bin"), [1, 2, 3]).unwrap();
    let before = fs::read(source.join(MANIFEST)).unwrap();
    let app = router(state.clone());
    let api = format!("/api/projects/{}/backup", project.id);
    let save = Some(json!({"directory":backups}));
    let (status, report) = call(&app, Method::POST, &api, save.clone()).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    let backup = Path::new(report["path"].as_str().unwrap());
    assert_eq!(backup.parent(), Some(backups.as_path()));
    assert!(report["files"].as_u64().unwrap() >= 6);
    assert!(report["bytes"].as_u64().unwrap() > before.len() as u64);
    assert_eq!(fs::read(backup.join(MANIFEST)).unwrap(), before);
    assert_eq!(fs::read(source.join(MANIFEST)).unwrap(), before);
    assert!(backup.join(".vangogh/memory/empty").is_dir());
    assert!(!source.join(CHECKSUM).exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(backup.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    }
    let hash = fs::read(backup.join(CHECKSUM)).unwrap();
    assert_eq!(hash.len(), 64);
    let (status, copy) = call(&app, Method::POST, &api, save).await;
    assert_eq!(status, StatusCode::OK, "{copy}");
    assert_ne!(copy["path"], report["path"]);
    assert_eq!(fs::read_dir(&backups).unwrap().count(), 2);
    assert_eq!(
        call(&app, Method::POST, "/api/projects/open", Some(json!({"path": backup}))).await.0,
        StatusCode::BAD_REQUEST
    );
    let restore = Some(json!({"directory":backup}));
    let (status, error) = call(&app, Method::POST, RESTORE, restore.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "duplicate_project");
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    let destination = home.join("another workspace");
    let receiving = AppState::open(&destination).await.unwrap();
    let target = router(receiving.clone());
    let (status, restored) = call(&target, Method::POST, RESTORE, restore.clone()).await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["id"], project.id);
    let output = Path::new(restored["path"].as_str().unwrap());
    assert_eq!(output.parent(), Some(destination.as_path()));
    assert!(!output.join(CHECKSUM).exists());
    assert_eq!(fs::read(output.join(MANIFEST)).unwrap(), before);
    assert_eq!(fs::read(output.join("assets/ref.bin")).unwrap(), [1, 2, 3]);
    assert_eq!(fs::read_to_string(output.join(".vangogh/memory/decision.md")).unwrap(), "Keep checkout accessible");
    assert_eq!(receiving.ws.restore_file(&other.id).await.unwrap().name, "Other");
    assert_eq!(receiving.ws.file_meta(&file.id).await.unwrap().project_id, project.id);
    drop(target);
    drop(receiving);
    let restarted = Workspace::open(&destination).await.unwrap();
    assert_eq!(restarted.file_meta(&other.id).await.unwrap().project_id, project.id);
    assert_eq!(fs::read(backup.join(MANIFEST)).unwrap(), before);
    assert_eq!(fs::read(backup.join(CHECKSUM)).unwrap(), hash);
    assert_eq!(fs::read(source.join(MANIFEST)).unwrap(), before);
    let empty = home.join("empty");
    let target = router(AppState::open(&empty).await.unwrap());
    fs::write(backup.join("assets/ref.bin"), [3, 2, 1]).unwrap();
    let (status, error) = call(&target, Method::POST, RESTORE, restore).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "backup_conflict");
    assert_eq!(fs::read_dir(&empty).unwrap().count(), 0);
}

#[tokio::test]
async fn backup_rejects_active_runs_nested_folders_and_links_without_output() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let backups = home.join("archives");
    fs::create_dir(&backups).unwrap();
    let state = AppState::open(&root).await.unwrap();
    let project = state.ws.create_project("Shop", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    let app = router(state.clone());
    let api = format!("/api/projects/{}/backup", project.id);
    for destination in [&root, &root.join("Shop"), &home.join("nonexistent")] {
        let save = Some(json!({"directory":destination}));
        assert_eq!(call(&app, Method::POST, &api, save).await.0, StatusCode::BAD_REQUEST);
    }
    let save = Some(json!({"directory":backups}));
    #[cfg(unix)]
    {
        let link = root.join("Shop/assets/unsafe");
        std::os::unix::fs::symlink(&home, &link).unwrap();
        let (status, error) = call(&app, Method::POST, &api, save.clone()).await;
        assert_eq!(status, StatusCode::CONFLICT, "{error}");
        assert_eq!(fs::read_dir(&backups).unwrap().count(), 0);
        fs::remove_file(link).unwrap();
    }
    let body = Some(json!({"prompt":"Review Checkout", "agent":{"name":"fixture"}}));
    let runs = format!("/api/files/{}/runs", file.id);
    let (status, started) = call(&app, Method::POST, &runs, body).await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    let (status, error) = call(&app, Method::POST, &api, save.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "backup_conflict");
    assert_eq!(fs::read_dir(&backups).unwrap().count(), 0);
    let cancel = format!("{runs}/{}/cancel", started["runId"].as_str().unwrap());
    let (status, done) = call(&app, Method::POST, &cancel, Some(json!({}))).await;
    assert!(status.is_success(), "{done}");
    let (status, report) = call(&app, Method::POST, &api, save).await;
    assert_eq!(status, StatusCode::OK, "{report}");
}

#[tokio::test]
async fn reconnect_never_initializes_a_folder_after_a_link_or_manifest_disappears() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let folder = home.join("linked");
    fs::create_dir(&folder).unwrap();
    let state = AppState::open(&root).await.unwrap();
    let reconnect = Some(json!({"path":folder, "reconnect":true}));
    let uri = "/api/projects/open";
    let app = router(state.clone());
    assert_eq!(call(&app, Method::POST, uri, reconnect.clone()).await.0, StatusCode::NOT_FOUND);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    let project = state.ws.open_folder(folder.to_str().unwrap(), false).await.unwrap();
    drop(state);
    drop(app);
    let path = folder.join(MANIFEST);
    let moved = home.join("away");
    fs::rename(&path, &moved).unwrap();
    let app = router(AppState::open(&root).await.unwrap());
    assert_eq!(call(&app, Method::POST, uri, reconnect.clone()).await.0, StatusCode::NOT_FOUND);
    assert!(!path.exists());
    fs::rename(&moved, &path).unwrap();
    let (status, linked) = call(&app, Method::POST, uri, reconnect).await;
    assert_eq!(status, StatusCode::OK, "{linked}");
    assert_eq!(linked["id"], project.id);
}

#[tokio::test]
async fn corrupt_links_keep_local_projects_and_preserve_the_broken_file() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let ws = Workspace::open(&root).await.unwrap();
    let local = ws.create_project("Local", "").await.unwrap();
    drop(ws);
    let settings = root.join(".vangogh-workspace");
    fs::create_dir(&settings).unwrap();
    let broken = settings.join("linked-projects.json");
    fs::write(&broken, b"[").unwrap();
    let state = launch(&home, &home.join("prefs"), Some(&root)).await;
    assert_eq!(state.ws.list_projects().await[0].id, local.id);
    let (status, info) = call(&router(state.clone()), Method::GET, SETTINGS, None).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["rootDisconnected"], false);
    assert!(info["issue"].as_str().unwrap().contains("linked-projects.json"));
    let link = home.join("external");
    fs::create_dir(&link).unwrap();
    assert_eq!(state.ws.open_folder(link.to_str().unwrap(), false).await.unwrap_err().code, "invalid_links");
    assert_eq!(fs::read(&broken).unwrap(), b"[");
    assert_eq!(fs::read_dir(link).unwrap().count(), 0);
}

#[cfg(unix)]
#[tokio::test]
async fn purge_refuses_linked_sidecars_and_project_trash_keeps_the_actual_folder_name() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let ws = Workspace::open(&root).await.unwrap();
    let project = ws.create_project("Shop", "").await.unwrap();
    let file = ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    ws.trash_file(&file.id).await.unwrap();
    let meta = root.join("Shop/.vangogh");
    let journal = meta.join(format!("oplog/{}.base", file.id));
    fs::create_dir_all(journal.parent().unwrap()).unwrap();
    fs::write(&journal, b"recovery base").unwrap();
    let other = home.join("other");
    fs::create_dir(&other).unwrap();
    let unrelated = other.join(format!("{}.json", file.id));
    fs::write(&unrelated, b"untouched").unwrap();
    let symlink = meta.join("comments");
    std::os::unix::fs::symlink(&other, &symlink).unwrap();
    assert_eq!(ws.purge_file(&file.id).await.unwrap_err().code, "read_only");
    assert_eq!(fs::read(&unrelated).unwrap(), b"untouched");
    assert_eq!(ws.list_trash().await.files[0].id, file.id);
    assert!(journal.exists());
    fs::remove_file(&symlink).unwrap();
    ws.purge_file(&file.id).await.unwrap();
    assert!(!journal.exists());
    ws.update_project(&project.id, Some("Display name"), None).await.unwrap();
    ws.trash_project(&project.id).await.unwrap();
    let restored = ws.restore_project(&project.id).await.unwrap();
    assert_eq!(Path::new(&restored.path), root.join("Shop"));
    assert_eq!(restored.name, "Display name");
    assert!(!meta.join("trashed.json").exists());
    assert!(!meta.join(".vangogh/trashed.json").exists());
}

#[tokio::test]
async fn storage_breakdown_and_cleanup_only_include_regenerable_local_cache_files() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let state = AppState::open(&root).await.unwrap();
    let project = state.ws.create_project("Shop", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    let linked = home.join("linked");
    fs::create_dir(&linked).unwrap();
    let other = state.ws.open_folder(linked.to_str().unwrap(), false).await.unwrap();
    let second = state.ws.create_file(&other.id, None).await.unwrap();
    let app = router(state.clone());
    let shop = root.join("Shop");
    let thumb = state.ws.thumb_path(&file.id).await.unwrap();
    let screen = thumb.with_file_name(format!("{}-1_2.png", file.id));
    let untouched = state.ws.thumb_path(&second.id).await.unwrap();
    let png = b"\x89PNG\r\n\x1a\npreview";
    for path in [&thumb, &screen, &untouched] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, png).unwrap();
    }
    let personal = thumb.with_file_name("my-reference.png");
    fs::write(&personal, png).unwrap();
    let logs = shop.join(".vangogh/runs");
    fs::create_dir_all(&logs).unwrap();
    let jsonl = logs.join(format!("{}.jsonl", file.id));
    fs::write(&jsonl, b"{}\n").unwrap();
    let index = jsonl.with_extension("offsets");
    let index_bytes = format!("{}[1,2]", "a".repeat(64));
    fs::write(&index, &index_bytes).unwrap();
    let orphan = index.with_file_name(format!("{}.offsets", second.id));
    fs::write(&orphan, &index_bytes).unwrap();
    let original = shop.join("assets/ref.bin");
    fs::write(&original, b"original").unwrap();
    let (_, brief) = call(&app, Method::GET, "/api/workspace/settings?storage=false", None).await;
    assert!(brief["storage"].is_null() && brief["storageBytes"].is_null());
    let (_, info) = call(&app, Method::GET, SETTINGS, None).await;
    let storage = &info["storage"];
    let cache = 2 * png.len() + index_bytes.len();
    assert_eq!(storage["cache"], cache);
    assert_eq!(storage["assets"], 8);
    assert_eq!(storage["designs"], shop.join("Checkout.vangogh").metadata().unwrap().len());
    let sum: u64 = storage.as_object().unwrap().values().map(|n| n.as_u64().unwrap()).sum();
    assert_eq!(info["storageBytes"], sum);
    let backups = home.join("backups");
    fs::create_dir(&backups).unwrap();
    let api = format!("/api/projects/{}/backup", project.id);
    let (status, report) = call(&app, Method::POST, &api, Some(json!({"directory":backups}))).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    let backup = Path::new(report["path"].as_str().unwrap());
    assert!(!backup.join(thumb.strip_prefix(&shop).unwrap()).exists());
    assert!(!backup.join(index.strip_prefix(&shop).unwrap()).exists());
    assert!(backup.join(personal.strip_prefix(&shop).unwrap()).exists());
    let (status, after) = call(&app, Method::POST, "/api/workspace/cache/clear", None).await;
    assert_eq!(status, StatusCode::OK, "{after}");
    assert_eq!(after["storage"]["cache"], 0);
    assert_eq!(after["storageBytes"], sum - cache as u64);
    assert!(!thumb.exists() && !screen.exists() && !index.exists());
    for path in [&personal, &untouched, &orphan, &jsonl, &original] {
        assert!(path.is_file(), "{} was removed", path.display());
    }
}

#[tokio::test]
async fn external_manifest_edits_with_the_same_id_are_never_overwritten() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    fs::create_dir(&root).unwrap();
    let state = launch(&home, &home.join("preferences"), Some(&root)).await;
    let project = state.ws.create_project("Shop", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Cart")).await.unwrap();
    let manifest = root.join("Shop").join(MANIFEST);
    let before = fs::read(&manifest).unwrap();
    let mut data: serde_json::Value = serde_json::from_slice(&before).unwrap();
    data["name"] = json!("Different manifest");
    let replacement = serde_json::to_vec(&data).unwrap();
    fs::write(&manifest, &replacement).unwrap();
    assert_eq!(state.ws.update_file(&file.id, Some("Unsafe"), None).await.unwrap_err().code, "project_disconnected");
    assert_eq!(
        state.ws.update_project(&project.id, Some("Unsafe"), None).await.unwrap_err().code,
        "project_disconnected"
    );
    assert!(state.storage.docs.set_session_counter(&file.id, 12).await.is_err());
    let app = router(state.clone());
    let (_, info) = call(&app, Method::GET, SETTINGS, None).await;
    assert_eq!(info["disconnected"], json!([root.join("Shop")]));
    assert!(!root.join("Shop/Unsafe.vangogh").exists());
    assert_eq!(fs::read(&manifest).unwrap(), replacement);
    fs::write(&manifest, &before).unwrap();
    state.ws.update_file(&file.id, Some("Safe"), None).await.unwrap();
    assert!(root.join("Shop/Safe.vangogh").exists());
}

#[cfg(unix)]
#[tokio::test]
async fn explicit_reconnect_reacquires_an_identical_linked_manifest_after_a_remount() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let mounted = home.join("drive");
    fs::create_dir(&root).unwrap();
    fs::create_dir(&mounted).unwrap();
    let state = launch(&home, &home.join("preferences"), Some(&root)).await;
    let project = state.ws.open_folder(mounted.to_str().unwrap(), false).await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    let detached = home.join("detached");
    fs::rename(&mounted, &detached).unwrap();
    crate::copy_dir(&detached, &mounted);
    let app = router(state.clone());
    let (_, info) = call(&app, Method::GET, SETTINGS, None).await;
    assert_eq!(info["disconnected"], json!([mounted]));
    let uri = "/api/projects/open";
    let req = Some(json!({"path":mounted,"reconnect":true}));
    let lease = settings::writer_lock(&mounted).unwrap();
    let (status, error) = call(&app, Method::POST, uri, req.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "project_busy");
    drop(lease);
    let (status, linked) = call(&app, Method::POST, uri, req).await;
    assert_eq!(status, StatusCode::OK, "{linked}");
    assert_eq!(linked["id"], project.id);
    state.ws.ensure_file_writable(&file.id).await.unwrap();
    assert!(settings::writer_lock(&mounted).is_err());
    assert!(settings::writer_lock(&detached).is_ok());
}

#[tokio::test]
async fn linked_project_backup_restores_decisions_and_threads_without_user_or_source_volume() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let linked = home.join("external");
    let backups = home.join("backups");
    let prefs = home.join("private");
    for dir in [&root, &linked, &backups, &prefs] {
        fs::create_dir(dir).unwrap();
    }
    fs::write(prefs.join("personal.txt"), b"private settings").unwrap();
    let state = launch(&home, &prefs, Some(&root)).await;
    let project = state.ws.open_folder(linked.to_str().unwrap(), false).await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    let session = state.sessions.create(&project.id, Some("Alternative")).await.unwrap();
    let guidance = format!("/api/projects/{}/guidance", project.id);
    let session_uri = format!("/api/projects/{}/sessions/{}", project.id, session.id);
    let app = router(state);
    let (status, saved) =
        call(&app, Method::POST, &guidance, Some(json!({"text":"Keep labels visible","reason":"Clarity"}))).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    let api = format!("/api/projects/{}/backup", project.id);
    let (status, report) = call(&app, Method::POST, &api, Some(json!({"directory":backups}))).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    let backup = Path::new(report["path"].as_str().unwrap());
    assert!(!backup.join("personal.txt").exists());
    assert!(!backup.join(".vangogh-workspace").exists());
    let nested = backup.join("assets");
    let (status, error) = call(&app, Method::POST, "/api/projects/open", Some(json!({"path":nested}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert_eq!(fs::read_dir(nested).unwrap().count(), 0);
    drop(app);
    fs::rename(&linked, home.join("detached")).unwrap();
    fs::rename(&prefs, home.join("old prefs")).unwrap();
    let current = home.join("new prefs");
    let offline = router(launch(&home, &current, Some(&root)).await);
    let restore = Some(json!({"directory":backup}));
    let (status, error) = call(&offline, Method::POST, RESTORE, restore.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "duplicate_project");
    drop(offline);
    let destination = home.join("empty");
    fs::create_dir(&destination).unwrap();
    let receiving = router(launch(&home, &current, Some(&destination)).await);
    let held = settings::writer_lock(backup).unwrap();
    let (status, error) = call(&receiving, Method::POST, RESTORE, restore.clone()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
    drop(held);
    let (status, restored) = call(&receiving, Method::POST, RESTORE, restore).await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["linked"], false);
    assert_eq!(restored["id"], project.id);
    assert!(settings::writer_lock(Path::new(restored["path"].as_str().unwrap())).is_err());
    drop(receiving);
    let restarted = router(launch(&home, &current, Some(&destination)).await);
    assert_eq!(call(&restarted, Method::GET, &guidance, None).await.1, saved);
    let (status, thread) = call(&restarted, Method::GET, &session_uri, None).await;
    assert_eq!(status, StatusCode::OK, "{thread}");
    assert_eq!(thread["id"], session.id);
    let runs = format!("/api/files/{}/runs", file.id);
    let run = Some(json!({"prompt":"Continue","agent":{"name":"isolated-test"}}));
    let (status, started) = call(&restarted, Method::POST, &runs, run).await;
    assert_eq!(status, StatusCode::CREATED, "{started}");
    assert!(started["context"].as_str().unwrap().contains("Keep labels visible"));
    let cancel = format!("{runs}/{}/cancel", started["runId"].as_str().unwrap());
    assert!(call(&restarted, Method::POST, &cancel, None).await.0.is_success());
}

#[tokio::test]
async fn closing_an_open_editor_releases_project_leases_and_background_workers() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    fs::create_dir(&root).unwrap();
    let state = launch(&home, &home.join("preferences"), Some(&root)).await;
    let project = state.ws.create_project("Shop", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    let document = state.hub.open(&file.id).await.unwrap();
    let hub = std::sync::Arc::downgrade(&state.hub);
    let workspace = std::sync::Arc::downgrade(&state.ws);
    let ai = std::sync::Arc::downgrade(&state.ai);
    let app = router(state);
    assert_eq!(call(&app, Method::GET, SETTINGS, None).await.0, StatusCode::OK);
    assert!(settings::writer_lock(&root).is_err());
    assert!(settings::writer_lock(Path::new(&project.path)).is_err());
    drop(document);
    drop(app);
    // In-flight maintenance may finish. Sleeping timers must have relinquished
    // all state without waiting for their next scheduled interval.
    tokio::time::timeout(crate::support::HANG, async {
        while hub.strong_count() != 0 || workspace.strong_count() != 0 || ai.strong_count() != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("last editor closed with background workers retaining the workspace");
    let reopened = launch(&home, &home.join("preferences"), Some(&root)).await;
    assert_eq!(reopened.ws.file_meta(&file.id).await.unwrap().project_id, project.id);
}

#[tokio::test]
async fn read_only_source_can_be_rescued_to_an_external_writable_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("workspace");
    let backups = home.join("archives");
    fs::create_dir(&backups).unwrap();
    let state = AppState::open(&root).await.unwrap();
    let project = state.ws.create_project("Read only", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    let source = Path::new(&project.path);
    let before = fs::read(source.join(MANIFEST)).unwrap();
    let permissions = source.metadata().unwrap().permissions();
    let mut protected = permissions.clone();
    protected.set_readonly(true);
    fs::set_permissions(source, protected).unwrap();
    let app = router(state.clone());
    let api = format!("/api/projects/{}/backup", project.id);
    let (status, report) = call(&app, Method::POST, &api, Some(json!({"directory":backups}))).await;
    fs::set_permissions(source, permissions).unwrap();
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(fs::read(source.join(MANIFEST)).unwrap(), before);
    let destination = Path::new(report["path"].as_str().unwrap());
    assert_eq!(fs::read(destination.join(MANIFEST)).unwrap(), before);
    let snapshot = state.ws.file_paths(&file.id).await.unwrap().0;
    assert_eq!(fs::read(destination.join("Checkout.vangogh")).unwrap(), fs::read(snapshot).unwrap());
}

#[tokio::test]
async fn linked_identity_outlives_a_restart_a_local_copy_and_an_interrupted_move() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("root");
    let source = home.join("source");
    let local = root.join("copy");
    let moved = home.join("moved");
    let settings = root.join(".vangogh-workspace");
    let paths = settings.join("linked-projects.json");
    let identities = settings.join("linked-identities.json");
    fs::create_dir(&source).unwrap();
    let ws = Workspace::open(&root).await.unwrap();
    let project = ws.open_folder(source.to_str().unwrap(), false).await.unwrap();
    let file = ws.create_file(&project.id, Some("Original")).await.unwrap();
    drop(ws);
    crate::copy_dir(&source, &local);
    let ws = Workspace::open(&root).await.unwrap();
    assert_eq!(ws.file_paths(&file.id).await.unwrap().0.parent().unwrap(), source);
    assert_eq!(ws.open_folder(local.to_str().unwrap(), false).await.unwrap_err().code, "duplicate_project");
    fs::rename(&source, &moved).unwrap();
    assert_eq!(ws.open_folder(moved.to_str().unwrap(), false).await.unwrap_err().code, "project_disconnected");
    drop(ws);

    // A power loss after writing a candidate ID but before committing the path
    // list leaves the original registration effective and the new one inert.
    let before = fs::read(&paths).unwrap();
    fs::write(
        &identities,
        serde_json::to_vec(&json!({(source.to_str().unwrap()): project.id, (moved.to_str().unwrap()): project.id}))
            .unwrap(),
    )
    .unwrap();
    let state = launch(&home, &home.join("prefs"), Some(&root)).await;
    assert!(state.ws.list_projects().await.is_empty());
    let app = router(state.clone());
    let uri = "/api/projects/open";
    let reconnect = Some(json!({"path":local,"reconnect":true}));
    assert_eq!(call(&app, Method::POST, uri, reconnect).await.0, StatusCode::CONFLICT);
    let (status, review) = call(&app, Method::POST, uri, Some(json!({"path":moved}))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(review["error"]["code"], "moved_project");
    let revision = review["error"]["relink"].as_str().unwrap();
    let confirm = Some(json!({"path":moved,"relink":revision}));
    let substituted = Some(json!({"path":local,"relink":revision}));
    assert_eq!(call(&app, Method::POST, uri, substituted).await.0, StatusCode::CONFLICT);
    crate::copy_dir(&moved, &source);
    assert_eq!(call(&app, Method::POST, uri, confirm.clone()).await.0, StatusCode::CONFLICT);
    fs::rename(&source, home.join("aside")).unwrap();
    let manifest = moved.join("vangogh.project.json");
    let saved = home.join("saved.json");
    fs::rename(&manifest, &saved).unwrap();
    assert_eq!(call(&app, Method::POST, uri, confirm.clone()).await.0, StatusCode::NOT_FOUND);
    assert!(!manifest.exists());
    let mut edited: serde_json::Value = serde_json::from_slice(&fs::read(&saved).unwrap()).unwrap();
    edited["name"] = json!("Changed during review");
    fs::write(&manifest, serde_json::to_vec(&edited).unwrap()).unwrap();
    assert_eq!(call(&app, Method::POST, uri, confirm.clone()).await.0, StatusCode::CONFLICT);
    fs::rename(&saved, &manifest).unwrap();
    assert_eq!(fs::read(&paths).unwrap(), before);
    let (status, linked) = call(&app, Method::POST, uri, confirm).await;
    assert_eq!(status, StatusCode::OK, "{linked}");
    assert_eq!(linked["id"], project.id);
    assert_eq!(linked["path"], json!(moved));
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&fs::read(&paths).unwrap()).unwrap(), json!([moved]));
    let (_, info) = call(&app, Method::GET, SETTINGS, None).await;
    assert!(!info["disconnected"].as_array().unwrap().contains(&json!(source)));
    drop((app, state));
    let ws = Workspace::open(&root).await.unwrap();
    assert_eq!(ws.file_paths(&file.id).await.unwrap().0.parent().unwrap(), moved);
    let before = fs::read(&manifest).unwrap();
    assert_eq!(ws.open_folder(local.to_str().unwrap(), false).await.unwrap_err().code, "duplicate_project");
    assert_eq!(fs::read(&manifest).unwrap(), before);
}

#[tokio::test]
async fn a_confirmed_move_into_the_workspace_preserves_identity_without_an_external_link() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("root");
    let source = home.join("source");
    let local = root.join("moved");
    fs::create_dir(&source).unwrap();
    let ws = Workspace::open(&root).await.unwrap();
    let project = ws.open_folder(source.to_str().unwrap(), false).await.unwrap();
    let file = ws.create_file(&project.id, Some("Screen")).await.unwrap();
    drop(ws);
    fs::rename(&source, &local).unwrap();
    fs::create_dir(&source).unwrap(); // empty mountpoint
    let app = router(launch(&home, &home.join("prefs"), Some(&root)).await);
    let uri = "/api/projects/open";
    let (_, review) = call(&app, Method::POST, uri, Some(json!({"path":local}))).await;
    assert_eq!(review["error"]["code"], "moved_project");
    let revision = review["error"]["relink"].as_str().unwrap();
    let confirm = Some(json!({"path": local, "relink": revision}));
    let competing = root.join("competing");
    crate::copy_dir(&local, &competing);
    assert_eq!(call(&app, Method::POST, uri, confirm.clone()).await.0, StatusCode::CONFLICT);
    fs::rename(competing, home.join("aside")).unwrap();
    #[cfg(unix)]
    {
        let redirected = home.join("redirect");
        std::os::unix::fs::symlink(&local, &redirected).unwrap();
        let body = Some(json!({"path":redirected,"relink":revision}));
        assert_eq!(call(&app, Method::POST, uri, body).await.0, StatusCode::BAD_REQUEST);
    }
    let (status, moved) = call(&app, Method::POST, uri, confirm).await;
    assert_eq!(status, StatusCode::OK, "{moved}");
    assert_eq!(moved["id"], project.id);
    assert_eq!(moved["linked"], false);
    drop(app);
    let ws = Workspace::open(&root).await.unwrap();
    assert_eq!(ws.file_paths(&file.id).await.unwrap().0.parent().unwrap(), local);
    let links = root.join(".vangogh-workspace/linked-projects.json");
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&fs::read(links).unwrap()).unwrap(), json!([]));
}
