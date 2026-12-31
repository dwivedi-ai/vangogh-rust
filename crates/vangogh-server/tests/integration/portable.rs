//! A design copied directly into a project keeps its own image payload.
//! Explicit import publishes only the originals used by the copied design.
use crate::support::{call_raw, json_request};
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use std::fs;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_io::{CarriedImages, sha256_hex};
use vangogh_render::skia_safe::{Color, EncodedImageFormat};
use vangogh_schema::NodeId;
use vangogh_server::{AppState, router};

pub(super) fn swatch(color: Color) -> Vec<u8> {
    let mut surface = vangogh_render::raster_surface((2, 1)).unwrap();
    surface.canvas().clear(color);
    surface.image_snapshot().encode(None, EncodedImageFormat::PNG, 100).unwrap().as_bytes().to_vec()
}

struct Design {
    doc: Doc,
    layer: NodeId,
    used: String,
    extra: String,
    images: CarriedImages,
}

fn checkout() -> Design {
    let (red, blue) = (swatch(Color::RED), swatch(Color::BLUE));
    let (used, extra) = (sha256_hex(&red), sha256_hex(&blue));
    let images = CarriedImages::from([(used.clone(), red), (extra.clone(), blue)]);
    let mut doc = Doc::new_with_page("Checkout");
    let mut ids = IdGen::for_session(47, &doc);
    let (_, ids) = vangogh_commands::Registry::standard()
        .exec(&mut doc, &mut ids, Actor::System, "image.place", json!({"hash":used,"width":2,"height":1}))
        .unwrap();
    Design { doc, layer: ids.unwrap()[0], used, extra, images }
}

