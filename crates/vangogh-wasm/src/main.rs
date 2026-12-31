//! The browser engine (TODO P0.8.4): holds the synced document and draws the current page with
//! Skia into a WebGL2 canvas. The TS glue (`packages/engine/src/wasm.ts`) creates the WebGL
//! context through Emscripten's `GL` object, makes it current, then calls these C functions.
//!
//! Strings cross the boundary as UTF-8 in linear memory (`malloc` + pointer + length). Every
//! function returns 0 on success and a negative number on failure (`vangogh_last_error` explains).
//!
//! What it draws (P0.8.5): the document, or a whole-document preview built from it (a drag that
//! changes the tree, an AI suggestion's "After" view), with per-frame preview patches on top; in
//! outline mode or as a pixel preview when asked. Large pages stay fluid while the view moves
//! (P0.8.7): a frame that takes long is drawn once with a margin into a snapshot, and while the
//! view pans or zooms the snapshot is moved instead of drawing the page again.

use skia_safe::{Canvas, Color, FilterMode, Image, MipmapMode, Paint, Rect, SamplingOptions, Surface};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use vangogh_doc::{Actor, ChangeSummary, Doc, Op, Transaction};
use vangogh_geometry::Rect as BRect;
use vangogh_render::{PageBounds, skia_safe};
use vangogh_schema::{ColorProfile, Document, Node, NodeId, Paint as SPaint};

mod gl;

/// Memory decoded images may take (docs/04: raster caches capped, about 256 MB).
const IMAGE_BUDGET: usize = 256 << 20;

/// What an image takes in memory (RGBA, plus a third for its mipmaps).
fn image_bytes(img: &Image) -> usize {
    img.width() as usize * img.height() as usize * 4 * 4 / 3
}

/// A full frame slower than this (ms) makes the page "heavy": it is drawn through a snapshot,
/// and moving the view moves the snapshot (60 fps leaves 16.7 ms; the browser needs some).
const HEAVY_MS: f64 = 8.0;
/// The snapshot covers the view plus this much of its size on each side, for panning into.
const MARGIN: f32 = 0.25;

/// An AI suggestion's "After" view: the document with the suggestion's ops applied. Built once,
/// then kept: ops staged later go on top, and a document change that touches none of the layers
/// the suggestion touches is applied to it too. After any other change it is `stale`: what the
/// ops do may depend on it, so the page sends them all again.
struct Suggestion {
    doc: Doc,
    bounds: Option<PageBounds>,
    /// The layers its ops changed, with what followed from them (instances, layout).
    touched: HashSet<NodeId>,
    /// Some of its ops didn't fit: they may once the document changes.
    refused: bool,
    stale: bool,
}

impl Suggestion {
    fn add(&mut self, ops: Vec<Op>) {
        let (touched, bounds) = (&mut self.touched, &mut self.bounds);
        let all = apply_lenient(&mut self.doc, ops, |doc, changes| {
            touched.extend(touched_by(changes));
            if let Some(b) = bounds.as_mut() {
                b.update(doc, changes);
            }
        });
        self.refused |= !all;
    }

    /// The document changed by `ops`.
    fn follow(&mut self, ops: Vec<Op>) {
        if self.stale || self.refused {
            self.stale = true;
            return;
        }
        match self.doc.apply(Transaction::new(ops, Actor::System, "sync")) {
            Ok(applied) => {
                if let Some(b) = self.bounds.as_mut() {
                    b.update(&self.doc, &applied.changes);
                }
                self.stale = touched_by(&applied.changes).any(|id| self.touched.contains(&id));
            }
            Err(_) => self.stale = true,
        }
    }
}

/// Every layer in `changes`, some more than once.
fn touched_by(changes: &ChangeSummary) -> impl Iterator<Item = NodeId> + '_ {
    let ChangeSummary { created, deleted, updated, moved } = changes;
    created.iter().chain(deleted).chain(updated.keys()).chain(moved).copied()
}

/// A gesture's preview: the document (or the suggestion shown) with ops applied in their order,
/// rebuilt when that document or the ops before the closing property sets change; those sets are
/// re-applied every time (a drag's positions).
struct Preview {
    /// The ops before the closing sets (JSON) and the `Engine::doc_rev` it was built on.
    key: String,
    doc_rev: u64,
    /// The properties (layer, path) the last call's closing sets set.
    sets: Vec<(NodeId, String)>,
    doc: Doc,
    bounds: Option<PageBounds>,
}

/// The last heavy frame, drawn off screen with a margin (device pixels aligned with the canvas's).
struct Snapshot {
    surface: Surface,
    image: Option<Image>,
    /// The view it was drawn with (`offset`: the canvas's origin inside the snapshot).
    view: View,
    /// `Engine::scene_rev` it shows.
    rev: u64,
}

