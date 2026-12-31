//! Golden images: a fixture covering every drawing feature, rendered natively and compared to
//! committed PNGs (`tests/golden/*.png`). Regenerate with `BLESS=1 cargo test -p vangogh-render`
//! and look at the images before committing them.

use serde_json::json;
use skia_safe::{Data, Image};
use std::path::PathBuf;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_render::{ImageFormat, render};
use vangogh_schema::NodeId;

const FIXTURE: &str = r##"
<Screen name="Kitchen sink" device="custom" x=0 y=0 w=480 h=360 fill="#F4F5F7" radius=16 clip>
  <Rect name="Card" x=24 y=24 w=200 h=120 fill="#FFFFFF" radius=12 stroke="#D7DAE0" strokeWeight=1 shadow="0 8 24 0 #0000002E"/>
  <Text name="Title" x=40 y=40 size=20 weight=600 fill="#1E1E1E">Hello, vanGogh</Text>
  <Text name="Body" x=40 y=72 w=168 size=13 fill="#5C6370">Skia draws the same document as the web canvas.</Text>
  <Ellipse name="Orb" x=256 y=24 w=96 h=96 fill="radial-gradient(#5298ED, #1473E6)" innerShadow="0 -6 12 0 #00000059"/>
  <Star name="Rating" x=372 y=28 w=84 h=84 points=5 inner=0.45 fill="#F5A623" stroke="#B3730C" strokeWeight=2 strokeAlign="outside"/>
  <Rect name="Gradient" x=24 y=168 w=200 h=64 radius=8 fill="linear-gradient(90deg, #2D9D78, #1473E6)"/>
  <Rect name="Dashed" x=24 y=248 w=200 h=88 radius=8 fill="none" stroke="#D7373F" strokeWeight=2 dash="6 4" strokeAlign="center"/>
  <Vector name="Ring" x=256 y=144 d="M0 0 H96 V96 H0 Z M24 24 V72 H72 V24 Z" fillRule="evenodd" fill="#2680EB"/>
  <Vector name="Check" x=376 y=152 d="M2 24 L28 50 L80 2" stroke="#2D9D78" strokeWeight=8 cap="round" join="round"/>
  <Line name="Arrow" x1=256 y1=272 x2=440 y2=272 stroke="#1E1E1E" strokeWeight=2 arrow="end"/>
  <Ellipse name="Blurred" x=380 y=290 w=40 h=40 fill="#D7373F" blur=6/>
  <Rect name="Multiply" x=300 y=296 w=60 h=40 fill="#F5A623" blend="multiply" opacity=0.8/>
</Screen>
"##;

/// Rich text (P3.6): runs, colors, a link, decorations, case, lists, paragraph spacing,
/// truncation, vertical alignment and letter spacing.
const RICH_TEXT: &str = r##"
<Screen name="Rich text" device="custom" x=0 y=0 w=480 h=360 fill="#FFFFFF">
  <Text name="Heading" x=24 y=20 size=28 weight=700 fill="#1E1E1E">Ship <span color="#1473E6">faster</span> with <i>vanGogh</i></Text>
  <Text name="Body" x=24 y=64 w=260 size=14 lineHeight=22 paragraphSpacing=8 fill="#3E3E3E">Plain, <b>bold</b>, <u>underlined</u>, <s>struck</s> and <a href="https://vangogh.design" color="#1473E6" decoration="underline">a link</a>.
<li>Bullets</li>
<li indent=1>nested</li>
<li ordered>First</li>
<li ordered>Second</li></Text>
  <Text name="Caps" x=300 y=64 size=12 weight=600 letterSpacing=1.5 case="upper" fill="#909090">Section label</Text>
  <Text name="Clamp" x=300 y=96 w=156 size=14 truncate maxLines=2 fill="#1E1E1E">This sentence is far too long to fit in two lines, so it ends with an ellipsis.</Text>
  <Rect name="Box" x=300 y=160 w=156 h=80 fill="#F4F5F7" radius=8/>
  <Text name="Middle" x=300 y=160 w=156 h=80 resize="fixed" align="center" alignV="middle" size=16 weight=500 fill="#2D9D78">Centered both ways</Text>
  <Text name="Gradient" x=24 y=280 size=40 weight=800 fill="linear-gradient(90deg, #1473E6, #D7373F)">Gradient</Text>