#[tokio::test]
async fn a_copied_portable_design_renders_read_only_then_saves_without_losing_originals() {
    let home = tempfile::tempdir().unwrap();
    let workspace = home.path().join("work");
    let folder = workspace.join("Checkout");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("Payment.vangogh");
    let Design { doc, layer, used, extra, images } = checkout();
    let original = vangogh_io::snapshot(doc.document(), &images);
    fs::write(&path, &original).unwrap();
    let mode = path.metadata().unwrap().permissions();
    let mut limited = mode.clone();
    limited.set_readonly(true);
    fs::set_permissions(&path, limited).unwrap();
    let state = AppState::open(&workspace).await.unwrap();
    let app = router(state.clone());
    let project = state.ws.open_folder(folder.to_str().unwrap(), false).await.unwrap();
    let file = &state.ws.project_detail(&project.id).await.unwrap().files[0].id;
    let base = format!("/api/files/{file}");
    let project_blobs = state.ws.blobs_dir(file).await.unwrap();

    // Cold fetches must work even before a tab opens the file.
    let (s, bytes) = call_raw(&app, Method::GET, &format!("{base}/blobs/{used}"), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(bytes, images[&used]);
    assert_eq!(call_raw(&app, Method::GET, &format!("{base}/blobs/{extra}"), None).await.0, StatusCode::NOT_FOUND);
    let (s, design) = call_raw(&app, Method::GET, &format!("{base}/export/vangogh"), None).await;
    assert_eq!(s, StatusCode::OK);
    let (portable, pins) = vangogh_io::checked_unbundle(std::str::from_utf8(&design).unwrap(), "Copy").unwrap();
    assert_eq!(doc.document(), portable.document());
    assert_eq!(pins.len(), 1, "unused originals stay out of the exported copy");
    assert_eq!(pins[&used], images[&used]);
    for (method, url, body) in [
        (Method::GET, format!("{base}/thumbnail"), None),
        (Method::POST, format!("{base}/export"), Some(json!({"ids":[layer],"format":"png"}))),
        (Method::GET, format!("{base}/thumbnail?node={layer}&live=true"), None),
        (Method::POST, format!("{base}/export/pdf"), Some(json!({"ids":[layer]}))),
    ] {
        let (s, bytes) = call_raw(&app, method, &url, body).await;
        assert_eq!(s, StatusCode::OK, "{url}");
        assert!(bytes.starts_with(b"\x89PNG") || bytes.starts_with(b"%PDF"));
    }
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(!project_blobs.join(&used).exists());
    assert!(!state.ws.thumb_path(file).await.unwrap().exists());

    fs::set_permissions(&path, mode).unwrap();
    let open = state.hub.open(file).await.unwrap();
    let session = state.hub.join(&open).await.session;
    assert!(session > layer.session);
    assert_eq!(fs::read(project_blobs.join(&used)).unwrap(), images[&used]);
    assert!(!project_blobs.join(&extra).exists());
    state.hub.exec(&open, session, "node.rename", json!({"id":layer,"name":"Visa"}), None).await.unwrap();
    state.hub.snapshot(&open).await.unwrap();
    let (edited, saved) = vangogh_io::load_with_images(&path).unwrap();
    assert_eq!(edited.get(layer).unwrap().name, "Visa");
    assert_eq!(saved, images);
    state.hub.flush_all().await.unwrap();
    drop((open, app, state));
    let restarted = AppState::open(&workspace).await.unwrap();
    assert_eq!(restarted.hub.peek_document(file).await.unwrap(), *edited.document());
    assert_eq!(restarted.ws.project_of_file(file).await.unwrap(), project.id);
}

#[tokio::test]
async fn portable_import_validates_every_image_before_publishing_and_deduplicates_originals() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let project = state.ws.create_project("Payment", "").await.unwrap();
    let folder = state.ws.project_folder(&project.id).await.unwrap();
    let endpoint = format!("/api/projects/{}/files/import?name=Payment.vangogh", project.id);
    let assets = format!("/api/projects/{}/assets", project.id);
    let Design { doc, used, extra, images, .. } = checkout();
    let value: Value = serde_json::from_slice(&vangogh_io::snapshot(doc.document(), &images)).unwrap();
    let mut bad = value.clone();
    bad["blobs"][&"f".repeat(64)] = value["blobs"][&used].clone();
    assert_eq!(json_request(&app, "POST", &endpoint, Some(bad)).await.0, 400);
    assert!(state.ws.project_detail(&project.id).await.unwrap().files.is_empty());
    assert!(state.storage.blobs.list(&project.id).await.unwrap().is_empty());
    assert_eq!(fs::read_dir(folder.join("assets")).unwrap().count(), 0);
    let mut files = Vec::new();
    for _ in 0..2 {
        let (s, file) = json_request(&app, "POST", &endpoint, Some(value.clone())).await;
        assert_eq!(s, 201, "{file}");
        let id = file["id"].as_str().unwrap().to_owned();
        assert_eq!(state.hub.peek_document(&id).await.unwrap(), *doc.document());
        files.push(id);
    }
    assert_ne!(files[0], files[1]);
    let inventory = json_request(&app, "GET", &assets, None).await.1;
    assert_eq!(inventory["assets"].as_array().unwrap().len(), 1);
    let item = &inventory["assets"][0];
    assert_eq!(item["hash"], used);
    assert_eq!(item["origin"], "import");
    let original = folder.join("assets").join(item["path"].as_str().unwrap());
    assert_eq!(fs::read(&original).unwrap(), images[&used]);
    assert!(!folder.join(".vangogh/blobs").join(&extra).exists());

    // An external replacement changes the original, never the pinned design.
    fs::write(original, &images[&extra]).unwrap();
    let refreshed = json_request(&app, "GET", &assets, None).await.1;
    assert_eq!(refreshed["assets"][0]["id"], item["id"]);
    assert_eq!(refreshed["assets"][0]["hash"], extra);
    let exported = call_raw(&app, Method::GET, &format!("/api/files/{}/export/vangogh", files[0]), None).await.1;
    let (_, pins) = vangogh_io::checked_unbundle(std::str::from_utf8(&exported).unwrap(), "copy").unwrap();
    assert_eq!(pins[&used], images[&used]);
    assert!(!pins.contains_key(&extra));
}

