//! Mains, component sets and instances are frames with more to them (`NodeKind::is_frame_like`):
//! they draw their fill, radius and stroke, clip their layers, like frames.

use serde_json::json;
use skia_safe::{AlphaType, Color, ImageInfo, surfaces};
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_schema::NodeId;

fn run(doc: &mut Doc, ids: &mut IdGen, name: &str, args: serde_json::Value) -> Vec<NodeId> {
    Registry::standard()
        .exec(doc, ids, Actor::System, name, args)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
        .1
        .unwrap_or_default()
}

/// Layer `id` drawn on white; the RGBA pixel at `(x, y)`.
fn pixel(doc: &Doc, id: NodeId, x: i32, y: i32) -> [u8; 4] {
    let mut s = surfaces::raster_n32_premul((128, 64)).unwrap();
    s.canvas().clear(Color::WHITE);
    let t = doc.get(id).unwrap().transform;
    s.canvas().translate((-t.e as f32, -t.f as f32));
    vangogh_render::draw_node(s.canvas(), doc, id);
    let info = ImageInfo::new((1, 1), skia_safe::ColorType::RGBA8888, AlphaType::Unpremul, None);
    let mut px = [0u8; 4];
    assert!(s.read_pixels(&info, &mut px, 4, (x, y)));
    px
}

#[test]
fn mains_and_instances_draw_like_frames() {
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    let frame = run(
        &mut doc,
        &mut ids,
        "markup.apply",
        json!({"markup": r##"<Frame name="Button" x=0 y=0 w=100 h=40 fill="#1473E6"><Rect x=60 y=0 w=80 h=40 fill="#FF0000"/></Frame>"##}),
    )[0];
    let main = run(&mut doc, &mut ids, "component.create", json!({"ids": [frame.to_string()]}))[0];
    let inst = run(&mut doc, &mut ids, "instance.create", json!({"component": main.to_string(), "x": 200, "y": 0}))[0];
    for (what, id) in [("main", main), ("instance", inst)] {
        assert_eq!(pixel(&doc, id, 10, 20), [0x14, 0x73, 0xE6, 255], "{what}: its own fill");
        assert_eq!(pixel(&doc, id, 70, 20), [255, 0, 0, 255], "{what}: its layers");
        assert_eq!(pixel(&doc, id, 120, 20), [255, 255, 255, 255], "{what}: clips its layers (frames clip by default)");
    }
}
