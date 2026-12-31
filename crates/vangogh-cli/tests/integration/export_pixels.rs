//! Fix 3, exports that match the canvas: a page of boxes, one per feature the canvas draws
//! (strokes on chosen sides, dashes, styled runs, lists, truncation, masks, arrows, …), is drawn
//! by vanGogh and exported as HTML, React and Tailwind the way the Code panel downloads it (the
//! code beside its fonts/ folder); Chrome draws each export, and every box must match the
//! canvas's within [`BUDGET`].
//!
//! Needs Chrome, the web app's node_modules (`pnpm install`: Playwright, React, Vite) and
//! Tailwind CSS 3's command-line tool, so it is ignored by default:
//!
//! ```sh
//! VANGOGH_TAILWIND=/path/to/tailwindcss cargo test -p vangogh-cli --test integration export_pixels -- --ignored
//! ```
//!
//! `VANGOGH_CHROME` overrides the browser (default `/usr/bin/google-chrome`). The pages, the
//! report and side-by-side pictures (canvas | export) land in `target/tmp/vangogh-export-pixels/`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// The most a box may differ from the canvas: the share of its pixels with a channel off by more
/// than 48 of 255, in % (room for a browser's anti-aliasing to drift between versions).
const BUDGET: f64 = 0.2;

/// Boxes allowed more, and why. Chrome snaps underlines and strikethroughs to whole device pixels,
/// a row below where Skia draws them anti-aliased (measured: canvas rows 121–123, Chrome 122–123).
/// The canvas spreads a shadow with a square filter, so a rounded box's shadow keeps its corner
/// radius; a CSS box shadow's corners grow by the spread (measured: 0.4% at radius 12, spread 8).
const KNOWN: &[(&str, f64)] = &[("underline-strike", 0.6), ("spread-round", 0.5)];

fn vangogh(args: &[&str]) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_vangogh")).args(args).output().expect("runs vangogh");
    assert!(out.status.success(), "vangogh {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).unwrap()
}

fn here() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/export_pixels")
}

#[test]
#[ignore = "needs Chrome, the web app's node_modules and Tailwind CSS 3; run with --ignored"]
fn web_exports_match_the_canvas_box_by_box() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vangogh-export-pixels");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = |f: &str| dir.join(f).to_str().unwrap().to_string();
    let script = here().join("features.vangogh-script");
    let file = p("features.vangogh");
    vangogh(&["script", script.to_str().unwrap(), &file]);
    let ids: Vec<String> = serde_json::from_str(&vangogh(&["find", &file, "--name", "Features", "--json"])).unwrap();
    let id = &ids[0];
    vangogh(&["render", &file, &p("canvas.png"), "--node", id, "--scale", "2"]);

    // The download: the bundled Geist ships with the code (its licence is the SIL OFL).
    let font = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../vangogh-render/fonts/Geist-Variable.ttf");
    let opts =
        r#"{"fonts":[{"family":"Geist","weight":[100,900],"italic":false,"stem":"Geist-Variable","ext":"ttf"}]}"#;
    for target in ["html", "react", "tailwind"] {
        let out = dir.join("out").join(target);
        std::fs::create_dir_all(out.join("fonts")).unwrap();
        vangogh(&["codegen", &file, id, "--target", target, "--out", out.to_str().unwrap(), "--options", opts]);
        std::fs::copy(&font, out.join("fonts/Geist-Variable.ttf")).unwrap();
    }
    let text = std::fs::read_to_string(&script).unwrap();
    let cells: Vec<&str> = text.split("name=\"cell:").skip(1).filter_map(|s| s.split('"').next()).collect();
    assert_eq!(cells.len(), 48);
    std::fs::write(dir.join("cells.json"), serde_json::to_string(&cells).unwrap()).unwrap();

    let node = std::env::var("VANGOGH_NODE").unwrap_or_else(|_| "node".into());
    let out = Command::new(node).arg(here().join("compare.mjs")).arg(&dir).output().expect("runs node");
    assert!(out.status.success(), "compare.mjs: {}", String::from_utf8_lossy(&out.stderr));
    check(&dir, &cells);
}

fn check(dir: &Path, cells: &[&str]) {
    let report: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&std::fs::read_to_string(dir.join("report.json")).unwrap()).unwrap();
    let mut table = format!("{:<20}", "box");
    let formats: Vec<&String> = report.keys().collect();
    for f in &formats {
        table.push_str(&format!("{f:>10}"));
    }
    let mut over = vec![];
    for (i, cell) in cells.iter().enumerate() {
        table.push_str(&format!("\n{cell:<20}"));
        for f in &formats {
            let v = report[*f][i].as_f64().unwrap();
            table.push_str(&format!("{v:>10}"));
            let budget = KNOWN.iter().find(|(c, _)| c == cell).map_or(BUDGET, |(_, b)| *b);
            if v > budget {
                over.push(format!("{f} {cell}: {v}%"));
            }
        }
    }
    println!("{table}\n(pages and pictures: {})", dir.display());
    assert!(over.is_empty(), "boxes over their budget ({BUDGET}%, {KNOWN:?}): {over:?}\n{table}");
}
