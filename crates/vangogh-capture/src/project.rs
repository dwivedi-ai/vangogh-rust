//! A whole capture run (`manifest.json` + captures) → one `.vangogh` document, with a report.

use crate::assets::Assets;
use crate::build::{BuildStats, Builder, Options};
use crate::doc::{Emitter, ScreenSpec, device_for};
use crate::fonts::{FontFile, FontResolver};
use crate::snapshot::Page;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Instant;
use vangogh_doc::Doc;
use vangogh_schema::NodeId;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    #[serde(default)]
    pub base: String,
    #[serde(default)]
    pub widths: Vec<f64>,
    #[serde(default)]
    pub routes: Vec<RouteEntry>,
    #[serde(default)]
    pub fonts: Vec<FontFile>,
    #[serde(default)]
    pub timings: serde_json::Value,
    #[serde(default)]
    pub discovery: serde_json::Value,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RouteEntry {
    pub route: String,
    #[serde(default)]
    pub captures: Vec<CaptureEntry>,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureEntry {
    pub width: f64,
    pub file: String,
    #[serde(default)]
    pub shot: Option<String>,
    /// The screenshot as viewport tiles taken while scrolling (stitched into `shot`).
    #[serde(default)]
    pub tiles: Vec<Tile>,
    #[serde(default)]
    pub doc_height: f64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Tile {
    pub file: String,
    pub y: f64,
}

/// The full-page screenshot of a capture (stitched from its tiles on first use).
pub fn screenshot(dir: &Path, c: &CaptureEntry) -> Option<PathBuf> {
    let shot = dir.join(c.shot.as_ref()?);
    if shot.exists() {
        return Some(shot);
    }
    if c.tiles.is_empty() {
        return None;
    }
    let tiles: Vec<(PathBuf, f64)> = c.tiles.iter().map(|t| (dir.join(&t.file), t.y)).collect();
    crate::assets::stitch(&tiles, c.width as i32, c.doc_height.min(16384.0).ceil() as i32, &shot).ok()?;
    Some(shot)
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenReport {
    pub id: String,
    pub route: String,
    pub width: f64,
    pub height: f64,
    pub layers: usize,
    pub build_ms: f64,
    pub stats: BuildStats,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_layout: Option<crate::autolayout::AutoLayoutStats>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<crate::diff::DiffResult>,
    #[serde(skip)]
    pub shot: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    pub screens: Vec<ScreenReport>,
    pub fonts_registered: usize,
    pub build_ms: f64,
    pub layout_ms: f64,
}

pub struct BuildOptions {
    pub auto_layout: bool,
    /// Limit to these routes (empty = all).
    pub routes: Vec<String>,
    pub widths: Vec<f64>,
}

pub fn read_manifest(dir: &Path) -> anyhow::Result<Manifest> {
    let text = std::fs::read_to_string(dir.join("manifest.json"))?;
    Ok(serde_json::from_str(&text)?)
}

/// Text measurement for auto layout: Skia's (as the editor installs it).
pub fn install_text_measurer() {
    vangogh_doc::layout::set_text_measurer(vangogh_render::text_metrics);
}

/// Build the capture in `dir` into a document: rows = routes, columns = breakpoints.
pub fn build(dir: &Path, opts: &BuildOptions) -> anyhow::Result<(Doc, Report)> {
    let t0 = Instant::now();
    install_text_measurer();
    let manifest = read_manifest(dir)?;
    let mut fonts = FontResolver::default();
    let tf = Instant::now();
    let registered = fonts.register_files(&dir.join("fonts"), &manifest.fonts);
    if std::env::var_os("LENS_PROFILE").is_some() {
        eprintln!("  fonts: {registered} registered in {:.0} ms", tf.elapsed().as_secs_f64() * 1000.0);
    }
    let mut assets = Assets::new(dir.join("blobs"));
    let mut em = Emitter::new("Screens");
    let mut reports = vec![];
    let mut y = 0.0;
    for r in &manifest.routes {
        if r.error.is_some() || (!opts.routes.is_empty() && !opts.routes.contains(&r.route)) {
            continue;
        }
        let mut x = 0.0;
        let mut row_h: f64 = 0.0;
        let mut first: Option<NodeId> = None;
        for c in &r.captures {
            if !opts.widths.is_empty() && !opts.widths.contains(&c.width) {
                continue;
            }
            let ts = Instant::now();
            let page = Page::parse(&std::fs::read_to_string(dir.join(&c.file))?)?;
            let t_parse = ts.elapsed().as_secs_f64();
            fonts.add_platform(&page.file.fonts);
            let mut b = Builder::new(
                &page,
                &mut assets,
                &fonts,
                Options { keep_structure: opts.auto_layout, ..Default::default() },
            );
            let shot = screenshot(dir, c);
            b.shot = shot.clone();
            let tb = Instant::now();
            let mut tree = b.screen();
            if std::env::var_os("LENS_PROFILE").is_some() {
                let (v, bl, _) = crate::build::PROF.with(|p| *p.borrow());
                eprintln!(
                    "  {} @{}: parse {:.0} ms, build {:.0} ms (verify {:.0}, baseline {:.0} cumulative)",
                    r.route,
                    c.width,
                    t_parse * 1000.0,
                    tb.elapsed().as_secs_f64() * 1000.0,
                    v * 1000.0,
                    bl * 1000.0
                );
            }
            let stats = b.stats.clone();
            let al = opts.auto_layout.then(|| crate::autolayout::infer(&page, &mut tree));
            let name = format!("{} · {}", if r.route == "/" { "Home" } else { r.route.trim_matches('/') }, c.width);
            let id =
                em.screen(ScreenSpec { name, tree: &tree, at: (x, y), device: device_for(c.width), variant_of: first });
            first.get_or_insert(id);
            reports.push(ScreenReport {
                id: id.to_string(),
                route: r.route.clone(),
                width: c.width,
                height: tree.rect.h,
                layers: tree.count(),
                build_ms: ts.elapsed().as_secs_f64() * 1000.0,
                stats,
                auto_layout: al,
                diff: None,
                shot,
            });
            x += c.width + 160.0;
            row_h = row_h.max(tree.rect.h);
        }
        y += row_h + 320.0;
    }
    let tl = Instant::now();
    let doc = em.finish()?;
    let layout_ms = tl.elapsed().as_secs_f64() * 1000.0;
    Ok((
        doc,
        Report {
            screens: reports,
            fonts_registered: registered,
            build_ms: t0.elapsed().as_secs_f64() * 1000.0,
            layout_ms,
        },
    ))
}

/// The `.vangogh` file with the images it uses carried inside (importable as is:
/// `POST /api/projects/:id/files/import`).
pub fn write_vangogh(doc: &Doc, blobs: &Path, out: &Path) -> anyhow::Result<()> {
    let bytes = vangogh_io::bundle(doc, |hash| std::fs::read(blobs.join(hash)).ok());
    vangogh_io::write_atomic(out, &bytes)?;
    Ok(())
}

/// Render every screen with vanGogh's renderer and compare it with Chrome's screenshot.
pub fn diff_all(doc: &Doc, dir: &Path, report: &mut Report, diffs_dir: Option<&Path>) -> anyhow::Result<()> {
    let blobs = dir.join("blobs");
    for s in &mut report.screens {
        let Some(shot) = &s.shot else { continue };
        let chrome = crate::diff::decode_png(shot)?;
        let id: NodeId = s.id.parse().map_err(|_| anyhow::anyhow!("bad id"))?;
        let stem = shot.file_stem().unwrap().to_string_lossy().to_string();
        let render = diffs_dir.map(|d| d.join(format!("{stem}.vangogh.png")));
        let vangogh = crate::diff::render_screen(doc, &blobs, id, render.as_deref())?;
        let out = diffs_dir.map(|d| d.join(format!("{stem}.diff.png")));
        // Text layers' boxes, relative to the screen.
        let origin = doc.world_transform(id).translation();
        let text: Vec<vangogh_geometry::Rect> = crate::doc::subtree(doc, id)
            .into_iter()
            .filter_map(|n| {
                let node = doc.get(n)?;
                (node.kind == vangogh_schema::NodeKind::Text).then(|| {
                    let t = doc.world_transform(n).translation();
                    vangogh_geometry::Rect::new(t.x - origin.x, t.y - origin.y, node.size.w, node.size.h)
                })
            })
            .collect();
        s.diff = Some(crate::diff::compare_masked(&chrome, &vangogh, 3.0, out.as_deref(), &text));
    }
    Ok(())
}

/// Reflow check (spike 2): the screen captured at `from` px, with verified auto layout, resized
/// to `to` px by vanGogh's layout engine, against Chrome's own layout at `to`. Returns (elements
/// within 2 px of Chrome's box, elements compared) with auto layout, and the same for the flat
/// import (which can't reflow) as the baseline.
pub fn reflow(dir: &Path, route: &str, from: f64, to: f64) -> anyhow::Result<((usize, usize), (usize, usize))> {
    install_text_measurer();
    let manifest = read_manifest(dir)?;
    let mut fonts = FontResolver::default();
    fonts.register_files(&dir.join("fonts"), &manifest.fonts);
    let r = manifest.routes.iter().find(|r| r.route == route).ok_or_else(|| anyhow::anyhow!("no route {route}"))?;
    let load = |w: f64| -> anyhow::Result<Page> {
        let c = r.captures.iter().find(|c| c.width == w).ok_or_else(|| anyhow::anyhow!("no capture at {w}"))?;
        Page::parse(&std::fs::read_to_string(dir.join(&c.file))?)
    };
    let (a, b) = (load(from)?, load(to)?);
    fonts.add_platform(&a.file.fonts);
    let mut assets = Assets::new(dir.join("blobs"));
    // Chrome's boxes at `to`, by element tag.
    let target: std::collections::HashMap<usize, vangogh_geometry::Rect> =
        b.nodes.iter().filter_map(|n| Some((n.lens?, b.layouts[n.layout?].bounds))).collect();
    let mut run = |auto: bool| -> anyhow::Result<(usize, usize)> {
        let mut bld = Builder::new(&a, &mut assets, &fonts, Options { keep_structure: true, ..Default::default() });
        let mut tree = bld.screen();
        if auto {
            crate::autolayout::infer(&a, &mut tree);
        }
        tree.rect.w = to;
        let mut em = Emitter::new("reflow");
        em.screen(ScreenSpec {
            name: "reflow".into(),
            tree: &tree,
            at: (0.0, 0.0),
            device: device_for(to),
            variant_of: None,
        });
        let placed = em.placed.clone();
        let doc = em.finish()?;
        let mut nodes = vec![];
        fn walk<'b>(b: &'b crate::build::BNode, out: &mut Vec<&'b crate::build::BNode>) {
            out.push(b);
            for c in &b.children {
                walk(c, out);
            }
        }
        walk(&tree, &mut nodes);
        let (mut ok, mut n) = (0, 0);
        for (k, bn) in nodes.iter().enumerate() {
            if bn.kind == crate::build::BKind::Text {
                continue;
            }
            let Some(lens) = bn.dom.and_then(|d| a.nodes[d].lens) else { continue };
            let Some(want) = target.get(&lens) else { continue };
            if want.w <= 0.0 || want.h <= 0.0 {
                continue;
            }
            let node = doc.get(placed[k].0).unwrap();
            let t = doc.world_transform(placed[k].0).translation();
            n += 1;
            if (t.x - want.x).abs() <= 2.0
                && (t.y - want.y).abs() <= 2.0
                && (node.size.w - want.w).abs() <= 2.0
                && (node.size.h - want.h).abs() <= 2.0
            {
                ok += 1;
            } else if auto && std::env::var_os("LENS_DEBUG").is_some() && n - ok <= 12 {
                eprintln!(
                    "  off: {} ({:?}) got ({:.0},{:.0} {:.0}×{:.0}) chrome ({:.0},{:.0} {:.0}×{:.0}) al {:?} item {:?}",
                    bn.name,
                    bn.kind,
                    t.x,
                    t.y,
                    node.size.w,
                    node.size.h,
                    want.x,
                    want.y,
                    want.w,
                    want.h,
                    bn.auto_layout.as_ref().map(|a| a.mode),
                    bn.item.map(|i| (i.sizing_h, i.sizing_v))
                );
            }
        }
        Ok((ok, n))
    };
    Ok((run(true)?, run(false)?))
}