struct Engine {
    doc: Option<Doc>,
    /// Bumped by every change of the document or the suggestion shown: a gesture's preview built
    /// on an older one is rebuilt.
    doc_rev: u64,
    page: Option<NodeId>,
    /// Page → device pixels: zoom and pan in CSS pixels, times the device pixel ratio.
    zoom: f32,
    pan: (f32, f32),
    dpr: f32,
    /// Preview patches as given (`{ id: { property: value } }`) and as full nodes of the scene.
    patches: HashMap<NodeId, serde_json::Map<String, serde_json::Value>>,
    overrides: HashMap<NodeId, Node>,
    suggestion: Option<Suggestion>,
    preview: Option<Preview>,
    outline: bool,
    pixel_preview: bool,
    /// The editor theme's canvas colour, drawn where the page has no colour of its own.
    canvas: Color,
    /// The view is moving (pan, zoom): heavy pages draw from their snapshot.
    motion: bool,
    /// Decoded image paints by blob hash (the page decodes them and hands over RGBA pixels),
    /// oldest first, and the memory they take.
    images: HashMap<String, Image>,
    image_order: Vec<String>,
    image_bytes: usize,
    /// The document's colour profile, which `images` are converted into (P3.8b).
    profile: ColorProfile,
    /// [`IMAGE_BUDGET`] (smaller in tests).
    image_budget: usize,
    /// Font faces the page has handed over (or found unavailable): family, weight, italic.
    fonts_given: HashSet<(String, u16, bool)>,
    /// Characters already reported as having no font.
    chars_asked: HashSet<char>,
    error: String,
    /// Draw time of the last frame, and of the last full (not snapshot) frame, in milliseconds.
    last_frame_ms: f64,
    full_ms: f64,
    gl: Option<gl::Gpu>,
    /// Canvas size in device pixels.
    size: (i32, i32),
    /// Culling bounds of the current page's layers (rebuilt after document changes).
    bounds: Option<PageBounds>,
    /// Bumped by everything that changes what the page looks like (not by the view).
    scene_rev: u64,
    snapshot: Option<Snapshot>,
}

thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::new(Engine {
        doc: None,
        doc_rev: 0,
        page: None,
        zoom: 1.0,
        pan: (0.0, 0.0),
        dpr: 1.0,
        patches: HashMap::new(),
        overrides: HashMap::new(),
        suggestion: None,
        preview: None,
        outline: false,
        pixel_preview: false,
        canvas: Color::TRANSPARENT,
        motion: false,
        images: HashMap::new(),
        image_order: Vec::new(),
        image_bytes: 0,
        profile: ColorProfile::Srgb,
        image_budget: IMAGE_BUDGET,
        fonts_given: HashSet::new(),
        chars_asked: HashSet::new(),
        error: String::new(),
        last_frame_ms: 0.0,
        full_ms: 0.0,
        gl: None,
        size: (0, 0),
        bounds: None,
        scene_rev: 0,
        snapshot: None,
    });
}

fn with<T>(f: impl FnOnce(&mut Engine) -> Result<T, String>) -> i32 {
    ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        match f(&mut e) {
            Ok(_) => 0,
            Err(msg) => {
                e.error = msg;
                -1
            }
        }
    })
}

/// # Safety
/// `ptr` must point to `len` readable bytes (or be null with `len` 0).
unsafe fn read_str<'a>(ptr: *const u8, len: usize) -> Result<&'a str, String> {
    if ptr.is_null() {
        return if len == 0 { Ok("") } else { Err("null pointer".into()) };
    }
    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
    std::str::from_utf8(bytes).map_err(|e| e.to_string())
}

/// Apply ops to a preview in their order, skipping those that don't fit (a preview is built from
/// a document that may have moved on). The ops before a refused one go in as one transaction and
/// the rest is tried again: each refusal costs a pass, not each op. `applied` gets what each
/// transaction changed; returns whether every op fit.
fn apply_lenient(doc: &mut Doc, ops: Vec<Op>, mut applied: impl FnMut(&Doc, &ChangeSummary)) -> bool {
    let mut all = true;
    // Runs of ops still to apply, the next one last.
    let mut runs = vec![ops];
    while let Some(ops) = runs.pop() {
        if ops.is_empty() {
            continue;
        }
        match doc.apply(Transaction::new(ops.clone(), Actor::System, "preview")) {
            Ok(done) => applied(doc, &done.changes),
            Err(err) => {
                all = false;
                // Skip the op it names: the ops before it go next, then those after it.
                let mut before = ops;
                let after = before.split_off((err.op_index + 1).min(before.len()));
                before.pop();
                runs.extend([after, before]);
            }
        }
    }
    all
}

impl Engine {
    /// The document drawn: the gesture's preview, else the suggestion, else the document itself.
    fn scene_doc(&self) -> Option<&Doc> {
        self.preview.as_ref().map(|p| &p.doc).or(self.shown_doc())
    }

    /// What a gesture starts from: the suggestion shown, else the document itself.
    fn shown_doc(&self) -> Option<&Doc> {
        self.suggestion.as_ref().map(|s| &s.doc).or(self.doc.as_ref())
    }

    /// Something that changes the page's look happened: snapshots are stale.
    fn changed(&mut self) {
        self.scene_rev += 1;
    }

    /// Rebuild the previewed nodes from the patches, against the document drawn now.
    fn refresh_overrides(&mut self) {
        let Some(doc) = self.scene_doc() else {
            self.overrides.clear();
            return;
        };
        let overrides = self
            .patches
            .iter()
            .filter_map(|(id, patch)| {
                let mut v = serde_json::to_value(doc.get(*id)?).ok()?;
                v.as_object_mut()?.extend(patch.clone());
                Some((*id, serde_json::from_value(v).ok()?))
            })
            .collect();
        self.overrides = overrides;
        self.changed();
    }

