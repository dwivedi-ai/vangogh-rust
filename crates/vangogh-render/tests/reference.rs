//! Reference designs (P3.X1): ten screens authored in markup, covering vectors, booleans, masks,
//! gradients, images, effects, blend modes, rich and multi-script text, strokes and auto layout.
//! Each is a `.vangogh` file in `tests/reference/` (what `e2e:skia` imports into the editor) with its
//! golden image next to it. Checks (docs/PHASE5_GATE.md §5):
//! - native: the golden, within 8/255 on ≥ 99.8 % of pixels;
//! - PDF (`mutool draw -r 144`) against the native 2× render: ≤ 2 % of pixels off by > 24/255;
//! - the browser engine and the SVG export are compared in `e2e:skia`.
//!
//! A fixture-specific tolerance goes in `tests/reference/tolerances.json` with its reason.
//! `BLESS=1 cargo test -p vangogh-render --test reference` writes the `.vangogh` files from the markup
//! below and the goldens; look at them before committing.

use base64::Engine as _;
use serde_json::{Value, json};
use sha2::Digest as _;
use skia_safe::{Data, Image};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_render::{ImageFormat, ImageSource, render_pdf_with, render_with};
use vangogh_schema::{Document, NodeId};

/// `{IMG}` stands for the reference photo's blob hash.
const DESIGNS: [(&str, &str); 10] = [
    (
        "vectors",
        r##"<Screen name="Vectors" device="custom" w=360 h=240 fill="#FFFFFF">
  <Vector name="Wave" x=20 y=16 d="M0 40 C40 0 80 80 120 40 C160 0 200 80 240 40" stroke="#1473E6" strokeWeight=4 cap="round"/>
  <Vector name="Ring" x=20 y=104 d="M0 0 H96 V96 H0 Z M24 24 V72 H72 V24 Z" fillRule="evenodd" fill="#2680EB"/>
  <Vector name="Blob" x=136 y=104 d="M48 0 C80 0 96 24 96 48 C96 80 64 96 40 92 C16 88 0 64 4 40 C8 16 24 0 48 0 Z" fill="#2D9D78" stroke="#1E1E1E" strokeWeight=2/>
  <Polygon name="Hexagon" x=264 y=16 w=76 h=76 points=6 fill="#F5A623"/>
  <Star name="Star" x=256 y=112 w=88 h=88 points=7 inner=0.5 fill="#D7373F" stroke="#7A1F24" strokeWeight=2 join="round"/>
  <Line name="Arrow" x1=20 y1=222 x2=232 y2=222 stroke="#1E1E1E" strokeWeight=2 arrow="both"/>
</Screen>"##,
    ),
    (
        "booleans",
        r##"<Screen name="Booleans" device="custom" w=360 h=240 fill="#FFFFFF">
  <Boolean name="Union" op="union" fill="#1473E6"><Rect x=24 y=20 w=64 h=64/><Ellipse x=56 y=52 w=64 h=64/></Boolean>
  <Boolean name="Subtract" op="subtract" fill="#2D9D78"><Rect x=200 y=20 w=88 h=88 radius=12/><Ellipse x=236 y=56 w=64 h=64/></Boolean>
  <Boolean name="Intersect" op="intersect" fill="#F5A623"><Ellipse x=24 y=132 w=92 h=92/><Rect x=64 y=132 w=92 h=92/></Boolean>
  <Boolean name="Exclude" op="exclude" fill="#D7373F" stroke="#1E1E1E" strokeWeight=2><Star x=200 y=132 w=92 h=92 points=5 inner=0.5/><Ellipse x=226 y=158 w=40 h=40/></Boolean>
</Screen>"##,
    ),
    (
        "masks",
        r##"<Screen name="Masks" device="custom" w=360 h=240 fill="#FFFFFF">
  <Group name="Alpha">
    <Ellipse name="Alpha mask" x=20 y=16 w=144 h=144 fill="#000000" mask/>
    <Rect x=20 y=16 w=144 h=144 fill="linear-gradient(135deg, #1473E6, #D7373F)"/>
    <Rect x=20 y=72 w=144 h=32 fill="#FFFFFF"/>
  </Group>
  <Group name="Vector">
    <Star name="Vector mask" x=196 y=16 w=144 h=144 points=5 inner=0.5 fill="#00000033" mask="vector"/>
    <Rect x=196 y=16 w=144 h=144 fill="#2D9D78"/>
    <Ellipse x=236 y=56 w=64 h=64 fill="#F5A623"/>
  </Group>
  <Group name="Luminance">
    <Rect name="Luminance mask" x=20 y=180 w=320 h=44 fill="linear-gradient(90deg, #000000, #FFFFFF)" mask="luminance"/>
    <Rect x=20 y=180 w=320 h=44 fill="#7A3EF0"/>
  </Group>
</Screen>"##,
    ),
    (
        "gradients",
        r##"<Screen name="Gradients" device="custom" w=360 h=240 fill="#FFFFFF">
  <Rect name="Linear" x=20 y=20 w=150 h=90 radius=8 fill="linear-gradient(45deg, #1473E6, #2D9D78, #F5A623)"/>
  <Ellipse name="Radial" x=190 y=20 w=150 h=90 fill="radial-gradient(#FFFFFF, #1473E6)"/>
  <Rect name="Conic" x=20 y=130 w=150 h=90 radius=8 fill="conic-gradient(#D7373F, #F5A623, #2D9D78, #1473E6, #D7373F)"/>
  <Rect name="Diamond" x=190 y=130 w=150 h=90 radius=8 fill="diamond-gradient(#FFFFFF, #7A3EF0)" stroke="linear-gradient(90deg, #1E1E1E, #D7373F)" strokeWeight=4/>
</Screen>"##,
    ),
    (
        "images",
        r##"<Screen name="Images" device="custom" w=360 h=240 fill="#F4F5F7">
  <Rect name="Fill" x=20 y=20 w=150 h=100 radius=12 fill="image({IMG} 96x64 fill)"/>
  <Rect name="Fit" x=190 y=14 w=150 h=112 fill="#1E1E1E image({IMG} 96x64 fit)"/>
  <Rect name="Tile" x=20 y=140 w=150 h=80 fill="image({IMG} 96x64 tile)"/>
  <Ellipse name="Avatar" x=224 y=134 w=84 h=84 fill="image({IMG} 96x64 fill)" stroke="#FFFFFF" strokeWeight=4 strokeAlign="outside" shadow="0 4 12 0 #00000040"/>
</Screen>"##,
    ),
    (
        "effects",
        r##"<Screen name="Effects" device="custom" w=360 h=240 fill="#EEF1F5">
  <Rect name="Shadows" x=24 y=24 w=140 h=80 radius=12 fill="#FFFFFF" shadow="0 8 24 0 #0000002E, 0 1 2 0 #00000026"/>
  <Rect name="Inner" x=196 y=24 w=140 h=80 radius=12 fill="#FFFFFF" innerShadow="0 4 8 0 #1473E680"/>
  <Ellipse name="Blur" x=40 y=132 w=80 h=80 fill="#D7373F" blur=8/>
  <Ellipse name="Behind" x=196 y=128 w=72 h=72 fill="#1473E6"/>
  <Rect name="Glass" x=220 y=148 w=116 h=72 radius=12 fill="#FFFFFF66" bgBlur=10/>
</Screen>"##,
    ),
    (
        "blend",
        r##"<Screen name="Blend" device="custom" w=360 h=240 fill="linear-gradient(90deg, #1473E6, #F5A623)">
  <Rect name="Multiply" x=20 y=30 w=70 h=70 radius=8 fill="#D7373F" blend="multiply"/>
  <Rect name="Screen" x=105 y=30 w=70 h=70 radius=8 fill="#D7373F" blend="screen"/>
  <Rect name="Overlay" x=190 y=30 w=70 h=70 radius=8 fill="#D7373F" blend="overlay"/>
  <Rect name="Darken" x=275 y=30 w=70 h=70 radius=8 fill="#D7373F" blend="darken"/>
  <Rect name="Lighten" x=20 y=140 w=70 h=70 radius=8 fill="#D7373F" blend="lighten"/>
  <Rect name="Difference" x=105 y=140 w=70 h=70 radius=8 fill="#D7373F" blend="difference"/>
  <Rect name="Exclusion" x=190 y=140 w=70 h=70 radius=8 fill="#D7373F" blend="exclusion"/>
  <Rect name="Luminosity" x=275 y=140 w=70 h=70 radius=8 fill="#D7373F" blend="luminosity" opacity=0.8/>
</Screen>"##,
    ),
    (
        "text",
        r##"<Screen name="Text" device="custom" w=360 h=264 fill="#FFFFFF">
  <Text name="Heading" x=20 y=14 size=24 weight=700 fill="#1E1E1E">Ship <span color="#1473E6">faster</span> with <i>vanGogh</i></Text>
  <Text name="Body" x=20 y=52 w=200 size=13 lineHeight=20 paragraphSpacing=6 fill="#3E3E3E">Plain, <b>bold</b>, <u>underlined</u> and <s>struck</s>.
<li>Bullets</li>
<li ordered>First</li>
<li ordered>Second</li></Text>
  <Text name="Label" x=236 y=52 size=11 weight=600 letterSpacing=1.5 case="upper" fill="#909090">Section label</Text>
  <Text name="Clamp" x=236 y=76 w=110 size=13 truncate maxLines=2 fill="#1E1E1E">Far too long to fit in two lines of this box.</Text>
  <Text name="Scripts" x=20 y=182 size=18 fill="#1E1E1E">Hello مرحبا 你好 नमस्ते</Text>
  <Text name="Gradient" x=20 y=214 size=28 weight=800 fill="linear-gradient(90deg, #1473E6, #D7373F)">Gradient</Text>
</Screen>"##,
    ),
    (
        "strokes",
        r##"<Screen name="Strokes" device="custom" w=360 h=240 fill="#FFFFFF">
  <Rect name="Inside" x=24 y=24 w=80 h=60 fill="#E8F1FC" stroke="#1473E6" strokeWeight=8 strokeAlign="inside"/>
  <Rect name="Center" x=140 y=24 w=80 h=60 fill="#E8F1FC" stroke="#1473E6" strokeWeight=8 strokeAlign="center"/>
  <Rect name="Outside" x=256 y=24 w=80 h=60 fill="#E8F1FC" stroke="#1473E6" strokeWeight=8 strokeAlign="outside"/>
  <Rect name="Dashed" x=24 y=120 w=120 h=88 radius=16 fill="none" stroke="#D7373F" strokeWeight=3 dash="10 6" cap="round"/>
  <Rect name="Bottom only" x=180 y=120 w=150 h=40 fill="#F4F5F7" stroke="#1E1E1E" strokeWeights="0 0 4 0"/>
  <Vector name="Zigzag" x=180 y=180 d="M0 20 L40 0 L80 20 L120 0 L150 20" stroke="#2D9D78" strokeWeight=6 join="bevel" cap="square"/>
</Screen>"##,
    ),
    (
        "autolayout",
        r##"<Screen name="Auto layout" device="custom" w=360 h=240 fill="#F4F5F7" layout="vertical" padding="16" gap=12>
  <Frame name="Header" layout="horizontal" sizingH="fill" padding="10 14" gap=8 crossAlign="center" fill="#FFFFFF" radius=8>
    <Ellipse w=24 h=24 fill="#1473E6"/>
    <Text size=14 weight=600 fill="#1E1E1E">Inbox</Text>
    <Rect w="fill" h=1 fill="none"/>
    <Text size=12 fill="#909090">12 new</Text>
  </Frame>
  <Frame name="Grid" layout="grid" columns="1fr 1fr 1fr" columnGap=8 rowGap=8 sizingH="fill">
    <Rect w="fill" h=36 radius=6 fill="#1473E6"/>
    <Rect w="fill" h=36 radius=6 fill="#2D9D78"/>
    <Rect w="fill" h=36 radius=6 fill="#F5A623"/>
    <Rect w="fill" h=36 radius=6 fill="#D7373F"/>
    <Rect w="fill" h=36 radius=6 fill="#7A3EF0"/>
    <Rect w="fill" h=36 radius=6 fill="#1E1E1E"/>
  </Frame>
  <Frame name="Buttons" layout="horizontal" gap="auto" sizingH="fill">
    <Frame layout="horizontal" padding="8 16" fill="#FFFFFF" radius=6 stroke="#D0D5DD"><Text size=13 fill="#1E1E1E">Cancel</Text></Frame>
    <Frame layout="horizontal" padding="8 16" fill="#1473E6" radius=6><Text size=13 weight=600 fill="#FFFFFF">Save</Text></Frame>
  </Frame>
</Screen>"##,
    ),
];

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/reference")
}

