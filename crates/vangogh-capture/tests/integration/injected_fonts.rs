//! Web fonts declared in a `<style>` the page injects at run time (what a dev server does with
//! imported CSS: Vite serves `import "katex/dist/katex.css"` as JS that adds a `<style>`) are
//! collected like those of a linked stylesheet (real Chrome through the capture driver).

use std::process::Command;

const PAGE: &str = r#"<!doctype html><html><body style="margin:0">
<p style="font-family: 'Injected Face', serif; font-size: 32px">Injected</p>
<script>
  const s = document.createElement("style");
  s.textContent = "@font-face { font-family: 'Injected Face'; src: url(fonts/face.woff2) format('woff2'), url(fonts/face.ttf) format('truetype'); }";
  document.head.append(s);
</script>
</body></html>"#;

#[test]
fn fonts_from_injected_style_sheets_are_collected() {
    if Command::new("node").arg("--version").output().is_err() {
        eprintln!("skipped: no node");
        return;
    }
    let base = std::env::temp_dir().join(format!("vangogh-lens-injected-fonts-{}", std::process::id()));
    let (site, out) = (base.join("site"), base.join("out"));
    std::fs::create_dir_all(site.join("fonts")).unwrap();
    std::fs::write(site.join("index.html"), PAGE).unwrap();
    let ttf = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/ds/fonts/GeistMono.ttf");
    std::fs::copy(ttf, site.join("fonts/face.ttf")).unwrap();
    let status = Command::new("node")
        .arg(vangogh_capture::driver_path())
        .args(["capture", "--routes", "/", "--widths", "1440", "--dir"])
        .arg(&site)
        .arg("--out")
        .arg(&out)
        .status()
        .unwrap();
    assert!(status.success());
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out.join("manifest.json")).unwrap()).unwrap();
    let fonts = manifest["fonts"].as_array().cloned().unwrap_or_default();
    let face = fonts
        .iter()
        .find(|f| f["family"] == "Injected Face")
        .unwrap_or_else(|| panic!("no Injected Face in {fonts:?}"));
    // The TrueType source is preferred (Skia reads TTF/OTF; WOFF2 needs a decoder).
    let file = face["file"].as_str().unwrap_or_else(|| panic!("no file: {face}"));
    assert!(file.ends_with(".ttf"), "{file}");
    assert!(out.join("fonts").join(file).exists());
    let _ = std::fs::remove_dir_all(&base);
}