</Screen>
"##;

fn fixture() -> (Doc, NodeId) {
    fixture_of(FIXTURE)
}

fn fixture_of(markup: &str) -> (Doc, NodeId) {
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    let reg = Registry::standard();
    let (_, sel) = reg
        .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": markup }))
        .expect("fixture applies");
    (doc, sel.expect("selects the screen")[0])
}

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name)
}

/// Fraction of pixels whose channels differ by more than `tol`.
fn diff(a: &Image, b: &Image, tol: u8) -> f64 {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()), "image size changed");
    let info = skia_safe::ImageInfo::new_n32_premul((a.width(), a.height()), None);
    let read = |img: &Image| {
        let mut px = vec![0u8; (a.width() * a.height() * 4) as usize];
        assert!(img.read_pixels(
            &info,
            &mut px,
            (a.width() * 4) as usize,
            (0, 0),
            skia_safe::image::CachingHint::Allow
        ));
        px
    };
    let (pa, pb) = (read(a), read(b));
    let bad = pa
        .chunks(4)
        .zip(pb.chunks(4))
        .filter(|(x, y)| x.iter().zip(y.iter()).any(|(p, q)| p.abs_diff(*q) > tol))
        .count();
    bad as f64 / (a.width() * a.height()) as f64
}

fn check(name: &str, png: Vec<u8>) {
    let path = golden(name);
    if std::env::var_os("BLESS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &png).unwrap();
        eprintln!("wrote {}", path.display());
        return;
    }
    // A missing golden fails: a renamed or deleted image mustn't pass silently (H1 T3).
    assert!(path.exists(), "no golden image {}: run with BLESS=1 to create it, then look at it", path.display());
    let want = Image::from_encoded(Data::new_copy(&std::fs::read(&path).unwrap())).expect("golden decodes");
    let got = Image::from_encoded(Data::new_copy(&png)).expect("render decodes");
    let d = diff(&got, &want, 8);
    if d > 0.002 {
        let out = path.with_extension("actual.png");
        std::fs::write(&out, &png).unwrap();
        panic!("{name}: {:.2}% of pixels differ (wrote {})", d * 100.0, out.display());
    }
}

#[test]
fn kitchen_sink_matches_the_golden_image() {
    let (doc, screen) = fixture();
    check("kitchen-sink.png", render(&doc, &[screen], 1.0, ImageFormat::Png).unwrap());
    check("kitchen-sink@2x.png", render(&doc, &[screen], 2.0, ImageFormat::Png).unwrap());
}

#[test]
fn rich_text_matches_the_golden_image() {
    let (doc, screen) = fixture_of(RICH_TEXT);
    check("rich-text.png", render(&doc, &[screen], 1.0, ImageFormat::Png).unwrap());
    check("rich-text@2x.png", render(&doc, &[screen], 2.0, ImageFormat::Png).unwrap());
}

#[test]
fn layers_export_with_room_for_shadows_and_arrowheads() {
    let (doc, screen) = fixture();
    let find = |name: &str| *doc.children(screen).iter().find(|c| doc.get(**c).unwrap().name == name).unwrap();
    let card = vangogh_render::export_bounds(&doc, find("Card")).unwrap();
    // 200×120 plus the shadow's reach (y 8 + blur 24·1.5 + 2 = 46) on every side.
    assert_eq!((card.w, card.h), (200.0 + 92.0, 120.0 + 92.0));
    let png = render(&doc, &[find("Arrow")], 1.0, ImageFormat::Png).unwrap();
    let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
    assert_eq!(img.height(), 14, "a 2 px line with room for its arrowhead (7 px each side)");
    let jpg = render(&doc, &[find("Check")], 2.0, ImageFormat::Jpg).unwrap();
    assert_eq!(&jpg[..3], &[0xFF, 0xD8, 0xFF], "JPEG");
}

