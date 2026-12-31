//! The engine's exports, natively: the same drawing on a CPU raster (`gl.rs`), read back with
//! `vangogh_read_pixels`.

use super::*;
use vangogh_schema::{Color as SColor, FractionalIndex, NodeKind, Paint as SPaint, Size};

#[test]
fn every_export_is_linked_into_the_browser_module() {
    // The browser module only exposes what build.rs lists (EXPORTED_FUNCTIONS).
    let listed = include_str!("../build.rs");
    let missing: Vec<&str> = include_str!("main.rs")
        .lines()
        .filter_map(|l| l.split("extern \"C\" fn ").nth(1)?.split('(').next())
        .filter(|name| !listed.contains(&format!("\"_{name}\"")))
        .collect();
    assert!(missing.is_empty(), "add to build.rs's exports: {missing:?}");
}

fn call_str(f: unsafe extern "C" fn(*const u8, usize) -> i32, s: &str) -> i32 {
    unsafe { f(s.as_ptr(), s.len()) }
}

fn last_error() -> String {
    unsafe { std::ffi::CStr::from_ptr(vangogh_last_error() as *const std::ffi::c_char) }.to_string_lossy().into_owned()
}

const RED: [u8; 4] = [255, 0, 0, 255];
const WHITE_BG: [u8; 4] = [255, 255, 255, 255];

/// A page (white) with a red 40×40 rectangle "1:1" at (20, 20) and a 100×100 clipping frame
/// "1:2" at (200, 0), loaded into this thread's engine on a 400×120 canvas at zoom 1.
fn setup() -> (NodeId, NodeId) {
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let mut bg = doc.get(page).unwrap().page.clone().unwrap();
    bg.background = Some(SColor::WHITE);
    let rect = |id: u32, kind: NodeKind, x: f64, w: f64, idx: FractionalIndex| {
        let mut n = Node::new(NodeId::new(1, id), kind, Some(page), idx, "n");
        n.transform = vangogh_geometry::Affine::translate(x, if id == 1 { 20.0 } else { 0.0 });
        n.size = Size::new(w, w);
        n
    };
    let mut r = rect(1, NodeKind::Rectangle, 20.0, 40.0, FractionalIndex::first());
    r.fills = vec![SPaint::solid(SColor::rgba(1.0, 0.0, 0.0, 1.0))];
    let mut f = rect(2, NodeKind::Frame, 200.0, 100.0, FractionalIndex::after(&FractionalIndex::first()));
    f.clips_content = true;
    let ops = vec![Op::set(page, "page", bg), Op::create(r), Op::create(f)];
    doc.apply(Transaction::new(ops, Actor::System, "t")).unwrap();
    load(&doc);
    (NodeId::new(1, 1), NodeId::new(1, 2))
}

/// Load `doc` into this thread's engine on a 400×120 canvas at zoom 1.
fn load(doc: &Doc) {
    let json = serde_json::to_string(doc.document()).unwrap();
    assert_eq!(vangogh_init_gl(400, 120, 1.0), 0, "{}", last_error());
    assert_eq!(call_str(vangogh_load, &json), 0, "{}", last_error());
    assert_eq!(vangogh_set_view(1.0, 0.0, 0.0), 0);
}

fn preview(ops: &serde_json::Value) {
    assert_eq!(call_str(vangogh_set_preview, &ops.to_string()), 0, "{}", last_error());
}

/// Show a suggestion made of `ops`, or add them to the one shown.
fn suggest(ops: serde_json::Value, more: bool) {
    let json = ops.to_string();
    assert_eq!(unsafe { vangogh_set_suggestion(json.as_ptr(), json.len(), more.into()) }, 0, "{}", last_error());
}

/// The suggestion's document.
fn suggested<T>(f: impl FnOnce(&Doc) -> T) -> T {
    ENGINE.with(|e| f(&e.borrow().suggestion.as_ref().expect("a suggestion").doc))
}

/// The preview's document, and how many transactions its document took to build since it was
/// copied from the loaded one: each one derives geometry across the whole document.
fn previewed<T>(f: impl FnOnce(&Doc, u64) -> T) -> T {
    ENGINE.with(|e| {
        let e = e.borrow();
        let p = &e.preview.as_ref().expect("a preview").doc;
        f(p, p.version() - e.doc.as_ref().unwrap().version())
    })
}

/// The pixel at device (x, y), drawn in full.
fn px(x: i32, y: i32) -> [u8; 4] {
    let p = vangogh_read_pixels(x, y, 1, 1);
    assert!(!p.is_null(), "{}", last_error());
    let s = unsafe { std::slice::from_raw_parts(p, 4) };
    [s[0], s[1], s[2], s[3]]
}

