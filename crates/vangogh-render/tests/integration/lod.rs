//! Level of detail (P0.8.7, P1.1.3): what the canvas leaves out or simplifies when zoomed far out.

use serde_json::json;
use skia_safe::{AlphaType, Color, ImageInfo, surfaces};
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_schema::NodeId;

fn doc_of(markup: &str) -> (Doc, NodeId) {
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    let (_, sel) = Registry::standard()
        .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": markup }))
        .unwrap();
    (doc, sel.unwrap()[0])
}

/// Layer `id` drawn at `scale` on white; the RGBA pixel at `(x, y)`.
fn pixel(doc: &Doc, id: NodeId, scale: f32, x: i32, y: i32) -> [u8; 4] {
    let mut s = surfaces::raster_n32_premul((64, 64)).unwrap();
    s.canvas().clear(Color::WHITE);
    s.canvas().scale((scale, scale));
    vangogh_render::draw_node(s.canvas(), doc, id);
    let info = ImageInfo::new((1, 1), skia_safe::ColorType::RGBA8888, AlphaType::Unpremul, None);
    let mut px = [0u8; 4];
    assert!(s.read_pixels(&info, &mut px, 4, (x, y)));
    px
}

#[test]
fn layers_under_half_a_pixel_are_skipped() {
    let (doc, r) = doc_of(r##"<Rect x=0 y=0 w=1 h=1 fill="#000000"/>"##);
    assert_eq!(pixel(&doc, r, 0.25, 0, 0), [255, 255, 255, 255], "a quarter pixel: not drawn");
    assert_ne!(pixel(&doc, r, 1.0, 0, 0), [255, 255, 255, 255], "a whole pixel: drawn");
}

#[test]
fn text_too_small_to_read_is_greeked() {
    // 11 px text at 25 %: under 3 px on screen. Its line is a bar, spaces included.
    let (doc, t) = doc_of(r##"<Text x=0 y=0 size=11 fill="#000000">W            W</Text>"##);
    let mid = pixel(&doc, t, 0.25, 6, 1);
    assert!(mid[0] < 255 && mid[0] > 64, "a half-strength bar across the line: {mid:?}");
    // Readable sizes are shaped: the spaces stay empty.
    assert_eq!(pixel(&doc, t, 1.0, 24, 7), [255, 255, 255, 255]);
}