#[test]
fn jpg_exports_over_white_where_the_layer_is_see_through() {
    // U17: a gradient top fill that fades out, with round corners: what shows through is white
    // (JPEG has no alpha; a transparent canvas encodes as black).
    let (doc, rect) = fixture_of(
        r##"<Rect name="G" x=0 y=0 w=40 h=40 radius=20 fill="linear-gradient(90deg, #0000FF, #0000FF00)"/>"##,
    );
    let img = Image::from_encoded(Data::new_copy(&render(&doc, &[rect], 1.0, ImageFormat::Jpg).unwrap())).unwrap();
    let px = |x: i32, y: i32| {
        let mut out = [0u8; 4];
        let info =
            skia_safe::ImageInfo::new((1, 1), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Premul, None);
        assert!(img.read_pixels(&info, &mut out, 4, (x, y), skia_safe::image::CachingHint::Allow));
        out
    };
    let corner = px(0, 0);
    assert!(corner[..3].iter().all(|c| *c > 245), "the round corner is white: {corner:?}");
    let faded = px(38, 20);
    assert!(faded[0] > 200 && faded[1] > 200, "the faded end shows white through: {faded:?}");
    let solid = px(2, 20);
    assert!(solid[2] > 200 && solid[0] < 60, "the opaque end is blue: {solid:?}");
}

#[test]
fn groups_and_unclipped_frames_export_what_their_layers_draw() {
    // H1 R15: only the group's own box was exported, cutting off its layers' shadows and strokes.
    let markup = r##"<Frame name="Open" x=0 y=0 w=100 h=100 clip=false>
  <Group name="G"><Rect name="R" x=0 y=0 w=100 h=100 fill="#FF0000" stroke="#000000" strokeWeight=10 strokeAlign="outside" shadow="0 0 20 0 #00000080"/></Group>
  <Rect name="Hidden" x=500 y=0 w=10 h=10 hidden/>
</Frame>"##;
    let (doc, frame) = fixture_of(markup);
    let id = |name: &str| doc.document().nodes.values().find(|n| n.name == name).unwrap().id;
    let child = vangogh_render::export_bounds(&doc, id("R")).unwrap();
    assert!(child.w > 140.0, "the stroke and the shadow's reach: {child:?}");
    assert_eq!(vangogh_render::export_bounds(&doc, id("G")).unwrap(), child);
    assert_eq!(vangogh_render::export_bounds(&doc, frame).unwrap(), child, "hidden layers don't count");
    let png = render(&doc, &[id("G")], 1.0, ImageFormat::Png).unwrap();
    let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
    assert_eq!((img.width() as f64, img.height() as f64), (child.w, child.h));
}

