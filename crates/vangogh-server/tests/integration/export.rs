//! Native image export (P1.8.3): `POST /api/files/:id/export`.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use vangogh_render::skia_safe::{Data, Image};
use vangogh_server::{AppState, router};

async fn post(app: &axum::Router, uri: &str, body: Value) -> (StatusCode, String, Vec<u8>) {
    let req = Request::post(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let mime = res.headers().get("content-type").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
    (status, mime, res.into_body().collect().await.unwrap().to_bytes().to_vec())
}

/// A file with a 100×50 red screen at (0, 0) and a blue 10×10 rect at (300, 0), and their ids.
async fn file(app: &axum::Router) -> (String, String, String) {
    let req = Request::post("/api/projects").header("content-type", "application/json");
    let res = app.clone().oneshot(req.body(Body::from(json!({"name": "Export"}).to_string())).unwrap()).await.unwrap();
    let p: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let mut doc = vangogh_doc::Doc::new_with_page("Page 1");
    let mut ids = vangogh_doc::IdGen::for_session(1, &doc);
    let (_, sel) = vangogh_commands::Registry::standard()
        .exec(
            &mut doc,
            &mut ids,
            vangogh_doc::Actor::System,
            "markup.apply",
            json!({"markup": "<Screen name=\"A\" device=\"custom\" w=100 h=50 fill=\"#FF0000\"/><Rect x=300 w=10 h=10 fill=\"#0000FF\"/>"}),
        )
        .unwrap();
    let sel: Vec<String> = sel.unwrap().iter().map(|i| i.to_string()).collect();
    let uri = format!("/api/projects/{}/files/import?name=Export", p["id"].as_str().unwrap());
    let (_, _, f) = post(app, &uri, serde_json::to_value(doc.document()).unwrap()).await;
    let f: Value = serde_json::from_slice(&f).unwrap();
    (f["id"].as_str().unwrap().to_string(), sel[0].clone(), sel[1].clone())
}

#[tokio::test]
async fn layers_export_as_png_and_jpg_drawn_natively() {
    let dir = tempfile::tempdir().unwrap();
    let app = router(AppState::open(dir.path()).await.unwrap());
    let (fid, screen, rect) = file(&app).await;
    let uri = format!("/api/files/{fid}/export");
    let (s, mime, png) = post(&app, &uri, json!({"ids": [screen], "format": "png", "scale": 2})).await;
    assert_eq!((s, mime.as_str()), (StatusCode::OK, "image/png"));
    let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
    assert_eq!((img.width(), img.height()), (200, 100), "at 2×");
    let (s, mime, jpg) = post(&app, &uri, json!({"ids": [rect], "format": "jpg"})).await;
    assert_eq!((s, mime.as_str()), (StatusCode::OK, "image/jpeg"));
    assert_eq!(Image::from_encoded(Data::new_copy(&jpg)).unwrap().width(), 10);
    // Several layers: one image over their union.
    let (_, _, both) = post(&app, &uri, json!({"ids": [screen, rect], "format": "png"})).await;
    assert_eq!(Image::from_encoded(Data::new_copy(&both)).unwrap().width(), 310);
    // Refused: unknown layers, bad scales, unknown formats.
    for body in [
        json!({"ids": ["9:9"], "format": "png"}),
        json!({"ids": [], "format": "png"}),
        json!({"ids": [screen], "format": "png", "scale": 0}),
        json!({"ids": [screen], "format": "png", "scale": 1000}),
    ] {
        assert_eq!(post(&app, &uri, body.clone()).await.0, StatusCode::BAD_REQUEST, "{body}");
    }
    assert_eq!(post(&app, &uri, json!({"ids": [screen], "format": "gif"})).await.0, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_exports_all_complete() {
    // They are serialized (one render at a time; see export::serialized's unit test), not refused.
    let dir = tempfile::tempdir().unwrap();
    let app = router(AppState::open(dir.path()).await.unwrap());
    let (fid, screen, _) = file(&app).await;
    let uri = format!("/api/files/{fid}/export");
    let jobs: Vec<_> = (0..8)
        .map(|i| {
            let (app, uri, screen) = (app.clone(), uri.clone(), screen.clone());
            tokio::spawn(async move {
                post(&app, &uri, json!({"ids": [screen], "format": "png", "scale": 1 + i % 3})).await
            })
        })
        .collect();
    for (i, j) in jobs.into_iter().enumerate() {
        let (s, _, png) = j.await.unwrap();
        assert_eq!(s, StatusCode::OK);
        assert_eq!(Image::from_encoded(Data::new_copy(&png)).unwrap().width(), 100 * (1 + i as i32 % 3));
    }
}

#[tokio::test]
async fn a_read_only_project_still_exports_image_pdf_and_portable_design() {
    let temp = tempfile::tempdir().unwrap();
    let state = AppState::open(temp.path()).await.unwrap();
    let app = router(state.clone());
    let (fid, screen, _) = file(&app).await;
    let (snapshot, _) = state.ws.file_paths(&fid).await.unwrap();
    let folder = snapshot.parent().unwrap();
    let manifest = folder.join("vangogh.project.json");
    let before = std::fs::read(&manifest).unwrap();
    let bytes = std::fs::read(&snapshot).unwrap();
    let mode = folder.metadata().unwrap().permissions();
    let mut restricted = mode.clone();
    restricted.set_readonly(true);
    std::fs::set_permissions(folder, restricted).unwrap();
    let uri = format!("/api/files/{fid}/export");
    let (png_status, _, png) = post(&app, &uri, json!({"ids":[screen],"format":"png"})).await;
    let (pdf_status, _, pdf) = post(&app, &format!("{uri}/pdf"), json!({"ids":[screen]})).await;
    let (design_status, design) =
        crate::support::call_raw(&app, axum::http::Method::GET, &format!("{uri}/vangogh"), None).await;
    std::fs::set_permissions(folder, mode).unwrap();
    assert_eq!((png_status, pdf_status, design_status), (StatusCode::OK, StatusCode::OK, StatusCode::OK));
    assert!(png.starts_with(b"\x89PNG"));
    assert!(pdf.starts_with(b"%PDF"));
    assert!(vangogh_io::unbundle(std::str::from_utf8(&design).unwrap(), "Checkout").is_ok());
    assert_eq!(std::fs::read(manifest).unwrap(), before);
    assert_eq!(std::fs::read(snapshot).unwrap(), bytes);
}