#[tokio::test]
async fn backup_checks_direct_pins_once_and_accepts_embedded_images_without_a_store() {
    let home = tempfile::tempdir().unwrap();
    let destination = home.path().join("archive");
    fs::create_dir(&destination).unwrap();
    let state = AppState::open(&home.path().join("work")).await.unwrap();
    let app = router(state.clone());
    let project = state.ws.create_project("New", "").await.unwrap();
    let Design { doc, used, images, .. } = checkout();
    let f = state.ws.create_file_from(&project.id, "First", doc.document()).await.unwrap();
    let path = state.ws.file_paths(&f.id).await.unwrap().0;
    vangogh_io::save_with_images(&path, doc.document(), &images).unwrap();
    let endpoint = format!("/api/projects/{}/backup", project.id);
    let backup = async || {
        let (s, r) = json_request(&app, "POST", &endpoint, Some(json!({"directory":destination}))).await;
        assert_eq!(s, 200, "{r}");
        (r["missingBlobs"].as_u64().unwrap(), r["corruptBlobs"].as_u64().unwrap())
    };
    assert_eq!(backup().await, (0, 0), "portable file contains its own bytes");
    for name in ["Second", "Third"] {
        state.ws.create_file_from(&project.id, name, doc.document()).await.unwrap();
    }
    assert_eq!(backup().await, (1, 0), "two designs refer to the same missing image");
    state.storage.blobs.put(&project.id, images[&used].clone()).await.unwrap();
    assert_eq!(backup().await, (0, 0));
    let pin = state.ws.blobs_dir(&f.id).await.unwrap().join(used);
    fs::write(&pin, b"corrupt").unwrap();
    assert_eq!(backup().await, (0, 1));
    assert_eq!(fs::read(pin).unwrap(), b"corrupt", "checking never overwrites the original");
}

#[tokio::test]
async fn a_paste_uses_only_its_source_file_without_opening_or_changing_that_file() {
    let home = tempfile::tempdir().unwrap();
    let state = AppState::open(home.path()).await.unwrap();
    let source = state.ws.create_project("Kit", "").await.unwrap();
    let file = state.ws.create_file(&source.id, Some("Artwork")).await.unwrap();
    let path = state.ws.file_paths(&file.id).await.unwrap().0;
    let Design { doc, layer, used, extra, images } = checkout();
    let original = vangogh_io::snapshot(doc.document(), &images);
    fs::write(&path, &original).unwrap();
    let mode = path.metadata().unwrap().permissions();
    let mut limited = mode.clone();
    limited.set_readonly(true);
    fs::set_permissions(&path, limited).unwrap();
    let project = state.ws.create_project("App", "").await.unwrap();
    let app = state.ws.create_file(&project.id, Some("Checkout")).await.unwrap();
    let open = state.hub.open(&app.id).await.unwrap();
    let session = state.hub.join(&open).await.session;
    let blank = state.hub.document(&open).await;
    let paste = json!({
        "parent":"0:1", "nodes":[doc.get(layer).unwrap()],
        "from":{"file":file.id,"definitions":[]}
    });
    let mut unrelated = paste.clone();
    unrelated["nodes"][0]["fills"][0]["hash"] = json!(extra);
    let err = state.hub.exec(&open, session, "node.paste", unrelated, None).await.unwrap_err();
    assert_eq!(err.code, "not_found");
    assert_eq!(state.hub.document(&open).await, blank);
    assert!(state.storage.blobs.list(&project.id).await.unwrap().is_empty());

    // Restore the exact bytes from the file-local payload, even though it was never
    // promoted to the source project's blob store.
    state.hub.exec(&open, session, "node.paste", paste.clone(), None).await.unwrap();
    assert_eq!(fs::read(&path).unwrap(), original);
    assert!(!state.hub.loaded_file_ids().await.contains(&file.id));
    assert!(state.storage.blobs.list(&source.id).await.unwrap().is_empty());
    let pin = state.ws.blobs_dir(&app.id).await.unwrap().join(&used);
    assert_eq!(fs::read(&pin).unwrap(), images[&used]);
    assert_eq!(state.storage.blobs.list(&project.id).await.unwrap().len(), 1);
    let pasted = state.hub.document(&open).await;
    state.hub.undo_redo_with(&open, session, false, None).await.unwrap();
    assert_eq!(state.hub.document(&open).await.nodes, blank.nodes);
    state.hub.undo_redo_with(&open, session, true, None).await.unwrap();
    assert_eq!(state.hub.document(&open).await.nodes, pasted.nodes);

    // Never clobber a corrupt pin. Restoring it allows another paste after source removal.
    fs::write(&pin, b"damaged").unwrap();
    let err = state.hub.exec(&open, session, "node.paste", paste.clone(), None).await.unwrap_err();
    assert_eq!(err.code, "damaged_revision");
    assert_eq!(fs::read(&pin).unwrap(), b"damaged");
    assert_eq!(state.hub.document(&open).await.nodes, pasted.nodes);
    fs::write(&pin, &images[&used]).unwrap();
    fs::set_permissions(&path, mode).unwrap();
    state.ws.trash_file(&file.id).await.unwrap();
    state.hub.exec(&open, session, "node.paste", paste.clone(), None).await.unwrap();

    let other = state.ws.create_project("Other", "").await.unwrap();
    let empty = state.ws.create_file(&other.id, None).await.unwrap();
    let target = state.hub.open(&empty.id).await.unwrap();
    let s = state.hub.join(&target).await.session;
    let err = state.hub.exec(&target, s, "node.paste", paste, None).await.unwrap_err();
    assert_eq!(err.code, "not_found");
    assert!(state.storage.blobs.list(&other.id).await.unwrap().is_empty());
}