/// The image the `images` design paints with: a 96×64 PNG drawn here (a sky, a sun, hills).
fn photo() -> Vec<u8> {
    use skia_safe::gradient::{Colors, Gradient, Interpolation, shaders};
    use skia_safe::{Color, Color4f, Paint, Point, TileMode, surfaces};
    let mut s = surfaces::raster_n32_premul((96, 64)).unwrap();
    let c = s.canvas();
    let mut sky = Paint::default();
    let stops = [Color4f::from(Color::from_rgb(0x52, 0x98, 0xED)), Color4f::from(Color::from_rgb(0xF5, 0xE6, 0xC8))];
    let g = Gradient::new(Colors::new(&stops, None, TileMode::Clamp, None), Interpolation::default());
    sky.set_shader(shaders::linear_gradient((Point::new(0.0, 0.0), Point::new(0.0, 64.0)), &g, None));
    c.draw_paint(&sky);
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_color(Color::from_rgb(0xF5, 0xA6, 0x23));
    c.draw_circle((70.0, 20.0), 10.0, &p);
    p.set_color(Color::from_rgb(0x2D, 0x9D, 0x78));
    c.draw_circle((24.0, 80.0), 40.0, &p);
    p.set_color(Color::from_rgb(0x1E, 0x6B, 0x50));
    c.draw_circle((80.0, 90.0), 44.0, &p);
    s.image_snapshot().encode(None, skia_safe::EncodedImageFormat::PNG, 100).unwrap().as_bytes().to_vec()
}

