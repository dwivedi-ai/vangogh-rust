//! Multi-script text (P3.6c): Arabic, Hebrew, mixed LTR/RTL, Devanagari, CJK and emoji, shaped,
//! ordered and drawn with the installed fallback fonts, against a golden image (`BLESS=1 cargo test
//! -p vangogh-render --test multiscript`, then look at it). The browser engine draws the same corpus
//! from the server's fonts; `e2e:skia` compares the two.
//!
//! Which installed family draws each script is part of the golden: it's recorded next to it
//! (`multiscript.fonts.json`), and on a machine whose fonts differ the comparison is skipped, with
//! the differences printed (CI images have other fonts).

use serde_json::json;
use skia_safe::{Data, Image};
use std::collections::BTreeMap;
use std::path::PathBuf;
use vangogh_commands::Registry;
use vangogh_doc::{Actor, Doc, IdGen};
use vangogh_render::{ImageFormat, render};

/// The corpus (`e2e/editor-skia.mjs` draws the same lines).
const CORPUS: &str = r##"
<Screen name="Scripts" device="custom" w=480 h=300 fill="#FFFFFF">
  <Text name="Arabic" x=16 y=12 size=22 fill="#1E1E1E">مرحبا بالعالم</Text>
  <Text name="Hebrew" x=16 y=52 size=22 fill="#1E1E1E">שלום עולם</Text>
  <Text name="Mixed" x=16 y=92 size=20 fill="#1E1E1E">Hello مرحبا world</Text>
  <Text name="RTL right" x=16 y=128 w=448 size=18 align="right" fill="#1E1E1E">العربية (123) والعبرية עברית</Text>
  <Text name="Devanagari" x=16 y=164 size=22 fill="#1E1E1E">नमस्ते दुनिया</Text>
  <Text name="CJK" x=16 y=204 size=22 fill="#1E1E1E">你好，世界 こんにちは 안녕</Text>
  <Text name="Emoji" x=16 y=248 size=22 fill="#1E1E1E">Emoji 😀 🎉 👍🏽</Text>
</Screen>
"##;

/// A character of each script, and the family that draws it here.
fn fonts_here() -> BTreeMap<String, Option<String>> {
    [('م', "ar"), ('ש', "he"), ('न', "hi"), ('你', "zh"), ('こ', "ja"), ('안', "ko"), ('😀', "und-Zsye")]
        .into_iter()
        .map(|(c, locale)| (format!("{locale} {c}"), vangogh_render::fonts::fallback_family(Some(locale), c)))
        .collect()
}

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name)
}

#[test]
fn every_script_matches_the_golden_image() {
    let mut doc = Doc::new_with_page("Page 1");
    let mut ids = IdGen::for_session(1, &doc);
    let (_, sel) = Registry::standard()
        .exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({ "markup": CORPUS }))
        .unwrap();
    let png = render(&doc, &sel.unwrap(), 1.0, ImageFormat::Png).unwrap();
    let (path, fonts_path) = (golden("multiscript.png"), golden("multiscript.fonts.json"));
    let fonts = fonts_here();
    if std::env::var_os("BLESS").is_some() {
        std::fs::write(&path, &png).unwrap();
        std::fs::write(&fonts_path, serde_json::to_string_pretty(&fonts).unwrap() + "\n").unwrap();
        eprintln!("wrote {} and {}", path.display(), fonts_path.display());
        return;
    }
    let recorded: BTreeMap<String, Option<String>> =
        serde_json::from_slice(&std::fs::read(&fonts_path).expect("the golden's fonts")).unwrap();
    if recorded != fonts {
        eprintln!(
            "skipped: this machine's fonts differ from the golden's\n  golden: {recorded:?}\n  here:   {fonts:?}"
        );
        return;
    }
    let want = Image::from_encoded(Data::new_copy(&std::fs::read(&path).unwrap())).unwrap();
    let got = Image::from_encoded(Data::new_copy(&png)).unwrap();
    assert_eq!((got.width(), got.height()), (want.width(), want.height()));
    let info = skia_safe::ImageInfo::new_n32_premul((got.width(), got.height()), None);
    let read = |img: &Image| {
        let mut px = vec![0u8; (img.width() * img.height() * 4) as usize];
        assert!(img.read_pixels(
            &info,
            &mut px,
            (img.width() * 4) as usize,
            (0, 0),
            skia_safe::image::CachingHint::Allow
        ));
        px
    };
    let (a, b) = (read(&got), read(&want));
    let off =
        a.chunks(4).zip(b.chunks(4)).filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 8)).count();
    let share = off as f64 / (got.width() * got.height()) as f64;
    if share > 0.002 {
        let out = path.with_extension("actual.png");
        std::fs::write(&out, &png).unwrap();
        panic!("{:.2}% of pixels differ (wrote {})", share * 100.0, out.display());
    }
}