#[test]
fn image_fills_draw_from_the_blob_store() {
    // A 2×1 PNG: red then blue.
    let png: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00,
        0x00, 0x02, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x7B, 0x40, 0xE8, 0xDD, 0x00, 0x00, 0x00,
        0x0F, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xC0, 0xC0, 0xF0, 0x1F, 0x00, 0x07, 0x00,
        0x01, 0xFF, 0x7E, 0x08, 0xB1, 0xD0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let blobs = tempfile::tempdir().unwrap();
    let hash = "c".repeat(64);
    std::fs::write(blobs.path().join(&hash), png).unwrap();
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    let reg = Registry::standard();
    let (_, sel) = reg
        .exec(
            &mut doc,
            &mut ids,
            Actor::System,
            "image.place",
            json!({"hash": hash, "width": 2, "height": 1, "w": 100, "h": 50}),
        )
        .unwrap();
    let id = sel.unwrap()[0];
    let src = vangogh_render::BlobDir::new(blobs.path());
    let png = vangogh_render::render_with(&doc, &src, &[id], 1.0, ImageFormat::Png).unwrap();
    let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
    let info = skia_safe::ImageInfo::new_n32((100, 50), skia_safe::AlphaType::Unpremul, None);
    let mut px = vec![0u8; 100 * 50 * 4];
    assert!(img.read_pixels(&info, &mut px, 400, (0, 0), skia_safe::image::CachingHint::Allow));
    let at = |x: usize, y: usize| {
        let i = (y * 100 + x) * 4;
        // N32 is BGRA on little-endian hosts.
        (px[i + 2], px[i + 1], px[i])
    };
    assert_eq!(at(10, 25), (255, 0, 0), "left half red");
    assert_eq!(at(90, 25), (0, 0, 255), "right half blue");
    // The edge rows and columns are the image's own pixels, opaque (decal sampling faded them).
    for (x, y) in [(10, 0), (0, 25), (99, 25), (90, 49)] {
        assert_eq!(px[(y * 100 + x) * 4 + 3], 255, "opaque at the image's edge ({x}, {y})");
    }
    assert_eq!(at(10, 0), (255, 0, 0));
    // A missing blob draws nothing (transparent), it doesn't fail.
    let none = vangogh_render::BlobDir::new(blobs.path().join("missing"));
    let png = vangogh_render::render_with(&doc, &none, &[id], 1.0, ImageFormat::Png).unwrap();
    let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
    assert!(img.read_pixels(&info, &mut px, 400, (0, 0), skia_safe::image::CachingHint::Allow));
    assert_eq!(px[(25 * 100 + 50) * 4 + 3], 0);

    // P3.8b: in a Display P3 document, colour values are drawn as they are (now P3 colours), images
    // are converted into P3 (sRGB red is a duller P3 red), and the PNG is tagged Display P3.
    let rect = reg
        .exec(
            &mut doc,
            &mut ids,
            Actor::System,
            "shape.createRectangle",
            json!({"x": 0, "y": 60, "w": 100, "h": 10, "fill": "#FF0000"}),
        )
        .unwrap()
        .1
        .unwrap()[0];
    reg.exec(&mut doc, &mut ids, Actor::System, "document.setColorProfile", json!({"profile": "displayP3"})).unwrap();
    let png = vangogh_render::render_with(&doc, &src, &[id, rect], 1.0, ImageFormat::Png).unwrap();
    let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
    let read = |space: Option<skia_safe::ColorSpace>| {
        let info = skia_safe::ImageInfo::new_n32((100, 70), skia_safe::AlphaType::Unpremul, space);
        let mut px = vec![0u8; 100 * 70 * 4];
        assert!(img.read_pixels(&info, &mut px, 400, (0, 0), skia_safe::image::CachingHint::Allow));
        move |x: usize, y: usize| {
            let i = (y * 100 + x) * 4;
            (px[i + 2], px[i + 1], px[i])
        }
    };
    let at = read(None); // the stored values
    assert_eq!(at(50, 65), (255, 0, 0), "#FF0000 is P3's red, drawn as is");
    let (r, g, b) = at(10, 25);
    assert!(
        (228..=240).contains(&r) && (40..=60).contains(&g) && (25..=45).contains(&b),
        "sRGB red in P3: ({r}, {g}, {b})"
    );
    // Tagged Display P3: read as P3 the values stay, read as sRGB the image's red is red again.
    let p3 = read(Some(vangogh_render::color_space(vangogh_schema::ColorProfile::DisplayP3)));
    let close =
        |a: (u8, u8, u8), b: (u8, u8, u8)| a.0.abs_diff(b.0) <= 2 && a.1.abs_diff(b.1) <= 2 && a.2.abs_diff(b.2) <= 2;
    assert!(close(p3(10, 25), (r, g, b)), "the PNG carries the Display P3 profile: {:?}", p3(10, 25));
    assert!(close(read(Some(skia_safe::ColorSpace::new_srgb()))(10, 25), (255, 0, 0)));
}

#[test]
fn drop_shadows_are_cut_by_the_shapes_coverage() {
    // CAT.2: under a translucent fill the shape cuts its shadow out by how much of each pixel it
    // covers, so its anti-aliased edge stays smooth (a mask of "any alpha" made it jagged and cut
    // the shadow under the whole soft edge).
    let (doc, screen) = fixture_of(
        r##"<Screen name="Shadow" device="custom" x=0 y=0 w=120 h=120 fill="#FFFFFF">
  <Ellipse name="Disc" x=30 y=30 w=60 h=60 fill="#1473E640" stroke="#1E1E1E" strokeWeight=1 shadow="0 0 6 0 #000000"/>
</Screen>"##,
    );
    check("shadow-cutout@2x.png", render(&doc, &[screen], 2.0, ImageFormat::Png).unwrap());
}

