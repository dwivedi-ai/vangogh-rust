//! Repair invalid preferences and reconnect only the original project tree.
use super::*;
use crate::support::wait_for;

#[tokio::test]
async fn invalid_preference_never_opens_a_default_and_explicit_repair_preserves_the_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let user = home.join("private");
    let chosen = home.join("original");
    let legacy = home.join("vanGogh");
    let original = Workspace::open(&chosen).await.unwrap();
    let project = original.create_project("Shop", "").await.unwrap();
    drop(original);
    fs::create_dir(&user).unwrap();
    fs::create_dir(&legacy).unwrap();
    let broken = user.join("workspace.json");
    let bytes = br#"{"root":"/missing"#;
    fs::write(&broken, bytes).unwrap();
    // A broken preference selects no workspace; settings stay available to choose one.
    assert_eq!(settings::launch_root(None, false, Some(&home), Some(&user)).unwrap(), std::path::PathBuf::new());

    let app = router(launch(&home, &user, None).await);
    let (status, info) = call(&app, Method::GET, SETTINGS, None).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["root"], "");
    assert_eq!(info["rootDisconnected"], true);
    assert!(info["issue"].as_str().unwrap().contains("workspace preference"));
    assert_eq!(call(&app, Method::POST, RECONNECT, None).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&app, Method::GET, "/api/projects", None).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&app, Method::GET, "/api/ai/status", None).await.0, StatusCode::OK);
    assert_eq!(fs::read(&broken).unwrap(), bytes);
    assert_eq!(fs::read_dir(&user).unwrap().count(), 1);
    assert_eq!(fs::read_dir(&legacy).unwrap().count(), 0);
    assert!(!home.join("vangogh-workspace").exists());

    // Explicit overrides remain usable while Settings explains the problem.
    let other = router(launch(&home, &user, Some(&legacy)).await);
    let (status, info) = call(&other, Method::GET, SETTINGS, None).await;
    assert_eq!(status, StatusCode::OK, "{info}");
    assert_eq!(info["override"], true);
    assert_eq!(info["rootDisconnected"], false);
    assert_eq!(info["root"], json!(legacy));
    assert!(info["issue"].is_string());
    drop(other);

    let (status, saved) = call(&app, Method::PUT, SETTINGS, Some(json!({"root": chosen}))).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["restartRequired"], true);
    assert_eq!(saved["rootDisconnected"], true);
    assert_eq!(saved["savedRoot"], json!(chosen));
    let archives: Vec<_> = fs::read_dir(&user)
        .unwrap()
        .map(|item| item.unwrap().path())
        .filter(|path| path.file_name().unwrap().to_string_lossy().starts_with("workspace.corrupt-"))
        .collect();
    assert_eq!(archives.len(), 1);
    assert_eq!(fs::read(&archives[0]).unwrap(), bytes);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(archives[0].metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    drop(app);
    let restarted = launch(&home, &user, None).await;
    assert_eq!(restarted.ws.root(), chosen);
    assert_eq!(restarted.ws.list_projects().await[0].id, project.id);
}

#[cfg(unix)]
#[tokio::test]
async fn non_regular_preferences_never_redirect_writes_or_hang_startup() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let user = home.join("private");
    let destination = home.join("safe");
    fs::create_dir(&user).unwrap();
    fs::create_dir(&destination).unwrap();
    let settings = user.join("workspace.json");
    let outside = home.join("untouched");
    fs::write(&outside, serde_json::to_vec(&json!({"root": destination})).unwrap()).unwrap();
    for fifo in [false, true] {
        if fifo {
            assert!(std::process::Command::new("mkfifo").arg(&settings).status().unwrap().success());
        } else {
            std::os::unix::fs::symlink(&outside, &settings).unwrap();
        }
        let app = router(launch(&home, &user, None).await);
        let (_, info) = call(&app, Method::GET, SETTINGS, None).await;
        assert_eq!(info["rootDisconnected"], true);
        assert_eq!(
            call(&app, Method::PUT, SETTINGS, Some(json!({"root": destination}))).await.0,
            StatusCode::BAD_REQUEST
        );
        assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
        assert_eq!(fs::read(&outside).unwrap(), serde_json::to_vec(&json!({"root": destination})).unwrap());
        fs::remove_file(&settings).unwrap();
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_symlink_in_a_saved_link_parent_cannot_retarget_even_an_identical_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let user = home.join("private");
    let root = home.join("ws");
    let drive = home.join("drive");
    let linked = drive.join("Project");
    let moved = home.join("moved");
    fs::create_dir_all(&linked).unwrap();
    let owner = Workspace::open(&root).await.unwrap();
    let project = owner.open_folder(linked.to_str().unwrap(), false).await.unwrap();
    let file = owner.create_file(&project.id, Some("Checkout")).await.unwrap();
    drop(owner);
    fs::rename(&drive, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &drive).unwrap();
    let state = launch(&home, &user, Some(&root)).await;
    let app = router(state.clone());
    assert!(state.ws.list_projects().await.is_empty());
    assert_eq!(call(&app, Method::GET, SETTINGS, None).await.1["disconnected"], json!([linked]));
    assert!(state.ws.reconnect_folder(linked.to_str().unwrap()).await.is_err());
    assert!(state.ws.ensure_file_writable(&file.id).await.is_err());
    fs::remove_file(&drive).unwrap();
    fs::rename(&moved, &drive).unwrap();
    assert_eq!(state.ws.reconnect_folder(linked.to_str().unwrap()).await.unwrap().id, project.id);
    state.ws.ensure_file_writable(&file.id).await.unwrap();
}