    /// Draw a frame: from the snapshot while a heavy page's view moves (unless `full`), else the
    /// whole page (through a new snapshot when the page is heavy).
    fn frame(&mut self, full: bool) -> Result<(), String> {
        let start = gl::now_ms();
        let Some(page) = self.page else { return Ok(()) };
        if self.scene_doc().is_none() {
            return Ok(());
        }
        // Culling bounds of the page drawn: those of the document drawn.
        let (doc, bounds) = match (&mut self.preview, &mut self.suggestion) {
            (Some(p), _) => (&p.doc, &mut p.bounds),
            (None, Some(s)) => (&s.doc, &mut s.bounds),
            (None, None) => (self.doc.as_ref().expect("checked"), &mut self.bounds),
        };
        if bounds.as_ref().is_none_or(|b| b.page != page) {
            *bounds = Some(PageBounds::new(doc, page));
        }
        let heavy = self.full_ms > HEAVY_MS;
        let snapshot_ok = self
            .snapshot
            .as_ref()
            .is_some_and(|s| s.rev == self.scene_rev && s.image.is_some() && s.view.dpr == self.dpr);
        let mut gpu = self.gl.take().ok_or("call vangogh_init_gl first")?;
        let result = if !full && self.motion && heavy && snapshot_ok && !self.pixel_preview {
            self.draw_from_snapshot(&mut gpu);
            Ok(())
        } else {
            let r = if self.pixel_preview && self.zoom > 1.0 {
                self.draw_pixel_preview(&mut gpu)
            } else if heavy {
                self.draw_through_snapshot(&mut gpu)
            } else {
                self.snapshot = None;
                self.draw_scene(gpu.surface().canvas(), self.view());
                Ok(())
            };
            self.full_ms = gl::now_ms() - start;
            r
        };
        gpu.submit();
        self.gl = Some(gpu);
        self.last_frame_ms = gl::now_ms() - start;
        result
    }

    /// Font faces the page drawn uses (family, weight, italic): each text's base style and runs.
    fn page_fonts(&self) -> HashSet<(String, u16, bool)> {
        let (Some(doc), Some(page)) = (self.scene_doc(), self.page) else { return Default::default() };
        let mut out = HashSet::new();
        for t in doc.subtree(page).iter().filter_map(|id| doc.get(*id)?.text.as_ref()) {
            for style in std::iter::once(None).chain(t.runs.iter().map(|r| Some(&r.style))) {
                let r = t.resolve(style);
                out.insert((r.font_family.to_string(), r.font_weight, r.italic));
            }
        }
        out
    }