#[tokio::test]
async fn cutting_an_image_keeps_it_available_in_a_closed_tabs_undo_history() {
    let home = tempfile::tempdir().unwrap();
    let state = AppState::open(home.path()).await.unwrap();
    let source = state.ws.create_project("Kit", "").await.unwrap();
    let kit = state.ws.create_file(&source.id, None).await.unwrap();
    let open = state.hub.open(&kit.id).await.unwrap();
    let session = state.hub.join(&open).await.session;
    let bytes = swatch(Color::GREEN);
    let hash = state.storage.blobs.put(&source.id, bytes.clone()).await.unwrap();
    let args = json!({"hash":hash,"width":2,"height":1});
    let photo = state.hub.exec(&open, session, "image.place", args, None).await.unwrap().select.unwrap()[0];
    let node = state.hub.document(&open).await.nodes[&photo].clone();
    let paste = json!({"parent":"0:1","nodes":[node],"from":{"file":kit.id,"definitions":[]}});
    state.hub.exec(&open, session, "node.delete", json!({"ids":[photo]}), None).await.unwrap();
    state.hub.leave(&open, session).await;
    let destination = state.ws.create_project("App", "").await.unwrap();
    let target = state.ws.create_file(&destination.id, None).await.unwrap();
    let app = state.hub.open(&target.id).await.unwrap();
    let s = state.hub.join(&app).await.session;
    state.hub.exec(&app, s, "node.paste", paste, None).await.unwrap();
    assert_eq!(state.storage.blobs.get(&destination.id, &hash).await.unwrap(), Some(bytes));
}