/// A design as a `.vangogh` file: its document and the images it uses (`blobs`), as the server's
/// "Save local copy" writes it.
fn author(markup: &str) -> Value {
    let png = photo();
    let hash = format!("{:x}", sha2::Sha256::digest(&png));
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    Registry::standard()
        .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": markup.replace("{IMG}", &hash) }))
        .expect("the design applies");
    let mut file = serde_json::to_value(doc.document()).unwrap();
    if markup.contains("{IMG}") {
        file["blobs"] = json!({ hash: base64::engine::general_purpose::STANDARD.encode(&png) });
    }
    file
}

/// Images from a `.vangogh` file's `blobs`.
struct Blobs(HashMap<String, Vec<u8>>);

impl ImageSource for Blobs {
    fn image(&self, hash: &str) -> Option<Image> {
        Image::from_encoded(Data::new_copy(self.0.get(hash)?))
    }
}

/// A design's document, images and screens (from its `.vangogh` file).
fn load(name: &str) -> (Doc, Blobs, Vec<NodeId>) {
    let path = dir().join(format!("{name}.vangogh"));
    let mut file: Value = serde_json::from_slice(
        &std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e} (BLESS=1 writes it)", path.display())),
    )
    .unwrap();
    let blobs = file
        .as_object_mut()
        .unwrap()
        .remove("blobs")
        .and_then(|b| serde_json::from_value::<BTreeMap<String, String>>(b).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|(h, b)| (h, base64::engine::general_purpose::STANDARD.decode(b).unwrap()))
        .collect();
    let document: Document = serde_json::from_value(file).unwrap();
    let doc = Doc::from_document(document).unwrap();
    let screens = doc.children(doc.pages()[0]).to_vec();
    (doc, Blobs(blobs), screens)
}

