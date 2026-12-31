//! Canvas and iframe pixels reach the screen (real Chrome through the capture driver): each is
//! filled from its own clipped screenshot; without one, a labelled placeholder, never a blank.

use std::process::Command;
use vangogh_capture::convert::Converter;
use vangogh_schema::Paint;

const PAGE: &str = r#"<!doctype html><html><body style="margin:0">
<canvas id="c" width="120" height="80"></canvas>
<iframe srcdoc="<body style='margin:0;background:#0000ff'></body>" width="160" height="90" style="border:0"></iframe>
<script>const g = document.getElementById('c').getContext('2d'); g.fillStyle = '#ff0000'; g.fillRect(0, 0, 120, 80);</script>
</body></html>"#;

/// The colour at the centre of an image blob.
fn centre(bytes: &[u8]) -> (u8, u8, u8) {
    let img = vangogh_capture::assets::decode(bytes).expect("an image");
    let info = vangogh_render::skia_safe::ImageInfo::new_n32_premul((1, 1), None);
    let mut px = [0u8; 4];
    img.read_pixels(
        &info,
        &mut px,
        4,
        ((img.width() / 2), (img.height() / 2)),
        vangogh_render::skia_safe::image::CachingHint::Allow,
    );
    // N32 is BGRA here.
    (px[2], px[1], px[0])
}

#[test]
fn canvas_and_iframe_pixels_are_captured() {
    if Command::new("node").arg("--version").output().is_err() {
        eprintln!("skipped: no node");
        return;
    }
    let base = std::env::temp_dir().join(format!("vangogh-lens-embeds-{}", std::process::id()));
    let (site, out) = (base.join("site"), base.join("out"));
    std::fs::create_dir_all(&site).unwrap();
    std::fs::write(site.join("index.html"), PAGE).unwrap();
    let status = Command::new("node")
        .arg(vangogh_capture::driver_path())
        .args(["capture", "--routes", "/", "--widths", "1440", "--dir"])
        .arg(&site)
        .arg("--out")
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.success());
    let file = "captures/index@1440.json";
    let fills = |conv: &mut Converter| -> Vec<(String, Vec<Paint>)> {
        let s = conv.screen("/", 1440.0, file).unwrap();
        s.nodes
            .iter()
            .filter(|n| n.name.contains("canvas") || n.name.contains("iframe") || n.name.contains("—"))
            .map(|n| (n.name.clone(), n.fills.clone()))
            .collect()
    };
    let mut conv = Converter::new(&out, false);
    let got = fills(&mut conv);
    let colour = |name: &str| -> (u8, u8, u8) {
        let (_, f) = got.iter().find(|(n, _)| n.contains(name)).unwrap_or_else(|| panic!("{name} in {got:?}"));
        let Some(Paint::Image { hash, .. }) = f.iter().find(|p| matches!(p, Paint::Image { .. })) else {
            panic!("{name}: {f:?}")
        };
        centre(&conv.blob(hash).unwrap())
    };
    assert_eq!(colour("canvas"), (255, 0, 0));
    assert_eq!(colour("iframe"), (0, 0, 255));
    // Without its pixels (an older capture, a failed screenshot): a placeholder that says so.
    let path = out.join(file);
    let mut cap: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    cap["embeds"] = serde_json::json!({});
    std::fs::write(&path, cap.to_string()).unwrap();
    let names: Vec<String> = fills(&mut Converter::new(&out, false)).into_iter().map(|(n, _)| n).collect();
    assert!(names.contains(&"Canvas — pixels not captured".to_string()), "{names:?}");
    assert!(names.contains(&"Embedded page — pixels not captured".to_string()), "{names:?}");
    let _ = std::fs::remove_dir_all(&base);
}