#[test]
fn boolean_groups_draw_their_combined_shape() {
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    let reg = Registry::standard();
    let mut exec = |doc: &mut Doc, cmd: &str, args: serde_json::Value| {
        reg.exec(doc, &mut ids, Actor::System, cmd, args).unwrap().1.unwrap_or_default()
    };
    let a = exec(&mut doc, "shape.createRectangle", json!({"x": 0, "y": 0, "w": 100, "h": 100, "fill": "#FF0000"}))[0];
    let b = exec(&mut doc, "shape.createRectangle", json!({"x": 50, "y": 0, "w": 100, "h": 100, "fill": "#00FF00"}))[0];
    let g = exec(&mut doc, "boolean.create", json!({"ids": [a.to_string(), b.to_string()], "op": "subtract"}))[0];
    let alpha_at = |doc: &Doc, x: usize, y: usize| {
        let png = render(doc, &[g], 1.0, ImageFormat::Png).unwrap();
        let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
        let (w, h) = (img.width() as usize, img.height() as usize);
        let info = skia_safe::ImageInfo::new_n32((w as i32, h as i32), skia_safe::AlphaType::Unpremul, None);
        let mut px = vec![0u8; w * h * 4];
        assert!(img.read_pixels(&info, &mut px, w * 4, (0, 0), skia_safe::image::CachingHint::Allow));
        let i = (y * w + x) * 4;
        (px[i + 2], px[i + 1], px[i], px[i + 3])
    };
    // Subtract: the red square without the overlap; the green square isn't drawn at all.
    assert_eq!(alpha_at(&doc, 25, 50), (255, 0, 0, 255));
    assert_eq!(alpha_at(&doc, 75, 50).3, 0, "the overlap is cut out");
    assert_eq!(alpha_at(&doc, 125, 50).3, 0, "the subtracted shape doesn't draw");
    exec(&mut doc, "boolean.setOp", json!({"ids": [g.to_string()], "op": "intersect"}));
    assert_eq!(alpha_at(&doc, 75, 50), (255, 0, 0, 255), "intersect keeps only the overlap");
    assert_eq!(alpha_at(&doc, 25, 50).3, 0);
}

#[test]
fn masks_show_layers_only_where_the_mask_is() {
    let (doc, screen) = fixture_of(
        r##"<Screen name="Masks" device="custom" x=0 y=0 w=300 h=100 fill="#FFFFFF">
  <Group name="Alpha">
    <Ellipse name="Circle" x=0 y=0 w=100 h=100 fill="#00000080" mask/>
    <Rect name="Red" x=0 y=0 w=100 h=100 fill="#FF0000"/>
  </Group>
  <Group name="Vector">
    <Ellipse x=100 y=0 w=100 h=100 fill="#00000020" mask="vector"/>
    <Rect x=100 y=0 w=100 h=100 fill="#00FF00"/>
  </Group>
  <Group name="Luminance">
    <Rect x=200 y=0 w=50 h=100 fill="#FFFFFF" mask="luminance"/>
    <Rect x=200 y=0 w=100 h=100 fill="#0000FF"/>
  </Group>
</Screen>"##,
    );
    let png = render(&doc, &[screen], 1.0, ImageFormat::Png).unwrap();
    let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
    let info = skia_safe::ImageInfo::new_n32((300, 100), skia_safe::AlphaType::Unpremul, None);
    let mut px = vec![0u8; 300 * 100 * 4];
    assert!(img.read_pixels(&info, &mut px, 1200, (0, 0), skia_safe::image::CachingHint::Allow));
    let at = |x: usize, y: usize| {
        let i = (y * 300 + x) * 4;
        (px[i + 2], px[i + 1], px[i])
    };
    // Alpha: half-transparent mask → red at half strength over white; outside the circle: white.
    let (r, g, _) = at(50, 50);
    assert!(r == 255 && (120..=136).contains(&g), "alpha mask at 50%: {:?}", at(50, 50));
    assert_eq!(at(3, 3), (255, 255, 255), "outside the circle the red is hidden");
    // Vector: the outline counts, not the mask's faint paint.
    assert_eq!(at(150, 50), (0, 255, 0));
    assert_eq!(at(103, 3), (255, 255, 255));
    // Luminance: white shows (left half), nothing outside the mask.
    assert_eq!(at(225, 50), (0, 0, 255));
    assert_eq!(at(275, 50), (255, 255, 255));
}

