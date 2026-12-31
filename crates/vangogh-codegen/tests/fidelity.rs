//! Visual fidelity of the HTML/CSS emitter (docs/07 "what you design is what ships").
//!
//! Every fixture is lowered to IR (whose boxes `vangogh-layout` computed), emitted as HTML with
//! `data-node-id` attributes and pinned text sizes (so fonts don't matter), rendered by headless
//! Chrome, and every element's `getBoundingClientRect()` must match the IR's box — transformed to
//! page space with rotations and mirroring — within 0.5 px. A second case leaves text unpinned so
//! the emitted line height alone must produce vanGogh's line boxes.
//!
//! Needs Chrome, so it is ignored by default:
//!
//! ```sh
//! cargo test -p vangogh-codegen --test fidelity -- --ignored --nocapture
//! # or: crates/vangogh-codegen/tests/fidelity/run.sh
//! ```
//!
//! `VANGOGH_CHROME` overrides the browser (default: `google-chrome`, then `chromium`, then
//! Playwright's cached Chromium). Pages and the report land in `target/tmp/vangogh-codegen-fidelity/`.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use vangogh_codegen::{IrDocument, IrKind, IrNode, Options, Target, emit, lower};
use vangogh_geometry::{Affine, Vec2};

const TOLERANCE: f64 = 0.5;

fn chrome() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("VANGOGH_CHROME") {
        return Some(PathBuf::from(p));
    }
    for name in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser"] {
        if Command::new(name).arg("--version").output().is_ok_and(|o| o.status.success()) {
            return Some(PathBuf::from(name));
        }
    }
    let home = std::env::var("HOME").ok()?;
    let cache = PathBuf::from(home).join(".cache/ms-playwright");
    let mut dirs: Vec<_> = std::fs::read_dir(&cache).ok()?.flatten().map(|e| e.path()).collect();
    dirs.sort();
    dirs.into_iter().rev().find_map(|d| {
        let p = d.join("chrome-linux/chrome");
        p.exists().then_some(p)
    })
}

/// Page-space axis-aligned boxes of every IR node: `source id → [x, y, w, h]`. A vector 0 px
/// wide or tall (a line) is a band centred on it, as wide as its stroke rounded up to an even
/// number of pixels: browsers draw no `<svg>` 0 px tall, and an even band keeps a line on a whole
/// pixel on whole pixels.
fn expected_boxes(ir: &IrDocument) -> BTreeMap<String, [f64; 4]> {
    fn walk(n: &IrNode, parent: Affine, out: &mut BTreeMap<String, [f64; 4]>) {
        let mut b = n.layout.bounds;
        if let (IrKind::Vector, Some(s)) = (n.kind, &n.style.stroke) {
            let band = 2.0 * (s.weight.value() / 2.0).ceil();
            if b.width <= 0.0 {
                (b.x, b.width) = (b.x - band / 2.0, band);
            }
            if b.height <= 0.0 {
                (b.y, b.height) = (b.y - band / 2.0, band);
            }
        }
        let mut t = parent.mul(&Affine::translate(b.x, b.y)).mul(&Affine::rotate(n.layout.rotation.to_radians()));
        if n.layout.flip_x {
            // Mirrored about the box's own left edge, like CSS `scaleX(-1)` with a top-left origin.
            t = t.mul(&Affine::scale(-1.0, 1.0));
        }
        let pts =
            [(0.0, 0.0), (b.width, 0.0), (0.0, b.height), (b.width, b.height)].map(|(x, y)| t.apply(Vec2::new(x, y)));
        let (x0, x1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, z), p| (a.min(p.x), z.max(p.x)));
        let (y0, y1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, z), p| (a.min(p.y), z.max(p.y)));
        out.insert(n.source.to_string(), [x0, y0, x1 - x0, y1 - y0]);
        for c in &n.children {
            walk(c, t, out);
        }
    }
    let mut out = BTreeMap::new();
    walk(&ir.root, Affine::IDENTITY, &mut out);
    out
}

const MEASURE: &str = r#"<script>
const out = {};
for (const el of document.querySelectorAll('[data-node-id]')) {
  const r = el.getBoundingClientRect();
  out[el.dataset.nodeId] = [r.left, r.top, r.width, r.height];
}
document.body.innerHTML = '<pre id="out">' + JSON.stringify(out) + '</pre>';
</script>"#;