    /// Blob hashes of the image paints on the page drawn (fills, strokes, text runs).
    fn page_images(&self) -> std::collections::HashSet<String> {
        let (Some(doc), Some(page)) = (self.scene_doc(), self.page) else { return Default::default() };
        let runs = |n: &'_ Node| -> Vec<SPaint> {
            n.text.iter().flat_map(|t| &t.runs).flat_map(|r| r.style.fills.iter().flatten().cloned()).collect()
        };
        doc.subtree(page)
            .iter()
            .filter_map(|id| doc.get(*id))
            .flat_map(|n| n.fills.iter().chain(&n.strokes).cloned().chain(runs(n)))
            .filter_map(|p| match p {
                SPaint::Image { hash, .. } => Some(hash),
                _ => None,
            })
            .collect()
    }

    /// Follow the document's colour profile (P3.8b). Colour values are drawn as they are (the
    /// page tags the canvas with the profile); images are held converted into it, so a change
    /// drops them and the page decodes them again (`vangogh_missing_images`).
    fn sync_profile(&mut self) {
        let profile = self.doc.as_ref().map(|d| d.document().color_profile()).unwrap_or_default();
        if profile != self.profile {
            self.profile = profile;
            self.images.clear();
            self.image_order.clear();
            self.image_bytes = 0;
        }
    }

    /// Keep decoded images within their budget: drop the oldest ones the page drawn doesn't
    /// use (they come back, decoded again, when a page shows them: `vangogh_missing_images`).
    fn evict_images(&mut self) {
        if self.image_bytes <= self.image_budget {
            return;
        }
        let used = self.page_images();
        let mut i = 0;
        while self.image_bytes > self.image_budget && i < self.image_order.len() {
            if used.contains(&self.image_order[i]) {
                i += 1;
                continue;
            }
            let hash = self.image_order.remove(i);
            if let Some(img) = self.images.remove(&hash) {
                self.image_bytes -= image_bytes(&img);
            }
        }
    }

    /// The page's canvas colour, else the editor theme's.
    fn background(&self) -> Color {
        let page = self.page.and_then(|p| self.scene_doc()?.get(p));
        page.and_then(|p| p.page.as_ref()?.background)
            .map_or(self.canvas, |b| skia_safe::Color4f::new(b.r, b.g, b.b, 1.0).to_color())
    }

    /// The canvas's view.
    fn view(&self) -> View {
        View { zoom: self.zoom, pan: self.pan, dpr: self.dpr, offset: (0, 0) }
    }

    /// Draw the page on `canvas` as `view` shows it.
    fn draw_scene(&self, canvas: &Canvas, view: View) {
        let (Some(doc), Some(page)) = (self.scene_doc(), self.page) else { return };
        let bounds = match (&self.preview, &self.suggestion) {
            (Some(p), _) => &p.bounds,
            (None, Some(s)) => &s.bounds,
            (None, None) => &self.bounds,
        };
        let Some(bounds) = bounds else { return };
        let scene =
            vangogh_render::Overlay { doc, nodes: &self.overrides, images: &self.images, outline: self.outline };
        // A previewed layer may have moved: draw its top-level ancestor whatever its cached bounds.
        let top = |id: NodeId| doc.get(id).and_then(|n| n.parent) == Some(page);
        let mut dirty_tops: Vec<NodeId> = self
            .overrides
            .keys()
            .filter_map(|id| std::iter::once(*id).chain(doc.ancestors(*id)).find(|a| top(*a)))
            .collect();
        dirty_tops.sort_unstable();
        dirty_tops.dedup();
        let size = canvas.base_layer_size();
        canvas.save();
        canvas.clear(self.background());
        view.apply(canvas);
        vangogh_render::draw_page_culled(canvas, &scene, bounds, view.visible(size.width, size.height), &dirty_tops);
        canvas.restore();
    }

    /// Draw the page with a margin into the snapshot, then show it.
    fn draw_through_snapshot(&mut self, gpu: &mut gl::Gpu) -> Result<(), String> {
        let (w, h) = self.size;
        let (mx, my) = ((w as f32 * MARGIN).ceil() as i32, (h as f32 * MARGIN).ceil() as i32);
        let (sw, sh) = (w + 2 * mx, h + 2 * my);
        let mut snap = match self.snapshot.take() {
            Some(s) if s.surface.width() == sw && s.surface.height() == sh => s,
            _ => Snapshot {
                surface: gpu.offscreen(sw, sh).ok_or("could not make a snapshot surface")?,
                image: None,
                view: self.view(),
                rev: 0,
            },
        };
        snap.image = None; // drawing into the surface again shouldn't copy the old picture
        self.draw_scene(snap.surface.canvas(), View { offset: (mx, my), ..self.view() });
        snap.image = Some(snap.surface.image_snapshot());
        snap.view = View { offset: (mx, my), ..self.view() };
        snap.rev = self.scene_rev;
        let canvas = gpu.surface().canvas();
        canvas.clear(self.background());
        canvas.draw_image(snap.image.as_ref().expect("just made"), (-mx as f32, -my as f32), None);
        self.snapshot = Some(snap);
        Ok(())
    }

    /// Show the snapshot moved and scaled to the current view (the view is moving).
    fn draw_from_snapshot(&self, gpu: &mut gl::Gpu) {
        let s = self.snapshot.as_ref().expect("checked by the caller");
        let image = s.image.as_ref().expect("checked by the caller");
        let area = s.view.visible(image.width(), image.height());
        let area = Rect::from_xywh(area.x as f32, area.y as f32, area.w as f32, area.h as f32);
        let canvas = gpu.surface().canvas();
        canvas.save();
        canvas.clear(self.background());
        self.view().apply(canvas);
        let sampling = SamplingOptions::new(FilterMode::Linear, MipmapMode::None);
        canvas.draw_image_rect_with_sampling_options(image, None, area, sampling, &Paint::default());
        canvas.restore();
    }

    /// Pixel preview (P3.8a): the page as a 1× export, its pixels enlarged without smoothing.
    fn draw_pixel_preview(&mut self, gpu: &mut gl::Gpu) -> Result<(), String> {
        self.snapshot = None;
        let v = self.view().visible(self.size.0, self.size.1);
        let (x0, y0) = (v.x.floor(), v.y.floor());
        let (w, h) = ((v.x + v.w).ceil() - x0, (v.y + v.h).ceil() - y0);
        let mut off = gpu.offscreen(w.max(1.0) as i32, h.max(1.0) as i32).ok_or("could not make a preview surface")?;
        // One page unit = one pixel, the area's corner at the origin.
        self.draw_scene(off.canvas(), View { zoom: 1.0, pan: (-x0 as f32, -y0 as f32), dpr: 1.0, offset: (0, 0) });
        let image = off.image_snapshot();
        let canvas = gpu.surface().canvas();
        canvas.save();
        canvas.clear(self.background());
        self.view().apply(canvas);
        let dst = Rect::from_xywh(x0 as f32, y0 as f32, w as f32, h as f32);
        let sampling = SamplingOptions::new(FilterMode::Nearest, MipmapMode::None);
        canvas.draw_image_rect_with_sampling_options(&image, None, dst, sampling, &Paint::default());
        canvas.restore();
        Ok(())
    }
}

/// How the page maps to a canvas: device = (page · zoom + pan) · dpr + offset.
#[derive(Clone, Copy)]
struct View {
    zoom: f32,
    pan: (f32, f32),
    dpr: f32,
    offset: (i32, i32),
}

impl View {
    fn apply(&self, canvas: &Canvas) {
        canvas.translate((self.offset.0 as f32, self.offset.1 as f32));
        canvas.scale((self.dpr, self.dpr));
        canvas.translate(self.pan);
        canvas.scale((self.zoom, self.zoom));
    }

