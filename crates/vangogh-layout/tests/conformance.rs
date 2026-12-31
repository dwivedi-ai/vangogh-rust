//! CSS conformance suite (docs/07 § CSS mapping, docs/14 "Layout conformance").
//!
//! Every fixture in `conformance/fixtures.rs` is laid out by the engine and rendered as HTML/CSS
//! with `vangogh_layout::css::to_html`; headless Chrome measures every box with
//! `getBoundingClientRect()` and the boxes must match within 0.5 px.
//!
//! Needs Chrome, so it is ignored by default:
//!
//! ```sh
//! cargo test -p vangogh-layout --test conformance -- --ignored --nocapture
//! # or: crates/vangogh-layout/tests/conformance/run.sh
//! ```
//!
//! `VANGOGH_CHROME` overrides the browser binary (default: `google-chrome`, then `chromium`, then
//! Playwright's cached Chromium). The generated page and the report are written to
//! `target/tmp/vangogh-layout-conformance/`.

mod common;
#[path = "conformance/fixtures.rs"]
mod fixtures;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

use vangogh_layout::*;

const TOLERANCE: f64 = 0.5;
const SPACING: f64 = 1000.0;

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

/// Engine boxes per fixture: id → (x, y, w, h) relative to the parent (root: to its section).
fn engine_boxes(t: &LayoutTree) -> BTreeMap<u64, [f64; 4]> {
    let mut out = BTreeMap::new();
    let mut stack = vec![t.root()];
    while let Some(id) = stack.pop() {
        if !t.style(id).unwrap().visible {
            continue; // display:none in CSS; nothing to compare
        }
        let l = t.layout(id).unwrap();
        out.insert(id.0, [l.x, l.y, l.width, l.height]);
        stack.extend(t.children(id));
    }
    out
}

fn page(trees: &[(String, LayoutTree)]) -> String {
    let mut html = String::from(
        "<!doctype html><html><head><meta charset=\"utf-8\"><style>html,body{margin:0;padding:0}\
         section{position:absolute;left:0;width:3000px;height:900px;overflow:visible}</style></head><body>\n",
    );
    for (k, (name, t)) in trees.iter().enumerate() {
        html.push_str(&format!(
            "<section data-fixture=\"{name}\" style=\"top:{}px\">{}</section>\n",
            k as f64 * SPACING,
            css::to_html(t, t.root())
        ));
    }
    html.push_str(
        r#"<script>
const out = {};
for (const sec of document.querySelectorAll('section')) {
  const boxes = {};
  for (const el of sec.querySelectorAll('[data-layout-id]')) {
    if (getComputedStyle(el).display === 'none') continue;
    const r = el.getBoundingClientRect();
    const parent = el.parentElement.closest('[data-layout-id], section');
    const p = parent.getBoundingClientRect();
    boxes[el.dataset.layoutId] = [r.left - p.left, r.top - p.top, r.width, r.height];
  }
  out[sec.dataset.fixture] = boxes;
}
document.body.innerHTML = '<pre id="out">' + JSON.stringify(out) + '</pre>';
</script></body></html>"#,
    );
    html
}

#[test]
#[ignore = "needs headless Chrome; run with --ignored"]
fn css_conformance() {
    let fixtures = fixtures::all();
    assert!(fixtures.len() >= 25, "the suite must keep at least 25 fixtures");
    assert!(fixtures.iter().filter(|f| f.name.starts_with("rtl")).count() >= 25, "and at least 25 RTL ones");
    let trees: Vec<(String, LayoutTree)> = fixtures
        .into_iter()
        .map(|f| {
            let mut t = LayoutTree::new(f.root).expect("fixture tree");
            t.compute();
            (f.name, t)
        })
        .collect();

    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vangogh-layout-conformance");
    std::fs::create_dir_all(&dir).unwrap();
    let html_path = dir.join("index.html");
    std::fs::write(&html_path, page(&trees)).unwrap();

    let chrome = chrome().expect("no Chrome found; set VANGOGH_CHROME");
    let output = Command::new(&chrome)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-sandbox",
            "--hide-scrollbars",
            "--window-size=3000,2000",
            "--dump-dom",
        ])
        .arg(format!("file://{}", html_path.display()))
        .output()
        .expect("run Chrome");
    let dom = String::from_utf8_lossy(&output.stdout);
    let start = dom.find("<pre id=\"out\">").expect("measurement output in the DOM") + "<pre id=\"out\">".len();
    let end = dom[start..].find("</pre>").unwrap() + start;
    let json = dom[start..end].replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">");
    let measured: BTreeMap<String, BTreeMap<String, [f64; 4]>> = serde_json::from_str(&json).expect("measurement JSON");

    let mut report = String::new();
    let mut passed = 0;
    let mut max_dev = 0.0f64;
    let mut boxes = 0;
    for (name, t) in &trees {
        let engine = engine_boxes(t);
        let browser = measured.get(name).cloned().unwrap_or_default();
        let mut bad = Vec::new();
        for (id, e) in &engine {
            match browser.get(&id.to_string()) {
                None => bad.push(format!("  #{id}: missing in the browser")),
                Some(b) => {
                    boxes += 1;
                    max_dev = e.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(max_dev, f64::max);
                    if e.iter().zip(b).any(|(a, b)| (a - b).abs() > TOLERANCE) {
                        bad.push(format!("  #{id}: engine {e:?} vs chrome {b:?}"));
                    }
                }
            }
        }
        if bad.is_empty() {
            passed += 1;
            report.push_str(&format!("PASS {name} ({} boxes)\n", engine.len()));
        } else {
            report.push_str(&format!("FAIL {name}\n{}\n", bad.join("\n")));
        }
    }
    report.push_str(&format!(
        "\n{passed}/{} fixtures match within {TOLERANCE}px ({boxes} boxes, max deviation {max_dev}px)\n",
        trees.len()
    ));
    std::fs::write(dir.join("report.txt"), &report).unwrap();
    println!("{report}");
    println!("page: {}", html_path.display());
    assert_eq!(passed, trees.len(), "CSS conformance failures (see report above)");
}

/// The page generator itself is testable without Chrome.
#[test]
fn fixtures_generate_html() {
    for f in fixtures::all() {
        let mut t = LayoutTree::new(f.root).unwrap();
        t.compute();
        let html = css::to_html(&t, t.root());
        assert!(html.starts_with("<div data-layout-id=\"1\""), "{}", f.name);
        assert_eq!(html.matches("<div data-layout-id=").count(), common::layouts(&t).len(), "{}", f.name);
    }
}