/// The pixel at (x, y) as the last `vangogh_frame` left it (no new frame).
fn shown(x: i32, y: i32) -> [u8; 4] {
    ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        let px = gl::read_rgba(e.gl.as_mut().unwrap().surface(), x, y, 1, 1).unwrap();
        [px[0], px[1], px[2], px[3]]
    })
}

#[test]
fn a_page_without_a_colour_shows_the_editor_canvas() {
    setup();
    let page = ENGINE.with(|e| e.borrow().page).unwrap();
    assert_eq!(vangogh_set_canvas_color(30, 30, 30), 0);
    assert_eq!(px(5, 5), WHITE_BG, "the page's own colour wins");
    let plain = serde_json::to_string(&vec![Op::set(page, "page", vangogh_schema::PageData::default())]).unwrap();
    assert_eq!(call_str(vangogh_apply, &plain), 0, "{}", last_error());
    assert_eq!(px(5, 5), [30, 30, 30, 255], "the theme's canvas, opaque");
    assert_eq!(px(250, 50), [30, 30, 30, 255], "an unfilled frame shows it too");
    assert_eq!(vangogh_set_canvas_color(247, 245, 240), 0);
    assert_eq!(px(5, 5), [247, 245, 240, 255], "a theme change redraws");
}

#[test]
fn loads_applies_and_previews() {
    let doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let json = serde_json::to_string(doc.document()).unwrap();
    assert_eq!(call_str(vangogh_load, &json), 0);
    let mut rect = Node::new(NodeId::new(1, 1), NodeKind::Rectangle, Some(page), FractionalIndex::first(), "R");
    rect.size = Size::new(10.0, 10.0);
    let ops = serde_json::to_string(&vec![Op::create(rect)]).unwrap();
    assert_eq!(call_str(vangogh_apply, &ops), 0);
    assert_eq!(call_str(vangogh_set_overrides, r#"{"1:1": {"opacity": 0.5}}"#), 0);
    ENGINE.with(|e| assert_eq!(e.borrow().overrides[&NodeId::new(1, 1)].opacity, 0.5));
    assert_eq!(call_str(vangogh_apply, "not json"), -1);
    assert!(last_error().starts_with("ops:"));
    // Image paints the engine hasn't been given are listed for the page to fetch.
    let hash = "ab".repeat(32);
    let fill = serde_json::to_value(vec![SPaint::image(hash.clone(), 2, 1)]).unwrap();
    let ops = serde_json::to_string(&vec![Op::set_json(NodeId::new(1, 1), "fills", fill)]).unwrap();
    assert_eq!(call_str(vangogh_apply, &ops), 0);
    let missing = unsafe { std::ffi::CStr::from_ptr(vangogh_missing_images() as *const std::ffi::c_char) };
    assert_eq!(missing.to_str().unwrap(), format!("[\"{hash}\"]"));
    let px = [255u8, 0, 0, 255, 0, 0, 255, 255];
    assert_eq!(unsafe { vangogh_put_image(hash.as_ptr(), hash.len(), 2, 1, px.as_ptr()) }, 0);
    let missing = unsafe { std::ffi::CStr::from_ptr(vangogh_missing_images() as *const std::ffi::c_char) };
    assert_eq!(missing.to_str().unwrap(), "[]");
    // Without a canvas, a frame is an error (not a crash).
    assert_eq!(vangogh_frame(), -1);
    assert!(vangogh_read_pixels(0, 0, 1, 1).is_null());
}

#[test]
fn draws_and_reads_back_what_it_drew() {
    setup();
    assert_eq!(px(40, 40), RED);
    assert_eq!(px(100, 40), WHITE_BG);
    // Pan and zoom move it: zoom 2, pan (10, 0) → the rect covers 50..130.
    vangogh_set_view(2.0, 10.0, 0.0);
    assert_eq!(px(52, 45), RED);
    assert_eq!(px(48, 45), WHITE_BG);
    // Reads are clamped to the canvas; nothing there is an error.
    assert!(vangogh_read_pixels(500, 0, 4, 4).is_null());
    let p = vangogh_read_pixels(398, 0, 10, 1);
    assert!(!p.is_null());
}

#[test]
fn outline_mode_draws_outlines_only() {
    setup();
    assert_eq!(vangogh_set_outline(1), 0);
    assert_eq!(px(40, 40), WHITE_BG, "no fill inside");
    let edge = px(20, 40);
    assert!(edge != WHITE_BG && edge != RED, "a gray outline on the edge: {edge:?}");
    assert_eq!(vangogh_set_outline(0), 0);
    assert_eq!(px(40, 40), RED);
}

#[test]
fn previews_a_tree_change_from_ops_then_ends() {
    let (rect, frame) = setup();
    // Drop the rect into the clipping frame, at frame-local (90, 20): only 10 px of it shows.
    let ops = serde_json::json!([
        { "op": "move", "id": rect.to_string(), "parent": frame.to_string(), "index": "V" },
        { "op": "set", "id": rect.to_string(), "path": "transform", "value": { "a": 1, "b": 0, "c": 0, "d": 1, "e": 90, "f": 20 } },
    ]);
    assert_eq!(call_str(vangogh_set_preview, &ops.to_string()), 0, "{}", last_error());
    assert_eq!(px(40, 40), WHITE_BG, "it left its old place");
    assert_eq!(px(295, 40), RED, "it shows inside the frame");
    assert_eq!(px(305, 40), WHITE_BG, "clipped at the frame's edge");
    // The next frame of the drag only moves it: the preview isn't rebuilt, the position is set
    // again on it (one more transaction).
    let built = previewed(|_, passes| passes);
    let ops = serde_json::json!([
        { "op": "move", "id": rect.to_string(), "parent": frame.to_string(), "index": "V" },
        { "op": "set", "id": rect.to_string(), "path": "transform", "value": { "a": 1, "b": 0, "c": 0, "d": 1, "e": 10, "f": 20 } },
    ]);
    assert_eq!(call_str(vangogh_set_preview, &ops.to_string()), 0);
    assert_eq!(px(230, 40), RED);
    assert_eq!(previewed(|_, passes| passes), built + 1);
    // Ops that no longer fit are skipped, not fatal.
    let bad = serde_json::json!([{ "op": "delete", "id": "9:9" }, { "op": "set", "id": rect.to_string(), "path": "opacity", "value": 1 }]);
    assert_eq!(call_str(vangogh_set_preview, &bad.to_string()), 0);
    // `null` ends it: the document again.
    assert_eq!(call_str(vangogh_set_preview, "null"), 0);
    assert_eq!(px(40, 40), RED);
    assert_eq!(px(230, 40), WHITE_BG);
}

#[test]
fn a_preview_applies_its_ops_in_their_order() {
    // A suggestion hides the second of two layers in a row (auto layout), then adds a layer at the
    // row's start, each change with the geometry derived from it, as a draft stages them. A hidden
    // layer takes no room in the row, so it stays where it was when it was hidden.
    let mut doc = Doc::new_with_page("Page 1");
    let page = doc.pages()[0];
    let layer = |id: u32, parent: NodeId, index: FractionalIndex| {
        let mut n = Node::new(NodeId::new(1, id), NodeKind::Rectangle, Some(parent), index, "n");
        n.size = Size::new(20.0, 20.0);
        n
    };
    let mut row = Node::new(NodeId::new(1, 1), NodeKind::Frame, Some(page), FractionalIndex::first(), "row");
    row.size = Size::new(200.0, 20.0);
    row.auto_layout = Some(Default::default());
    let second = FractionalIndex::after(&FractionalIndex::first());
    let (row_id, hidden) = (row.id, NodeId::new(1, 3));
    let ops = vec![
        Op::create(row),
        Op::create(layer(2, row_id, second.clone())),
        Op::create(layer(3, row_id, FractionalIndex::after(&second))),
    ];
    doc.apply(Transaction::new(ops, Actor::System, "t")).unwrap();
    load(&doc);
    let mut staged = doc.clone();
    let mut ops = vec![];
    for change in
        [vec![Op::set(hidden, "visible", false)], vec![Op::create(layer(4, row_id, FractionalIndex::first()))]]
    {
        ops.extend(staged.apply(Transaction::new(change, Actor::System, "t")).unwrap().tx.ops);
    }
    let place = |d: &Doc| d.get(hidden).unwrap().transform;
    assert_eq!(place(&staged), place(&doc));
    let same = |p: &Doc| {
        assert_eq!(place(p), place(&staged), "the hidden layer stays where it was");
        assert!(p.document().nodes == staged.document().nodes);
    };
    preview(&serde_json::to_value(&ops).unwrap());
    previewed(|p, _| same(p));
    suggest(serde_json::json!(&ops), false);
    suggested(same);
}

#[test]
fn ops_staged_later_go_on_top_of_the_suggestion_shown() {
    let (rect, frame) = setup();
    let set = |id: NodeId, x: f64| Op::set(id, "opacity", x);
    suggest(serde_json::json!([set(rect, 0.5)]), false);
    let built = suggested(Doc::version);
    suggest(serde_json::json!([set(frame, 0.25)]), true);
    suggested(|d| {
        assert_eq!((d.get(rect).unwrap().opacity, d.get(frame).unwrap().opacity), (0.5, 0.25));
        assert_eq!(d.version(), built + 1, "one transaction more: nothing is built again");
    });
    assert_eq!(vangogh_suggestion_current(), 1);
    // `null` ends it, and then there is nothing to add to.
    suggest(serde_json::Value::Null, false);
    assert_eq!(vangogh_suggestion_current(), 0);
    let ops = serde_json::to_string(&[set(rect, 1.0)]).unwrap();
    assert_eq!(unsafe { vangogh_set_suggestion(ops.as_ptr(), ops.len(), 1) }, -1);
}

#[test]
fn a_change_the_suggestion_couldnt_make_is_tried_again_once_the_document_changes() {
    let (rect, frame) = setup();
    let late = NodeId::new(3, 1);
    let ops = serde_json::json!([Op::set(late, "opacity", 0.5), Op::set(rect, "opacity", 0.5)]);
    suggest(ops.clone(), false);
    // The rest of it is shown, and what is staged later still goes on top.
    assert_eq!(vangogh_suggestion_current(), 1);
    let change = |op: Op| {
        assert_eq!(call_str(vangogh_apply, &serde_json::to_string(&[op]).unwrap()), 0, "{}", last_error());
    };
    let page = suggested(|d| d.pages()[0]);
    let index = suggested(|d| d.index_for_append(page));
    change(Op::create(Node::new(late, NodeKind::Rectangle, Some(page), index, "late")));
    assert_eq!(vangogh_suggestion_current(), 0);
    suggest(ops, false);
    assert_eq!(suggested(|d| d.get(late).unwrap().opacity), 0.5);
    // All of it fits now: a change elsewhere leaves it current, one of its own layers doesn't.
    change(Op::set(frame, "name", "elsewhere"));
    assert_eq!(vangogh_suggestion_current(), 1);
    assert_eq!(suggested(|d| d.get(frame).unwrap().name.clone()), "elsewhere");
    change(Op::set(rect, "opacity", 1.0));
    assert_eq!(vangogh_suggestion_current(), 0);
}

#[test]
fn a_drag_over_a_suggestion_draws_both_and_leaves_the_suggestion_when_it_ends() {
    let (rect, frame) = setup();
    let blue = vec![SPaint::solid(SColor::rgba(0.0, 0.0, 1.0, 1.0))];
    suggest(serde_json::json!([Op::set(rect, "fills", blue)]), false);
    assert_eq!(px(40, 40), [0, 0, 255, 255]);
    // Dragged into the frame, as the suggestion colours it.
    let mv = serde_json::json!({ "op": "move", "id": rect, "parent": frame, "index": "V" });
    let at = |e: i32| serde_json::json!({ "op": "set", "id": rect, "path": "transform", "value": { "a": 1, "b": 0, "c": 0, "d": 1, "e": e, "f": 20 } });
    preview(&serde_json::json!([mv, at(10)]));
    assert_eq!((px(40, 40), px(230, 40)), (WHITE_BG, [0, 0, 255, 255]));
    preview(&serde_json::Value::Null);
    assert_eq!((px(40, 40), px(230, 40)), ([0, 0, 255, 255], WHITE_BG));
}

/// Random edits of a file with components, instances and auto layout while a random suggestion is
/// shown: as long as the engine calls it current, it is what building it again would give.
#[test]
fn a_suggestion_that_follows_an_edit_is_what_building_it_again_gives() {
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    let mut rand = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 16) as usize % n
    };
    let (mut followed, mut rebuilt) = (0, 0);
    for _ in 0..150 {
        let mut doc = Doc::new_with_page("Page 1");
        let page = doc.pages()[0];
        let mut next = 0;
        let mut node = |doc: &Doc, kind: NodeKind, parent: NodeId, w: f64| {
            next += 1;
            let mut n = Node::new(NodeId::new(1, next), kind, Some(parent), doc.index_for_append(parent), "n");
            n.size = Size::new(w, 20.0);
            n
        };
        // Mains Icon and Button (a row holding an Icon); two frames, one a row, with instances.
        let mut add = |doc: &mut Doc, kind: NodeKind, parent: NodeId, w: f64, of: Option<NodeId>, row: bool| {
            let mut n = node(doc, kind, parent, w);
            let id = n.id;
            n.auto_layout = row.then(Default::default);
            n.component = (kind == NodeKind::Component).then(Default::default);
            n.instance = of.map(|main| {
                serde_json::from_value(serde_json::json!({ "componentId": main })).expect("an instance of it")
            });
            doc.apply(Transaction::new(vec![Op::create(n)], Actor::System, "t")).unwrap();
            id
        };
        let icon = add(&mut doc, NodeKind::Component, page, 24.0, None, false);
        add(&mut doc, NodeKind::Rectangle, icon, 24.0, None, false);
        let button = add(&mut doc, NodeKind::Component, page, 80.0, None, true);
        add(&mut doc, NodeKind::Instance, button, 24.0, Some(icon), false);
        add(&mut doc, NodeKind::Rectangle, button, 40.0, None, false);
        let homes = [
            add(&mut doc, NodeKind::Frame, page, 300.0, None, true),
            add(&mut doc, NodeKind::Frame, page, 300.0, None, false),
            icon,
            button,
        ];
        for home in &homes[..2] {
            add(&mut doc, NodeKind::Rectangle, *home, 30.0, None, false);
            add(&mut doc, NodeKind::Instance, *home, 80.0, Some(button), false);
            add(&mut doc, NodeKind::Instance, *home, 24.0, Some(icon), false);
        }
        // One edit someone or an agent could make, with the ops the document derived from it.
        let mut edit = |doc: &mut Doc, session: u32, k: u32| -> Vec<Op> {
            let plain: Vec<NodeId> = doc
                .subtree(page)
                .into_iter()
                .filter(|id| *id != page && doc.get(*id).unwrap().instance_source.is_none())
                .collect();
            let id = plain[rand(plain.len())];
            let home = homes[rand(homes.len())];
            let op = match rand(7) {
                0 => Op::set(id, "opacity", rand(100) as f64 / 100.0),
                1 => Op::set(id, "visible", rand(2) == 0),
                2 => Op::set(id, "size", Size::new(10.0 + rand(60) as f64, 20.0)),
                3 => Op::set(id, "name", format!("n{}", rand(9))),
                4 if doc.get(home).is_some() => {
                    let index = doc.index_for_append(home);
                    let mut n = Node::new(NodeId::new(session, k), NodeKind::Ellipse, Some(home), index, "new");
                    n.size = Size::new(15.0, 15.0);
                    Op::create(n)
                }
                5 if !homes.contains(&id) => Op::Delete { id },
                6 if doc.get(home).is_some() && !homes.contains(&id) => {
                    Op::Move { id, parent: home, index: doc.index_for_append(home) }
                }
                _ => return vec![],
            };
            doc.apply(Transaction::new(vec![op], Actor::System, "t")).map(|a| a.tx.ops).unwrap_or_default()
        };
        let mut staged = doc.clone();
        let ops: Vec<Op> = (0..4).flat_map(|k| edit(&mut staged, 2, k)).collect();
        load(&doc);
        suggest(serde_json::json!(&ops), false);
        for k in 0..6 {
            let was = vangogh_suggestion_current();
            let change = serde_json::to_string(&edit(&mut doc, 3, k)).unwrap();
            assert_eq!(call_str(vangogh_apply, &change), 0, "{}", last_error());
            let current = vangogh_suggestion_current();
            assert!(was == 1 || current == 0, "only building it again makes it current");
            let kept = suggested(|d| d.document().nodes.clone());
            suggest(serde_json::json!(&ops), false);
            if current == 1 {
                followed += 1;
                assert!(suggested(|d| d.document().nodes == kept), "after {change} over {ops:?}");
            } else {
                rebuilt += 1;
            }
        }
    }
    assert!(followed > 200 && rebuilt > 200, "both happen: {followed} followed, {rebuilt} rebuilt");
}

