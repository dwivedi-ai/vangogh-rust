//! Check all four brand/theme combinations on the CLI-generated screens.
//! Regenerate with BLESS=1 cargo test -p vangogh-cli --test integration reference_ds::.

use serde_json::json;
use skia_safe::{Data, Image};
use std::path::{Path, PathBuf};
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_render::skia_safe;
use vangogh_render::{ImageFormat, render};
use vangogh_schema::{ModeId, NodeId, NodeKind};

/// Register the fonts `fonts/fonts.json` lists (text is measured and drawn with them).
fn fonts(dir: &Path) {
    let list: Vec<serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("fonts.json")).unwrap()).unwrap();
    for f in list {
        let data = std::fs::read(dir.join(f["file"].as_str().unwrap())).unwrap();
        vangogh_render::fonts::register(f["family"].as_str().unwrap(), &data, 0, f["fallback"].as_str()).unwrap();
    }
}

/// The collection named `collection` and its mode named `mode`.
fn mode(doc: &Doc, collection: &str, mode: &str) -> (NodeId, ModeId) {
    let c =
        doc.document().nodes.values().find(|n| n.kind == NodeKind::VariableCollection && n.name == collection).unwrap();
    let m = c.variable_collection.as_ref().unwrap().modes.iter().find(|m| m.name == mode).unwrap();
    (c.id, m.mode_id)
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

pub fn check(ds: &Path, app: &Path) {
    fonts(&ds.join("fonts"));
    let doc = vangogh_io::load(app).unwrap();
    let reg = Registry::standard();
    let screens = ["S03 · Writing", "S10 · Not found", "S12 · vanGogh — Files", "S17 · vanGogh — Publish library"];
    let mut failed = vec![];
    for name in screens {
        let id = doc.document().nodes.values().find(|n| n.name == name).unwrap().id;
        for (brand, theme) in [("vanGogh", "Light"), ("vanGogh", "Dark"), ("Site", "Light"), ("Site", "Dark")] {
            let mut d = doc.clone();
            let mut ids = IdGen::for_session(7, &d);
            for (c, m) in [mode(&d, "Brand", brand), mode(&d, "Theme", theme)] {
                let args = json!({ "ids": [id], "collection": c, "mode": m });
                // The screen may already be in that mode.
                if let Err(e) = reg.exec(&mut d, &mut ids, Actor::System, "node.setMode", args) {
                    assert_eq!(e.code, "no_op", "{}", e.message);
                }
            }
            let png = render(&d, &[id], 0.5, ImageFormat::Png).unwrap();
            let file = format!("{}-{}-{}.png", &name[..3], brand.to_lowercase(), theme.to_lowercase());
            let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../vangogh-render/tests/golden/ds").join(&file);
            if std::env::var_os("BLESS").is_some() {
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(&path, &png).unwrap();
                continue;
            }
            assert!(path.exists(), "no golden {}: run with BLESS=1, then look at it", path.display());
            let want = Image::from_encoded(Data::new_copy(&std::fs::read(&path).unwrap())).unwrap();
            let got = Image::from_encoded(Data::new_copy(&png)).unwrap();
            // Bundled fonts make text machine-independent; allow anti-aliasing noise only.
            let d = diff(&got, &want, 8);
            if d > 0.002 {
                std::fs::write(path.with_extension("actual.png"), &png).unwrap();
                failed.push(format!("{file}: {:.2}% of pixels differ", d * 100.0));
            }
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}
