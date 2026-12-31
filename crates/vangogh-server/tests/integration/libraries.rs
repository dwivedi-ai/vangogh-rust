//! Local libraries (PLAN 5.9, D31): publish a file's components as a version, list the
//! workspace's libraries, insert a component in a file of another project, edit and republish,
//! see per-item updates, take them in one undo step (and undo it), and the consumer keeps
//! rendering once the library is gone.

use crate::support;
use serde_json::{Value, json};
use support::json_request as call;
use vangogh_server::{AppState, router};

/// The changes `keys` (all: none given) as the publish preview `pv` lists them: what a person
/// reviewed and chose.
fn reviewed(pv: &Value, keys: Option<&[&str]>) -> Value {
    let list = pv["changes"].as_array().unwrap().iter();
    let chosen = list.filter(|c| keys.is_none_or(|k| k.contains(&c["key"].as_str().unwrap())));
    chosen.map(|c| json!({"key": c["key"], "hash": c["hash"]})).collect()
}

/// Publish the changes `keys` (all: none given) of `file`'s library as its preview lists them now.
async fn publish(app: &axum::Router, file: &str, description: &str, keys: Option<&[&str]>) -> (u16, Value) {
    let (_, pv) = call(app, "GET", &format!("/api/files/{file}/library/preview"), None).await;
    let body = json!({"description": description, "items": reviewed(&pv, keys)});
    call(app, "POST", &format!("/api/files/{file}/library/publish"), Some(body)).await
}

fn fill(doc: &vangogh_schema::Document, id: &str) -> String {
    let n = doc.nodes.get(&id.parse().unwrap()).unwrap();
    match &n.fills[0] {
        vangogh_schema::Paint::Solid { color, .. } => color.to_hex(),
        p => panic!("{p:?}"),
    }
}