#[tokio::test]
async fn backup_checks_retired_images_without_turning_hash_mentions_into_missing_images() {
    use vangogh_server::model::{new_id, now};
    let home = tempfile::tempdir().unwrap();
    let destination = home.path().join("backup");
    fs::create_dir(&destination).unwrap();
    let state = AppState::open(&home.path().join("work")).await.unwrap();
    let app = router(state.clone());
    let project = state.ws.create_project("Archive", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Blank")).await.unwrap();
    let meta = state.ws.project_meta_dir(&project.id).await.unwrap();
    let Design { doc, layer, used, extra, images } = checkout();
    let endpoint = format!("/api/projects/{}/backup", project.id);
    let verify = async |missing: u64| {
        let (s, r) = json_request(&app, "POST", &endpoint, Some(json!({"directory":destination}))).await;
        assert_eq!(s, 200, "{r}");
        assert_eq!(r["corruptBlobs"], 0, "{r}");
        assert_eq!(r["missingBlobs"], missing, "{r}");
    };
    let library = meta.join("libraries").join(&file.id);
    fs::create_dir_all(&library).unwrap();
    let published = json!({
        "fileId":file.id, "fileName":file.name, "version":1,"publishedAt":now(),
        "items":[],"document":doc.document(), "description":extra
    });
    let publication = library.join("1.json");
    fs::write(&publication, serde_json::to_vec(&published).unwrap()).unwrap();
    verify(1).await;
    fs::rename(publication, home.path().join("publication")).unwrap();

    let drafts = meta.join("drafts").join(&file.id);
    fs::create_dir_all(&drafts).unwrap();
    let run = new_id();
    let saved = json!({
        "projectId":project.id,"version":1,"run":{
            "runId":run,"model":"test","prompt":extra,"scope":[],"requestedBy":1,
            "status":"awaitingReview","usage":{"inputTokens":0,"outputTokens":0},
            "createdAt":now(),"stepCount":0
        },
        "ops":[{"op":"create","node":doc.get(layer).unwrap()}]
    });
    let path = drafts.join(format!("{run}.json"));
    fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
    verify(1).await;
    fs::rename(path, home.path().join("draft")).unwrap();

    let trash = meta.join("trash");
    fs::create_dir_all(&trash).unwrap();
    let trashed = trash.join(format!("{} Retired.vangogh", new_id()));
    vangogh_io::save_with_images(&trashed, doc.document(), &Default::default()).unwrap();
    verify(1).await;
    vangogh_io::save_with_images(&trashed, doc.document(), &images).unwrap();
    verify(0).await;
    assert!(!meta.join("versions.git").exists());
    assert!(!state.ws.blobs_dir(&file.id).await.unwrap().join(&used).exists());
}

#[tokio::test]
async fn backup_checks_version_only_images_in_the_correct_historical_design() {
    use vangogh_versions::{Change, CommitMeta, CommitOutcome, Person, VersionKind, Versions};
    let home = tempfile::tempdir().unwrap();
    let destination = home.path().join("archives");
    fs::create_dir(&destination).unwrap();
    let state = AppState::open(&home.path().join("work")).await.unwrap();
    let project = state.ws.create_project("Archive", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Blank")).await.unwrap();
    let meta = state.ws.project_meta_dir(&project.id).await.unwrap();
    let app = router(state.clone());
    let Design { doc, used, images, .. } = checkout();
    let versions = Versions::open(&meta).unwrap();
    let author = Person::new("Test", "test@example.org");
    let change = CommitMeta::new(VersionKind::Manual, "Archived", author.clone());
    let path = vangogh_server::versions::file_path(&file.id);
    let design = || Change::design(&path, vangogh_io::to_bytes(doc.document()));
    let verify = async |missing: u64| {
        let endpoint = format!("/api/projects/{}/backup", project.id);
        let (s, r) = json_request(&app, "POST", &endpoint, Some(json!({"directory":destination}))).await;
        assert_eq!(s, 200, "{r}");
        assert_eq!(r["corruptBlobs"], 0, "{r}");
        assert_eq!(r["missingBlobs"], missing, "{r}");
    };
    let CommitOutcome::Created { version, .. } =
        versions.commit(&[design()], &change, |h| images.get(h).cloned()).unwrap()
    else {
        panic!("missing version")
    };
    versions.create_tag(&version.id, "Original", "", &author).unwrap();
    versions.commit(&[Change::remove(&path)], &change, |_| None).unwrap();
    verify(0).await;
    versions.commit(&[design()], &change, |_| None).unwrap();
    versions.commit(&[Change::remove(&path)], &change, |_| None).unwrap();
    verify(1).await;
    state.storage.blobs.put(&project.id, images[&used].clone()).await.unwrap();
    verify(0).await;
}