fn measure(chrome: &Path, html: &Path) -> BTreeMap<String, [f64; 4]> {
    let output = Command::new(chrome)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-sandbox",
            "--hide-scrollbars",
            "--window-size=1600,1200",
            "--dump-dom",
        ])
        .arg(format!("file://{}", html.display()))
        .output()
        .expect("run Chrome");
    let dom = String::from_utf8_lossy(&output.stdout);
    let start = dom.find("<pre id=\"out\">").expect("measurement output in the DOM") + "<pre id=\"out\">".len();
    let end = dom[start..].find("</pre>").unwrap() + start;
    let json = dom[start..end].replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"");
    serde_json::from_str(&json).expect("measurement JSON")
}

/// Renders `f`'s HTML in Chrome and compares every element's box with the IR's.
/// Returns the failures (empty = pass), the number of boxes compared and the largest deviation.
fn check(chrome: &Path, dir: &Path, f: &common::Fixture, opts: &Options) -> (Vec<String>, usize, f64) {
    let ir = lower(&f.doc, f.root, &f.provider).unwrap();
    let html = emit(&ir, Target::Html, opts).replace("</body>", &format!("{MEASURE}\n</body>"));
    let path = dir.join(format!("{}.html", f.name));
    std::fs::write(&path, html).unwrap();
    let browser = measure(chrome, &path);
    let (mut bad, mut boxes, mut max_dev) = (Vec::new(), 0, 0.0f64);
    for (id, e) in &expected_boxes(&ir) {
        match browser.get(id) {
            None => bad.push(format!("  {id}: missing in the page")),
            Some(b) => {
                boxes += 1;
                max_dev = e.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(max_dev, f64::max);
                if e.iter().zip(b).any(|(a, b)| (a - b).abs() > TOLERANCE) {
                    bad.push(format!("  {id}: IR {e:?} vs Chrome {b:?}"));
                }
            }
        }
    }
    (bad, boxes, max_dev)
}

fn fidelity_dir() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vangogh-codegen-fidelity");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
#[ignore = "needs headless Chrome; run with --ignored"]
fn html_matches_ir_layout_in_chrome() {
    let chrome = chrome().expect("no Chrome found; set VANGOGH_CHROME");
    let dir = fidelity_dir();
    let opts = Options { node_ids: true, pin_text_size: true, ..Options::default() };
    let fixtures = common::all();
    let mut report = String::new();
    let (mut passed, mut boxes, mut max_dev) = (0, 0, 0.0f64);
    for f in &fixtures {
        let (bad, n, dev) = check(&chrome, &dir, f, &opts);
        boxes += n;
        max_dev = max_dev.max(dev);
        if bad.is_empty() {
            passed += 1;
            report.push_str(&format!("PASS {} ({n} boxes)\n", f.name));
        } else {
            report.push_str(&format!("FAIL {}\n{}\n", f.name, bad.join("\n")));
        }
    }
    report.push_str(&format!(
        "\n{passed}/{} fixtures match within {TOLERANCE}px ({boxes} boxes, max deviation {max_dev}px)\n",
        fixtures.len()
    ));
    std::fs::write(dir.join("report.txt"), &report).unwrap();
    println!("{report}");
    println!("pages: {}", dir.display());
    assert_eq!(passed, fixtures.len(), "fidelity failures (see the report above)");
}

/// Text heights come from the emitted line height, not from pinned sizes: one-line texts (Auto
/// and explicit line heights) must be exactly vanGogh's line box tall in Chrome, whatever font it
/// picks (docs/02 D14). Catches the browser's `normal` line height leaking in (review D9/T5).
#[test]
#[ignore = "needs headless Chrome; run with --ignored"]
fn unpinned_text_gets_vangoghs_line_box_in_chrome() {
    let chrome = chrome().expect("no Chrome found; set VANGOGH_CHROME");
    let opts = Options { node_ids: true, pin_text_size: false, ..Options::default() };
    let (bad, boxes, max_dev) = check(&chrome, &fidelity_dir(), &common::line_boxes(), &opts);
    println!("line boxes: {boxes} boxes, max deviation {max_dev}px");
    assert!(bad.is_empty(), "line-box drift:\n{}", bad.join("\n"));
}