#[test]
fn a_suggestion_that_changes_a_layer_then_deletes_it_is_built_in_one_pass() {
    let (rect, frame) = setup();
    let opacity = |id: NodeId, v: f64| serde_json::json!({ "op": "set", "id": id, "path": "opacity", "value": v });
    let mut ops = vec![opacity(rect, 0.5)];
    ops.extend((1..=50).map(|i| opacity(frame, f64::from(i) / 50.0)));
    ops.push(serde_json::json!({ "op": "delete", "id": rect }));
    let built = |p: &Doc, passes: u64| {
        assert!(p.get(rect).is_none());
        assert_eq!(p.get(frame).unwrap().opacity, 1.0);
        assert_eq!(passes, 1, "one transaction, not one per change");
    };
    preview(&serde_json::json!(ops));
    previewed(built);
    let loaded = ENGINE.with(|e| e.borrow().doc.as_ref().unwrap().version());
    suggest(serde_json::json!(&ops), false);
    suggested(|p| built(p, p.version() - loaded));
}

#[test]
fn a_change_the_document_refuses_costs_one_more_pass_not_one_per_change() {
    let (rect, frame) = setup();
    let opacity =
        |id: NodeId, v: serde_json::Value| serde_json::json!({ "op": "set", "id": id, "path": "opacity", "value": v });
    let mut ops: Vec<_> = (1..=25).map(|i| opacity(frame, (f64::from(i) / 25.0).into())).collect();
    ops.push(opacity(rect, "half".into()));
    ops.extend((1..=25).map(|i| opacity(rect, (f64::from(i) / 100.0).into())));
    preview(&serde_json::json!(ops));
    previewed(|p, passes| {
        assert_eq!((p.get(frame).unwrap().opacity, p.get(rect).unwrap().opacity), (1.0, 0.25), "the others apply");
        assert_eq!(passes, 2, "the changes before the refused one, then those after it");
    });
}

