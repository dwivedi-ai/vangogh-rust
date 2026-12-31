//! `GET /api/fonts` and `POST /api/fonts/rescan` (UF1.3: fonts installed while vanGogh runs).

use serde_json::Value;
use vangogh_server::{AppState, router};

async fn call(app: &axum::Router, method: &str, uri: &str) -> (u16, Value) {
    use tower::ServiceExt;
    let req = axum::http::Request::builder().method(method).uri(uri).body(axum::body::Body::empty()).unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status().as_u16();
    let bytes = http_body_util::BodyExt::collect(res.into_body()).await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn the_font_list_can_be_rescanned_and_reaches_the_text_engine() {
    let dir = tempfile::tempdir().unwrap();
    let app = router(AppState::open(dir.path()).await.unwrap());
    let (status, listed) = call(&app, "GET", "/api/fonts").await;
    assert_eq!(status, 200);
    let families = listed["families"].as_array().unwrap();
    assert_eq!(families[0]["family"], "Geist", "the bundled font first");
    // Unchanged fonts: the same list again (the fingerprint matches; no rebuild).
    let generation = vangogh_render::fonts::generation();
    assert_eq!(call(&app, "GET", "/api/fonts").await.1, listed);
    assert_eq!(vangogh_render::fonts::generation(), generation, "nothing changed, nothing rebuilt");
    // A rescan rebuilds the list and tells text measurement and rendering to reload their fonts.
    let (status, rescanned) = call(&app, "POST", "/api/fonts/rescan").await;
    assert_eq!((status, rescanned["families"][0]["family"].as_str()), (200, Some("Geist")));
    assert!(vangogh_render::fonts::generation() > generation);
    assert_eq!(call(&app, "GET", "/api/fonts/rescan").await.0, 405);
}

/// UF1.2: text set in a system font whose stored size doesn't match today's fonts is measured
/// again once, when the file opens (a system change), so a later unrelated edit doesn't move it.
#[tokio::test]
async fn opening_a_file_measures_text_in_system_fonts_again() {
    let Some(family) = vangogh_render::fonts::system_fonts().find(|f| !f.bundled).map(|f| f.family) else {
        eprintln!("no system fonts here; skipped");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let p = state.ws.create_project("P", "").await.unwrap();
    let mut doc = vangogh_doc::Doc::new_with_page("Page 1");
    let reg = vangogh_commands::Registry::standard();
    let mut ids = vangogh_doc::IdGen::for_session(1, &doc);
    let page = doc.pages()[0].to_string();
    let markup = format!(
        "<Frame name=\"Row\" layout=\"horizontal\" gap=8><Text name=\"Sys\" font=\"{family}\" size=20>System font</Text></Frame><Frame name=\"Other\" y=200 layout=\"horizontal\"><Text name=\"Bundled\" size=20>Geist</Text></Frame>"
    );
    reg.exec(
        &mut doc,
        &mut ids,
        vangogh_doc::Actor::System,
        "markup.apply",
        serde_json::json!({"parent": page, "markup": markup}),
    )
    .unwrap();
    let mut document = doc.into_document();
    // As if both were measured with other fonts than this machine has now.
    let id_of = |d: &vangogh_schema::Document, name: &str| d.nodes.values().find(|n| n.name == name).unwrap().id;
    let (sys, bundled) = (id_of(&document, "Sys"), id_of(&document, "Bundled"));
    std::sync::Arc::make_mut(document.nodes.get_mut(&sys).unwrap()).size.w = 3.0;
    std::sync::Arc::make_mut(document.nodes.get_mut(&bundled).unwrap()).size.w = 3.0;
    let f = state.ws.create_file_from(&p.id, "Stale", &document).await.unwrap();

    let d = state.hub.open(&f.id).await.unwrap();
    let now = state.hub.document(&d).await;
    assert!(now.nodes[&sys].size.w > 20.0, "the system-font text is measured again: {:?}", now.nodes[&sys].size);
    assert_eq!(now.nodes[&bundled].size.w, 3.0, "the bundled font never changes: left as saved");
    // Opening again (already measured) changes nothing.
    assert_eq!(state.hub.remeasure_text(&[family]).await, 0, "nothing left to measure");
    assert_eq!(state.hub.document(&d).await, now, "and nothing changed");
}

/// P3.6b: the browser engine gets installed fonts from the server, face by face.
#[tokio::test]
async fn installed_faces_and_fallbacks_are_served_for_the_browser_engine() {
    let dir = tempfile::tempdir().unwrap();
    let app = router(AppState::open(dir.path()).await.unwrap());
    let raw = |uri: String| {
        let app = app.clone();
        async move {
            use tower::ServiceExt;
            let req = axum::http::Request::get(uri).body(axum::body::Body::empty()).unwrap();
            let res = app.oneshot(req).await.unwrap();
            let index = res.headers().get("x-font-index").map(|v| v.to_str().unwrap().to_string());
            let status = res.status().as_u16();
            (status, index, http_body_util::BodyExt::collect(res.into_body()).await.unwrap().to_bytes().to_vec())
        }
    };
    // Unknown families aren't substituted.
    assert_eq!(raw("/api/fonts/file?family=No%20Such%20Font%2041".into()).await.0, 404);
    let Some(family) = vangogh_render::fonts::system_fonts().find(|f| !f.bundled).map(|f| f.family) else {
        eprintln!("no system fonts here; skipped");
        return;
    };
    let uri = format!("/api/fonts/file?family={}&weight=400&italic=false", urlencode(&family));
    let (status, index, bytes) = raw(uri).await;
    assert_eq!(status, 200, "{family}");
    let index: u32 = index.expect("the face's index").parse().unwrap();
    // It's that family's font: the engine can register it.
    assert!(vangogh_render::fonts::face_from(&bytes, index).is_some_and(|f| f.family_name() == family));
    // Fallbacks: a family for each character other fonts lack, grouped.
    let (status, list) = call(&app, "GET", "/api/fonts/fallback?text=%D8%A8%D8%AA").await; // "بت"
    assert_eq!(status, 200);
    for f in list.as_array().unwrap() {
        assert!(f["family"].as_str().is_some_and(|s| !s.is_empty()) && f["weight"].as_u64().is_some());
        assert!(f["text"].as_str().unwrap().chars().all(|c| "بت".contains(c)), "{f}");
    }
}

fn urlencode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Fix 3: a download includes a font file only when its licence lets anyone share it, and
/// names the others (here: one that isn't installed).
#[tokio::test]
async fn downloads_include_the_fonts_their_licence_lets_them_share() {
    let dir = tempfile::tempdir().unwrap();
    let app = router(AppState::open(dir.path()).await.unwrap());
    let faces = serde_json::json!({ "faces": [
        { "family": "Geist", "weight": 400, "italic": false },
        { "family": "Geist", "weight": 700, "italic": false },
        { "family": "Nope Sans", "weight": 400, "italic": false },
    ]});
    let (status, v) = crate::support::json_request(&app, "POST", "/api/fonts/shareable", Some(faces)).await;
    assert_eq!(status, 200, "{v}");
    // Geist is one variable file for every weight: listed once, with its weight range.
    assert_eq!(
        v["files"],
        serde_json::json!([{
            "file": { "family": "Geist", "weight": [100, 900], "italic": false, "stem": "Geist-Variable", "ext": "ttf" },
            "face": { "family": "Geist", "weight": 400, "italic": false },
        }])
    );
    assert_eq!(
        v["notices"],
        serde_json::json!([{ "family": "Nope Sans", "reason": "it isn't installed on this computer" }])
    );
    let many: Vec<Value> =
        (0..257).map(|w| serde_json::json!({ "family": "Geist", "weight": w + 1, "italic": false })).collect();
    let (status, _) =
        crate::support::json_request(&app, "POST", "/api/fonts/shareable", Some(serde_json::json!({ "faces": many })))
            .await;
    assert_eq!(status, 400);
}