    /// The page area a `w`×`h` device-pixel canvas shows.
    fn visible(&self, w: i32, h: i32) -> BRect {
        let k = (self.dpr * self.zoom).max(1e-6) as f64;
        let x = ((-self.offset.0 as f32 / self.dpr - self.pan.0) / self.zoom.max(1e-6)) as f64;
        let y = ((-self.offset.1 as f32 / self.dpr - self.pan.1) / self.zoom.max(1e-6)) as f64;
        BRect::new(x, y, w as f64 / k, h as f64 / k)
    }
}

/// Set up Skia on the current WebGL2 context, `w`×`h` device pixels.
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_init_gl(w: i32, h: i32, dpr: f32) -> i32 {
    with(|e| {
        e.gl = Some(gl::Gpu::new(w, h)?);
        e.dpr = dpr;
        e.size = (w, h);
        e.snapshot = None;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn vangogh_resize(w: i32, h: i32, dpr: f32) -> i32 {
    with(|e| {
        e.dpr = dpr;
        e.size = (w, h);
        e.snapshot = None;
        e.gl.as_mut().ok_or("call vangogh_init_gl first")?.resize(w, h)
    })
}

/// Replace the document (a `Document` as JSON, like `GET /api/files/:id/document`).
///
/// # Safety
/// `ptr`/`len` must describe a readable UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vangogh_load(ptr: *const u8, len: usize) -> i32 {
    with(|e| {
        let text = unsafe { read_str(ptr, len) }?;
        let document: Document = serde_json::from_str(text).map_err(|err| format!("document: {err}"))?;
        let doc = Doc::from_document(document).map_err(|err| err.message)?;
        if e.page.is_none_or(|p| doc.get(p).is_none()) {
            e.page = doc.pages().first().copied();
        }
        e.doc = Some(doc);
        e.doc_rev += 1;
        e.sync_profile();
        e.patches.clear();
        e.overrides.clear();
        e.suggestion = None;
        e.preview = None;
        e.bounds = None;
        e.changed();
        Ok(())
    })
}

/// Apply ops the server has committed (a JSON array of `Op`, as in the sync protocol's `applied`).
///
/// # Safety
/// `ptr`/`len` must describe a readable UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vangogh_apply(ptr: *const u8, len: usize) -> i32 {
    with(|e| {
        let text = unsafe { read_str(ptr, len) }?;
        let ops: Vec<Op> = serde_json::from_str(text).map_err(|err| format!("ops: {err}"))?;
        let doc = e.doc.as_mut().ok_or("no document loaded")?;
        let again = e.suggestion.is_some().then(|| ops.clone());
        let applied = doc.apply(Transaction::new(ops, Actor::System, "sync")).map_err(|err| err.message)?;
        if let Some(b) = e.bounds.as_mut() {
            b.update(doc, &applied.changes);
        }
        if let (Some(s), Some(ops)) = (e.suggestion.as_mut(), again) {
            s.follow(ops);
        }
        e.doc_rev += 1;
        e.sync_profile();
        // A gesture's preview shows this document with its ops: the page sends it again.
        if !e.patches.is_empty() {
            e.refresh_overrides();
        }
        e.changed();
        Ok(())
    })
}

/// The page to draw (a node id like "0:1").
///
/// # Safety
/// `ptr`/`len` must describe a readable UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vangogh_set_page(ptr: *const u8, len: usize) -> i32 {
    with(|e| {
        let id: NodeId = unsafe { read_str(ptr, len) }?.parse().map_err(|_| "invalid page id".to_string())?;
        if e.page != Some(id) {
            e.page = Some(id);
            e.bounds = None;
            if let Some(s) = e.suggestion.as_mut() {
                s.bounds = None;
            }
            if let Some(p) = e.preview.as_mut() {
                p.bounds = None;
            }
            e.changed();
        }
        Ok(())
    })
}

/// The view: CSS-pixel zoom and pan (screen = page · zoom + pan), like the editor's viewport.
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_set_view(zoom: f32, pan_x: f32, pan_y: f32) -> i32 {
    with(|e| {
        e.zoom = zoom;
        e.pan = (pan_x, pan_y);
        Ok(())
    })
}

/// Whether the view is moving (panning, zooming): heavy pages then draw from their snapshot,
/// and draw in full again once it stops (`motion` 0).
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_set_motion(motion: i32) -> i32 {
    with(|e| {
        e.motion = motion != 0;
        Ok(())
    })
}

/// The editor theme's canvas colour (0–255 per channel), drawn where the page has no colour of
/// its own. It belongs to the view, not the document.
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_set_canvas_color(r: i32, g: i32, b: i32) -> i32 {
    with(|e| {
        let channel = |v: i32| v.clamp(0, 255) as u8;
        let c = Color::from_rgb(channel(r), channel(g), channel(b));
        if e.canvas != c {
            e.canvas = c;
            e.changed();
        }
        Ok(())
    })
}

/// Outline mode (⌘Y): layers as thin outlines, without fills, effects or opacity.
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_set_outline(on: i32) -> i32 {
    with(|e| {
        if e.outline != (on != 0) {
            e.outline = on != 0;
            e.changed();
        }
        Ok(())
    })
}