#[test]
fn flattened_regions_fill_with_their_own_rules() {
    // An evenodd ring (hole 25–75) and a square over its corner, flattened into one vector: two
    // regions, evenodd and nonzero. Drawn as one evenodd path, the overlap used to cancel out.
    let (mut doc, screen) = fixture_of(
        r##"<Screen name="Regions" device="custom" x=0 y=0 w=100 h=100 fill="#FFFFFF">
  <Vector name="Ring" x=0 y=0 d="M0 0 H100 V100 H0 Z M25 25 V75 H75 V25 Z" fillRule="evenodd" fill="#2680EB"/>
  <Rect name="Corner" x=0 y=0 w=20 h=20 fill="#2680EB"/>
</Screen>"##,
    );
    let kids: Vec<String> = doc.children(screen).iter().map(|k| k.to_string()).collect();
    let mut ids = IdGen::for_session(1, &doc);
    let (_, sel) =
        Registry::standard().exec(&mut doc, &mut ids, Actor::System, "node.flatten", json!({ "ids": kids })).unwrap();
    let v = doc.get(sel.unwrap()[0]).unwrap();
    let rules: Vec<_> = v.vector.as_ref().unwrap().regions.iter().map(|r| r.winding_rule).collect();
    assert_eq!(rules.len(), 2, "two regions: {rules:?}");
    assert_ne!(rules[0], rules[1], "with different rules");
    let png = render(&doc, &[screen], 1.0, ImageFormat::Png).unwrap();
    let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
    let info = skia_safe::ImageInfo::new_n32((100, 100), skia_safe::AlphaType::Unpremul, None);
    let mut px = vec![0u8; 100 * 100 * 4];
    assert!(img.read_pixels(&info, &mut px, 400, (0, 0), skia_safe::image::CachingHint::Allow));
    let at = |x: usize, y: usize| {
        let i = (y * 100 + x) * 4;
        (px[i + 2], px[i + 1], px[i])
    };
    let blue = (0x26, 0x80, 0xEB);
    assert_eq!(at(10, 10), blue, "the square's overlap with the ring is filled (union)");
    assert_eq!(at(50, 10), blue, "the ring");
    assert_eq!(at(50, 50), (255, 255, 255), "the ring's evenodd hole stays open");
}

#[test]
fn per_side_strokes_paint_only_their_sides() {
    let (doc, screen) = fixture_of(
        r##"<Screen name="Sides" device="custom" x=0 y=0 w=120 h=60 fill="#FFFFFF">
  <Rect x=10 y=10 w=100 h=40 fill="none" stroke="#FF0000" strokeWeights="0 0 4 0"/>
</Screen>"##,
    );
    let png = render(&doc, &[screen], 1.0, ImageFormat::Png).unwrap();
    let img = Image::from_encoded(Data::new_copy(&png)).unwrap();
    let info = skia_safe::ImageInfo::new_n32((120, 60), skia_safe::AlphaType::Unpremul, None);
    let mut px = vec![0u8; 120 * 60 * 4];
    assert!(img.read_pixels(&info, &mut px, 480, (0, 0), skia_safe::image::CachingHint::Allow));
    let at = |x: usize, y: usize| {
        let i = (y * 120 + x) * 4;
        (px[i + 2], px[i + 1], px[i])
    };
    assert_eq!(at(60, 48), (255, 0, 0), "the bottom side (inside: y 46–50)");
    assert_eq!(at(60, 12), (255, 255, 255), "no top side");
    assert_eq!(at(12, 30), (255, 255, 255), "no left side");
}

