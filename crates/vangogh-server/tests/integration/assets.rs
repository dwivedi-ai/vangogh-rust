use crate::support::json_request;
use axum::{body::Body, http::Request};
use base64::Engine;
use std::{fs, time::Duration};
use tower::ServiceExt;
use vangogh_server::{AppState, blobs, router};

mod isolation;
mod writes;

fn swatch(color: vangogh_render::skia_safe::Color) -> Vec<u8> {
    use vangogh_render::skia_safe::EncodedImageFormat;
    let mut surface = vangogh_render::raster_surface((2, 1)).unwrap();
    surface.canvas().clear(color);
    surface.image_snapshot().encode(None, EncodedImageFormat::PNG, 100).unwrap().as_bytes().to_vec()
}

#[tokio::test]
async fn only_the_pinned_render_and_attachment_can_reach_a_provider() {
    use crate::support::wait_for;
    use serde_json::json;
    use std::sync::Arc;
    use vangogh_adapters::FakeProvider;
    use vangogh_ai::{Provider, messages::Turn};
    use vangogh_render::skia_safe::Color;
    use vangogh_server::ai::{AdapterConfig, RunRequest};

    let dir = tempfile::tempdir().unwrap();
    let provider = Arc::new(Provider::new(FakeProvider::new(vec![])));
    let state =
        AppState::open_with_ai(dir.path(), AdapterConfig::Provider(provider.clone()), "m".into()).await.unwrap();
    let project = state.ws.create_project("Checkout", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Design")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let session = state.hub.join(&doc).await.session;
    let red = swatch(Color::RED);
    let hash = blobs::put(&*state.storage.blobs, &project.id, &red).await.unwrap().hash;
    let path = state.ws.blobs_dir(&file.id).await.unwrap().join(&hash);
    state.hub.exec(&doc, session, "image.place", json!({"width":2,"height":1,"hash":hash}), None).await.unwrap();
    let fake = provider.as_ref().implementation::<vangogh_adapters::FakeProvider>().unwrap();
    let app = router(state.clone());
    let url = format!("/api/files/{}/runs", file.id);
    for intact in [false, true] {
        let bytes = if intact { red.clone() } else { swatch(Color::BLUE) };
        fs::write(&path, bytes).unwrap();
        let mut request =
            RunRequest { prompt: "Inspect the photo".into(), images: vec![hash.clone()], ..Default::default() };
        if !intact {
            let err = state.ai.start_run(doc.clone(), &project.id, 0, request.clone()).await.unwrap_err();
            assert_eq!(err.code, "not_found");
            assert!(fake.requests.lock().unwrap().is_empty());
            request.images.clear();
        }
        fake.push(Turn {
            content: vec![
                json!({"type":"tool_use","name":"get_snapshot","id":"s","input":{"node":format!("{session}:1")}}),
                json!({"type":"tool_use","name":"finish","id":"f","input":{"summary":"Inspection complete."}}),
            ],
            kind: vangogh_ai::messages::TurnKind::Tools,
            ..Default::default()
        });
        let (run, _) = state.ai.start_run(doc.clone(), &project.id, 0, request).await.unwrap();
        let status = format!("{url}/{run}");
        wait_for("inspection", async || {
            json_request(&app, "GET", &status, None).await.1["run"]["status"] == "completed"
        })
        .await;
        let (_, receipt) = json_request(&app, "GET", &status, None).await;
        assert_eq!(receipt["steps"][0]["ok"], intact, "{receipt}");
        if !intact {
            assert!(receipt["steps"][0].to_string().contains("damaged"), "{receipt}");
        }
    }
}

#[tokio::test]
async fn exports_require_intact_revisions_only_for_the_exported_content() {
    use crate::support::call_raw;
    use axum::http::{Method, StatusCode};
    use serde_json::json;
    use vangogh_doc::Op;
    use vangogh_render::skia_safe::Color;
    use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};

    let root = tempfile::tempdir().unwrap();
    let state = AppState::open(root.path()).await.unwrap();
    let project = state.ws.create_project("Brand", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Photos")).await.unwrap();
    let red = swatch(Color::RED);
    let blue = swatch(Color::BLUE);
    let first = blobs::put(&*state.storage.blobs, &project.id, &red).await.unwrap();
    let second = blobs::put(&*state.storage.blobs, &project.id, &blue).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let session = state.hub.join(&doc).await.session;
    let ids = [NodeId::new(session, 1), NodeId::new(session, 2)];
    for (id, revision) in ids.into_iter().zip([&first, &second]) {
        let mut n = Node::new(id, NodeKind::Rectangle, Some(NodeId::new(0, 1)), FractionalIndex::first(), "Logo");
        n.size.w = 20.0;
        n.size.h = 10.0;
        n.fills = serde_json::from_value(json!([{"type":"image","hash":revision.hash,"width":2,"height":1}])).unwrap();
        state.hub.apply_ops(&doc, session, vec![Op::create(n)], "Logo").await.unwrap();
    }
    let path = state.ws.blobs_dir(&file.id).await.unwrap().join(&second.hash);
    let app = router(state);
    let export = format!("/api/files/{}/export", file.id);
    let bundle = format!("{export}/vangogh");
    let pdf = format!("{export}/pdf");
    let check = async |reason: &str| {
        for (method, url, body) in [
            ("GET", &bundle, None),
            ("POST", &export, Some(json!({"ids":[ids[1]],"format":"png"}))),
            ("POST", &export, Some(json!({"ids":[ids[1]],"format":"jpg"}))),
            ("POST", &pdf, Some(json!({"ids":ids}))),
        ] {
            let (s, err) = json_request(&app, method, url, body).await;
            assert_eq!(s, 409, "{url} {err}");
            assert_eq!(err["error"]["code"], "missing_asset");
            assert_eq!(err["error"]["hash"], second.hash);
            assert!(err["error"]["message"].as_str().unwrap().contains(reason), "{err}");
        }
        let only_red = Some(json!({"ids":[ids[0]],"format":"png"}));
        assert_eq!(call_raw(&app, Method::POST, &export, only_red).await.0, StatusCode::OK);
    };
    fs::remove_file(&path).unwrap();
    check("missing").await;
    fs::write(&path, &red).unwrap();
    check("damaged").await;
    #[cfg(unix)]
    {
        fs::remove_file(&path).unwrap();
        let other = root.path().join("other.png");
        fs::write(&other, &blue).unwrap();
        std::os::unix::fs::symlink(other, &path).unwrap();
        check("unreadable").await;
        fs::remove_file(&path).unwrap();
    }
    fs::write(path, &blue).unwrap();
    assert_eq!(call_raw(&app, Method::GET, &bundle, None).await.0, StatusCode::OK);
}

#[tokio::test]
async fn full_project_backup_reports_damaged_revisions_and_restores_a_verified_copy_privately() {
    use crate::support::call_raw;
    use axum::http::Method;
    use serde_json::json;
    use vangogh_render::skia_safe::Color;

    let home = tempfile::tempdir().unwrap();
    let backups = home.path().join("archives");
    fs::create_dir(&backups).unwrap();
    let state = AppState::open(&home.path().join("working")).await.unwrap();
    let project = state.ws.create_project("Brand", "").await.unwrap();
    let folder = state.ws.project_folder(&project.id).await.unwrap();
    let app = router(state);
    let (red, blue) = (swatch(Color::RED), swatch(Color::BLUE));
    let uri = format!("/api/projects/{}/assets", project.id);
    let copy = format!("/api/projects/{}/backup", project.id);
    for name in ["logo.png", "duplicate.png"] {
        fs::write(folder.join("assets").join(name), &red).unwrap();
    }
    let first = json_request(&app, "GET", &uri, None).await.1;
    let previous = first["assets"][0]["hash"].as_str().unwrap();
    let id = first["assets"][0]["id"].as_str().unwrap();
    fs::write(folder.join("assets/duplicate.png"), &blue).unwrap();
    let next = json_request(&app, "GET", &uri, None).await.1;
    let current = next["assets"][0]["hash"].as_str().unwrap();
    assert_ne!(previous, current);
    let destination = Some(json!({"directory": backups}));
    let (s, intact) = json_request(&app, "POST", &copy, destination.clone()).await;
    assert_eq!(s, 200, "{intact}");
    assert_eq!(intact["missingBlobs"], 0);
    assert_eq!(intact["corruptBlobs"], 0);

    // Simulate a damaged source after making the intact backup. Each blob
    // counts once even when several originals refer to it.
    let blobs = folder.join(".vangogh/blobs");
    fs::remove_file(blobs.join(previous)).unwrap();
    fs::write(blobs.join(current), b"damaged").unwrap();
    let (s, rescue) = json_request(&app, "POST", &copy, destination).await;
    assert_eq!(s, 200, "{rescue}");
    assert_eq!(rescue["missingBlobs"], 1);
    assert_eq!(rescue["corruptBlobs"], 1);
    assert_ne!(rescue["path"], intact["path"]);
    drop(app);
    let receiving = router(AppState::open(&home.path().join("receiving")).await.unwrap());
    let body = Some(json!({"directory": intact["path"]}));
    let (s, restored) = json_request(&receiving, "POST", "/api/workspace/restore", body).await;
    assert_eq!(s, 200, "{restored}");
    assert_eq!(restored["id"], project.id);
    assert_eq!(json_request(&receiving, "GET", &uri, None).await.1, next);
    for (hash, bytes) in [(previous, red), (current, blue)] {
        let preview = format!("{uri}/{id}/preview?hash={hash}");
        assert_eq!(call_raw(&receiving, Method::GET, &preview, None).await.1, bytes);
    }
}

#[tokio::test]
async fn originals_reject_stale_replacements_and_recover_only_identical_bytes() {
    use axum::http::Method;
    use vangogh_render::skia_safe::Color;
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let project = state.ws.create_project("Checkout", "").await.unwrap();
    let app = router(state.clone());
    let folder = state.ws.project_folder(&project.id).await.unwrap();
    let path = folder.join("assets/mark.png");
    let (red, blue) = (swatch(Color::RED), swatch(Color::BLUE));
    fs::write(&path, &red).unwrap();
    let uri = format!("/api/projects/{}/assets", project.id);
    let (_, records) = json_request(&app, "GET", &uri, None).await;
    let record = &records["assets"][0];
    let hash = record["hash"].as_str().unwrap();
    let id = record["id"].as_str().unwrap();
    let send = async |action: &str, bytes: &[u8]| {
        let url = format!("{uri}/{id}/original?hash={hash}&action={action}");
        let req = Request::post(url).body(Body::from(bytes.to_vec())).unwrap();
        app.clone().oneshot(req).await.unwrap().status().as_u16()
    };
    let preview = format!("{uri}/{id}/preview?hash={hash}");
    assert_eq!(crate::support::call_raw(&app, Method::GET, &preview, None).await.1, red);
    assert_eq!(send("locate", &red).await, 409);
    assert_eq!(send("replace", b"invalid").await, 400);
    fs::write(&path, b"co-worker edit").unwrap();
    assert_eq!(send("replace", &blue).await, 409);
    assert_eq!(fs::read(&path).unwrap(), b"co-worker edit");
    fs::remove_file(&path).unwrap();
    assert_eq!(json_request(&app, "GET", &uri, None).await.1["assets"][0]["missing"], true);
    fs::remove_file(folder.join(".vangogh/blobs").join(hash)).unwrap();
    assert_eq!(send("locate", &blue).await, 409);
    assert!(!path.exists());
    #[cfg(unix)]
    {
        let outside = dir.path().join("private");
        fs::write(&outside, b"private").unwrap();
        std::os::unix::fs::symlink(&outside, &path).unwrap();
        assert_eq!(send("locate", &red).await, 409);
        assert_eq!(fs::read(&outside).unwrap(), b"private");
        fs::remove_file(&path).unwrap();
    }
    assert_eq!(send("locate", &red).await, 200);
    assert_eq!(fs::read(&path).unwrap(), red);
    assert_eq!(send("replace", &blue).await, 200);
    assert_eq!(send("replace", &red).await, 409, "stale tab");
    assert_eq!(fs::read(&path).unwrap(), blue);
    assert_eq!(crate::support::call_raw(&app, Method::GET, &preview, None).await.1, red);
    let (meta, refs) = state.ws.blob_referrers(&project.id).await.unwrap();
    let index = meta.join("assets.json");
    let old = fs::read(&index).unwrap();
    let mut damaged = records["assets"].clone();
    damaged[0]["revisions"][0] = "broken".into();
    for bad in [damaged.to_string(), "[".into()] {
        fs::write(&index, &bad).unwrap();
        assert_eq!(json_request(&app, "GET", &uri, None).await.0, 409);
        assert!(blobs::collect(&meta, &refs, Duration::ZERO).is_err());
        assert_eq!(fs::read_to_string(&index).unwrap(), bad);
        assert_eq!(fs::read(meta.join("blobs").join(hash)).unwrap(), red);
    }
    fs::write(&index, old).unwrap();
    let mut permissions = fs::metadata(&folder).unwrap().permissions();
    let normal = permissions.clone();
    permissions.set_readonly(true);
    fs::set_permissions(&folder, permissions).unwrap();
    let (status, saved) = json_request(&app, "GET", &uri, None).await;
    assert_eq!(status, 200, "{saved}");
    assert_eq!(saved["assets"][0]["revisions"].as_array().unwrap().len(), 2);
    assert_eq!(send("replace", &red).await, 403);
    fs::set_permissions(&folder, normal).unwrap();
}

#[tokio::test]
async fn asset_history_survives_rename_replacement_gc_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let project = state.ws.create_project("Checkout", "").await.unwrap();
    let root = state.ws.project_folder(&project.id).await.unwrap().join("assets");
    fs::create_dir_all(root.join("brand")).unwrap();
    let first = root.join("brand/original");
    fs::write(&first, b"first").unwrap();
    let uri = format!("/api/projects/{}/assets", project.id);
    let app = router(state.clone());
    let (status, index) = json_request(&app, "GET", &uri, None).await;
    assert_eq!(status, 200, "{index}");
    let record = &index["assets"][0];
    assert_eq!(record["path"], "brand/original");
    assert_eq!(record["license"], "unknown");
    let id = record["id"].as_str().unwrap();
    let hash = record["hash"].as_str().unwrap();
    let credit = format!("{uri}/{id}");
    // Each edit names the fields its editor showed.
    let shown = |origin: &str, attribution: &str, license: &str| serde_json::json!({"origin":origin,"attribution":attribution,"license":license});
    let terms = |url: &str, expected: serde_json::Value| serde_json::json!({"hash":hash,"origin":url,"attribution":"Studio","license":"CC BY","expected":expected});
    let fresh = || shown("filesystem", "unknown", "unknown");
    let mut missing = terms("generated", fresh());
    missing.as_object_mut().unwrap().remove("expected");
    assert_eq!(json_request(&app, "PATCH", &credit, Some(missing)).await.0, 422, "an edit says what it changes");
    assert_eq!(json_request(&app, "PATCH", &credit, Some(terms("javascript:void(0)", fresh()))).await.0, 400);
    let (status, updated) =
        json_request(&app, "PATCH", &credit, Some(terms("https://x:y@example.org/art?key=secret#fragment", fresh())))
            .await;
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["origin"], "https://example.org/art");
    assert_eq!(updated["license"], "CC BY");
    assert_eq!(json_request(&app, "PATCH", &credit, Some(terms("generated", fresh()))).await.0, 409, "stale metadata");
    let renamed = root.join("brand/second");
    fs::rename(&first, &renamed).unwrap();
    let index = json_request(&app, "GET", &uri, None).await.1;
    assert_eq!(index["assets"][0]["id"], id);
    assert_eq!(index["assets"][0]["path"], "brand/second");
    assert_eq!(index["assets"][0]["attribution"], "Studio");
    fs::write(&renamed, b"replacement").unwrap();
    let current = shown("https://example.org/art", "Studio", "CC BY");
    assert_eq!(json_request(&app, "PATCH", &credit, Some(terms("", current))).await.0, 409);
    let index = json_request(&app, "GET", &uri, None).await.1;
    assert_eq!(index["assets"][0]["id"], id);
    assert_eq!(index["assets"][0]["revisions"].as_array().unwrap().len(), 2);
    assert_eq!(index["assets"][0]["license"], "unknown");
    assert_eq!(index["assets"][0]["history"][hash]["license"], "CC BY");
    assert_eq!(index["assets"][0]["history"][hash]["origin"], "https://example.org/art");
    // A portable project can bring its own index. Redact both current and
    // archived origins even when an external editor bypassed the credit API.
    let mut portable = index["assets"].clone();
    portable[0]["origin"] = "javascript:bad".into();
    portable[0]["history"][hash]["origin"] = "https://user:p@example.org/art?token=X".into();
    fs::write(root.parent().unwrap().join(".vangogh/assets.json"), portable.to_string()).unwrap();
    let (_, safe) = json_request(&app, "GET", &uri, None).await;
    assert_eq!(safe["assets"][0]["origin"], "unknown");
    assert_eq!(safe["assets"][0]["history"][hash]["origin"], "https://example.org/art");
    fs::remove_file(&renamed).unwrap();
    assert_eq!(json_request(&app, "GET", &uri, None).await.1["assets"][0]["missing"], true);
    let (meta, refs) = state.ws.blob_referrers(&project.id).await.unwrap();
    assert_eq!(blobs::collect(&meta, &refs, Duration::ZERO).unwrap(), 0);
    assert_eq!(fs::read(meta.join("blobs").join(hash)).unwrap(), b"first");
    drop(app);
    drop(state);
    let app = router(AppState::open(dir.path()).await.unwrap());
    let restore = format!("{uri}/{id}/restore");
    let (status, error) = json_request(&app, "POST", &restore, None).await;
    assert_eq!(status, 204, "{error}");
    assert_eq!(fs::read(&renamed).unwrap(), b"replacement");
    fs::write(&renamed, b"mine").unwrap();
    assert_eq!(json_request(&app, "POST", &restore, None).await.0, 409);
    assert_eq!(fs::read(&renamed).unwrap(), b"mine");
}