/// The `text` design's fallback fonts here (its golden is skipped where they differ, like multiscript).
fn text_fonts() -> BTreeMap<String, Option<String>> {
    [('م', "ar"), ('你', "zh"), ('न', "hi")]
        .into_iter()
        .map(|(c, locale)| (format!("{locale} {c}"), vangogh_render::fonts::fallback_family(Some(locale), c)))
        .collect()
}

/// Tolerances for a check: `tolerances.json` → { design: { pdf?, svg?, why } } (shares of pixels).
fn tolerance(name: &str, check: &str, default: f64) -> f64 {
    let all: Value = serde_json::from_slice(&std::fs::read(dir().join("tolerances.json")).unwrap()).unwrap();
    all[name][check].as_f64().unwrap_or(default)
}

fn rgba(img: &Image) -> (i32, i32, Vec<u8>) {
    let (w, h) = (img.width(), img.height());
    let info = skia_safe::ImageInfo::new((w, h), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Unpremul, None);
    let mut px = vec![0u8; (w * h * 4) as usize];
    assert!(img.read_pixels(&info, &mut px, (w * 4) as usize, (0, 0), skia_safe::image::CachingHint::Allow));
    (w, h, px)
}

/// Over white (what a PDF viewer shows, and what's under a transparent export).
fn on_white(img: &Image) -> Image {
    let mut s = skia_safe::surfaces::raster_n32_premul((img.width(), img.height())).unwrap();
    s.canvas().clear(skia_safe::Color::WHITE);
    s.canvas().draw_image(img, (0, 0), None);
    s.image_snapshot()
}