#[test]
fn exports_are_capped_at_64_megapixels() {
    // H1 R19: 9000² px is under the 16384 px side limit, but 81 MP would take seconds and 324 MB.
    let (doc, r) = fixture_of(r##"<Rect x=0 y=0 w=9000 h=9000 fill="#FF0000"/>"##);
    let err = render(&doc, &[r], 1.0, ImageFormat::Png).unwrap_err();
    assert!(matches!(err, vangogh_render::RenderError::TooLarge(9000, 9000)), "{err:?}");
    assert!(err.to_string().contains("64 megapixels; use a smaller scale"), "{err}");
    let png = render(&doc, &[r], 0.01, ImageFormat::Png).unwrap();
    assert_eq!(Image::from_encoded(Data::new_copy(&png)).unwrap().width(), 90);
}

/// The red channel at `(x, y)` of a page drawn with culling into a 200×200 view of `visible`.
fn culled_red_at(doc: &Doc, bounds: &vangogh_render::PageBounds, x: i32, y: i32) -> u8 {
    let mut surface = skia_safe::surfaces::raster_n32_premul((200, 200)).unwrap();
    let visible = vangogh_geometry::Rect::new(0.0, 0.0, 200.0, 200.0);
    surface.canvas().clear(skia_safe::Color::BLACK);
    vangogh_render::draw_page_culled(surface.canvas(), doc, bounds, visible, &[]);
    let info = skia_safe::ImageInfo::new_n32((200, 200), skia_safe::AlphaType::Unpremul, None);
    let mut px = vec![0u8; 200 * 200 * 4];
    assert!(surface.image_snapshot().read_pixels(&info, &mut px, 800, (0, 0), skia_safe::image::CachingHint::Allow));
    px[((y * 200 + x) * 4 + 2) as usize]
}

#[test]
fn culling_bounds_follow_each_transaction() {
    // H1 R18: the bounds are updated from what a transaction changed, not rebuilt.
    let (mut doc, a) = fixture_of(r##"<Rect name="A" x=-500 y=0 w=20 h=20 fill="#FF0000"/>"##);
    let page = doc.pages()[0];
    let mut bounds = vangogh_render::PageBounds::new(&doc, page);
    let mut ids = IdGen::for_session(1, &doc);
    let reg = Registry::standard();
    let mut exec = |doc: &mut Doc, bounds: &mut vangogh_render::PageBounds, cmd: &str, args: serde_json::Value| {
        let (applied, sel) = reg.exec(doc, &mut ids, Actor::System, cmd, args).unwrap();
        bounds.update(doc, &applied.changes);
        sel.unwrap_or_default()
    };
    assert_eq!(culled_red_at(&doc, &bounds, 10, 10), 0, "out of view");
    exec(&mut doc, &mut bounds, "node.translate", json!({ "ids": [a.to_string()], "dx": 500 }));
    assert_eq!(culled_red_at(&doc, &bounds, 10, 10), 255, "moved into view");
    let b = exec(
        &mut doc,
        &mut bounds,
        "markup.apply",
        json!({ "markup": r##"<Rect x=100 y=100 w=20 h=20 fill="#FF0000"/>"## }),
    );
    assert_eq!(culled_red_at(&doc, &bounds, 110, 110), 255, "created in view");
    exec(&mut doc, &mut bounds, "node.delete", json!({ "ids": [a.to_string()] }));
    assert_eq!(culled_red_at(&doc, &bounds, 10, 10), 0, "deleted");
    assert_eq!(culled_red_at(&doc, &bounds, 110, 110), 255, "still drawn after the list changed");
    exec(&mut doc, &mut bounds, "node.translate", json!({ "ids": [b[0].to_string()], "dx": 500 }));
    assert_eq!(culled_red_at(&doc, &bounds, 110, 110), 0, "moved out of view");
}

#[test]
fn remembered_text_layouts_follow_edits() {
    // Text layouts are reused across frames (H1 R18), never once the text has changed.
    let (mut doc, t) = fixture_of(r##"<Text name="T" x=0 y=0 size=20 fill="#000000">Hi</Text>"##);
    let width = |doc: &Doc| {
        let png = render(doc, &[t], 1.0, ImageFormat::Png).unwrap();
        Image::from_encoded(Data::new_copy(&png)).unwrap().width()
    };
    let narrow = width(&doc);
    assert_eq!(width(&doc), narrow);
    let mut ids = IdGen::for_session(1, &doc);
    Registry::standard()
        .exec(
            &mut doc,
            &mut ids,
            Actor::System,
            "text.setContent",
            json!({ "id": t.to_string(), "characters": "Hi there, vanGogh" }),
        )
        .unwrap();
    assert!(width(&doc) > narrow * 3, "laid out again for the new text");
}
