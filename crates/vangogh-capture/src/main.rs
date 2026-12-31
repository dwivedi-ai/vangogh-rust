//! `vangogh-lens`: capture a web app's screens into a `.vangogh` file.

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;
use vangogh_capture::project::{self, BuildOptions};

#[derive(Parser)]
#[command(name = "vangogh-lens", about = "Capture a running web app's screens as an editable vanGogh design")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Capture every route × breakpoint of a URL (or a built project folder) into a .vangogh file.
    Capture {
        /// http(s) URL of the running app, or a project folder with a built site (dist/, build/, out/).
        target: String,
        #[arg(long)]
        out: PathBuf,
        /// Breakpoints (viewport widths).
        #[arg(long, default_value = "1440,768,390")]
        widths: String,
        /// Parallel browser tabs.
        #[arg(long, default_value_t = 5)]
        workers: usize,
        /// Only these routes (comma-separated); default: discovered.
        #[arg(long)]
        routes: Option<String>,
        /// Infer auto layout (verified with vangogh-layout).
        #[arg(long)]
        auto_layout: bool,
        /// Render every screen with vanGogh and compare it with Chrome's screenshot.
        #[arg(long)]
        diff: bool,
        /// Keep the raw capture here (default: next to the output, `<out>.capture/`).
        #[arg(long)]
        capture_dir: Option<PathBuf>,
    },
    /// Build a .vangogh file from an existing capture folder.
    Build {
        capture: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        auto_layout: bool,
        #[arg(long)]
        diff: bool,
        /// Only these routes (comma-separated).
        #[arg(long)]
        routes: Option<String>,
        /// Only these widths (comma-separated).
        #[arg(long)]
        widths: Option<String>,
        /// Write diff pictures (red = differing pixels) into this folder.
        #[arg(long)]
        diff_images: Option<PathBuf>,
    },
    /// Resize a captured screen in vanGogh and compare with Chrome's layout at the new width.
    Reflow {
        capture: PathBuf,
        #[arg(long)]
        route: String,
        #[arg(long)]
        from: f64,
        #[arg(long)]
        to: f64,
    },
    /// Spike 2's oracle: random auto-layout trees → vangogh-layout's CSS → Chrome → capture → import,
    /// compared with the trees that made them.
    Roundtrip {
        #[arg(long, default_value_t = 1000)]
        cases: usize,
        #[arg(long, default_value_t = 250)]
        per_page: usize,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Work folder (pages, captures, failures.json).
        #[arg(long)]
        dir: PathBuf,
        #[arg(long, default_value_t = 5)]
        workers: usize,
        /// Only these cases (comma-separated case numbers), one page: for debugging a failure.
        #[arg(long)]
        only: Option<String>,
    },
}

fn driver() -> PathBuf {
    vangogh_capture::driver_path()
}