#[test]
fn a_preview_drops_a_change_the_next_call_leaves_out() {
    let (rect, _) = setup();
    let blue = serde_json::to_value(vec![SPaint::solid(SColor::rgba(0.0, 0.0, 1.0, 1.0))]).unwrap();
    preview(&serde_json::json!([{ "op": "set", "id": rect, "path": "fills", "value": blue }]));
    assert_eq!(px(40, 40), [0, 0, 255, 255]);
    preview(&serde_json::json!([{ "op": "set", "id": rect, "path": "opacity", "value": 1.0 }]));
    assert_eq!(px(40, 40), RED, "its own fill again");
}

#[test]
fn a_heavy_page_moves_its_snapshot_while_the_view_moves() {
    let (rect, _) = setup();
    // Pretend the page is heavy: frames go through a snapshot with a margin.
    ENGINE.with(|e| e.borrow_mut().full_ms = 100.0);
    assert_eq!(vangogh_frame(), 0);
    assert!(ENGINE.with(|e| e.borrow().snapshot.is_some()));
    assert_eq!(shown(40, 40), RED, "the snapshot is shown exactly");
    // Moving: the snapshot moves; a layer only the margin has comes into view.
    vangogh_set_motion(1);
    ENGINE.with(|e| e.borrow_mut().full_ms = 100.0);
    vangogh_set_view(1.0, 50.0, 0.0);
    assert_eq!(vangogh_frame(), 0);
    assert_eq!(shown(90, 40), RED);
    assert_eq!(shown(60, 40), WHITE_BG);
    // From the snapshot, not drawn again: a change the snapshot doesn't have is drawn in full.
    let ops = serde_json::json!([{ "op": "set", "id": rect.to_string(), "path": "opacity", "value": 0 }]);
    let snap_rev = ENGINE.with(|e| e.borrow().snapshot.as_ref().unwrap().rev);
    assert_eq!(call_str(vangogh_apply, &ops.to_string()), 0);
    ENGINE.with(|e| e.borrow_mut().full_ms = 100.0);
    assert_eq!(vangogh_frame(), 0);
    assert_eq!(shown(90, 40), WHITE_BG);
    assert!(ENGINE.with(|e| e.borrow().snapshot.as_ref().unwrap().rev) > snap_rev);
    // Zooming scales it.
    let ops = serde_json::json!([{ "op": "set", "id": rect.to_string(), "path": "opacity", "value": 1 }]);
    assert_eq!(call_str(vangogh_apply, &ops.to_string()), 0);
    vangogh_set_motion(0);
    ENGINE.with(|e| e.borrow_mut().full_ms = 100.0);
    vangogh_set_view(1.0, 0.0, 0.0);
    assert_eq!(vangogh_frame(), 0);
    vangogh_set_motion(1);
    vangogh_set_view(2.0, 0.0, 0.0);
    assert_eq!(vangogh_frame(), 0);
    assert_eq!(shown(110, 110), RED, "(20..60) × 2");
    assert_eq!(shown(130, 100), WHITE_BG);
    // A light page draws in full every frame, and keeps no snapshot.
    vangogh_set_motion(0);
    ENGINE.with(|e| e.borrow_mut().full_ms = 0.0);
    assert_eq!(vangogh_frame(), 0);
    assert!(ENGINE.with(|e| e.borrow().snapshot.is_none()));
}

