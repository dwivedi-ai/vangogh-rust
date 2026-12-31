//! Generated code over REST (`GET /api/files/:id/code`), for Inspect ▸ Code.

use serde_json::{Value, json};
use vangogh_server::{AppState, router};

async fn get(app: &axum::Router, uri: &str) -> (u16, Value) {
    use tower::ServiceExt;
    let req = axum::http::Request::builder().uri(uri).body(axum::body::Body::empty()).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let bytes = http_body_util::BodyExt::collect(res.into_body()).await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn layers_come_out_as_code_per_target() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let doc = state.hub.open(&f.id).await.unwrap();
    let s = state.hub.join(&doc).await.session;
    let markup = "<Screen name=\"Login\" device=\"phone\"><Text name=\"Title\" x=24 y=24 size=24>Welcome back</Text>\
                  <Frame name=\"Row\" layout=\"horizontal\" gap=12 y=80><Rect w=40 h=40/><Rect w=40 h=40/></Frame>\
                  <Text name=\"Note\" y=200 font=\"Nope Sans\">Fine print</Text></Screen>";
    state.hub.exec(&doc, s, "markup.apply", json!({ "markup": markup }), None).await.unwrap();
    let png = {
        use vangogh_render::skia_safe::{Color, EncodedImageFormat};
        let mut surface = vangogh_render::raster_surface((2, 1)).unwrap();
        surface.canvas().clear(Color::RED);
        surface.image_snapshot().encode(None, EncodedImageFormat::PNG, 100).unwrap().as_bytes().to_vec()
    };
    let hash = vangogh_server::blobs::put(&*state.storage.blobs, &p.id, &png).await.unwrap().hash;
    let place = json!({ "hash": hash, "width": 2, "height": 1, "parent": "1:1", "x": 24, "y": 140 });
    state.hub.exec(&doc, s, "image.place", place, None).await.unwrap();
    let app = router(state);
    let base = format!("/api/files/{}/code", f.id);

    let (status, v) = get(&app, &format!("{base}?node=1:1")).await;
    assert_eq!((status, v["target"].as_str()), (200, Some("react")), "{v}");
    let paths: Vec<&str> = v["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["Login.tsx", "Login.module.css", "fonts.css"]);
    let tsx = v["files"][0]["contents"].as_str().unwrap();
    assert!(tsx.contains("Welcome back") && tsx.contains("import \"./fonts.css\";"), "{tsx}");
    // The download carries the image (typed by its bytes) and the bundled font (open licence).
    let font = json!({ "kind": "font", "family": "Geist", "weight": 400, "italic": false });
    assert_eq!(
        v["assets"],
        json!([
            { "path": format!("assets/{hash}.png"), "source": { "kind": "image", "hash": hash } },
            { "path": "fonts/Geist-Variable.ttf", "source": font },
        ])
    );
    // Found next to the component: a bundler ships it from there.
    assert!(tsx.contains(&format!("src={{new URL(\"./assets/{hash}.png\", import.meta.url).href}}")), "{tsx}");
    assert!(v["files"][2]["contents"].as_str().unwrap().contains("font-weight: 100 900;"), "{v}");
    let (_, kt) = get(&app, &format!("{base}?node=1:1&target=compose")).await;
    let paths: Vec<&str> = kt["assets"].as_array().unwrap().iter().map(|a| a["path"].as_str().unwrap()).collect();
    let drawable = format!("res/drawable/image_{}.png", &hash[..12]);
    assert_eq!(paths, [drawable.as_str(), "res/font/geist_variable.ttf"]);
    assert!(kt["files"][0]["contents"].as_str().unwrap().contains("fontFamily = GeistFont"), "{kt}");
    let (_, html) = get(&app, &format!("{base}?node=1:1&target=html&nodeIds=true")).await;
    assert!(html["files"][0]["contents"].as_str().unwrap().contains("data-node-id=\"1:2\""), "{html}");
    // The document's auto layout comes out as a stack (the doc-model provider).
    let row = html["files"][0]["contents"].as_str().unwrap();
    assert!(row.contains("display: flex") && row.contains("gap: 12px"), "{row}");
    let (_, swift) = get(&app, &format!("{base}?node=1:1&target=swiftui")).await;
    assert!(
        swift["files"][0]["contents"].as_str().unwrap().contains("HStack(alignment: .top, spacing: 12)"),
        "{swift}"
    );
    assert!(swift["files"][0]["contents"].as_str().unwrap().contains("LoginView"));

    // A font the download can't include is named, with where to get it when known.
    let (_, missing) = get(&app, &format!("{base}?node=1:6&target=html")).await;
    let page = missing["files"][0]["contents"].as_str().unwrap();
    assert!(page.contains("/* Font \"Nope Sans\" is not included: it isn't installed on this computer. */"), "{page}");
    assert_eq!(missing["assets"], json!([]), "{missing}");

    assert_eq!(get(&app, &format!("{base}?node=1:1&target=cobol")).await.0, 400);
    assert_eq!(get(&app, &format!("{base}?node=0:1")).await.0, 400, "a page isn't a layer");
    assert_eq!(get(&app, &format!("{base}?node=9:9")).await.0, 404);
    assert_eq!(get(&app, &format!("{base}?node=x")).await.0, 400);
}