/// Pixel preview (⌃P): above 100 % zoom, draw the page's 1× pixels enlarged.
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_set_pixel_preview(on: i32) -> i32 {
    with(|e| {
        if e.pixel_preview != (on != 0) {
            e.pixel_preview = on != 0;
            e.changed();
        }
        Ok(())
    })
}

/// Preview patches drawn over the document: `{ "<id>": { "<property>": value, … }, … }` (the
/// editor's preview overrides). An empty object clears them.
///
/// # Safety
/// `ptr`/`len` must describe a readable UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vangogh_set_overrides(ptr: *const u8, len: usize) -> i32 {
    with(|e| {
        let text = unsafe { read_str(ptr, len) }?;
        e.patches = serde_json::from_str(text).map_err(|err| format!("overrides: {err}"))?;
        if e.doc.is_none() {
            return Err("no document loaded".into());
        }
        // Previewed layers are always drawn (see `draw_scene`), so the culling bounds stay valid.
        e.refresh_overrides();
        Ok(())
    })
}

/// Draw a suggestion's "After" view instead of the document: the document with `ops` applied in
/// their order (a JSON array of `Op`; `null` ends it). With `more` (1), `ops` are those that come
/// after the ones it has (an agent staged them since). Follows the document's changes for as long
/// as `vangogh_suggestion_current` says so.
///
/// # Safety
/// `ptr`/`len` must describe a readable UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vangogh_set_suggestion(ptr: *const u8, len: usize, more: i32) -> i32 {
    with(|e| {
        let text = unsafe { read_str(ptr, len) }?;
        let ops: Option<Vec<Op>> = serde_json::from_str(text).map_err(|err| format!("suggestion: {err}"))?;
        e.suggestion = match (ops, e.suggestion.take()) {
            (None, _) => None,
            (Some(ops), Some(mut s)) if more != 0 => {
                s.add(ops);
                Some(s)
            }
            (Some(_), None) if more != 0 => return Err("no suggestion to add to".into()),
            (Some(ops), _) => {
                let doc = e.doc.clone().ok_or("no document loaded")?;
                let mut s = Suggestion { doc, bounds: None, touched: HashSet::new(), refused: false, stale: false };
                s.add(ops);
                Some(s)
            }
        };
        e.doc_rev += 1;
        e.refresh_overrides();
        Ok(())
    })
}

/// Whether the suggestion shown is what its ops make of the document as it is now (1). When it
/// isn't (0: the document changed where it matters to them), send all of them again.
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_suggestion_current() -> i32 {
    ENGINE.with(|e| e.borrow().suggestion.as_ref().is_some_and(|s| !s.stale) as i32)
}

/// Draw the document (or the suggestion shown) with `ops` applied in their order instead (a JSON
/// array of `Op`; `null` ends the preview): a drag that changes the layer tree. The property sets
/// that end the list are cheap to send every frame (a drag lists its layers' moves, then their
/// positions); the ops before them rebuild the preview when they change (once per gesture).
///
/// # Safety
/// `ptr`/`len` must describe a readable UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vangogh_set_preview(ptr: *const u8, len: usize) -> i32 {
    with(|e| {
        let text = unsafe { read_str(ptr, len) }?;
        let ops: Option<Vec<Op>> = serde_json::from_str(text).map_err(|err| format!("preview: {err}"))?;
        let Some(ops) = ops else {
            if e.preview.take().is_some() {
                e.refresh_overrides();
            }
            return Ok(());
        };
        let doc = e.shown_doc().ok_or("no document loaded")?;
        // The sets that end the list are per-frame. Nothing moves ahead of what came before it:
        // what an op does can depend on the ops before it (a layer hidden before an instance of
        // its main is made keeps its place in the instance).
        let mut structure = ops;
        let start = structure.iter().rposition(|op| !matches!(op, Op::Set { .. })).map_or(0, |i| i + 1);
        let sets = structure.split_off(start);
        let key = serde_json::to_string(&structure).map_err(|err| err.to_string())?;
        let mut set_paths: Vec<(NodeId, String)> = sets
            .iter()
            .filter_map(|op| match op {
                Op::Set { id, path, .. } => Some((*id, path.to_string())),
                _ => None,
            })
            .collect();
        set_paths.sort_unstable();
        set_paths.dedup();
        // Reused, the last call's sets are all set again: none of its values stays.
        let reuse = e.preview.as_ref().is_some_and(|p| p.key == key && p.doc_rev == e.doc_rev && p.sets == set_paths);
        if !reuse {
            let mut copy = doc.clone();
            apply_lenient(&mut copy, structure, |_, _| {});
            e.preview = Some(Preview { key, doc_rev: e.doc_rev, sets: set_paths, doc: copy, bounds: None });
        }
        let p = e.preview.as_mut().expect("set above");
        let bounds = &mut p.bounds;
        apply_lenient(&mut p.doc, sets, |doc, changes| {
            if let Some(b) = bounds.as_mut() {
                b.update(doc, changes);
            }
        });
        e.refresh_overrides();
        Ok(())
    })
}