#[test]
fn pixel_preview_enlarges_1x_pixels_without_smoothing() {
    let (rect, _) = setup();
    // Half a pixel in: at 1× the edge pixel is half covered; at 8× it's an 8-px block of one color.
    let ops = serde_json::json!([{ "op": "set", "id": rect.to_string(), "path": "transform", "value": { "a": 1, "b": 0, "c": 0, "d": 1, "e": 2.5, "f": 2.5 } }]);
    assert_eq!(call_str(vangogh_apply, &ops.to_string()), 0);
    vangogh_set_view(8.0, 0.0, 0.0);
    let smooth = (px(17, 30), px(22, 30));
    assert_eq!(vangogh_set_pixel_preview(1), 0);
    let block: Vec<[u8; 4]> = (16..24).map(|x| px(x, 30)).collect();
    assert!(block.iter().all(|p| *p == block[0]), "one color per 1× pixel: {block:?}");
    assert!(block[0] != RED && block[0] != WHITE_BG, "the half-covered pixel: {:?}", block[0]);
    assert_eq!(px(24, 30), RED);
    assert_eq!(vangogh_set_pixel_preview(0), 0);
    assert_eq!((px(17, 30), px(22, 30)), smooth);
}

#[test]
fn decoded_images_stay_within_their_budget() {
    let (rect, _) = setup();
    let put = |hash: &str| {
        let px = vec![255u8; 64 * 64 * 4];
        assert_eq!(unsafe { vangogh_put_image(hash.as_ptr(), hash.len(), 64, 64, px.as_ptr()) }, 0, "{}", last_error());
    };
    let (a, b, c) = ("aa".repeat(32), "bb".repeat(32), "cc".repeat(32));
    // The page uses `a`; room for two images.
    let fill = serde_json::to_value(vec![SPaint::image(a.clone(), 64, 64)]).unwrap();
    let ops = serde_json::to_string(&vec![Op::set_json(rect, "fills", fill)]).unwrap();
    assert_eq!(call_str(vangogh_apply, &ops), 0);
    ENGINE.with(|e| e.borrow_mut().image_budget = 2 * image_bytes_of(64, 64));
    put(&a);
    put(&b);
    put(&c);
    // The oldest unused one went; the page's own stays even though it's the oldest.
    ENGINE.with(|e| {
        let e = e.borrow();
        assert!(e.images.contains_key(&a) && !e.images.contains_key(&b) && e.images.contains_key(&c));
        assert_eq!(e.image_bytes, 2 * image_bytes_of(64, 64));
    });
    let missing = unsafe { std::ffi::CStr::from_ptr(vangogh_missing_images() as *const std::ffi::c_char) };
    assert_eq!(missing.to_str().unwrap(), "[]");
    // Handed over again: replaced, not counted twice.
    put(&c);
    ENGINE.with(|e| assert_eq!(e.borrow().image_bytes, 2 * image_bytes_of(64, 64)));
}