/// Share of pixels (over the common area; sizes may differ by a pixel of rounding) off by > `tol`.
fn off(a: &Image, b: &Image, tol: u8) -> f64 {
    let ((aw, ah, pa), (bw, bh, pb)) = (rgba(a), rgba(b));
    assert!((aw - bw).abs() <= 1 && (ah - bh).abs() <= 1, "sizes {aw}×{ah} vs {bw}×{bh}");
    let (w, h) = (aw.min(bw), ah.min(bh));
    let mut bad = 0;
    for y in 0..h {
        for x in 0..w {
            let (i, j) = (((y * aw + x) * 4) as usize, ((y * bw + x) * 4) as usize);
            if (0..4).any(|k| pa[i + k].abs_diff(pb[j + k]) > tol) {
                bad += 1;
            }
        }
    }
    bad as f64 / (w * h) as f64
}

#[test]
fn reference_designs_match_their_goldens() {
    let bless = std::env::var_os("BLESS").is_some();
    let mut failures = vec![];
    for (name, markup) in DESIGNS {
        let golden = dir().join(format!("{name}.png"));
        if bless {
            std::fs::create_dir_all(dir()).unwrap();
            let file = author(markup);
            std::fs::write(dir().join(format!("{name}.vangogh")), serde_json::to_string_pretty(&file).unwrap() + "\n")
                .unwrap();
        }
        let (doc, blobs, screens) = load(name);
        assert_eq!(screens.len(), 1, "{name}: one screen");
        let png = render_with(&doc, &blobs, &screens, 1.0, ImageFormat::Png).unwrap();
        let fonts_path = dir().join("text.fonts.json");
        if bless {
            std::fs::write(&golden, &png).unwrap();
            if name == "text" {
                std::fs::write(&fonts_path, serde_json::to_string_pretty(&text_fonts()).unwrap() + "\n").unwrap();
            }
            eprintln!("wrote {name}.vangogh and {name}.png");
            continue;
        }
        if name == "text" {
            let recorded: BTreeMap<String, Option<String>> =
                serde_json::from_slice(&std::fs::read(&fonts_path).unwrap()).unwrap();
            if recorded != text_fonts() {
                eprintln!("text: skipped, this machine's fallback fonts differ ({recorded:?} vs {:?})", text_fonts());
                continue;
            }
        }
        let want = Image::from_encoded(Data::new_copy(&std::fs::read(&golden).unwrap())).unwrap();
        let got = Image::from_encoded(Data::new_copy(&png)).unwrap();
        let share = off(&got, &want, 8);
        if share > 0.002 {
            std::fs::write(golden.with_extension("actual.png"), &png).unwrap();
            failures.push(format!("{name}: {:.2}% of pixels differ from the golden", share * 100.0));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn pdf_exports_match_the_native_render() {
    // `mutool draw` rasterizes the PDF (MuPDF, not Skia): an independent reader of what we wrote.
    if std::process::Command::new("mutool").arg("-v").output().is_err() {
        eprintln!("skipped: mutool isn't installed (dnf install mupdf)");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let mut report = vec![];
    let mut failures = vec![];
    for (name, _) in DESIGNS {
        let (doc, blobs, screens) = load(name);
        let pdf = render_pdf_with(&doc, &blobs, &screens, name).unwrap();
        let (pdf_path, png_path) = (tmp.path().join(format!("{name}.pdf")), tmp.path().join(format!("{name}.png")));
        std::fs::write(&pdf_path, pdf).unwrap();
        let out = std::process::Command::new("mutool")
            .args(["draw", "-q", "-r", "144", "-o"])
            .arg(&png_path)
            .arg(&pdf_path)
            .output()
            .unwrap();
        assert!(out.status.success(), "{name}: mutool: {}", String::from_utf8_lossy(&out.stderr));
        let mupdf = Image::from_encoded(Data::new_copy(&std::fs::read(&png_path).unwrap())).unwrap();
        let native = render_with(&doc, &blobs, &screens, 2.0, ImageFormat::Png).unwrap();
        let native = on_white(&Image::from_encoded(Data::new_copy(&native)).unwrap());
        let share = off(&on_white(&mupdf), &native, 24);
        let limit = tolerance(name, "pdf", 0.02);
        report.push(format!("{name}: {:.3}% > 24/255 (limit {:.1}%)", share * 100.0, limit * 100.0));
        if share > limit {
            let keep = dir().join(format!("{name}.pdf.actual.png"));
            std::fs::copy(&png_path, &keep).unwrap();
            failures.push(format!(
                "{name}: {:.2}% of pixels off by > 24/255 (wrote {})",
                share * 100.0,
                keep.display()
            ));
        }
    }
    eprintln!("PDF vs native:\n  {}", report.join("\n  "));
    assert!(failures.is_empty(), "{failures:#?}");
}