#[tokio::test]
async fn import_deduplicates_bytes_and_preserves_existing_files() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let project = state.ws.create_project("Brand", "").await.unwrap();
    let root = state.ws.project_folder(&project.id).await.unwrap();
    let uri = format!("/api/projects/{}/assets", project.id);
    let app = router(state);
    let bytes = base64::engine::general_purpose::STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/aZkAAAAASUVORK5CYII=")
        .unwrap();
    for (name, expected) in [("..%2Fbad.png", 400), ("mark.png", 200), ("mark.png", 200)] {
        let request = Request::post(format!("{uri}?name={name}")).body(Body::from(bytes.clone())).unwrap();
        assert_eq!(app.clone().oneshot(request).await.unwrap().status().as_u16(), expected);
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(dir.path(), root.join("assets/outside")).unwrap();
    let index = json_request(&app, "GET", &uri, None).await.1;
    let assets = index["assets"].as_array().unwrap();
    assert_eq!(assets.len(), 2);
    assert_eq!(assets[0]["width"], 1);
    assert_eq!(assets[0]["hash"], assets[1]["hash"]);
    assert_ne!(assets[0]["id"], assets[1]["id"]);
    assert_eq!(fs::read(root.join("assets/mark.png")).unwrap(), bytes);
    let stored = fs::read_dir(root.join(".vangogh/blobs"))
        .unwrap()
        .map(|file| file.unwrap().metadata().unwrap().len())
        .collect::<Vec<_>>();
    let imports: u64 = assets.iter().map(|asset| asset["bytes"].as_u64().unwrap()).sum();
    assert_eq!(stored, vec![bytes.len() as u64]);
    assert_eq!(imports, 2 * stored[0]);
    eprintln!(
        "{imports} imported bytes, {} unique blob bytes, {} duplicate blob bytes avoided",
        stored[0],
        imports - stored[0]
    );
    #[cfg(unix)]
    assert_eq!(index["skipped"], 1);
}