#[test]
fn images_are_drawn_in_the_documents_colour_profile() {
    // P3.8b: the page hands over sRGB pixels; in a Display P3 document they're converted into P3
    // (sRGB red is a duller P3 red), like native export. Changing the profile asks for them again.
    let (rect, _) = setup();
    let a = "aa".repeat(32);
    let fill = serde_json::to_value(vec![SPaint::image(a.clone(), 1, 1)]).unwrap();
    let profile = |p: &str| {
        let ops = vec![
            Op::set_json(rect, "fills", fill.clone()),
            Op::set_json(vangogh_schema::ROOT_ID, "document", serde_json::json!({"colorProfile": p})),
        ];
        assert_eq!(call_str(vangogh_apply, &serde_json::to_string(&ops).unwrap()), 0, "{}", last_error());
    };
    let put = || {
        let red = [255u8, 0, 0, 255];
        assert_eq!(unsafe { vangogh_put_image(a.as_ptr(), a.len(), 1, 1, red.as_ptr()) }, 0, "{}", last_error());
    };
    let missing = || {
        unsafe { std::ffi::CStr::from_ptr(vangogh_missing_images() as *const std::ffi::c_char) }
            .to_str()
            .unwrap()
            .to_string()
    };
    profile("displayP3");
    put();
    let [r, g, b, _] = px(40, 40);
    assert!(
        (228..=240).contains(&r) && (40..=60).contains(&g) && (25..=45).contains(&b),
        "sRGB red in P3: {:?}",
        (r, g, b)
    );
    profile("srgb");
    assert_eq!(missing(), format!("[\"{a}\"]"), "converted for the old profile: handed over again");
    put();
    let [r, g, b, _] = px(40, 40);
    assert!(r >= 245 && g <= 10 && b <= 10, "sRGB red as is (a 1 px image, smoothed): {:?}", (r, g, b));
}

