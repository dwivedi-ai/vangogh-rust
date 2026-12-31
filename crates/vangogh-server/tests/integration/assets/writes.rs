//! Refuse known failures before publication and surface a late failure
//! without losing either the old revision or a newly published original.
use super::*;
use serde_json::{Value, json};
use vangogh_render::skia_safe::Color;

async fn upload(app: &axum::Router, url: &str, bytes: &[u8]) -> (u16, Value) {
    let request = Request::post(url).body(Body::from(bytes.to_vec())).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn read_only_index_prevents_original_and_blob_mutations_before_they_start() {
    let tmp = tempfile::tempdir().unwrap();
    let state = AppState::open(tmp.path()).await.unwrap();
    let project = state.ws.create_project("Shop", "").await.unwrap();
    let root = state.ws.project_folder(&project.id).await.unwrap();
    let index = root.join(".vangogh/assets.json");
    let blobs = root.join(".vangogh/blobs");
    let present = root.join("assets/available.png");
    let missing = root.join("assets/missing.png");
    let (red, blue) = (swatch(Color::RED), swatch(Color::BLUE));
    fs::write(&present, &red).unwrap();
    fs::write(&missing, &red).unwrap();
    let url = format!("/api/projects/{}/assets", project.id);
    let app = router(state);
    assert_eq!(json_request(&app, "GET", &url, None).await.0, 200);
    fs::remove_file(&missing).unwrap();
    let (_, inventory) = json_request(&app, "GET", &url, None).await;
    let original = &inventory["assets"][0];
    let id = original["id"].as_str().unwrap();
    let hash = original["hash"].as_str().unwrap();
    let lost = inventory["assets"][1]["id"].as_str().unwrap();
    let before = fs::read(&index).unwrap();
    let normal = fs::metadata(&index).unwrap().permissions();
    let mut locked = normal.clone();
    locked.set_readonly(true);
    fs::set_permissions(&index, locked).unwrap();
    let replace = format!("{url}/{id}/original?hash={hash}&action=replace");
    for (endpoint, bytes) in [
        (replace.clone(), &blue),
        (format!("{url}?name=new.png"), &blue),
        (format!("{url}/{lost}/original?hash={hash}&action=locate"), &red),
    ] {
        let (status, result) = upload(&app, &endpoint, bytes).await;
        assert_eq!(status, 403, "{result}");
        assert_eq!(result["error"]["code"], "read_only");
    }
    assert_eq!(json_request(&app, "POST", &format!("{url}/{lost}/restore"), None).await.0, 403);
    let expected = json!({"origin":"filesystem","attribution":"unknown","license":"unknown"});
    let credit =
        json!({"hash":hash,"origin":"generated","attribution":"Studio","license":"Unknown","expected":expected});
    assert_eq!(json_request(&app, "PATCH", &format!("{url}/{id}"), Some(credit)).await.0, 403);
    let (status, mut listed) = json_request(&app, "GET", &url, None).await;
    fs::set_permissions(&index, normal).unwrap();
    assert_eq!(status, 200);
    assert_eq!(listed.as_object_mut().unwrap().remove("recordedOnly"), Some(json!(true)));
    assert_eq!(listed, inventory);
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(fs::read(&present).unwrap(), red);
    assert!(!missing.exists());
    assert!(!root.join("assets/new.png").exists());
    assert!(!blobs.join(vangogh_store::sha256_hex(&blue)).exists());
    let (status, replaced) = upload(&app, &replace, &blue).await;
    assert_eq!(status, 200, "{replaced}");
    assert_eq!(replaced["id"], id);
    assert_eq!(fs::read(present).unwrap(), blue);
    assert_eq!(fs::read(blobs.join(hash)).unwrap(), red);
}

#[tokio::test]
async fn a_late_reconciliation_failure_identifies_the_saved_original_and_recovers_its_revision() {
    let tmp = tempfile::tempdir().unwrap();
    let state = AppState::open(tmp.path()).await.unwrap();
    let project = state.ws.create_project("Shop", "").await.unwrap();
    let root = state.ws.project_folder(&project.id).await.unwrap();
    let index = root.join(".vangogh/assets.json");
    let blobs = root.join(".vangogh/blobs");
    let target = root.join("assets/logo.png");
    let (red, blue, green) = (swatch(Color::RED), swatch(Color::BLUE), swatch(Color::GREEN));
    fs::write(&target, &red).unwrap();
    fs::write(root.join("assets/other.png"), &green).unwrap();
    let app = router(state);
    let url = format!("/api/projects/{}/assets", project.id);
    let (_, inventory) = json_request(&app, "GET", &url, None).await;
    let id = inventory["assets"][0]["id"].as_str().unwrap();
    let hash = inventory["assets"][0]["hash"].as_str().unwrap();
    let unrelated = blobs.join(inventory["assets"][1]["hash"].as_str().unwrap());
    let before = fs::read(&index).unwrap();
    // The replacement itself is valid. Reconciliation discovers an
    // unrelated damaged revision only after publishing the replacement.
    fs::write(&unrelated, b"damaged").unwrap();
    let replace = format!("{url}/{id}/original?hash={hash}&action=replace");
    let (status, result) = upload(&app, &replace, &blue).await;
    assert!(status >= 400, "{result}");
    let error = &result["error"];
    assert_eq!(error["code"], "asset_saved_unindexed");
    assert_eq!(error["committed"], true);
    assert!(error["message"].as_str().unwrap().contains("assets/logo.png"));
    assert_eq!(fs::read(&index).unwrap(), before);
    assert_eq!(fs::read(&unrelated).unwrap(), b"damaged");
    assert_eq!(fs::read(&target).unwrap(), blue);
    assert_eq!(fs::read(blobs.join(hash)).unwrap(), red);
    let new_hash = vangogh_store::sha256_hex(&blue);
    assert_eq!(fs::read(blobs.join(&new_hash)).unwrap(), blue);
    fs::write(unrelated, &green).unwrap();
    let (status, recovered) = json_request(&app, "GET", &url, None).await;
    assert_eq!(status, 200, "{recovered}");
    let asset = &recovered["assets"][0];
    assert_eq!(asset["id"], id);
    assert_eq!(asset["revisions"], json!([hash, new_hash]));
}
