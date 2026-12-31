//! WP-D graphics drawn by Skia (P3.1b, P3.1c, P3.2b–d, P3.7a): pixel checks on small renders
//! built from markup (and, for what markup can't say, from commands).

use serde_json::{Value, json};
use skia_safe::{Data, Image};
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_render::{ImageFormat, render};
use vangogh_schema::NodeId;

struct Scene {
    doc: Doc,
    ids: IdGen,
    reg: Registry,
}

impl Scene {
    fn new() -> Scene {
        let doc = Doc::new_with_page("Page 1");
        let ids = IdGen::for_session(1, &doc);
        Scene { doc, ids, reg: Registry::standard() }
    }

    fn run(&mut self, name: &str, args: Value) -> Vec<NodeId> {
        let (_, sel) = self.reg.exec(&mut self.doc, &mut self.ids, Actor::System, name, args).expect(name);
        sel.unwrap_or_default()
    }

    fn markup(&mut self, m: &str) -> NodeId {
        self.run("markup.apply", json!({ "markup": m }))[0]
    }

    /// Alpha (0–255) of each requested pixel of `id` rendered at 1× (export bounds, top-left at 0,0).
    fn alpha(&self, id: NodeId, at: &[(i32, i32)]) -> Vec<u8> {
        let png = render(&self.doc, &[id], 1.0, ImageFormat::Png).unwrap();
        let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
        let info = skia_safe::ImageInfo::new(
            img.dimensions(),
            skia_safe::ColorType::RGBA8888,
            skia_safe::AlphaType::Unpremul,
            None,
        );
        let mut px = vec![0u8; (img.width() * img.height() * 4) as usize];
        assert!(img.read_pixels(
            &info,
            &mut px,
            (img.width() * 4) as usize,
            (0, 0),
            skia_safe::image::CachingHint::Allow
        ));
        at.iter().map(|(x, y)| px[((y * img.width() + x) * 4 + 3) as usize]).collect()
    }
}

#[test]
fn reverse_z_only_changes_stacking_within_each_frame() {
    let mut s = Scene::new();
    let frame = s.markup(
        r##"<Frame w=40 h=20 layout="horizontal" gap=-10 reverseZ>
  <Frame w=30 h=20 layout="horizontal" gap=-10 reverseZ>
    <Rect w=20 h=20 fill="#FF0000"/>
    <Rect w=20 h=20 fill="#00FF00"/>
  </Frame>
  <Rect w=20 h=20 fill="#0000FF"/>
</Frame>"##,
    );
    let expected = s.markup(
        r##"<Frame w=40 h=20>
  <Rect x=20 w=20 h=20 fill="#0000FF"/>
  <Rect x=10 w=20 h=20 fill="#00FF00"/>
  <Rect x=0 w=20 h=20 fill="#FF0000"/>
</Frame>"##,
    );
    let pixels = |id| render(&s.doc, &[id], 1.0, ImageFormat::Png).unwrap();
    assert!(pixels(frame) == pixels(expected));
}