fn image_bytes_of(w: usize, h: usize) -> usize {
    w * h * 4 * 4 / 3
}

/// A text layer "1:9" on the page, in `family` weight 700, its first character italic.
fn add_text(page: NodeId, family: &str, chars: &str) {
    let mut n = Node::new(NodeId::new(1, 9), NodeKind::Text, Some(page), FractionalIndex::first(), "T");
    let t = vangogh_schema::TextData {
        characters: chars.into(),
        font_family: family.into(),
        font_weight: 700,
        runs: vec![vangogh_schema::TextRun {
            start: 0,
            end: 1,
            style: vangogh_schema::TextStyle { italic: Some(true), ..Default::default() },
        }],
        ..Default::default()
    };
    n.text = Some(t);
    n.size = Size::new(200.0, 40.0);
    let ops = serde_json::to_string(&vec![Op::create(n)]).unwrap();
    assert_eq!(call_str(vangogh_apply, &ops), 0, "{}", last_error());
}

fn c_json(p: *const u8) -> serde_json::Value {
    serde_json::from_str(unsafe { std::ffi::CStr::from_ptr(p as *const std::ffi::c_char) }.to_str().unwrap()).unwrap()
}

/// Hand over a font (`fallback`: the script it's a fallback for, "" for none).
fn put_font(family: &str, weight: i32, italic: bool, data: &[u8], fallback: &str) -> i32 {
    unsafe {
        vangogh_put_font(
            family.as_ptr(),
            family.len(),
            weight,
            italic as i32,
            data.as_ptr(),
            data.len(),
            0,
            fallback.as_ptr(),
            fallback.len(),
        )
    }
}

