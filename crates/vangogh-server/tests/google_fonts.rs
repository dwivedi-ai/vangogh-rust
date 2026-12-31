//! Google Fonts (CAT.1), against a local stand-in for Google's CSS API and font files.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tower::ServiceExt;
use vangogh_server::{AppState, router};

async fn call(app: &axum::Router, method: &str, uri: &str, body: Option<Value>) -> (u16, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    let req = req.body(body.map_or(Body::empty(), |b| Body::from(b.to_string()))).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn face(app: &axum::Router, suffix: &str) -> (u16, String, Vec<u8>) {
    get_bytes(app, &format!("/api/fonts/file?family=VG%20Runtime%20Alias{suffix}")).await
}

async fn get_bytes(app: &axum::Router, uri: &str) -> (u16, String, Vec<u8>) {
    let req = Request::get(uri).body(Body::empty()).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let cache = res.headers().get("cache-control").map_or("", |v| v.to_str().unwrap()).to_owned();
    (status, cache, res.into_body().collect().await.unwrap().to_bytes().to_vec())
}

/// Serves `/css2` (two faces of the asked family) and `/f/<name>.ttf` (a real font file).
async fn fake_google(broken: Arc<AtomicBool>) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let font: &'static [u8] = include_bytes!("../../vangogh-render/fonts/Geist-Variable.ttf");
    let files = base.clone();
    let app = axum::Router::new()
        .route(
            "/css2",
            axum::routing::get(move || {
                let files = files.clone();
                async move {
                    format!(
                        "@font-face {{\n  font-family: 'Inter';\n  font-style: normal;\n  font-weight: 400;\n  src: url({files}/f/regular.ttf) format('truetype');\n}}\n\
                         @font-face {{\n  font-family: 'Inter';\n  font-style: italic;\n  font-weight: 700;\n  src: url({files}/f/bold-italic.ttf) format('truetype');\n}}\n"
                    )
                }
            }),
        )
        .route("/f/{name}", axum::routing::get(move |axum::extract::Path(name): axum::extract::Path<String>| {
            let broken = broken.load(Ordering::Relaxed);
            async move {
                if !broken {
                    font
                } else if name == "regular.ttf" {
                    include_bytes!("../../../fixtures/ds/fonts/JetBrainsMono.ttf").as_slice()
                } else {
                    b"not a font".as_slice()
                }
            }
        }));
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("{base}/css2"), server)
}

#[tokio::test]
async fn a_google_family_downloads_and_becomes_usable() {
    let dir = tempfile::tempdir().unwrap();
    let fonts = tempfile::tempdir().unwrap();
    let broken = Arc::new(AtomicBool::new(true));
    let (css, server) = fake_google(broken.clone()).await;
    // SAFETY: this test binary has one test; nothing else reads the environment concurrently.
    unsafe {
        std::env::set_var("VANGOGH_FONTS_DIR", fonts.path());
        std::env::set_var("VANGOGH_GOOGLE_FONTS_CSS", css);
    }
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    // The catalog lists offline, most popular first.
    let (status, catalog) = call(&app, "GET", "/api/fonts/google", None).await;
    assert_eq!(status, 200);
    let inter = catalog["families"].as_array().unwrap().iter().find(|f| f["family"] == "Inter").unwrap().clone();
    assert_eq!(inter["installed"], false);
    let revision = call(&app, "GET", "/api/fonts", None).await.1["revision"].clone();
    // The first file is valid. A failure on the second must not install the first.
    let install = || call(&app, "POST", "/api/fonts/google/install", Some(json!({"family": "Inter"})));
    assert_eq!(install().await.0, 400);
    assert_eq!(call(&app, "GET", "/api/fonts", None).await.1["revision"], revision);
    assert!(!fonts.path().join("Inter/Inter-400.ttf").exists());
    // Installing: downloaded, registered, listed, served to the browser engine.
    broken.store(false, Ordering::Relaxed);
    let (status, done) = install().await;
    assert_eq!(status, 200, "{done}");
    assert_eq!(done["faces"], 2);
    assert_eq!(std::fs::read_dir(fonts.path().join("Inter")).unwrap().count(), 2);
    assert!(done["families"].as_array().unwrap().iter().any(|f| f["family"] == "Inter"));
    let (_, catalog) = call(&app, "GET", "/api/fonts/google", None).await;
    assert!(catalog["families"].as_array().unwrap().iter().any(|f| f["family"] == "Inter" && f["installed"] == true));
    // The fake provider serves Geist under a different family. Only the
    // registered aliases need their bytes added to the DOM text editor.
    for (family, managed) in [("Inter", "true"), ("iNtEr", "true"), ("Geist", "false")] {
        let req = Request::get(format!("/api/fonts/file?family={family}&weight=400")).body(Body::empty()).unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), 200, "{family}");
        assert_eq!(res.headers().get("x-font-managed").unwrap(), managed, "{family}");
    }
    let regular = fonts.path().join("Inter/Inter-400.ttf");
    let first = std::fs::read(&regular).unwrap();
    broken.store(true, Ordering::Relaxed);
    assert_eq!(install().await.0, 400);
    assert!(std::fs::read(&regular).unwrap() == first);
    assert_eq!(call(&app, "GET", "/api/fonts", None).await.1["revision"], done["revision"]);
    assert_eq!(std::fs::read_dir(fonts.path().join("Inter")).unwrap().count(), 2);

    rescan(&state, &app, fonts.path(), &done).await;
    // Not a Google family; Google unreachable.
    assert_eq!(call(&app, "POST", "/api/fonts/google/install", Some(json!({"family": "Nope Sans"}))).await.0, 404);
    server.abort();
    assert!(server.await.unwrap_err().is_cancelled());
    let (status, err) = call(&app, "POST", "/api/fonts/google/install", Some(json!({"family": "Roboto"}))).await;
    assert_eq!((status, err["error"]["code"].as_str()), (503, Some("offline")));
}