#[test]
fn reverse_z_masks_follow_paint_order_in_pixels_and_export_bounds() {
    let mut s = Scene::new();
    for (mask, width, alpha) in [
        ("mask", 30.0, [0, 255, 0]),
        ("mask hidden", 80.0, [255, 255, 255]),
        ("mask opacity=0", 30.0, [0, 0, 0]),
        (r#"mask="vector" opacity=0"#, 30.0, [0, 255, 0]),
    ] {
        let frame = s.markup(&format!(
            r##"<Frame w=30 h=10 fill="none" clip=false layout="horizontal" reverseZ>
  <Rect w=80 h=10 fill="#FF0000"/>
  <Rect absolute x=10 y=0 w=10 h=10 fill="#000000" {mask}/>
</Frame>"##
        ));
        assert_eq!(s.alpha(frame, &[(5, 5), (15, 5), (25, 5)]), alpha);
        assert_eq!(vangogh_render::export_bounds(&s.doc, frame).unwrap().w, width);
    }
}

#[test]
fn only_masks_with_visible_contents_render_or_report_fonts() {
    let mut s = Scene::new();
    let mut layers = [
        r#"<Text absolute name="Consecutive" mask size=20>First</Text>"#,
        r#"<Text absolute name="Used" mask size=20>Window</Text>"#,
        r#"<Text absolute name="Hidden" mask hidden size=20>Ignored</Text>"#,
        r##"<Rect absolute w=100 h=40 fill="#FF0000"/>"##,
        r#"<Text absolute name="Empty" mask size=20>Empty</Text>"#,
        r#"<Rect absolute w=100 h=40 hidden/>"#,
        r#"<Rect absolute w=100 h=40 opacity=0/>"#,
        r#"<Text absolute name="Trailing" mask size=20>Last</Text>"#,
    ];
    let expected = s.markup(&format!(r#"<Frame w=100 h=40>{}{}</Frame>"#, layers[1], layers[3]));
    let expected = render(&s.doc, &[expected], 1.0, ImageFormat::Png).unwrap();
    for reverse in [false, true] {
        if reverse {
            layers.reverse();
        }
        let id = s.markup(&format!(
            r#"<Frame w=100 h=40 layout="horizontal" reverseZ={reverse}>{}</Frame>"#,
            layers.concat()
        ));
        let seen = std::cell::RefCell::new(vec![]);
        let scene = vangogh_render::WithImages {
            doc: &s.doc,
            images: &vangogh_render::NoImages,
            observe_text: Some(&|n, _| seen.borrow_mut().push(n.name.clone())),
        };
        let bounds = vangogh_render::export_bounds(&s.doc, id).unwrap();
        let pixels = scene.render_region(&[id], bounds, 1.0, ImageFormat::Png, None).unwrap();
        assert!(pixels == expected);
        assert_eq!(seen.into_inner(), ["Used"]);
    }
}

#[test]
fn ellipse_arcs_draw_pies_and_rings() {
    let mut s = Scene::new();
    let pie = s.markup(r##"<Ellipse x=0 y=0 w=100 h=100 fill="#000000" start=0 sweep=90/>"##);
    // 3 → 6 o'clock: the bottom-right quarter only.
    assert_eq!(s.alpha(pie, &[(75, 75), (25, 25), (75, 25), (25, 75)]), vec![255, 0, 0, 0]);
    let ring = s.markup(r##"<Ellipse x=0 y=0 w=100 h=100 fill="#000000" ratio=0.5/>"##);
    assert_eq!(s.alpha(ring, &[(50, 50), (50, 10)]), vec![0, 255], "a hole in the middle");
}

#[test]
fn smoothed_corners_differ_from_circular_ones() {
    let mut s = Scene::new();
    let plain = s.markup(r##"<Rect x=0 y=0 w=100 h=100 radius=30 fill="#000000"/>"##);
    let smooth = s.markup(r##"<Rect x=0 y=0 w=100 h=100 radius=30 smoothing=1 fill="#000000"/>"##);
    // A smoothed corner starts curving further from the corner (on the same circle at the
    // diagonal), so the left edge just below the radius is already curving away.
    let probe: Vec<(i32, i32)> = (31..48).map(|y| (0, y)).collect();
    let sum = |v: Vec<u8>| v.iter().map(|a| *a as u32).sum::<u32>();
    let (a, b) = (sum(s.alpha(plain, &probe)), sum(s.alpha(smooth, &probe)));
    assert!(a > b + 100, "plain {a} vs smooth {b}");
    assert_eq!(s.alpha(smooth, &[(50, 50)]), vec![255]);
}

#[test]
fn dashed_per_side_strokes_leave_gaps() {
    let mut s = Scene::new();
    let r =
        s.markup(r##"<Rect x=0 y=0 w=100 h=40 fill="none" stroke="#000000" strokeWeights="4 0 0 0" dash="10 10"/>"##);
    // Top side only, inside: dashes on 0–10, 20–30…, gaps between; nothing on the other sides.
    assert_eq!(s.alpha(r, &[(5, 2), (15, 2), (25, 2), (5, 38), (98, 20)]), vec![255, 0, 255, 0, 0]);
}

#[test]
fn caps_draw_past_the_ends_of_lines_and_vectors() {
    let mut s = Scene::new();
    let line = s.markup(r##"<Line x1=10 y1=20 x2=110 y2=20 stroke="#000000" strokeWeight=2 endCap="triangleArrow"/>"##);
    // The export box has room for the head; the triangle starts at the end and points on.
    let png = render(&s.doc, &[line], 1.0, ImageFormat::Png).unwrap();
    let w = Image::from_encoded(Data::new_copy(&png)).unwrap().width();
    assert!(w >= 100 + 7, "{w}");
    let v = s.markup(r##"<Vector x=0 y=0 d="M0 20 L60 20" stroke="#000000" strokeWeight=2 startCap="circleArrow"/>"##);
    let b = vangogh_render::export_bounds(&s.doc, v).unwrap();
    assert!(b.x < -3.0, "the circle reaches before the start: {b:?}");
}

#[test]
fn point_radii_round_vector_corners_and_bucketed_regions_stay_empty() {
    let mut s = Scene::new();
    let sharp = s.markup(r##"<Vector x=0 y=0 d="M0 0 L100 0 L100 100 L0 100 Z" fill="#000000"/>"##);
    let round = s.markup(r##"<Vector x=0 y=0 d="M0 0 L100 0 L100 100 L0 100 Z" fill="#000000" radius=40/>"##);
    assert_eq!(s.alpha(sharp, &[(2, 2)]), vec![255]);
    assert_eq!(s.alpha(round, &[(2, 2), (50, 50)]), vec![0, 255]);
    // The paint bucket empties a region: its area draws nothing.
    let n = s.doc.get(sharp).unwrap().clone();
    let mut net = n.vector.unwrap();
    net.regions[0].fills = Some(vec![]);
    s.run("vector.setNetwork", json!({"id": sharp.to_string(), "network": net}));
    assert_eq!(s.alpha(sharp, &[(50, 50)]), vec![0]);
}

/// Images by hash for the render tests: tiny pictures made in memory.
struct Pictures(std::collections::HashMap<String, Image>);

impl vangogh_render::ImageSource for Pictures {
    fn image(&self, hash: &str) -> Option<Image> {
        self.0.get(hash).cloned()
    }
}

/// A `w`×`h` picture from RGBA pixels.
fn picture(w: i32, h: i32, rgba: &[u8]) -> Image {
    let info = skia_safe::ImageInfo::new((w, h), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Unpremul, None);
    skia_safe::images::raster_from_data(&info, Data::new_copy(rgba), (w * 4) as usize).unwrap()
}

/// RGBA of pixel (x, y) of layer `id` rendered at 1× with `pics`.
fn rgba(doc: &Doc, pics: &Pictures, id: NodeId, x: i32, y: i32) -> [u8; 4] {
    let png = vangogh_render::render_with(doc, pics, &[id], 1.0, ImageFormat::Png).unwrap();
    let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
    let info = skia_safe::ImageInfo::new(
        img.dimensions(),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Unpremul,
        None,
    );
    let mut px = vec![0u8; (img.width() * img.height() * 4) as usize];
    assert!(img.read_pixels(&info, &mut px, (img.width() * 4) as usize, (0, 0), skia_safe::image::CachingHint::Allow));
    let i = ((y * img.width() + x) * 4) as usize;
    [px[i], px[i + 1], px[i + 2], px[i + 3]]
}

#[test]
fn drop_shadows_stay_out_of_the_shape_unless_shown_behind() {
    let mut s = Scene::new();
    // A half-transparent black square over a red shadow right under it.
    let cut = s.markup(r##"<Rect x=0 y=0 w=40 h=40 fill="#00000080" shadow="0 0 0 0 #FF0000"/>"##);
    let behind = s.markup(r##"<Rect x=100 y=0 w=40 h=40 fill="#00000080" shadow="0 0 0 0 #FF0000 behind"/>"##);
    let pics = Pictures(Default::default());
    assert!(rgba(&s.doc, &pics, cut, 20, 20)[0] < 10, "Figma's default: the shape cuts the shadow out");
    assert!(rgba(&s.doc, &pics, behind, 20, 20)[0] > 60, "shown behind: red through the translucent fill");
}

#[test]
fn images_turn_and_take_adjustments() {
    let mut s = Scene::new();
    let hash = "a".repeat(64);
    // 2×1: red on the left, blue on the right.
    let pics = Pictures([(hash.clone(), picture(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]))].into());
    let r = s.markup(&format!(r##"<Rect x=0 y=0 w=100 h=100 fill="image({hash} 2x1 fill)"/>"##));
    let at = |doc: &Doc, x, y| rgba(doc, &pics, r, x, y);
    let full = at(&s.doc, 10, 50)[0];
    assert!(full > 200 && at(&s.doc, 90, 50)[2] > 200, "red left, blue right");
    // A quarter turn clockwise: the left (red) goes to the top.
    let turned = format!("image({hash} 2x1 fill rotate=90)");
    s.run("markup.apply", json!({"markup": format!(r##"<Rect id="{r}" fill="{turned}"/>"##)}));
    assert!(at(&s.doc, 50, 10)[0] > 200 && at(&s.doc, 50, 90)[2] > 200, "red top, blue bottom");
    // Exposure −1 halves the light.
    let dark = format!("image({hash} 2x1 fill exposure=-1)");
    s.run("markup.apply", json!({"markup": format!(r##"<Rect id="{r}" fill="{dark}"/>"##)}));
    let red = at(&s.doc, 10, 50)[0] as f64;
    assert!((red / full as f64 - 0.5).abs() < 0.03, "{red} vs {full}");
}

#[test]
fn sections_draw_and_slices_export_what_is_inside_them() {
    let mut s = Scene::new();
    let section = s.run("section.create", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#00FF00"}))[0];
    s.markup(r##"<Rect x=200 y=0 w=40 h=40 fill="#FF0000"/>"##);
    let pics = Pictures(Default::default());
    assert_eq!(rgba(&s.doc, &pics, section, 50, 50)[1], 255, "the section's fill");
    // A slice over half of the red square exports that half (and draws nothing itself).
    let slice = s.run("slice.create", json!({"x": 220, "y": 0, "w": 40, "h": 40}))[0];
    let png = render(&s.doc, &[slice], 1.0, ImageFormat::Png).unwrap();
    assert_eq!(Image::from_encoded(Data::new_copy(&png)).unwrap().width(), 40);
    let px = rgba(&s.doc, &pics, slice, 5, 20);
    assert!(px[0] > 250 && px[3] == 255, "red inside the slice: {px:?}");
    assert_eq!(rgba(&s.doc, &pics, slice, 30, 20)[3], 0, "nothing past the square");
}

/// RGBA of every pixel of `img`.
fn pixels(img: &Image) -> Vec<[u8; 4]> {
    let info = skia_safe::ImageInfo::new(
        img.dimensions(),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Unpremul,
        None,
    );
    let mut px = vec![0u8; (img.width() * img.height() * 4) as usize];
    assert!(img.read_pixels(&info, &mut px, (img.width() * 4) as usize, (0, 0), skia_safe::image::CachingHint::Allow));
    px.chunks(4).map(|p| [p[0], p[1], p[2], p[3]]).collect()
}

#[test]
fn webp_images_decode_and_draw_natively() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    // Lossless with alpha (8×8: opaque red left, half-transparent blue right) and lossy opaque (6×4 green).
    let alpha = std::fs::read(fixtures.join("alpha.webp")).unwrap();
    let img = vangogh_render::decode_image(&alpha).expect("WebP decodes");
    assert_eq!((img.width(), img.height()), (8, 8));
    let px = pixels(&img);
    assert_eq!(px[0], [255, 0, 0, 255]);
    assert!(px[7][2] == 255 && (127..=128).contains(&px[7][3]), "{:?}", px[7]);
    let opaque = vangogh_render::decode_image(&std::fs::read(fixtures.join("opaque.webp")).unwrap()).unwrap();
    assert_eq!((opaque.width(), opaque.height()), (6, 4));
    let green = pixels(&opaque)[9];
    assert!(green[3] == 255 && green[1] > 100 && green[0] < 30 && green[2] < 30, "{green:?}");
    assert!(vangogh_render::decode_image(b"RIFF\0\0\0\0WEBPnope").is_none());

    // An image fill whose blob is a WebP draws from the project's blob store.
    let dir = tempfile::tempdir().unwrap();
    let hash = "b".repeat(64);
    std::fs::write(dir.path().join(&hash), &alpha).unwrap();
    let mut s = Scene::new();
    let r = s.markup(&format!(r##"<Rect x=0 y=0 w=80 h=80 fill="image({hash} 8x8 fill)"/>"##));
    let blobs = vangogh_render::BlobDir::new(dir.path());
    let png = vangogh_render::render_with(&s.doc, &blobs, &[r], 1.0, ImageFormat::Png).unwrap();
    let out = pixels(&Image::from_encoded(Data::new_copy(&png)).unwrap());
    assert_eq!(out[40 * 80 + 10], [255, 0, 0, 255], "red on the left");
    let right = out[40 * 80 + 70];
    assert!(right[2] == 255 && (120..=135).contains(&right[3]), "translucent blue on the right: {right:?}");
}

#[test]
fn components_and_instances_draw_like_frames() {
    // A main component, its instance and a component set draw their fill, rounded corners,
    // clip and layers as a frame does (Figma: they are frames).
    let mut s = Scene::new();
    let f = s.markup(
        r##"<Frame x=0 y=0 w=100 h=100 fill="#000000" radius=30 clip><Rect x=60 y=60 w=80 h=80 fill="#000000"/></Frame>"##,
    );
    let main = s.run("component.create", json!({"ids": [f.to_string()]}))[0];
    let inst = s.run("instance.create", json!({"component": main.to_string(), "x": 300, "y": 0}))[0];
    for id in [main, inst] {
        // Inside: fill; the corner: rounded away; the layer: drawn, clipped at the frame's edge.
        assert_eq!(s.alpha(id, &[(50, 20), (2, 2), (90, 80)]), vec![255, 0, 255], "{id}");
    }
}