/// Draw the current page.
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_frame() -> i32 {
    with(|e| e.frame(false))
}

/// Draw the page in full, then read the canvas's pixels in `(x, y, w, h)` (device pixels,
/// clamped to the canvas): RGBA with straight alpha, `w·h·4` bytes at the returned pointer
/// (valid until the next call), or null (`vangogh_last_error` says why). The eyedropper and the
/// renderer parity checks read what the user sees this way.
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_read_pixels(x: i32, y: i32, w: i32, h: i32) -> *const u8 {
    thread_local! { static BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) }; }
    let mut out = None;
    let code = with(|e| {
        e.frame(true)?;
        let gpu = e.gl.as_mut().ok_or("call vangogh_init_gl first")?;
        out = Some(gl::read_rgba(gpu.surface(), x, y, w, h).ok_or("nothing to read there")?);
        Ok(())
    });
    match (code, out) {
        (0, Some(px)) => BUF.with(|b| {
            *b.borrow_mut() = px;
            b.borrow().as_ptr()
        }),
        _ => std::ptr::null(),
    }
}

/// Hand over a decoded image paint: `w`×`h` RGBA pixels (unpremultiplied, `w·4` bytes per row)
/// for blob `hash`.
///
/// # Safety
/// `hash_ptr`/`hash_len` must describe a UTF-8 buffer and `rgba` `w·h·4` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vangogh_put_image(
    hash_ptr: *const u8,
    hash_len: usize,
    w: i32,
    h: i32,
    rgba: *const u8,
) -> i32 {
    with(|e| {
        let hash = unsafe { read_str(hash_ptr, hash_len) }?.to_string();
        if !vangogh_schema::is_blob_hash(&hash) || w <= 0 || h <= 0 || rgba.is_null() {
            return Err("invalid image".into());
        }
        let bytes = unsafe { std::slice::from_raw_parts(rgba, (w * h * 4) as usize) };
        let info =
            skia_safe::ImageInfo::new((w, h), skia_safe::ColorType::RGBA8888, skia_safe::AlphaType::Unpremul, None);
        let img = skia_safe::images::raster_from_data(&info, skia_safe::Data::new_copy(bytes), (w * 4) as usize)
            .ok_or("could not make an image from the pixels")?;
        // The page decodes to sRGB; a Display P3 document draws images converted into P3.
        let img = match e.profile {
            ColorProfile::Srgb => img,
            p => vangogh_render::in_color_space(&img, &vangogh_render::color_space(p))
                .ok_or("could not convert the image")?,
        };
        // Mipmapped: zoomed out, images draw from their smaller levels (smooth, and cheap).
        let img = img.with_default_mipmaps().unwrap_or(img);
        if let Some(old) = e.images.insert(hash.clone(), img) {
            e.image_bytes -= image_bytes(&old);
            e.image_order.retain(|h| *h != hash);
        }
        e.image_bytes += image_bytes(&e.images[&hash]);
        e.image_order.push(hash);
        e.evict_images();
        e.changed();
        Ok(())
    })
}

/// Blob hashes of image paints on the current page that haven't been handed over yet, as a
/// JSON array (NUL-terminated, valid until the next call).
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_missing_images() -> *const u8 {
    thread_local! { static BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) }; }
    let list = ENGINE.with(|e| {
        let e = e.borrow();
        let mut out: Vec<String> = e.page_images().into_iter().filter(|h| !e.images.contains_key(h)).collect();
        out.sort();
        out
    });
    BUF.with(|b| {
        let mut b = b.borrow_mut();
        *b = serde_json::to_vec(&list).unwrap_or_default();
        b.push(0);
        b.as_ptr()
    })
}

/// Where text layer `id` draws its characters `start..end` (UTF-16 offsets), in the layer's own
/// box as drawn now (previews included): a box per line they're on, and the first line's
/// baseline, and how many lines it shows. JSON `{"rects": [[x, y, w, h], …], "baseline": y | null,
/// "lines": n}`, or `null` when `id` isn't a text layer (NUL-terminated, valid until the next
/// call). Find & replace highlights from it; the SVG export cuts text to its lines.
///
/// # Safety
/// `id_ptr`/`id_len` must describe a readable UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vangogh_text_geometry(id_ptr: *const u8, id_len: usize, start: i32, end: i32) -> *const u8 {
    thread_local! { static BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) }; }
    let id: Option<NodeId> = unsafe { read_str(id_ptr, id_len) }.ok().and_then(|s| s.parse().ok());
    let geometry = ENGINE.with(|e| {
        let e = e.borrow();
        let n = id.and_then(|id| e.overrides.get(&id).or_else(|| e.scene_doc()?.get(id)))?;
        let t = n.text.as_ref()?;
        let (w, h) = (n.size.w as f32, n.size.h as f32);
        let layout = vangogh_render::layout_text(t, w, h, &|_| None);
        let (start, end) = (start.max(0) as usize, end.max(0) as usize);
        let rects: Vec<[f32; 4]> =
            layout.range_rects(t, h, start, end).iter().map(|r| [r.left, r.top, r.width(), r.height()]).collect();
        Some(serde_json::json!({ "rects": rects, "baseline": layout.first_baseline(t, h), "lines": layout.line_count() }))
    });
    BUF.with(|b| {
        let mut b = b.borrow_mut();
        *b = serde_json::to_vec(&geometry).unwrap_or_default();
        b.push(0);
        b.as_ptr()
    })
}