#[test]
fn lists_the_fonts_a_page_needs_until_they_are_handed_over() {
    setup();
    let page = ENGINE.with(|e| e.borrow().page.unwrap());
    add_text(page, "Fancy Sans", "Hi there");
    let missing = c_json(vangogh_missing_fonts(0));
    assert_eq!(
        missing,
        serde_json::json!([
            { "family": "Fancy Sans", "italic": false, "weight": 700 },
            { "family": "Fancy Sans", "italic": true, "weight": 700 },
        ])
    );
    // Not a font: refused. The server has no such font (empty): not asked for again.
    assert_eq!(put_font("Fancy Sans", 700, false, b"nope", ""), -1);
    assert!(last_error().contains("not a font"));
    assert_eq!(c_json(vangogh_missing_fonts(0)), missing, "a malformed font stays retryable");
    assert_eq!(put_font("Fancy Sans", 700, false, b"", ""), 0);
    assert_eq!(c_json(vangogh_missing_fonts(0)).as_array().unwrap().len(), 1);
    // A real file: registered (once).
    let geist = include_bytes!("../../vangogh-render/fonts/Geist-Variable.ttf");
    let rev = ENGINE.with(|e| e.borrow().scene_rev);
    assert_eq!(put_font("Fancy Sans", 700, true, geist, ""), 0, "{}", last_error());
    assert!(ENGINE.with(|e| e.borrow().scene_rev) > rev, "redrawn with it");
    assert_eq!(c_json(vangogh_missing_fonts(0)), serde_json::json!([]));
    let rev = ENGINE.with(|e| e.borrow().scene_rev);
    assert_eq!(put_font("Fancy Sans", 700, true, geist, ""), 0);
    assert_eq!(ENGINE.with(|e| e.borrow().scene_rev), rev, "the same file again changes nothing");
    assert_eq!(c_json(vangogh_missing_fonts(1)), missing, "prefetch a replacement without dropping the old faces");
    assert_eq!(c_json(vangogh_missing_fonts(0)), serde_json::json!([]));
    assert_eq!(call_str(vangogh_reset_fonts, ""), 0);
    assert_eq!(c_json(vangogh_missing_fonts(0)), missing);
    assert!(ENGINE.with(|e| e.borrow().scene_rev) > rev, "discard snapshots using removed faces");
}

#[test]
fn reports_characters_no_font_has_once() {
    setup();
    let page = ENGINE.with(|e| e.borrow().page.unwrap());
    // Arabic and an emoji: Geist has neither, and nothing else was handed over.
    add_text(page, "Geist", "Hi مرحبا 😀");
    let chars = c_json(vangogh_missing_chars(0));
    let chars = chars.as_str().unwrap();
    assert!(chars.contains('م') && chars.contains('😀') && !chars.contains('H') && !chars.contains(' '), "{chars}");
    assert_eq!(c_json(vangogh_missing_chars(0)), serde_json::json!(""), "reported once");
    assert_eq!(c_json(vangogh_missing_chars(1)), chars, "a new catalog can add missing script support");
    assert_eq!(call_str(vangogh_reset_fonts, chars), 0);
    assert_eq!(c_json(vangogh_missing_chars(0)), "", "already queried for this revision");
    assert_eq!(call_str(vangogh_reset_fonts, ""), 0);
    assert_eq!(c_json(vangogh_missing_chars(0)), chars, "try again after a failed query");
}

#[test]
fn text_geometry_gives_range_boxes_and_the_baseline() {
    let (rect, _) = setup();
    let page = ENGINE.with(|e| e.borrow().page.unwrap());
    add_text(page, "Geist", "Find me here");
    let geometry =
        |id: &str, start: i32, end: i32| c_json(unsafe { vangogh_text_geometry(id.as_ptr(), id.len(), start, end) });
    let g = geometry("1:9", 5, 7);
    let rects = g["rects"].as_array().unwrap();
    assert_eq!(rects.len(), 1, "{g}");
    assert!(rects[0][0].as_f64().unwrap() > 20.0 && rects[0][2].as_f64().unwrap() > 5.0, "after “Find ”: {g}");
    assert!((10.0..20.0).contains(&g["baseline"].as_f64().unwrap()), "{g}");
    // Not a text layer, or no such layer: null.
    assert!(geometry(&rect.to_string(), 0, 1).is_null());
    assert!(geometry("9:99", 0, 1).is_null());
}
