//! File thumbnails (TODO P1.7.3): rendered on request from the saved file, small, and cached
//! until the file is saved again.

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use vangogh_server::{AppState, router};

/// (status, Cache-Control, body)
async fn get(app: &axum::Router, uri: &str) -> (u16, String, Vec<u8>) {
    let res = app.clone().oneshot(Request::builder().uri(uri).body(Body::empty()).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    let cache = res.headers().get("cache-control").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
    (status, cache, res.into_body().collect().await.unwrap().to_bytes().to_vec())
}

/// Width and height from a PNG's header.
fn png_size(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[1..4], b"PNG");
    let word = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    (word(16), word(20))
}

#[tokio::test]
async fn thumbnails_show_the_first_screen_and_follow_saves() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("P", "").await.unwrap();
    let f = state.ws.create_file(&p.id, Some("Home")).await.unwrap();
    let url = format!("/api/files/{}/thumbnail", f.id);
    assert!(f.thumbnail_url.is_none(), "a new, empty file has no thumbnail to ask for");
    let (status, _, body) = get(&app, &url).await;
    assert_eq!((status, body.len()), (204, 0), "an empty page shows nothing (not an error)");

    let doc = state.hub.open(&f.id).await.unwrap();
    let s = state.hub.join(&doc).await.session;
    let markup = "<Screen name=\"Home\" device=\"phone\" fill=\"#FFFFFF\"><Rect name=\"Hero\" x=24 y=80 w=345 h=200 fill=\"#1473E6\"/></Screen><Rect name=\"Note\" x=900 y=0 w=50 h=50 fill=\"#F5A623\"/>";
    state.hub.exec(&doc, s, "markup.apply", json!({ "markup": markup }), None).await.unwrap();
    state.hub.snapshot(&doc).await.unwrap();
    let meta = async || serde_json::to_value(state.ws.file_meta(&f.id).await.unwrap()).unwrap();
    let listed: Value = meta().await;
    let thumb_url = listed["thumbnailUrl"].as_str().unwrap().to_string();
    assert!(thumb_url.starts_with(&format!("{url}?v=")), "{thumb_url}");

    // The phone screen (393×852) fitted into 480×360; the loose layer beside it isn't in it.
    let (status, cache, png) = get(&app, &thumb_url).await;
    assert_eq!((status, cache.as_str()), (200, "private, max-age=31536000, immutable"));
    let (w, h) = png_size(&png);
    assert_eq!(h, 360);
    assert!((165..=167).contains(&w), "{w}×{h}");
    let cached = state.ws.thumb_path(&f.id).await.unwrap();
    assert_eq!(std::fs::read(&cached).unwrap(), png, "kept in .vangogh/thumbs");
    assert_eq!(get(&app, &url).await.2, png, "served from the cache while the file is unchanged");

    // A save makes it stale (and gives the card a new URL); the next request renders again.
    tokio::time::sleep(std::time::Duration::from_millis(20)).await; // a newer file time
    state.hub.exec(&doc, s, "node.setFill", json!({ "ids": ["1:2"], "color": "#D7373F" }), None).await.unwrap();
    state.hub.snapshot(&doc).await.unwrap();
    let again = meta().await;
    assert_ne!(again["thumbnailUrl"], thumb_url, "a new version, a new URL");
    let (_, cache, repainted) = get(&app, again["thumbnailUrl"].as_str().unwrap()).await;
    assert_ne!(repainted, png);
    assert_eq!(png_size(&repainted), (w, h));
    assert_eq!(get(&app, &url).await.1, "private, no-cache", "without a version it may change");
    assert_eq!(cache, "private, max-age=31536000, immutable");
    assert_eq!(get(&app, "/api/files/nope/thumbnail").await.0, 404);

    // P1.7.3b: one layer's thumbnail (the Screens overview): the loose note alone, 50×50 at 2×.
    let note = format!("{url}?node=1:3&v=1");
    let (status, cache, png) = get(&app, &note).await;
    assert_eq!((status, cache.as_str()), (200, "private, max-age=31536000, immutable"));
    assert_eq!(png_size(&png), (100, 100));
    let kept = state.ws.thumb_path(&f.id).await.unwrap().with_file_name(format!("{}-1_3.png", f.id));
    assert_eq!(std::fs::read(kept).unwrap(), png, "cached next to the file's");
    assert_eq!(get(&app, &format!("{url}?node=9:9")).await.0, 404, "a layer that isn't there");
    assert_eq!(get(&app, &format!("{url}?node=0:1")).await.0, 404, "a page isn't a layer");

    // ?live=true: the open document as it is now, before any save (the swap preview, Assets).
    state.hub.exec(&doc, s, "node.resize", json!({ "ids": ["1:3"], "w": 80 }), None).await.unwrap();
    let (status, _, png) = get(&app, &format!("{url}?node=1:3&live=true&v=2")).await;
    assert_eq!(status, 200, "{}", String::from_utf8_lossy(&png));
    assert_eq!(png_size(&png), (160, 100), "the unsaved width");
    assert_eq!(png_size(&get(&app, &format!("{url}?node=1:3")).await.2), (100, 100), "the saved picture is untouched");
}
