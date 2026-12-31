//! `vangogh render` end to end: a file made with the CLI renders to a PNG of the right size, a JPG and a PDF.

use std::process::Command;

fn vangogh(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_vangogh")).args(args).output().expect("runs")
}

#[test]
fn renders_layers_to_png_jpg_and_pdf() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.vangogh");
    let f = file.to_str().unwrap();
    assert!(vangogh(&["new", f]).status.success());
    let out = vangogh(&["exec", f, "shape.createRectangle", r##"{"x":10,"y":10,"w":40,"h":30,"fill":"#1473E6"}"##]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

    let png = dir.path().join("a.png");
    let out = vangogh(&["render", f, png.to_str().unwrap(), "--scale", "2"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let bytes = std::fs::read(&png).unwrap();
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    // IHDR width/height (big-endian) at bytes 16..24: 40×30 at 2x.
    assert_eq!(u32::from_be_bytes(bytes[16..20].try_into().unwrap()), 80);
    assert_eq!(u32::from_be_bytes(bytes[20..24].try_into().unwrap()), 60);

    let jpg = dir.path().join("a.jpg");
    assert!(vangogh(&["render", f, jpg.to_str().unwrap()]).status.success());
    assert_eq!(&std::fs::read(&jpg).unwrap()[..2], &[0xFF, 0xD8]);

    // PDFs are vector, one page per layer.
    let pdf = dir.path().join("a.pdf");
    assert!(vangogh(&["render", f, pdf.to_str().unwrap()]).status.success());
    let bytes = std::fs::read(&pdf).unwrap();
    assert!(bytes.starts_with(b"%PDF-") && String::from_utf8_lossy(&bytes).contains("/Count 1"));

    let bad = vangogh(&["render", f, dir.path().join("a.gif").to_str().unwrap()]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("use .png, .jpg or .pdf"));
}

#[test]
fn portable_designs_survive_edits_and_missing_images_cannot_overwrite_an_export() {
    use std::fs;
    use vangogh_render::skia_safe::{Color, Data, EncodedImageFormat, Image};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Image.vangogh");
    let out = dir.path().join("Photo.png");
    let (file, png) = (path.to_str().unwrap(), out.to_str().unwrap());
    let mut surface = vangogh_render::raster_surface((2, 1)).unwrap();
    surface.canvas().clear(Color::RED);
    let red = surface.image_snapshot().encode(None, EncodedImageFormat::PNG, 100).unwrap().as_bytes().to_vec();
    let hash = vangogh_io::sha256_hex(&red);
    assert!(vangogh(&["new", file]).status.success());
    let place = serde_json::json!({"hash":hash,"width":2,"height":1}).to_string();
    assert!(vangogh(&["exec", file, "image.place", &place]).status.success());
    let doc = vangogh_io::load(&path).unwrap();
    let carried = vangogh_io::CarriedImages::from([(hash.clone(), red.clone())]);
    vangogh_io::save_with_images(&path, doc.document(), &carried).unwrap();
    assert!(vangogh(&["validate", file]).status.success());
    let rename = serde_json::json!({"id":doc.pages()[0],"name":"Edited"}).to_string();
    let result = vangogh(&["exec", file, "node.rename", &rename]);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let (edited, images) = vangogh_io::load_with_images(&path).unwrap();
    assert_eq!(edited.get(doc.pages()[0]).unwrap().name, "Edited");
    assert_eq!(images, carried);
    let rendered = vangogh(&["render", file, png]);
    assert!(rendered.status.success(), "{}", String::from_utf8_lossy(&rendered.stderr));
    let saved = fs::read(&out).unwrap();
    let image = Image::from_encoded(Data::new_copy(&saved)).unwrap();
    assert_eq!((image.width(), image.height()), (2, 1));

    vangogh_io::save(&path, edited.document()).unwrap();
    let blobs = dir.path().join(".vangogh/blobs");
    for damaged in [false, true] {
        if damaged {
            fs::create_dir_all(&blobs).unwrap();
            fs::write(blobs.join(&hash), b"wrong").unwrap();
        }
        let result = vangogh(&["render", file, png]);
        assert!(!result.status.success());
        assert!(String::from_utf8_lossy(&result.stderr).contains(&hash));
        assert_eq!(fs::read(&out).unwrap(), saved);
    }
    fs::write(blobs.join(&hash), &red).unwrap();
    assert!(vangogh(&["render", file, png]).status.success());
    assert_eq!(fs::read(&out).unwrap(), saved);

    let invalid = vangogh_io::snapshot(doc.document(), &[(hash, b"wrong".to_vec())].into());
    fs::write(&path, &invalid).unwrap();
    assert!(!vangogh(&["validate", file]).status.success());
    assert!(!vangogh(&["exec", file, "node.rename", &rename]).status.success());
    assert_eq!(fs::read(&path).unwrap(), invalid);
}