/// Hand over a font file for `family` at `weight`/`italic` (the face the server matched; `index`:
/// the face in a .ttc file). `len` 0 says the server has no such font: it's no longer asked for,
/// and its text uses the fallback. `fallback` (a language tag, `und` for characters without a
/// script; empty: none): also try it for that script's characters other fonts lack.
///
/// # Safety
/// `family_ptr`/`family_len` must describe a UTF-8 buffer and `data` `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vangogh_put_font(
    family_ptr: *const u8,
    family_len: usize,
    weight: i32,
    italic: i32,
    data: *const u8,
    len: usize,
    index: u32,
    fallback_ptr: *const u8,
    fallback_len: usize,
) -> i32 {
    with(|e| {
        let family = unsafe { read_str(family_ptr, family_len) }?.to_string();
        let fallback = unsafe { read_str(fallback_ptr, fallback_len) }?;
        if len > 0 && !data.is_null() {
            let bytes = unsafe { std::slice::from_raw_parts(data, len) };
            if vangogh_render::fonts::register(&family, bytes, index, Some(fallback).filter(|f| !f.is_empty()))? {
                e.changed();
            }
        }
        // A malformed file must remain retryable. A script fallback is not
        // evidence that the page's own requested face was supplied.
        if fallback.is_empty() {
            e.fonts_given.insert((family, weight.clamp(1, 1000) as u16, italic != 0));
        }
        Ok(())
    })
}

/// Drop all face and glyph decisions from a previous font catalog. The page
/// has already queried `chars` against the new catalog and is about to supply
/// the new faces synchronously, before the next frame.
///
/// # Safety
/// `chars`/`len` must describe a UTF-8 buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vangogh_reset_fonts(chars: *const u8, len: usize) -> i32 {
    with(|e| {
        let asked = unsafe { read_str(chars, len) }?;
        #[cfg(target_os = "emscripten")]
        vangogh_render::fonts::clear_registered();
        e.fonts_given.clear();
        e.chars_asked.clear();
        e.chars_asked.extend(asked.chars());
        e.changed();
        Ok(())
    })
}

/// Font faces the current page uses that haven't been handed over, as a JSON array of
/// `{family, weight, italic}` (NUL-terminated, valid until the next call). For a new
/// catalog (`all`), include faces already given. Exclude the built-in family.
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_missing_fonts(all: i32) -> *const u8 {
    thread_local! { static BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) }; }
    let list = ENGINE.with(|e| {
        let e = e.borrow();
        let mut out: Vec<serde_json::Value> = e
            .page_fonts()
            .into_iter()
            .filter(|f| {
                !f.0.eq_ignore_ascii_case(vangogh_render::fonts::BUNDLED_FAMILY)
                    && (all != 0 || !e.fonts_given.contains(f))
            })
            .map(|(family, weight, italic)| serde_json::json!({ "family": family, "weight": weight, "italic": italic }))
            .collect();
        out.sort_by_key(|v| v.to_string());
        out
    });
    BUF.with(|b| {
        let mut b = b.borrow_mut();
        *b = serde_json::to_vec(&list).unwrap_or_default();
        b.push(0);
        b.as_ptr()
    })
}

/// Characters of the current page's text that no font the engine has covers (Geist and the
/// fallbacks handed over for their script) and that weren't reported before, as a JSON string
/// (NUL-terminated, valid until the next call): the page asks the server for families that have
/// them, and hands those over as fallbacks.
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_missing_chars(all: i32) -> *const u8 {
    thread_local! { static BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) }; }
    let chars: String = ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        let text: String = match (e.scene_doc(), e.page) {
            (Some(doc), Some(page)) => doc
                .subtree(page)
                .iter()
                .filter_map(|id| Some(doc.get(*id)?.text.as_ref()?.characters.as_str()))
                .collect(),
            _ => String::new(),
        };
        if all != 0 {
            vangogh_render::uncovered_builtin(&text).into_iter().collect()
        } else {
            vangogh_render::uncovered(&text).into_iter().filter(|c| e.chars_asked.insert(*c)).collect()
        }
    });
    BUF.with(|b| {
        let mut b = b.borrow_mut();
        *b = serde_json::to_vec(&chars).unwrap_or_default();
        b.push(0);
        b.as_ptr()
    })
}

/// A pointer to the last error message (NUL-terminated, valid until the next call).
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_last_error() -> *const u8 {
    thread_local! { static BUF: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) }; }
    ENGINE.with(|e| {
        let msg = e.borrow().error.clone();
        BUF.with(|b| {
            let mut b = b.borrow_mut();
            *b = msg.into_bytes();
            b.push(0);
            b.as_ptr()
        })
    })
}

/// Milliseconds the last `vangogh_frame` took (CPU side, including the GPU flush).
#[unsafe(no_mangle)]
pub extern "C" fn vangogh_stats() -> f64 {
    ENGINE.with(|e| e.borrow().last_frame_ms)
}

fn main() {
    // Nothing to do at startup: the glue calls the exports.
}

#[cfg(test)]
mod tests;