fn list(s: &Option<String>) -> Vec<String> {
    s.as_deref()
        .map(|s| s.split(',').map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect())
        .unwrap_or_default()
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Capture { target, out, widths, workers, routes, auto_layout, diff, capture_dir } => {
            let t0 = Instant::now();
            let cap = capture_dir.unwrap_or_else(|| out.with_extension("capture"));
            let mut cmd = Command::new("node");
            cmd.arg(driver()).arg("capture").arg("--out").arg(&cap).args(["--widths", &widths]);
            cmd.args(["--workers", &workers.to_string()]);
            if diff {
                // Screenshots only to measure fidelity (they cost more than the capture itself).
                cmd.arg("--shots");
            }
            if let Some(r) = &routes {
                cmd.args(["--routes", r]);
            }
            if target.starts_with("http://") || target.starts_with("https://") {
                cmd.args(["--url", &target]);
            } else {
                let dir = PathBuf::from(&target);
                let built =
                    ["dist", "build", "out", "."].iter().map(|d| dir.join(d)).find(|d| d.join("index.html").exists());
                let built = built.with_context(|| {
                    format!("{target}: no built site (dist/, build/ or out/ with an index.html); build it or pass the dev server's URL")
                })?;
                cmd.arg("--dir").arg(&built).arg("--project").arg(&dir);
            }
            let status = cmd.status().context("running the capture driver (node)")?;
            anyhow::ensure!(status.success(), "capture failed");
            let t_cap = t0.elapsed().as_secs_f64();
            let opts = BuildOptions { auto_layout, routes: vec![], widths: vec![] };
            finish(&cap, &out, &opts, diff, None)?;
            eprintln!("total {:.1} s (capture {:.1} s)", t0.elapsed().as_secs_f64(), t_cap);
        }
        Cmd::Roundtrip { cases, per_page, seed, dir, workers, only } => roundtrip(
            cases,
            per_page,
            seed,
            &dir,
            workers,
            list(&only).iter().filter_map(|c| c.parse().ok()).collect(),
        )?,
        Cmd::Reflow { capture, route, from, to } => {
            let ((ok, n), (fok, fnn)) = project::reflow(&capture, &route, from, to)?;
            eprintln!(
                "{route} {from} → {to}: {ok}/{n} boxes within 2 px of Chrome's ({:.1}%) with auto layout; flat import {fok}/{fnn} ({:.1}%)",
                ok as f64 * 100.0 / n.max(1) as f64,
                fok as f64 * 100.0 / fnn.max(1) as f64
            );
        }
        Cmd::Build { capture, out, auto_layout, diff, routes, widths, diff_images } => {
            let opts = BuildOptions {
                auto_layout,
                routes: list(&routes),
                widths: list(&widths).iter().filter_map(|w| w.parse().ok()).collect(),
            };
            finish(&capture, &out, &opts, diff, diff_images.as_deref())?;
        }
    }
    Ok(())
}

fn finish(cap: &Path, out: &Path, opts: &BuildOptions, diff: bool, diff_images: Option<&Path>) -> Result<()> {
    let (doc, mut report) = project::build(cap, opts)?;
    project::write_vangogh(&doc, &cap.join("blobs"), out)?;
    if diff {
        if let Some(d) = diff_images {
            std::fs::create_dir_all(d)?;
        }
        project::diff_all(&doc, cap, &mut report, diff_images)?;
    }
    let layers: usize = report.screens.iter().map(|s| s.layers).sum();
    eprintln!(
        "{}: {} screens, {} layers (build {:.0} ms, layout {:.0} ms)",
        out.display(),
        report.screens.len(),
        layers,
        report.build_ms,
        report.layout_ms
    );
    for s in &report.screens {
        let t = &s.stats.text;
        let mut line = format!(
            "  {:<44} {:>5} {:>6} layers  text {}/{} verified ({} multi-line: {}), {} fragments",
            s.route, s.width, s.layers, t.verified, t.paragraphs, t.multiline, t.multiline_verified, t.fragments
        );
        if let Some(al) = &s.auto_layout {
            line += &format!("  auto layout {}/{}", al.kept, al.containers);
        }
        if let Some(d) = &s.diff {
            line += &format!(
                "  pixels {:.2}% (outside text {:.2}%; {:.0}% of misses in text boxes)",
                d.percent, d.percent_outside_text, d.mismatch_in_text
            );
        }
        eprintln!("{line}");
    }
    let report_path = out.with_extension("lens.json");
    std::fs::write(&report_path, serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}

fn roundtrip(cases: usize, per_page: usize, seed: u64, dir: &Path, workers: usize, only: Vec<u64>) -> Result<()> {
    let r = vangogh_capture::roundtrip::run(cases, per_page, seed, dir, workers, &only)?;
    eprintln!(
        "round trip: {}/{} cases identical ({:.2}%), {} pages; capture {:.1} s, total {:.1} s; problems by kind: {:?}",
        r.ok,
        r.total,
        r.ok as f64 * 100.0 / r.total.max(1) as f64,
        r.pages,
        r.capture_s,
        r.total_s,
        r.kinds
    );
    Ok(())
}