async fn rescan(state: &AppState, app: &axum::Router, fonts: &std::path::Path, done: &Value) {
    // Same registered family and style, different bytes. Reusing cached
    // descriptors or an append-only registry would keep serving the first file.
    assert_eq!(face(app, "").await.0, 404);
    assert_eq!(face(app, "&optional=true").await.0, 204);
    let alias = fonts.join("VG Runtime Alias");
    std::fs::create_dir(&alias).unwrap();
    let file = alias.join("regular.ttf");
    // Start with a missing family. Restore it immediately before Finish,
    // then replace its bytes again after both previews have been cached.
    let project = state.ws.create_project("Font tests", "").await.unwrap();
    let label = state.ws.create_file(&project.id, Some("Label")).await.unwrap().id;
    let base = format!("/api/files/{label}");
    let markup = r##"<Component name="Chip" layout="horizontal" w=hug h=hug fill="#fff"><Text font="VG Runtime Alias" size=20>iiiiiiiii</Text></Component>"##;
    let start = json!({"agent":{"name":"test"},"mode":"apply","prompt":"Draw a chip."});
    let (_, run) = call(app, "POST", &format!("{base}/runs"), Some(start)).await;
    let path = format!("{base}/runs/{}", run["runId"].as_str().unwrap());
    let input = json!({"calls":[{"name":"markup_apply","input":{"markup":markup,"parent":"0:1"}}]});
    let (_, result) = call(app, "POST", &format!("{path}/calls"), Some(input)).await;
    assert_eq!(result["results"][0]["ok"], true, "{result}");
    let mut previous = done["revision"].as_str().unwrap().to_owned();
    let mut card = None;
    for (i, bytes) in [
        include_bytes!("../../../fixtures/ds/fonts/JetBrainsMono.ttf").as_slice(),
        include_bytes!("../../vangogh-render/fonts/Geist-Variable.ttf").as_slice(),
    ]
    .into_iter()
    .enumerate()
    {
        std::fs::write(&file, bytes).unwrap();
        let (status, catalog) = call(app, "GET", "/api/fonts", None).await;
        assert_eq!(status, 200);
        let revision = catalog["revision"].as_str().unwrap();
        assert_ne!(revision, previous);
        let (status, cache, received) = face(app, &format!("&revision={revision}")).await;
        assert_eq!(status, 200);
        assert!(cache.contains("max-age"));
        assert!(received == bytes, "wrong face bytes");
        assert!(face(app, &format!("&revision={previous}")).await.1.contains("no-store"));
        if card.is_none() {
            let body = json!({"summary":"Added a chip."});
            let (_, receipt) = call(app, "POST", &format!("{path}/finish"), Some(body)).await;
            assert_eq!(receipt["run"]["status"], "awaitingReview", "{receipt}");
            assert_eq!(receipt["run"]["work"]["state"], "unverified");
            assert!(receipt["run"]["gate"].as_str().unwrap().contains("Fonts changed"));
            let doc = state.hub.open(&label).await.unwrap();
            let session = state.hub.join(&doc).await.session;
            let made = state.hub.exec(&doc, session, "markup.apply", json!({"markup":markup}), None).await.unwrap();
            let main = made.select.unwrap()[0];
            state.hub.snapshot(&doc).await.unwrap();
            let (_, preview) = call(app, "GET", &format!("{base}/library/preview"), None).await;
            let changes = &preview["changes"][0];
            let publish = json!({"description":"Chip","items":[{"key":main,"hash":changes["hash"]}]});
            let (status, result) = call(app, "POST", &format!("{base}/library/publish"), Some(publish)).await;
            assert_eq!(status, 200, "{result}");
            card = Some((main, state.ws.file_meta(&label).await.unwrap()));
        }
        let (main, initial) = card.as_ref().unwrap();
        let current = state.ws.file_meta(&label).await.unwrap();
        assert_eq!(initial.updated_at, current.updated_at);
        let first = i == 0;
        assert_eq!(initial.thumbnail_url == current.thumbnail_url, first);
        for url in [
            current.thumbnail_url.unwrap(),
            format!("{base}/thumbnail?node={main}"),
            format!("/api/libraries/{label}/thumbnail?node={main}&v=1-{revision}"),
        ] {
            let (status, _, png) = get_bytes(app, &url).await;
            assert_eq!(status, 200, "{url}");
            let image = vangogh_render::decode_image(&png).unwrap();
            assert_eq!(image.width() > 150, first, "{}px for {url}", image.width());
            assert!(get_bytes(app, &url).await.2 == png);
        }
        previous = revision.to_owned();
    }
    std::fs::remove_file(&file).unwrap();
    let (_, catalog) = call(app, "GET", "/api/fonts", None).await;
    assert_ne!(catalog["revision"], previous);
    assert!(!catalog["families"].as_array().unwrap().iter().any(|f| f["family"] == "VG Runtime Alias"));
    assert_eq!(face(app, "").await.0, 404);
}