#[tokio::test]
async fn only_an_active_lens_run_holds_backups_and_switches() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    let root = home.join("root");
    let code = home.join("demo");
    let backups = home.join("backups");
    let next = home.join("next");
    for dir in [&root, &code, &backups, &next] {
        fs::create_dir(dir).unwrap();
    }
    // Yarn without a lockfile goes straight to the address prompt. This
    // exercises Lens without executing a package manager or opening a port.
    fs::write(
        code.join("package.json"),
        r#"{"packageManager":"yarn@4.5.0","scripts":{"dev":"vite"},"devDependencies":{"vite":"6"}}"#,
    )
    .unwrap();
    let state = launch(&home, &home.join("private"), Some(&root)).await;
    state.lens.set_config(vangogh_server::lens::LensConfig {
        driver: home.join("unused"),
        cache: home.join("cache"),
        fonts: home.join("fonts"),
        ports: None,
        ..state.lens.config()
    });
    let app = router(state);
    let (status, opened) = call(&app, Method::POST, "/api/lens/open", Some(json!({"path":code}))).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{opened}");
    let run = format!("/api/lens/runs/{}", opened["run"]["id"].as_str().unwrap());
    let save = format!("/api/projects/{}/backup", opened["projectId"].as_str().unwrap());
    wait_for("Lens to request an address", async || {
        call(&app, Method::GET, &run, None).await.1["status"] == "needsUrl"
    })
    .await;
    let backup = Some(json!({"directory":backups}));
    let choose = Some(json!({"root":next}));
    assert_eq!(call(&app, Method::POST, &save, backup.clone()).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&app, Method::PUT, SETTINGS, choose.clone()).await.0, StatusCode::CONFLICT);
    assert_eq!(fs::read_dir(&backups).unwrap().count(), 0);
    let (status, ended) = call(&app, Method::POST, &format!("{run}/cancel"), None).await;
    assert_eq!(status, StatusCode::OK, "{ended}");
    assert_eq!(ended["status"], "cancelled");
    let (status, report) = call(&app, Method::POST, &save, backup).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(call(&app, Method::PUT, SETTINGS, choose).await.0, StatusCode::OK);
    assert_eq!(fs::read_dir(&code).unwrap().count(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn activity_reports_bad_sources_while_other_projects_stay_available() {
    let tmp = tempfile::tempdir().unwrap();
    let state = AppState::open(tmp.path().join("root")).await.unwrap();
    let healthy = state.ws.create_project("Healthy", "").await.unwrap();
    let file = state.ws.create_file(&healthy.id, Some("Checkout")).await.unwrap();
    let damaged = state.ws.create_project("Damaged", "").await.unwrap();
    let other = state.ws.create_file(&damaged.id, Some("Other")).await.unwrap();
    let target = state.ws.comments_path(&other.id).await.unwrap();
    let app = router(state.clone());
    let body = json!({"body":"Visible","anchor":{"pageId":"0:1","point":{"x":0,"y":0}}});
    let (status, comment) = call(&app, Method::POST, &format!("/api/files/{}/comments", file.id), Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{comment}");
    let external = tmp.path().join("external");
    fs::create_dir(&external).unwrap();
    let outside = external.join(target.file_name().unwrap());
    fs::copy(state.ws.comments_path(&file.id).await.unwrap(), &outside).unwrap();
    let dir = target.parent().unwrap();
    fs::create_dir_all(dir.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&external, dir).unwrap();
    let scoped = format!("/api/activity?projectId={}", damaged.id);
    let (status, error) = call(&app, Method::GET, &scoped, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "activity_unavailable");
    let (status, activities) = call(&app, Method::GET, "/api/activity", None).await;
    assert_eq!(status, StatusCode::OK, "{activities}");
    assert_eq!(activities.as_array().unwrap().len(), 1);
    assert_eq!(activities[0]["projectId"], healthy.id);
    assert!(state.comments.list(&other.id).await.is_err());
    fs::remove_file(dir).unwrap();
    fs::create_dir(dir).unwrap();
    fs::write(&target, b"corrupt").unwrap();
    assert_eq!(call(&app, Method::GET, &scoped, None).await.0, StatusCode::CONFLICT);
    let good = format!("/api/activity?projectId={}", healthy.id);
    assert_eq!(call(&app, Method::GET, &good, None).await.1, activities);
    fs::remove_file(target).unwrap();
    let run = state.ws.runs_log_path(&other.id).await.unwrap();
    fs::create_dir_all(run.parent().unwrap()).unwrap();
    assert!(std::process::Command::new("mkfifo").arg(run).status().unwrap().success());
    assert_eq!(call(&app, Method::GET, &scoped, None).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&app, Method::GET, "/api/activity", None).await.1, activities);
}