#[tokio::test]
async fn publish_consume_update_and_undo_across_projects() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let lp = state.ws.create_project("Design system", "").await.unwrap();
    let lib = state.ws.create_file(&lp.id, Some("DS")).await.unwrap();
    let ap = state.ws.create_project("App", "").await.unwrap();
    let appf = state.ws.create_file(&ap.id, Some("Screens")).await.unwrap();

    // The library: a Button component.
    let dl = state.hub.open(&lib.id).await.unwrap();
    let sl = state.hub.join(&dl).await.session;
    let made = state
        .hub
        .exec(&dl, sl, "markup.apply", json!({"markup": r##"<Frame name="Button" layout="horizontal" padding="8 16" fill="#1473E6"><Text>Save</Text></Frame>"##}), None)
        .await
        .unwrap();
    let frame = made.select.unwrap()[0];
    let main =
        state.hub.exec(&dl, sl, "component.create", json!({"ids": [frame]}), None).await.unwrap().select.unwrap()[0];

    let (st, e) = call(&app, "GET", &format!("/api/files/{}/library/updates", appf.id), None).await;
    assert_eq!((st, e), (200, json!([])));
    let (st, p) = publish(&app, &lib.id, "v1", None).await;
    assert_eq!((st, p["version"].clone(), p["items"].clone()), (200, json!(1), json!(1)), "{p}");
    let (_, libs) = call(&app, "GET", "/api/libraries", None).await;
    assert_eq!(libs.as_array().unwrap().len(), 1, "{libs}");
    assert_eq!((libs[0]["fileName"].clone(), libs[0]["projectName"].clone()), (json!("DS"), json!("Design system")));
    let key = libs[0]["items"][0]["key"].as_str().unwrap().to_string();
    assert_eq!(key, main.to_string());
    // Its picture, for the Assets panel of files that enable it.
    let res = {
        use tower::ServiceExt;
        let uri = format!("/api/libraries/{}/thumbnail?node={key}&v=1", lib.id);
        app.clone().oneshot(axum::http::Request::get(uri).body(axum::body::Body::empty()).unwrap()).await.unwrap()
    };
    assert_eq!(res.status(), 200);
    assert_eq!(res.headers()["content-type"], "image/png");
    let (st, _) = call(&app, "GET", &format!("/api/libraries/{}/thumbnail?node=9:99", lib.id), None).await;
    assert_eq!(st, 404);

    // The app (another project) enables it and places a Button.
    let da = state.hub.open(&appf.id).await.unwrap();
    let sa = state.hub.join(&da).await.session;
    state.hub.exec(&da, sa, "library.enable", json!({"file": lib.id, "name": "DS"}), None).await.unwrap();
    let (st, defs) = call(&app, "GET", &format!("/api/libraries/{}/definitions?keys={key}", lib.id), None).await;
    assert_eq!((st, defs["version"].clone()), (200, json!("1")), "{defs}");
    let args = json!({"component": key, "x": 0, "y": 0, "from": defs});
    let inst = state.hub.exec(&da, sa, "instance.create", args, None).await.unwrap().select.unwrap()[0].to_string();
    let doc = state.hub.document(&da).await;
    assert_eq!(fill(&doc, &inst), "#1473E6");

    // The library changes and publishes v2: the app sees the Button changed, takes it, undoes it.
    state.hub.exec(&dl, sl, "node.setFill", json!({"ids": [main], "color": "#00AA00"}), None).await.unwrap();
    let (_, p2) = publish(&app, &lib.id, "", None).await;
    assert_eq!(p2["version"], json!(2));
    let (st, ups) = call(&app, "GET", &format!("/api/files/{}/library/updates", appf.id), None).await;
    assert_eq!(st, 200);
    assert_eq!(ups.as_array().unwrap().len(), 1, "{ups}");
    assert_eq!((ups[0]["version"].clone(), ups[0]["items"][0]["key"].clone()), (json!(2), json!(key)));
    assert_eq!(ups[0]["items"][0]["change"], json!("changed"));
    let (st, done) = call(
        &app,
        "POST",
        &format!("/api/files/{}/library/update", appf.id),
        Some(json!({"session": sa, "updates": [{"file": lib.id}]})),
    )
    .await;
    assert_eq!((st, done["canUndo"].clone()), (200, json!(true)), "{done}");
    assert_eq!(fill(&state.hub.document(&da).await, &inst), "#00AA00");
    let (_, ups) = call(&app, "GET", &format!("/api/files/{}/library/updates", appf.id), None).await;
    assert_eq!(ups, json!([]));
    state.hub.undo_redo_with(&da, sa, false, None).await.unwrap();
    assert_eq!(fill(&state.hub.document(&da).await, &inst), "#1473E6", "one undo takes the update back");
    let (_, ups) = call(&app, "GET", &format!("/api/files/{}/library/updates", appf.id), None).await;
    assert_eq!(ups.as_array().unwrap().len(), 1);

    // Offline: the library file goes; the app still has (and renders) its Button.
    state.ws.trash_file(&lib.id).await.unwrap();
    let (st, ups) = call(&app, "GET", &format!("/api/files/{}/library/updates", appf.id), None).await;
    assert_eq!((st, ups), (200, json!([])));
    let doc = vangogh_doc::Doc::from_document(state.hub.document(&da).await).unwrap();
    doc.check_instances().unwrap();
    let png = vangogh_render::render(&doc, &[inst.parse().unwrap()], 1.0, vangogh_render::ImageFormat::Png).unwrap();
    assert!(png.len() > 100);

    // A copy into another file: what the layers use comes along.
    let (st, closure) =
        call(&app, "POST", &format!("/api/files/{}/definitions", appf.id), Some(json!({"ids": [inst]}))).await;
    assert_eq!((st, closure["file"].clone()), (200, json!(appf.id)));
    assert!(closure["definitions"].as_array().unwrap().iter().any(|n| n["kind"] == "component"), "{closure}");
}

/// A file with components made from markup; returns the session and the mains' ids, in order.
async fn components(state: &AppState, file: &str, markups: &[&str]) -> (u32, Vec<String>) {
    let d = state.hub.open(file).await.unwrap();
    let s = state.hub.join(&d).await.session;
    let mut out = vec![];
    for m in markups {
        let made = state.hub.exec(&d, s, "markup.apply", json!({ "markup": m }), None).await.unwrap();
        let frame = made.select.unwrap()[0];
        let main =
            state.hub.exec(&d, s, "component.create", json!({"ids": [frame]}), None).await.unwrap().select.unwrap()[0];
        out.push(main.to_string());
    }
    (s, out)
}

fn changes(preview: &Value) -> Vec<(String, String)> {
    preview["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap().to_string(), c["change"].as_str().unwrap().to_string()))
        .collect()
}

#[tokio::test]
async fn publish_preview_lists_changes_hides_dot_names_and_publishes_chosen_items() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("DS", "").await.unwrap();
    let lib = state.ws.create_file(&p.id, Some("DS")).await.unwrap();
    let preview = format!("/api/files/{}/library/preview", lib.id);
    let publish_url = format!("/api/files/{}/library/publish", lib.id);

    // Nothing of its own: nothing to publish, and why.
    let (st, pv) = call(&app, "GET", &preview, None).await;
    assert_eq!((st, pv["changes"].clone(), pv["published"].clone()), (200, json!([]), Value::Null));
    assert!(pv["reason"].as_str().unwrap().contains("no components"), "{pv}");
    let (st, e) = publish(&app, &lib.id, "", None).await;
    assert_eq!((st, e["error"]["code"].clone()), (400, json!("nothing_to_publish")));

    // Only a hidden component: hidden, with its reason.
    let (s, _) = components(&state, &lib.id, &[r##"<Frame name=".Base" w=10 h=10 fill="#000000"/>"##]).await;
    let (_, pv) = call(&app, "GET", &preview, None).await;
    assert_eq!(pv["hidden"][0]["name"], json!(".Base"), "{pv}");
    assert!(pv["reason"].as_str().unwrap().contains("hidden"), "{pv}");

    // Two components: both added; the hidden one stays out.
    let (_, ids) = components(
        &state,
        &lib.id,
        &[
            r##"<Frame name="Button" w=80 h=30 fill="#1473E6"/>"##,
            r##"<Frame name="Card" w=200 h=100 fill="#FFFFFF"/>"##,
        ],
    )
    .await;
    let (button, card) = (ids[0].clone(), ids[1].clone());
    let (_, pv) = call(&app, "GET", &preview, None).await;
    assert_eq!(changes(&pv), [("Button".to_string(), "added".to_string()), ("Card".into(), "added".into())]);
    assert_eq!(pv["reason"], Value::Null);
    // Choose only Button: Card stays unpublished.
    let (st, r) = publish(&app, &lib.id, "First", Some(&[button.as_str()])).await;
    assert_eq!(
        (st, r["version"].clone(), r["items"].clone(), r["published"].clone()),
        (200, json!(1), json!(1), json!(1)),
        "{r}"
    );
    let (_, libs) = call(&app, "GET", "/api/libraries", None).await;
    assert_eq!(libs[0]["items"].as_array().unwrap().len(), 1);
    assert_eq!(libs[0]["description"], json!("First"));
    let (_, pv) = call(&app, "GET", &preview, None).await;
    assert_eq!(
        (changes(&pv), pv["published"].clone(), pv["unchanged"].clone()),
        (vec![("Card".to_string(), "added".to_string())], json!(1), json!(1))
    );
    let (st, e) = call(&app, "POST", &publish_url, Some(json!({"items": [{"key": "9:99", "hash": "0"}]}))).await;
    assert_eq!((st, e["error"]["code"].clone()), (409, json!("changed_since_preview")), "a key that isn't a change");
    let (st, _) = call(&app, "POST", &publish_url, Some(json!({"items": []}))).await;
    assert_eq!(st, 400, "nothing chosen");
    let (st, _) = call(&app, "POST", &publish_url, Some(json!({}))).await;
    assert!(st == 400 || st == 422, "the changes are always listed: {st}");

    // Publish Card; then change Button, delete Card: modified + removed. Publishing only the
    // removal keeps Button as it was published (its consumers see no update).
    publish(&app, &lib.id, "", None).await;
    let d = state.hub.open(&lib.id).await.unwrap();
    state.hub.exec(&d, s, "node.setFill", json!({"ids": [button], "color": "#00AA00"}), None).await.unwrap();
    state.hub.exec(&d, s, "node.delete", json!({"ids": [card]}), None).await.unwrap();
    let (_, pv) = call(&app, "GET", &preview, None).await;
    assert_eq!(changes(&pv), [("Button".to_string(), "changed".to_string()), ("Card".into(), "removed".into())]);
    let (st, r) = publish(&app, &lib.id, "", Some(&[card.as_str()])).await;
    assert_eq!((st, r["version"].clone(), r["items"].clone()), (200, json!(3), json!(1)), "{r}");
    let (_, pv) = call(&app, "GET", &preview, None).await;
    assert_eq!(changes(&pv), [("Button".to_string(), "changed".to_string())], "Button's change is still unpublished");
    let (_, defs) = call(&app, "GET", &format!("/api/libraries/{}/definitions?keys={button}", lib.id), None).await;
    let main = defs["definitions"].as_array().unwrap().iter().find(|n| n["id"] == json!(button)).unwrap().clone();
    let blue = main["fills"][0]["color"]["b"].as_f64().unwrap();
    assert!(blue > 0.8, "v3 has Button as v1 published it: {main}");

    // Unchanged since: nothing to publish, and the reason names the version.
    publish(&app, &lib.id, "", None).await;
    let (_, pv) = call(&app, "GET", &preview, None).await;
    assert_eq!(pv["reason"], json!("No changes since version 4."));

    // A chosen change brings the changes it uses: Button now nests a new component, Icon.
    let (_, ids) = components(&state, &lib.id, &[r##"<Frame name="Icon" w=16 h=16 fill="#333333"/>"##]).await;
    let icon = ids[0].clone();
    let inst = state
        .hub
        .exec(&d, s, "instance.create", json!({"component": icon, "parent": button, "x": 0, "y": 0}), None)
        .await
        .unwrap();
    assert!(inst.select.is_some());
    let (_, pv) = call(&app, "GET", &preview, None).await;
    let b = pv["changes"].as_array().unwrap().iter().find(|c| c["key"] == json!(button)).unwrap().clone();
    assert_eq!(b["requires"], json!([icon]), "{pv}");
    let (st, e) = publish(&app, &lib.id, "", Some(&[button.as_str()])).await;
    assert_eq!((st, e["error"]["code"].clone()), (409, json!("changed_since_preview")), "Icon goes with it: {e}");
    let (st, r) = publish(&app, &lib.id, "", Some(&[button.as_str(), icon.as_str()])).await;
    assert_eq!((st, r["published"].clone()), (200, json!(2)), "{r}");
}

/// Review fix #1: publishing one change leaves an unchanged item as published, with what it used
/// there — here Card is unchanged but binds a variable whose (described) change isn't chosen. (It was rebuilt
/// from the file, pulled the variable's new value in, and the publish was refused.)
#[tokio::test]
async fn an_unchanged_item_keeps_what_it_used_as_published() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("DS", "").await.unwrap();
    let lib = state.ws.create_file(&p.id, Some("DS")).await.unwrap();
    let (s, ids) = components(
        &state,
        &lib.id,
        &[
            r##"<Frame name="Card" w=80 h=30 fill="#1473E6"/>"##,
            r##"<Frame name="Button" x=100 w=80 h=30 fill="#000000"/>"##,
        ],
    )
    .await;
    let (card, button) = (ids[0].clone(), ids[1].clone());
    let d = state.hub.open(&lib.id).await.unwrap();
    let exec = |name: &'static str, args: Value| {
        let (state, d) = (state.clone(), d.clone());
        async move { state.hub.exec(&d, s, name, args, None).await.unwrap().select.unwrap_or_default() }
    };
    let col = exec("variable.createCollection", json!({"name": "Theme"})).await[0].to_string();
    let bg = exec("variable.create", json!({"collection": col, "name": "bg", "type": "color", "value": "#111111"}))
        .await[0]
        .to_string();
    exec("variable.bind", json!({"ids": [card], "path": "fills.0.color", "variable": bg})).await;
    assert_eq!(publish(&app, &lib.id, "v1", None).await.0, 200);
    let defs_of = |key: String| {
        let (app, file) = (app.clone(), lib.id.clone());
        async move {
            let (_, defs) = call(&app, "GET", &format!("/api/libraries/{file}/definitions?keys={key}"), None).await;
            defs["definitions"].as_array().unwrap().clone()
        }
    };
    let bg_v1 = defs_of(card.clone()).await.into_iter().find(|n| n["id"] == json!(bg)).unwrap();

    // A change of bg that Card's layers don't show (they would take a new value along).
    exec("variable.setDescription", json!({"id": bg, "description": "Card backgrounds"})).await;
    exec("node.setFill", json!({"ids": [button], "color": "#00AA00"})).await;
    let (_, pv) = call(&app, "GET", &format!("/api/files/{}/library/preview", lib.id), None).await;
    assert_eq!(changes(&pv), [("Button".to_string(), "changed".to_string()), ("bg".into(), "changed".into())]);
    let (st, r) = publish(&app, &lib.id, "Button only", Some(&[button.as_str()])).await;
    assert_eq!((st, r["published"].clone()), (200, json!(1)), "{r}");
    let card_v2 = defs_of(card).await;
    assert_eq!(card_v2.iter().find(|n| n["id"] == json!(bg)).unwrap(), &bg_v1, "bg as v1 published it");
    let (_, pv) = call(&app, "GET", &format!("/api/files/{}/library/preview", lib.id), None).await;
    assert_eq!(changes(&pv), [("bg".to_string(), "changed".to_string())], "bg's change is still unpublished");
}

/// Review fix #7 (Decision Kit): a publish carries the changes as the person reviewed them. One
/// that changed after the preview refuses it ("review again"); a change made after the preview
/// and not listed is never published.
#[tokio::test]
async fn a_publish_is_what_was_reviewed() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("DS", "").await.unwrap();
    let lib = state.ws.create_file(&p.id, Some("DS")).await.unwrap();
    let (s, ids) = components(&state, &lib.id, &[r##"<Frame name="Button" w=80 h=30 fill="#1473E6"/>"##]).await;
    let d = state.hub.open(&lib.id).await.unwrap();
    let url = format!("/api/files/{}/library/publish", lib.id);
    let (_, pv) = call(&app, "GET", &format!("/api/files/{}/library/preview", lib.id), None).await;
    let seen = reviewed(&pv, None);
    // Edited after the preview: refused, nothing published.
    state.hub.exec(&d, s, "node.setFill", json!({"ids": [ids[0]], "color": "#FF0000"}), None).await.unwrap();
    let (st, e) = call(&app, "POST", &url, Some(json!({"items": seen}))).await;
    assert_eq!((st, e["error"]["code"].clone()), (409, json!("changed_since_preview")), "{e}");
    assert!(e["error"]["message"].as_str().unwrap().contains("“Button” changed since you looked"), "{e}");
    let (_, libs) = call(&app, "GET", "/api/libraries", None).await;
    assert_eq!(libs, json!([]));
    // Reviewed again; then a new component comes in before Publish: only Button is published.
    let (_, pv) = call(&app, "GET", &format!("/api/files/{}/library/preview", lib.id), None).await;
    let seen = reviewed(&pv, None);
    components(&state, &lib.id, &[r##"<Frame name="Card" x=200 w=80 h=30 fill="#FFFFFF"/>"##]).await;
    let (st, r) = call(&app, "POST", &url, Some(json!({"items": seen}))).await;
    assert_eq!((st, r["items"].clone()), (200, json!(1)), "{r}");
    let (_, pv) = call(&app, "GET", &format!("/api/files/{}/library/preview", lib.id), None).await;
    assert_eq!(changes(&pv), [("Card".to_string(), "added".to_string())]);
}

#[tokio::test]
async fn concurrent_publishes_get_distinct_versions() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("DS", "").await.unwrap();
    let lib = state.ws.create_file(&p.id, Some("DS")).await.unwrap();
    let (s, ids) = components(&state, &lib.id, &[r##"<Frame name="Button" w=80 h=30 fill="#1473E6"/>"##]).await;
    let (st, _) = publish(&app, &lib.id, "", None).await;
    assert_eq!(st, 200);
    let d = state.hub.open(&lib.id).await.unwrap();
    let mut versions = vec![];
    for round in 0..4 {
        let color = format!("#00{round}0{round}0");
        state.hub.exec(&d, s, "node.setFill", json!({"ids": [ids[0]], "color": color}), None).await.unwrap();
        let (a, b) = tokio::join!(publish(&app, &lib.id, "a", None), publish(&app, &lib.id, "b", None));
        // One publishes the change; the other finds nothing left to publish — never the same version twice.
        let ok: Vec<&Value> = [&a, &b].into_iter().filter(|r| r.0 == 200).map(|r| &r.1).collect();
        assert_eq!(ok.len(), 1, "{a:?} {b:?}");
        let other = if a.0 == 200 { &b } else { &a };
        assert_eq!(other.1["error"]["code"], json!("nothing_to_publish"), "{other:?}");
        versions.push(ok[0]["version"].as_u64().unwrap());
    }
    assert_eq!(versions, [2, 3, 4, 5]);
}

#[tokio::test]
async fn update_all_takes_several_libraries_in_one_undo_step() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("P", "").await.unwrap();
    let la = state.ws.create_file(&p.id, Some("A")).await.unwrap();
    let lb = state.ws.create_file(&p.id, Some("B")).await.unwrap();
    let appf = state.ws.create_file(&p.id, Some("App")).await.unwrap();
    let (sa, a) = components(&state, &la.id, &[r##"<Frame name="Button" w=80 h=30 fill="#1473E6"/>"##]).await;
    let (sb, b) = components(&state, &lb.id, &[r##"<Frame name="Card" w=80 h=30 fill="#1473E6"/>"##]).await;
    for f in [&la.id, &lb.id] {
        assert_eq!(publish(&app, f, "", None).await.0, 200);
    }
    let d = state.hub.open(&appf.id).await.unwrap();
    let s = state.hub.join(&d).await.session;
    let mut insts = vec![];
    for (f, key) in [(&la.id, &a[0]), (&lb.id, &b[0])] {
        let (_, defs) = call(&app, "GET", &format!("/api/libraries/{f}/definitions?keys={key}"), None).await;
        let args = json!({"component": key, "x": 0, "y": 0, "from": defs});
        insts.push(state.hub.exec(&d, s, "instance.create", args, None).await.unwrap().select.unwrap()[0].to_string());
    }
    for (f, sess, key) in [(&la.id, sa, &a[0]), (&lb.id, sb, &b[0])] {
        let lib = state.hub.open(f).await.unwrap();
        state.hub.exec(&lib, sess, "node.setFill", json!({"ids": [key], "color": "#00AA00"}), None).await.unwrap();
        assert_eq!(publish(&app, f, "", None).await.0, 200);
    }
    let (_, ups) = call(&app, "GET", &format!("/api/files/{}/library/updates", appf.id), None).await;
    assert_eq!(ups.as_array().unwrap().len(), 2);
    let updates = json!([{"file": la.id}, {"file": lb.id}]);
    let (st, r) = call(
        &app,
        "POST",
        &format!("/api/files/{}/library/update", appf.id),
        Some(json!({"session": s, "updates": updates})),
    )
    .await;
    assert_eq!((st, r["label"].clone()), (200, json!("Update library items")), "{r}");
    let doc = state.hub.document(&d).await;
    assert_eq!((fill(&doc, &insts[0]), fill(&doc, &insts[1])), ("#00AA00".into(), "#00AA00".into()));
    state.hub.undo_redo_with(&d, s, false, None).await.unwrap();
    let doc = state.hub.document(&d).await;
    assert_eq!((fill(&doc, &insts[0]), fill(&doc, &insts[1])), ("#1473E6".into(), "#1473E6".into()), "one undo");
    // Nothing left to take: no_op.
    let (st, _) = call(
        &app,
        "POST",
        &format!("/api/files/{}/library/update", appf.id),
        Some(json!({"session": s, "updates": []})),
    )
    .await;
    assert_eq!(st, 400);
}

/// What a file's socket heard: the types of the wire messages so far.
fn heard(events: &mut tokio::sync::broadcast::Receiver<std::sync::Arc<vangogh_server::docs::DocEvent>>) -> Vec<Value> {
    let mut out = vec![];
    while let Ok(e) = events.try_recv() {
        if let vangogh_server::docs::DocEvent::Message(m) = &*e {
            out.push(m.clone());
        }
    }
    out
}

/// A publish is pushed to the sockets of the library file and of every open file that enabled
/// it or keeps copies of its items — nothing polls for updates (5.X B).
#[tokio::test]
async fn a_publish_reaches_the_files_that_use_the_library() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("P", "").await.unwrap();
    let lib = state.ws.create_file(&p.id, Some("DS")).await.unwrap();
    let user = state.ws.create_file(&p.id, Some("Uses it")).await.unwrap();
    let other = state.ws.create_file(&p.id, Some("Doesn't")).await.unwrap();
    components(&state, &lib.id, &[r##"<Frame name="Button" w=80 h=32 fill="#1473E6"/>"##]).await;
    let open = async |f: &str| {
        let d = state.hub.open(f).await.unwrap();
        let j = state.hub.join(&d).await;
        (d, j.session, j.events)
    };
    let (_, _, mut lib_events) = open(&lib.id).await;
    let (du, su, mut user_events) = open(&user.id).await;
    let (_, _, mut other_events) = open(&other.id).await;
    state.hub.exec(&du, su, "library.enable", json!({"file": lib.id, "name": "DS"}), None).await.unwrap();
    heard(&mut user_events);

    let (st, p1) = publish(&app, &lib.id, "", None).await;
    assert_eq!(st, 200, "{p1}");
    let event = json!({"type": "library.published", "file": lib.id, "version": 1});
    assert!(heard(&mut user_events).contains(&event), "the file that enabled it hears it");
    assert!(heard(&mut lib_events).contains(&event), "so does the library's own file");
    assert!(!heard(&mut other_events).iter().any(|m| m["type"] == "library.published"), "nobody else");
}

/// The top-left pixel of a PNG (RGBA8, as vangogh-render writes them): row 0's first pixel reads
/// the same under every PNG filter, so inflating the image data is enough.
fn top_left(png: &[u8]) -> [u8; 4] {
    use std::io::Read;
    let (mut at, mut idat) = (8, vec![]);
    while at + 8 <= png.len() {
        let len = u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
        if &png[at + 4..at + 8] == b"IDAT" {
            idat.extend_from_slice(&png[at + 8..at + 8 + len]);
        }
        at += 12 + len;
    }
    let mut raw = [0u8; 5];
    flate2::read::ZlibDecoder::new(&idat[..]).read_exact(&mut raw).unwrap();
    [raw[1], raw[2], raw[3], raw[4]]
}

async fn get_bytes(app: &axum::Router, uri: &str) -> (u16, Vec<u8>) {
    use tower::ServiceExt;
    let res =
        app.clone().oneshot(axum::http::Request::get(uri).body(axum::body::Body::empty()).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    (status, http_body_util::BodyExt::collect(res.into_body()).await.unwrap().to_bytes().to_vec())
}

/// Library thumbnails are drawn on what the item sits on in the library (its board's fill, else
/// the page), like the file's own tiles; and a grid of them reads the published version once
/// (5.X B: it used to read and index the whole library per tile, 404s too).
#[tokio::test]
async fn library_thumbnails_sit_on_their_backdrop_and_read_the_version_once() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("P", "").await.unwrap();
    let lib = state.ws.create_file(&p.id, Some("DS")).await.unwrap();
    let d = state.hub.open(&lib.id).await.unwrap();
    let s = state.hub.join(&d).await.session;
    let board = r##"<Frame name="Board" w=200 h=200 fill="#202020"><Frame name="Card" x=20 y=20 w=80 h=40 radius=16 fill="#FFFFFF"/></Frame>"##;
    let made = state.hub.exec(&d, s, "markup.apply", json!({ "markup": board }), None).await.unwrap();
    let card = state.hub.document(&d).await.nodes.values().find(|n| n.name == "Card").unwrap().id;
    assert_eq!(state.hub.document(&d).await.nodes[&card].parent, Some(made.select.unwrap()[0]));
    let main =
        state.hub.exec(&d, s, "component.create", json!({"ids": [card]}), None).await.unwrap().select.unwrap()[0];
    // Many more, for a grid of tiles.
    let many: Vec<String> =
        (0..39).map(|i| format!(r##"<Frame name="C{i}" x={} y=300 w=40 h=40 fill="#336699"/>"##, i * 50)).collect();
    let (_, mains) = components(&state, &lib.id, &many.iter().map(String::as_str).collect::<Vec<_>>()).await;
    let (st, _) = publish(&app, &lib.id, "", None).await;
    assert_eq!(st, 200);

    let started = std::time::Instant::now();
    for m in mains.iter().chain([&main.to_string()]) {
        let (st, _) = get_bytes(&app, &format!("/api/libraries/{}/thumbnail?node={m}&v=1", lib.id)).await;
        assert_eq!(st, 200);
    }
    eprintln!("40 library thumbnails: {:?}", started.elapsed());

    let (_, png) = get_bytes(&app, &format!("/api/libraries/{}/thumbnail?node={main}&v=1", lib.id)).await;
    assert_eq!(top_left(&png), [0x20, 0x20, 0x20, 0xFF], "the rounded corner shows the board, not transparency");
}

/// Swap library over REST: the preview lists what the file has from the old library and its
/// match by name ("None found" when none); the swap is one undo step and names what stayed.
#[tokio::test]
async fn swap_library_previews_matches_and_swaps_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("P", "").await.unwrap();
    let old = state.ws.create_file(&p.id, Some("Old DS")).await.unwrap();
    let new = state.ws.create_file(&p.id, Some("New DS")).await.unwrap();
    let user = state.ws.create_file(&p.id, Some("App")).await.unwrap();
    let (_, old_mains) = components(
        &state,
        &old.id,
        &[
            r##"<Frame name="Button" w=80 h=32 fill="#1473E6"/>"##,
            r##"<Frame name="Badge" x=100 w=40 h=20 fill="#FF0000"/>"##,
        ],
    )
    .await;
    let (_, new_mains) = components(&state, &new.id, &[r##"<Frame name="Button" w=96 h=40 fill="#00AA00"/>"##]).await;
    for f in [&old.id, &new.id] {
        let (st, _) = publish(&app, f, "", None).await;
        assert_eq!(st, 200);
    }
    let d = state.hub.open(&user.id).await.unwrap();
    let s = state.hub.join(&d).await.session;
    state.hub.exec(&d, s, "library.enable", json!({"file": old.id, "name": "Old DS"}), None).await.unwrap();
    let mut instances = vec![];
    for (i, m) in old_mains.iter().enumerate() {
        let (_, defs) = call(&app, "GET", &format!("/api/libraries/{}/definitions?keys={m}", old.id), None).await;
        let args = json!({"component": m, "x": i * 200, "y": 0, "from": defs});
        instances.push(state.hub.exec(&d, s, "instance.create", args, None).await.unwrap().select.unwrap()[0]);
    }

    let uri = format!("/api/files/{}/library/swap?from={}&to={}", user.id, old.id, new.id);
    let (st, preview) = call(&app, "GET", &uri, None).await;
    assert_eq!((st, preview["version"].clone()), (200, json!(1)), "{preview}");
    let items: Vec<(String, Value)> = preview["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["name"].as_str().unwrap().into(), i["to"].clone()))
        .collect();
    assert!(items.contains(&("Button".into(), json!(new_mains[0]))), "{items:?}");
    assert!(items.contains(&("Badge".into(), Value::Null)), "Badge: none found: {items:?}");

    let body = json!({"session": s, "from": old.id, "to": new.id});
    let (st, out) = call(&app, "POST", &format!("/api/files/{}/library/swap", user.id), Some(body)).await;
    assert_eq!((st, out["canUndo"].clone()), (200, json!(true)), "{out}");
    assert_eq!(out["warnings"], json!(["None found: Badge"]));
    let doc = state.hub.document(&d).await;
    let main_of = |id: vangogh_schema::NodeId| doc.nodes[&id].instance.as_ref().unwrap().component_id;
    let lib_of = |id: vangogh_schema::NodeId| doc.nodes[&main_of(id)].library.as_ref().unwrap().file_key.clone();
    assert_eq!((lib_of(instances[0]), lib_of(instances[1])), (new.id.clone(), old.id.clone()));
    state.hub.undo_redo_with(&d, s, false, None).await.unwrap();
    let doc = state.hub.document(&d).await;
    let back = doc.nodes[&doc.nodes[&instances[0]].instance.as_ref().unwrap().component_id].library.clone().unwrap();
    assert_eq!(back.file_key, old.id, "one undo takes the swap back");
}

/// Review-4 fix #2: a collection whose modes changed publishes with all its variables — one
/// variable with the new modes can't sit beside others as published (with the old). The preview
/// says so; publishing only one is refused with that reason (it was a 500).
#[tokio::test]
async fn a_collection_whose_modes_changed_publishes_its_variables_together() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("DS", "").await.unwrap();
    let lib = state.ws.create_file(&p.id, Some("DS")).await.unwrap();
    let d = state.hub.open(&lib.id).await.unwrap();
    let s = state.hub.join(&d).await.session;
    let exec = |name: &'static str, args: Value| {
        let (state, d) = (state.clone(), d.clone());
        async move { state.hub.exec(&d, s, name, args, None).await.unwrap().select.unwrap_or_default() }
    };
    let col = exec("variable.createCollection", json!({"name": "Theme"})).await[0].to_string();
    let mut vars = vec![];
    for name in ["bg", "fg", "line"] {
        let args = json!({"collection": col, "name": name, "type": "color", "value": "#111111"});
        vars.push(exec("variable.create", args).await[0].to_string());
    }
    let (bg, fg, line) = (vars[0].clone(), vars[1].clone(), vars[2].clone());
    assert_eq!(publish(&app, &lib.id, "v1", None).await.0, 200);

    // line leaves the library (hidden), then a Dark mode: every variable has a new value.
    exec("node.rename", json!({"id": line, "name": "_line"})).await;
    exec("variable.addMode", json!({"collection": col, "name": "Dark"})).await;
    let (_, pv) = call(&app, "GET", &format!("/api/files/{}/library/preview", lib.id), None).await;
    let change = |key: &str| pv["changes"].as_array().unwrap().iter().find(|c| c["key"] == json!(key)).unwrap().clone();
    let b = change(&bg);
    let mut req: Vec<String> = serde_json::from_value(b["requires"].clone()).unwrap();
    req.sort();
    let mut want = vec![fg.clone(), line.clone()];
    want.sort();
    assert_eq!(req, want, "{pv}");
    assert_eq!(b["why"], json!(["Theme's modes changed, so its variables publish together."]), "{pv}");
    // Only bg: refused with the reason, nothing published.
    let (st, e) = publish(&app, &lib.id, "", Some(&[bg.as_str()])).await;
    assert_eq!((st, e["error"]["code"].clone()), (409, json!("changed_since_preview")), "{e}");
    assert!(e["error"]["message"].as_str().unwrap().contains("Theme's modes changed"), "{e}");
    // Together: published, each with a value per mode.
    let (st, r) = publish(&app, &lib.id, "", Some(&[bg.as_str(), fg.as_str(), line.as_str()])).await;
    assert_eq!((st, r["version"].clone()), (200, json!(2)), "{r}");
    let (_, defs) = call(&app, "GET", &format!("/api/libraries/{}/definitions?keys={bg},{fg}", lib.id), None).await;
    let vals = |id: &str| {
        let n = defs["definitions"].as_array().unwrap().iter().find(|n| n["id"] == json!(id)).unwrap().clone();
        n["variable"]["valuesByMode"].as_object().unwrap().len()
    };
    assert_eq!((vals(&bg), vals(&fg)), (2, 2), "{defs}");
}

/// Review-4 fix #7: a change that uses an item leaving the library (hidden now) requires that
/// removal — the preview names it (it was missing, and publishing the change alone was a 400
/// with no hint).
#[tokio::test]
async fn a_change_requires_a_removed_item_it_uses() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let p = state.ws.create_project("DS", "").await.unwrap();
    let lib = state.ws.create_file(&p.id, Some("DS")).await.unwrap();
    let (s, ids) = components(
        &state,
        &lib.id,
        &[
            r##"<Frame name="Icon" w=16 h=16 fill="#333333"/>"##,
            r##"<Frame name="Button" x=100 w=80 h=30 fill="#1473E6"/>"##,
        ],
    )
    .await;
    let (icon, button) = (ids[0].clone(), ids[1].clone());
    let d = state.hub.open(&lib.id).await.unwrap();
    state
        .hub
        .exec(&d, s, "instance.create", json!({"component": icon, "parent": button, "x": 0, "y": 0}), None)
        .await
        .unwrap();
    assert_eq!(publish(&app, &lib.id, "v1", None).await.0, 200);
    state.hub.exec(&d, s, "node.rename", json!({"id": icon, "name": ".Icon"}), None).await.unwrap();
    state.hub.exec(&d, s, "node.setFill", json!({"ids": [button], "color": "#00AA00"}), None).await.unwrap();
    let (_, pv) = call(&app, "GET", &format!("/api/files/{}/library/preview", lib.id), None).await;
    assert_eq!(changes(&pv), [("Button".to_string(), "changed".to_string()), ("Icon".into(), "removed".into())]);
    let b = pv["changes"].as_array().unwrap().iter().find(|c| c["key"] == json!(button)).unwrap().clone();
    assert_eq!(
        (b["requires"].clone(), b["why"].clone()),
        (json!([icon]), json!(["Uses Icon, so they publish together."])),
        "{pv}"
    );
    let (st, e) = publish(&app, &lib.id, "", Some(&[button.as_str()])).await;
    assert_eq!((st, e["error"]["code"].clone()), (409, json!("changed_since_preview")), "{e}");
    let (st, r) = publish(&app, &lib.id, "", None).await;
    assert_eq!((st, r["items"].clone()), (200, json!(1)), "Button published; Icon goes with it, not as an item: {r}");
}

#[tokio::test]
async fn published_image_revisions_follow_the_chosen_items_across_projects() {
    use crate::portable::swatch;
    use vangogh_render::skia_safe::Color;
    use vangogh_schema::Paint;

    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let source = state.ws.create_project("Design systems", "").await.unwrap();
    let kit = state.ws.create_file(&source.id, Some("Kit")).await.unwrap();
    let replacement = state.ws.create_file(&source.id, Some("Alternative")).await.unwrap();
    let destination = state.ws.create_project("App", "").await.unwrap();
    let user = state.ws.create_file(&destination.id, Some("Checkout")).await.unwrap();
    let (sl, mains) =
        components(&state, &kit.id, &[r#"<Frame name="Button" w=80 h=32/>"#, r#"<Frame name="Badge" w=40 h=20/>"#])
            .await;
    let lib = state.hub.open(&kit.id).await.unwrap();
    let button = &mains[0];
    let put = |color| state.storage.blobs.put(&source.id, swatch(color));
    let (red, blue, green) =
        (put(Color::RED).await.unwrap(), put(Color::BLUE).await.unwrap(), put(Color::GREEN).await.unwrap());
    let set = |id: &str, hash: &str| json!({"ids":[id],"list":"fills","paints":[Paint::image(hash, 2, 1)]});
    state.hub.exec(&lib, sl, "node.setPaints", set(button, &red), None).await.unwrap();
    state.hub.exec(&lib, sl, "node.setPaints", set(&mains[1], &blue), None).await.unwrap();
    assert_eq!(publish(&app, &kit.id, "red", None).await.0, 200);
    let url = format!("/api/libraries/{}/definitions?keys={button}", kit.id);
    let (_, defs) = call(&app, "GET", &url, None).await;

    // Source has green on disk and on the live design, but the selected version did not.
    state.hub.exec(&lib, sl, "node.setPaints", set(button, &green), None).await.unwrap();
    let d = state.hub.open(&user.id).await.unwrap();
    let session = state.hub.join(&d).await.session;
    state.hub.exec(&d, session, "library.enable", json!({"file": kit.id,"name":"Kit"}), None).await.unwrap();
    let mut forged = defs.clone();
    forged["definitions"][0]["fills"][0]["hash"] = json!(green);
    let err = state.hub.exec(&d, session, "library.import", forged, None).await.unwrap_err();
    assert_eq!(err.code, "not_found");
    assert!(state.storage.blobs.list(&destination.id).await.unwrap().is_empty());
    let args = json!({"component": button, "x":0, "y":0, "from":defs});
    let instance = state.hub.exec(&d, session, "instance.create", args, None).await.unwrap().select.unwrap()[0];
    let pins = state.ws.blobs_dir(&user.id).await.unwrap();
    assert_eq!(std::fs::read(pins.join(&red)).unwrap(), swatch(Color::RED));
    assert!(!pins.join(&blue).exists());
    assert!(!pins.join(&green).exists());

    assert_eq!(publish(&app, &kit.id, "green", None).await.0, 200);
    let body = json!({"session":session, "updates":[{"file":kit.id,"items":[button]}]});
    let url = format!("/api/files/{}/library/update", user.id);
    let (st, result) = call(&app, "POST", &url, Some(body)).await;
    assert_eq!(st, 200, "{result}");
    assert_eq!(std::fs::read(pins.join(&green)).unwrap(), swatch(Color::GREEN));
    assert_eq!(state.hub.document(&d).await.nodes[&instance].fills[0], Paint::image(&green, 2, 1));
    state.hub.undo_redo_with(&d, session, false, None).await.unwrap();
    assert_eq!(state.hub.document(&d).await.nodes[&instance].fills[0], Paint::image(&red, 2, 1));
    assert!(!pins.join(&blue).exists(), "other items do not move on update");

    let (sr, ids) = components(&state, &replacement.id, &[r#"<Frame name="Button" w=80 h=32/>"#]).await;
    let new = state.hub.open(&replacement.id).await.unwrap();
    state.hub.exec(&new, sr, "node.setPaints", set(&ids[0], &blue), None).await.unwrap();
    assert_eq!(publish(&app, &replacement.id, "blue", None).await.0, 200);
    let uri = format!("/api/files/{}/library/swap", user.id);
    let (st, _) = call(&app, "GET", &format!("{uri}?from={}&to={}", kit.id, replacement.id), None).await;
    assert_eq!(st, 200);
    assert!(!pins.join(&blue).exists(), "preview must not copy assets");
    let (st, result) =
        call(&app, "POST", &uri, Some(json!({"session":session, "from":kit.id, "to":replacement.id}))).await;
    assert_eq!(st, 200, "{result}");
    assert_eq!(std::fs::read(pins.join(&blue)).unwrap(), swatch(Color::BLUE));
    assert_eq!(state.hub.document(&d).await.nodes[&instance].fills[0], Paint::image(&blue, 2, 1));
    state.hub.undo_redo_with(&d, session, false, None).await.unwrap();
    assert_eq!(state.hub.document(&d).await.nodes[&instance].fills[0], Paint::image(&red, 2, 1));
}

#[tokio::test]
async fn publishing_does_not_create_versions_for_read_only_or_damaged_sources() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::open(dir.path()).await.unwrap();
    let app = router(state.clone());
    let project = state.ws.create_project("Controls", "").await.unwrap();
    let file = state.ws.create_file(&project.id, Some("Kit")).await.unwrap();
    let (session, ids) = components(&state, &file.id, &[r#"<Frame name="Button" w=80 h=32/>"#]).await;
    let doc = state.hub.open(&file.id).await.unwrap();
    let hash = "a".repeat(64);
    let paints = json!({"ids":[ids[0]],"list":"fills","paints":[vangogh_schema::Paint::image(&hash,2,1)]});
    state.hub.exec(&doc, session, "node.setPaints", paints, None).await.unwrap();
    state.hub.snapshot(&doc).await.unwrap();
    let path = state.ws.file_paths(&file.id).await.unwrap().0;
    let mode = path.metadata().unwrap().permissions();
    let mut limited = mode.clone();
    limited.set_readonly(true);
    std::fs::set_permissions(&path, limited).unwrap();
    let (st, e) = publish(&app, &file.id, "", None).await;
    assert_eq!((st, e["error"]["code"].clone()), (403, json!("read_only")));
    std::fs::set_permissions(&path, mode).unwrap();
    let (st, e) = publish(&app, &file.id, "", None).await;
    assert_eq!((st, e["error"]["code"].clone()), (409, json!("missing_revision")));
    let images = state.ws.blobs_dir(&file.id).await.unwrap();
    std::fs::create_dir_all(&images).unwrap();
    std::fs::write(images.join(&hash), b"damaged").unwrap();
    let (st, e) = publish(&app, &file.id, "", None).await;
    assert_eq!((st, e["error"]["code"].clone()), (409, json!("damaged_revision")));
    assert!(!state.ws.project_meta_dir(&project.id).await.unwrap().join("libraries").join(&file.id).exists());
}