/// Constraints are responsive: resize the root in Chrome and its children must land where
/// `vangogh_layout::apply_constraints` puts them.
#[test]
#[ignore = "needs headless Chrome; run with --ignored"]
fn constraints_follow_a_resized_parent() {
    let chrome = chrome().expect("no Chrome found; set VANGOGH_CHROME");
    let dir = fidelity_dir();
    let f = common::constraints();
    let ir = lower(&f.doc, f.root, &f.provider).unwrap();
    let opts = Options { node_ids: true, ..Options::default() };
    let mut failures = Vec::new();
    for (w, h) in [(420.0, 260.0), (180.0, 150.0)] {
        let resize = format!(
            "<style>[data-node-id=\"{}\"] {{ width: {w}px !important; height: {h}px !important; }}</style>\n</head>",
            ir.root.source
        );
        let html = emit(&ir, Target::Html, &opts)
            .replace("</head>", &resize)
            .replace("</body>", &format!("{MEASURE}\n</body>"));
        let path = dir.join(format!("constraints-{w}x{h}.html"));
        std::fs::write(&path, html).unwrap();
        let browser = measure(&chrome, &path);
        let r = |x, y, width, height| vangogh_layout::Rect { x, y, width, height };
        let (old, new) = (r(0.0, 0.0, 300.0, 200.0), r(0.0, 0.0, w, h));
        for c in &ir.root.children {
            let b = c.layout.bounds;
            let con = vangogh_layout::Axes::new(constraint(c.layout.constraints.x), constraint(c.layout.constraints.y));
            let e = vangogh_layout::apply_constraints(old, new, r(b.x, b.y, b.width, b.height), con);
            let got = browser[&c.source.to_string()];
            let want = [e.x, e.y, e.width, e.height];
            if want.iter().zip(got).any(|(a, b)| (a - b).abs() > TOLERANCE) {
                failures.push(format!("{w}×{h} {}: expected {want:?}, Chrome {got:?}", c.name));
            }
        }
    }
    println!("constraints: {} children × 2 sizes, {} failures", ir.root.children.len(), failures.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn constraint(c: vangogh_codegen::IrConstraint) -> vangogh_layout::Constraint {
    use vangogh_codegen::IrConstraint as C;
    match c {
        C::Min => vangogh_layout::Constraint::Min,
        C::Max => vangogh_layout::Constraint::Max,
        C::MinMax => vangogh_layout::Constraint::MinMax,
        C::Center => vangogh_layout::Constraint::Center,
        C::Scale => vangogh_layout::Constraint::Scale,
    }
}

/// The expected-box math itself (no Chrome).
#[test]
fn expected_boxes_follow_rotation_and_mirroring() {
    let f = common::shapes();
    let ir = lower(&f.doc, f.root, &f.provider).unwrap();
    let boxes = expected_boxes(&ir);
    assert_eq!(boxes[&f.root.to_string()], [0.0, 0.0, 400.0, 300.0]);
    let flipped = ir.root.children.iter().find(|c| c.name == "Flipped").unwrap();
    assert!(flipped.layout.flip_x && flipped.layout.rotation == 0.0);
    let b = boxes[&flipped.source.to_string()];
    assert!((b[0] - 360.0).abs() < 1e-9 && (b[2] - 30.0).abs() < 1e-9, "{b:?}");
}

/// Apply real exported theme CSS to *one* export of the control. Switching
/// density in the browser must work without regenerating the markup.
#[test]
#[ignore = "needs headless Chrome; run with --ignored"]
fn exported_theme_changes_control_size_without_regenerating_html() {
    use vangogh_commands::token_export::{TokenFormat, write};
    let chrome = chrome().expect("no Chrome found; set VANGOGH_CHROME");
    let (doc, control, _, _) = common::density_control();
    let ir = lower(doc.document(), control, &vangogh_codegen::DocProvider).unwrap();
    let opts = Options { node_ids: true, ..Options::default() };
    let html = emit(&ir, Target::Html, &opts);
    let css = write(&doc, TokenFormat::Css, &Default::default()).unwrap().0;
    for (mode, height) in [("regular", 32.0), ("compact", 24.0)] {
        let path = fidelity_dir().join(format!("density-{mode}.html"));
        let test = format!(
            r#"<style>{css}</style><script>document.documentElement.dataset.theme="{mode}"</script>{MEASURE}</body>"#
        );
        std::fs::write(&path, html.replace("</body>", &test)).unwrap();
        let shape = measure(&chrome, &path)[&control.to_string()];
        assert_eq!([shape[2], shape[3]], [84.0, height], "{mode}: {css}");
    }
}