#[tokio::test]
async fn repaired_images_can_render_a_named_version_without_exposing_unrelated_blob_hashes() {
    use crate::support::call_raw;
    use axum::http::{Method, StatusCode};
    use serde_json::json;
    use vangogh_doc::Op;
    use vangogh_render::skia_safe::Color;
    use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};
    let temp = tempfile::tempdir().unwrap();
    let state = AppState::open(temp.path()).await.unwrap();
    let project = state.ws.create_project("Brand", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Mark")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let session = state.hub.join(&doc).await.session;
    let red = swatch(Color::RED);
    let hash = vangogh_store::sha256_hex(&red);
    let name = blobs::put(&*state.storage.blobs, &project.id, &swatch(Color::BLUE)).await.unwrap().hash;
    let id = NodeId::new(session, 1);
    let mut n = Node::new(id, NodeKind::Rectangle, Some(NodeId::new(0, 1)), FractionalIndex::first(), &name);
    n.fills = serde_json::from_value(json!([{"type":"image","hash":hash,"width":2,"height":1}])).unwrap();
    state.hub.apply_ops(&doc, session, vec![Op::create(n)], "Reference").await.unwrap();
    let app = router(state.clone());
    let versions = format!("/api/files/{}/versions", file.id);
    let (s, saved) = json_request(&app, "POST", &versions, Some(json!({"name":"Offline mark"}))).await;
    assert_eq!(s, 201, "{saved}");
    let path = format!("{versions}/{}/images", saved["version"]["id"].as_str().unwrap());
    assert_eq!(call_raw(&app, Method::GET, &format!("{path}/{hash}"), None).await.0, StatusCode::NOT_FOUND);
    blobs::put(&*state.storage.blobs, &project.id, &red).await.unwrap();
    assert_eq!(call_raw(&app, Method::GET, &format!("{path}/{hash}"), None).await.1, red);
    assert_eq!(call_raw(&app, Method::GET, &format!("{path}/{name}"), None).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn historical_render_and_guidance_survive_asset_replacement_and_workspace_relocation() {
    use crate::support::call_raw;
    use axum::http::{Method, StatusCode};
    use serde_json::json;
    use vangogh_doc::Op;
    use vangogh_render::{BlobDir, ImageFormat, render_with, skia_safe::Color};
    use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Studio");
    let relocated = temp.path().join("Moved Studio");
    let state = AppState::open(&root).await.unwrap();
    let project = state.ws.create_project("Brand", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Sign in")).await.unwrap();
    let swatch_path = root.join("Brand/assets/logo.png");
    let (red, blue) = (swatch(Color::RED), swatch(Color::BLUE));
    fs::write(&swatch_path, &red).unwrap();
    let app = router(state.clone());
    let assets = format!("/api/projects/{}/assets", project.id);
    let guidance = format!("/api/projects/{}/guidance", project.id);
    let versions = format!("/api/files/{}/versions", file.id);
    let export = format!("/api/files/{}/export", file.id);
    let (_, index) = json_request(&app, "GET", &assets, None).await;
    let asset = &index["assets"][0];
    let old_hash = asset["hash"].as_str().unwrap();
    let (s, saved) = json_request(
        &app,
        "POST",
        &guidance,
        Some(json!({
            "text":"Keep the approved logo on the sign-in screen",
            "scope":"Sign in",
            "source":format!("asset:{}@{old_hash}",asset["id"].as_str().unwrap())
        })),
    )
    .await;
    assert_eq!(s, 200, "{saved}");
    let d = state.hub.open(&file.id).await.unwrap();
    let session = state.hub.join(&d).await.session;
    let id = NodeId::new(session, 1);
    let mut n = Node::new(id, NodeKind::Rectangle, Some(NodeId::new(0, 1)), FractionalIndex::first(), "Logo");
    n.size.w = 20.0;
    n.size.h = 10.0;
    let fills = |hash: &str| json!([{"type":"image","hash":hash,"width":2,"height":1}]);
    n.fills = serde_json::from_value(fills(old_hash)).unwrap();
    state.hub.apply_ops(&d, session, vec![Op::create(n)], "Approved logo").await.unwrap();
    let params = Some(json!({"ids":[id],"format":"png"}));
    let (s, before) = call_raw(&app, Method::POST, &export, params.clone()).await;
    assert_eq!(s, StatusCode::OK);
    let (s, snapshot) = json_request(&app, "POST", &versions, Some(json!({"name":"Approved logo"}))).await;
    assert_eq!(s, 201, "{snapshot}");
    let historical = format!("{versions}/{}", snapshot["version"]["id"].as_str().unwrap());

    let replace = format!("{assets}/{}/original?hash={old_hash}&action=replace", asset["id"].as_str().unwrap());
    let req = Request::post(replace).body(Body::from(blue.clone())).unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::OK);
    let (_, updated) = json_request(&app, "GET", &assets, None).await;
    assert_eq!(updated["assets"][0]["id"], asset["id"]);
    let new_hash = updated["assets"][0]["hash"].as_str().unwrap();
    assert_ne!(old_hash, new_hash);
    state.hub.apply_ops(&d, session, vec![Op::set(id, "fills", fills(new_hash))], "Replace logo").await.unwrap();
    state.hub.leave(&d, session).await;
    state.hub.flush_all().await.unwrap();
    drop(d);
    drop(app);
    drop(state);
    // Restore the folder-only backup without the original workspace index.
    // Make the old path unavailable so absolute references cannot pass.
    let backup = temp.path().join("Backup/Brand");
    crate::copy_dir(&root.join("Brand"), &backup);
    fs::rename(&root, temp.path().join("Disconnected")).unwrap();
    crate::copy_dir(&backup, &relocated.join("Brand"));

    let state = AppState::open(&relocated).await.unwrap();
    assert_eq!(state.ws.project_folder(&project.id).await.unwrap(), relocated.join("Brand").canonicalize().unwrap());
    assert_eq!(fs::read(relocated.join("Brand/assets/logo.png")).unwrap(), blue);
    let app = router(state.clone());
    let (s, current) = call_raw(&app, Method::POST, &export, params).await;
    assert_eq!(s, StatusCode::OK);
    assert_ne!(current, before, "replacement renders different pixels");
    let (_, guidance_after) = json_request(&app, "GET", &guidance, None).await;
    assert_eq!(guidance_after, saved);
    let lookup = format!("{assets}/{}/usage?hash={old_hash}", asset["id"].as_str().unwrap());
    let (s, usage) = json_request(&app, "GET", &lookup, None).await;
    assert_eq!(s, 200, "{usage}");
    assert_eq!(usage["uses"], json!([]));
    assert_eq!(usage["history"]["incomplete"], json!([]));
    let groups = usage["history"]["groups"].as_array().unwrap();
    assert!(groups.iter().any(|g| g["kind"] == "versions"), "{groups:?}");
    assert!(groups.iter().any(|g| g["kind"] == "memory"));
    let (s, version_bytes) = call_raw(&app, Method::GET, &format!("{historical}/content"), None).await;
    assert_eq!(s, StatusCode::OK);
    let doc = vangogh_io::parse_document(std::str::from_utf8(&version_bytes).unwrap(), "historical").unwrap();
    let (s, image) = call_raw(&app, Method::GET, &format!("{historical}/images/{old_hash}"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(image, red);
    // Only the version's own image is available to the historical renderer.
    let isolated = tempfile::tempdir().unwrap();
    fs::write(isolated.path().join(old_hash), image).unwrap();
    let rendered = render_with(&doc, &BlobDir::new(isolated.path()), &[id], 1.0, ImageFormat::Png).unwrap();
    assert_eq!(rendered, before);
    let (s, fresh) = json_request(
        &app,
        "POST",
        &format!("/api/files/{}/runs", file.id),
        Some(json!({"prompt":"Continue", "scope":[], "agent":{"name":"test"}})),
    )
    .await;
    assert_eq!(s, 201, "{fresh}");
    let context = fresh["context"].as_str().unwrap();
    assert!(context.contains("Keep the approved logo") && context.contains(old_hash));
}

#[tokio::test]
async fn asset_usage_follows_pinned_revisions_in_live_and_closed_documents() {
    use serde_json::json;
    use vangogh_doc::Op;
    use vangogh_schema::{FractionalIndex, Node, NodeId, NodeKind, Paint};

    let temp = tempfile::tempdir().unwrap();
    let state = AppState::open(temp.path()).await.unwrap();
    let app = router(state.clone());
    let project = state.ws.create_project("Brand", "").await.unwrap();
    let other = state.ws.create_project("Other", "").await.unwrap();
    let original = temp.path().join("Brand/assets/logo.png");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+/aZkAAAAASUVORK5CYII=")
        .unwrap();
    fs::write(&original, &bytes).unwrap();
    let assets = format!("/api/projects/{}/assets", project.id);
    let (_, index) = json_request(&app, "GET", &assets, None).await;
    let asset = &index["assets"][0];
    let id = asset["id"].as_str().unwrap();
    let hash = asset["hash"].as_str().unwrap();
    let usage = format!("{assets}/{id}/usage");
    let file = state.ws.create_file(&project.id, Some("Live")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let session = state.hub.join(&doc).await.session;
    let layer = NodeId::new(session, 1);
    let mut node = Node::new(layer, NodeKind::Rectangle, Some(NodeId::new(0, 1)), FractionalIndex::first(), "Mark");
    node.size.w = 24.0;
    node.size.h = 24.0;
    node.fills = vec![Paint::image(hash, 1, 1), Paint::image(hash, 1, 1)];
    state.hub.apply_ops(&doc, session, vec![Op::create(node)], "Logo").await.unwrap();
    let copy = state.hub.document(&doc).await;
    let closed = state.ws.create_file_from(&project.id, "Closed", &copy).await.unwrap();
    let trash = state.ws.create_file_from(&project.id, "Deleted", &copy).await.unwrap();
    state.ws.trash_file(&trash.id).await.unwrap();
    state.ws.create_file_from(&other.id, "Elsewhere", &copy).await.unwrap();
    let broken = state.ws.create_file(&project.id, Some("Unreadable")).await.unwrap();
    fs::write(state.ws.file_paths(&broken.id).await.unwrap().0, b"invalid").unwrap();

    let (status, data) = json_request(&app, "GET", &usage, None).await;
    assert_eq!(status, 200, "{data}");
    assert_eq!(data["scope"], "activeDocuments");
    assert_eq!(data["scanned"], 2);
    assert_eq!(data["skipped"], 1);
    let saved = data["history"]["groups"].as_array().unwrap();
    let deleted = saved.iter().find(|g| g["kind"] == "trash").unwrap();
    assert_eq!(deleted["count"], 1, "duplicate paints in one record");
    assert!(deleted["examples"][0].as_str().unwrap().contains("Deleted"));
    let rows = data["uses"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "one row per layer in this project's active files");
    for f in [&file, &closed] {
        assert!(rows.contains(&json!({"fileId":f.id,"fileName":f.name,"nodeId":layer,"nodeName":"Mark"})));
    }
    assert!(!state.hub.loaded_file_ids().await.contains(&closed.id));

    fs::write(&original, b"replacement").unwrap();
    let (_, replacements) = json_request(&app, "GET", &assets, None).await;
    let (_, latest) = json_request(&app, "GET", &usage, None).await;
    assert_eq!(latest["hash"], replacements["assets"][0]["hash"]);
    assert_eq!(latest["uses"], json!([]));
    // The closed design still pins the original. An unrelated name containing
    // its hash must not count as an image use in the live design.
    state
        .hub
        .apply_ops(&doc, session, vec![Op::set(layer, "fills", json!([])), Op::set(layer, "name", hash)], "Clear")
        .await
        .unwrap();
    fs::remove_file(&original).unwrap();
    let (_, old) = json_request(&app, "GET", &format!("{usage}?hash={hash}"), None).await;
    assert_eq!(old["uses"], json!([{"fileId":closed.id,"fileName":"Closed","nodeId":layer,"nodeName":"Mark"}]));
    assert_eq!(old["hash"], hash);
    assert!(!original.exists());
    assert_eq!(json_request(&app, "GET", &format!("{usage}?hash=bad"), None).await.0, 400);
    assert_eq!(json_request(&app, "GET", &format!("{usage}?hash={}", "0".repeat(64)), None).await.0, 404);
    assert_eq!(json_request(&app, "GET", &format!("/api/projects/{}/assets/{id}/usage", other.id), None).await.0, 404);
}

#[tokio::test]
async fn asset_references_protect_recovered_and_off_canvas_bytes_without_the_index() {
    use serde_json::json;
    use vangogh_versions::{Change, CommitMeta, Person, VersionKind, Versions};
    let temp = tempfile::tempdir().unwrap();
    let state = AppState::open(temp.path()).await.unwrap();
    let app = router(state.clone());
    let project = state.ws.create_project("Brand", "").await.unwrap();
    let (meta, refs) = state.ws.blob_referrers(&project.id).await.unwrap();
    let root = meta.parent().unwrap().join("assets");
    fs::write(root.join("art"), b"image").unwrap();
    let assets = format!("/api/projects/{}/assets", project.id);
    let (_, index) = json_request(&app, "GET", &assets, None).await;
    let hash = index["assets"][0]["hash"].as_str().unwrap();
    let id = index["assets"][0]["id"].as_str().unwrap();
    let url = format!("{assets}/{id}/usage");
    let paint = json!({"type":"image", "hash":hash});
    for (name, contents) in [
        ("drafts/F/R.json", json!({"ops":[paint, paint]})),
        ("libraries/F/1.json", json!({"nodes":[paint]})),
        ("runs/F.jsonl", json!({"reverse":[paint]})),
        ("recovery/F.vangogh", json!({"nodes":[paint]})),
    ] {
        let path = meta.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents.to_string()).unwrap();
    }
    let (_, result) = json_request(&app, "GET", &url, None).await;
    assert_eq!(result["uses"], json!([]));
    let groups = result["history"]["groups"].as_array().unwrap();
    for kind in ["drafts", "libraries", "runs", "recovery"] {
        assert!(groups.iter().any(|g| g["kind"] == kind && g["count"] == 1), "{groups:?}");
    }
    fs::remove_file(meta.join("assets.json")).unwrap();
    for kind in ["drafts", "runs", "recovery", "libraries"] {
        assert_eq!(blobs::collect(&meta, &refs, Duration::ZERO).unwrap(), 0);
        fs::remove_dir_all(meta.join(kind)).unwrap();
    }
    // Save a checkpoint with an unavailable image. Even if no other record
    // remains, later recovery of that exact blob should be permanent.
    let versions = Versions::open(&meta).unwrap();
    let author = Person::new("Test", "test@example.test");
    let checkpoint = CommitMeta::new(VersionKind::Manual, "Approved", author);
    versions
        .commit(&[Change::design("F.vangogh", json!({"fills":[paint]}).to_string())], &checkpoint, |_| None)
        .unwrap();
    versions.commit(&[Change::remove("F.vangogh")], &checkpoint, |_| None).unwrap();
    let orphan = meta.join("blobs").join("0".repeat(64));
    fs::write(&orphan, b"orphan").unwrap();
    assert_eq!(blobs::collect(&meta, &refs, Duration::ZERO).unwrap(), 1);
    assert!(meta.join("blobs").join(hash).is_file());
    assert!(!orphan.exists());
}

/// A runtime that makes pictures leaves them in its own folder. The project gets each one before
/// the agent looks for it, so placing it needs no shell and no permission.
#[tokio::test]
async fn a_generated_picture_is_in_the_project_before_its_agent_looks() {
    use crate::support::wait_for;
    use serde_json::{Value, json};
    use vangogh_adapters::FakeProvider;
    use vangogh_ai::messages::{Turn, TurnKind};
    use vangogh_server::ai::{AdapterConfig, RunRequest};
    let (dir, runtime) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let made = runtime.path().join("made.png");
    let png = swatch(vangogh_render::skia_safe::Color::BLUE);
    fs::write(&made, &png).unwrap();
    let hash = vangogh_store::sha256_hex(&png);
    let run = async |workspace: &str, picture: Option<&std::path::Path>| {
        let tool = |name: &str, input: Value| Turn {
            content: vec![json!({"type":"tool_use","id":name,"name":name,"input":input})],
            kind: TurnKind::Tools,
            ..Default::default()
        };
        let mut script = FakeProvider::new(vec![
            tool("find_project_assets", json!({})),
            tool("image_place", json!({"hash":hash,"width":2,"height":1})),
            tool("finish", json!({"summary":"Placed the picture."})),
            tool("finish", json!({"summary":"There was no picture to place."})),
        ]);
        script.makes_picture = picture.map(Into::into);
        let provider = std::sync::Arc::new(vangogh_ai::Provider::new(script));
        let ai = AdapterConfig::Provider(provider.clone());
        let state = AppState::open_with_ai(&dir.path().join(workspace), ai, "m".into()).await.unwrap();
        let project = state.ws.create_project("Guesthouse", "").await.unwrap();
        let file = state.ws.create_file(&project.id, Some("Hero")).await.unwrap();
        let doc = state.hub.open(&file.id).await.unwrap();
        // More files than one lookup lists, copied in by hand and not seen by vanGogh yet.
        let folder = state.ws.project_folder(&project.id).await.unwrap().join("assets");
        fs::create_dir_all(&folder).unwrap();
        for i in 0..13 {
            fs::write(folder.join(format!("copied {i}.txt")), format!("Note {i}")).unwrap();
        }
        let app = router(state.clone());
        let req = RunRequest { prompt: "Design the hero".into(), ..Default::default() };
        let (id, _) = state.ai.start_run(doc, &project.id, 0, req).await.unwrap();
        let url = format!("/api/files/{}/runs/{id}", file.id);
        wait_for("the run", async || json_request(&app, "GET", &url, None).await.1["run"]["status"] != "running").await;
        let (_, view) = json_request(&app, "GET", &url, None).await;
        let (_, assets) = json_request(&app, "GET", &format!("/api/projects/{}/assets", project.id), None).await;
        let system =
            provider.implementation::<FakeProvider>().unwrap().requests.lock().unwrap()[0]["system"].to_string();
        let made = assets["assets"].as_array().unwrap().iter().filter(|a| a["origin"] != "filesystem");
        (view, made.cloned().collect::<Vec<_>>(), system)
    };

    let (view, assets, system) = run("makes", Some(&made)).await;
    let step = |view: &Value, name: &str| {
        view["steps"].as_array().unwrap().iter().find(|s| s["tool"] == name).unwrap_or_else(|| panic!("{view}")).clone()
    };
    assert!(step(&view, "find_project_assets")["result"].to_string().contains(&hash), "{view}");
    assert_eq!(step(&view, "image_place")["ok"], true, "{view}");
    assert_eq!(assets.len(), 1, "made again with every turn, kept once: {assets:?}");
    assert_eq!((&assets[0]["hash"], &assets[0]["origin"]), (&json!(hash), &json!("generated")));
    assert!(assets[0]["path"].as_str().unwrap().starts_with("generated/"), "{assets:?}");
    assert_eq!(fs::read(&made).unwrap(), png, "the runtime's own file stays");
    assert!(system.contains("saves each picture you generate"), "{system}");

    let (view, assets, plain) = run("makes-none", None).await;
    assert_eq!(step(&view, "image_place")["ok"], false, "{view}");
    assert!(assets.is_empty() && !plain.contains("picture you generate"), "{plain}");

    let broken = runtime.path().join("broken.png");
    fs::write(&broken, "not a picture").unwrap();
    let mut unusable = vec![("breaks", broken)];
    #[cfg(unix)]
    {
        let link = runtime.path().join("link.png");
        std::os::unix::fs::symlink(&made, &link).unwrap();
        unusable.push(("links", link));
    }
    for (workspace, file) in unusable {
        let (view, assets, _) = run(workspace, Some(&file)).await;
        assert!(assets.is_empty(), "{assets:?}");
        assert!(view.to_string().contains("A generated picture could not be saved"), "{view}");
    }
}

/// Makes a picture first, then keeps working. No transport or provider-specific messages.
struct Drawing(std::path::PathBuf, tokio::sync::Notify);

#[async_trait::async_trait]
impl vangogh_ai::provider::Adapter for Drawing {
    fn id(&self) -> &'static str {
        "drawing"
    }
    fn capabilities(&self) -> vangogh_ai::provider::Capabilities {
        vangogh_ai::provider::Capabilities { pictures: true, ..Default::default() }
    }
    async fn send(
        &self,
        _: &vangogh_ai::messages::Request,
        _: vangogh_ai::provider::SendCtx<'_>,
        notify: &mut vangogh_ai::provider::Events<'_>,
    ) -> Result<vangogh_ai::messages::Turn, vangogh_ai::provider::ProviderError> {
        use vangogh_ai::messages::{NativeAction, NativeEffect, StreamEvent};
        notify(StreamEvent::Native {
            name: "native.imageGeneration".into(),
            action: NativeAction::new(NativeEffect::External, "Image generation"),
            ok: true,
            summary: "Generated image".into(),
            web: None,
            picture: Some(self.0.clone()),
        });
        self.1.notify_one();
        std::future::pending().await
    }
}

/// Pictures come before the first change on the canvas. Cancel ends such a run at once, and the
/// finished picture still reaches the project.
#[tokio::test]
async fn a_picture_finished_before_the_first_change_survives_cancel() {
    use crate::support::wait_for;
    use vangogh_server::ai::{AdapterConfig, RunRequest};
    let dir = tempfile::tempdir().unwrap();
    let made = dir.path().join("made.png");
    fs::write(&made, swatch(vangogh_render::skia_safe::Color::BLUE)).unwrap();
    let provider = std::sync::Arc::new(vangogh_ai::Provider::new(Drawing(made, Default::default())));
    let ai = AdapterConfig::Provider(provider.clone());
    let state = AppState::open_with_ai(&dir.path().join("ws"), ai, "m".into()).await.unwrap();
    let project = state.ws.create_project("Guesthouse", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Hero")).await.unwrap();
    let doc = state.hub.open(&file.id).await.unwrap();
    let app = router(state.clone());
    let req = RunRequest { prompt: "Design the hero".into(), ..Default::default() };
    let (id, _) = state.ai.start_run(doc.clone(), &project.id, 0, req).await.unwrap();
    let reported = provider.implementation::<Drawing>().unwrap().1.notified();
    tokio::time::timeout(crate::support::HANG, reported).await.unwrap();
    state.ai.cancel(&doc, &id).await.unwrap();
    let (_, view) = json_request(&app, "GET", &format!("/api/files/{}/runs/{id}", file.id), None).await;
    assert_eq!(view["run"]["status"], "cancelled", "{view}");
    let url = format!("/api/projects/{}/assets", project.id);
    wait_for("the saved picture", async || {
        let (_, assets) = json_request(&app, "GET", &url, None).await;
        assets["assets"].as_array().unwrap().iter().any(|a| a["origin"] == "generated")
    })
    .await;
}
