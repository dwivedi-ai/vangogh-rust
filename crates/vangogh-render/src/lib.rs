//! Skia renderer for vanGogh documents (TODO P0.8.3).
//!
//! Draws exactly what the web canvas's interim SVG renderer draws (`apps/web/src/editor/canvas/
//! svg/`), from the same document: shapes, vectors, text, solid and gradient fills, strokes
//! (inside / center / outside, dashes, joins, caps, arrowheads), corner radius, frame clipping,
//! opacity, blend modes, drop / inner shadows, layer blur — and background blur, which only a
//! real renderer can do. Native builds export PNGs (`vangogh render`, golden tests); the WASM build
//! draws the editor canvas.

mod adjust;
pub mod booleans;
mod composition;
mod effects;
pub mod fonts;
mod memo;
mod paint;
pub use composition::{CapEvidence, Composition, Contribution, Unavailable, composition_root};
mod text;

use skia_safe::{
    BlendMode, Canvas, ClipOp, Color, EncodedImageFormat, Matrix, Paint, PaintCap, PaintJoin, PaintStyle, Path,
    PathBuilder, PathDirection, PathEffect, PathFillType, Point, QuickReject, RRect, Rect, canvas::SaveLayerRec,
    surfaces,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use vangogh_doc::Doc;
use vangogh_geometry::path::PathEl;
use vangogh_geometry::{Affine, Rect as BRect, Size};
use vangogh_schema::{
    BlendMode as SchemaBlend, ColorProfile, GradientKind, LineCap, Node, NodeId, NodeKind, Paint as SchemaPaint,
    StrokeAlign, StrokeCap, StrokeJoin, VectorNetwork, WindingRule, polygon_points,
};

type LayoutKey = (vangogh_schema::TextData, Vec<SchemaPaint>, Size, u64);

#[derive(Default)]
struct CachedText {
    layout: Option<TextLayout>,
    ink: Option<Rc<TextInk>>,
}

thread_local! {
    /// Text layouts by layer, with the text, fills and box they were laid out for.
    /// (Keyed by the font generation too: registered or installed fonts lay text out again.)
    static TEXT_LAYOUTS: memo::Memo<LayoutKey, Rc<RefCell<CachedText>>> =
        Default::default();
    /// Vectors' outlines by layer, with the network and box they were drawn from.
    static VECTOR_PATHS: memo::Memo<(VectorNetwork, Size), Rc<VectorPaths>> = Default::default();
}

/// A vector's outlines, its network fitted to its box with its corners rounded: fitting,
/// rounding and uniting its regions cost far more than drawing them, and a frame needs them
/// several times (fill, stroke, clip, end caps).
struct VectorPaths {
    /// The area it fills: its filled regions united.
    shape: Option<Path>,
    /// Each region's area with its own paints (`None`: the layer's), when a region has its own.
    regions: Option<Vec<(Path, Option<Vec<SchemaPaint>>)>>,
    /// The path its stroke follows.
    stroke: Path,
    /// Its open ends' caps.
    caps: Vec<vangogh_schema::EndCap>,
}

/// The outlines of a vector layer (`None` for any other layer), from its last frame's when the
/// network and box are the same.
fn vector_paths(n: &Node) -> Option<Rc<VectorPaths>> {
    let v = n.vector.as_ref().filter(|_| n.kind == NodeKind::Vector)?;
    let make = || {
        let net = v.drawn(n.size);
        let fills = net.fill_paths();
        let regions = v
            .regions
            .iter()
            .any(|r| r.fills.is_some())
            .then(|| fills.iter().zip(&net.regions).map(|(f, r)| (region_path(f), r.fills.clone())).collect());
        // Regions the paint bucket emptied aren't part of the shape.
        let kept: Vec<_> = fills
            .into_iter()
            .enumerate()
            .filter(|(i, _)| net.regions.get(*i).is_none_or(|r| !r.unfilled()))
            .map(|(_, f)| f)
            .collect();
        Rc::new(VectorPaths {
            shape: regions_path(&kept),
            regions,
            stroke: skia_path(&net.stroke_path()),
            caps: n.end_caps(),
        })
    };
    Some(memo::memo_with(&VECTOR_PATHS, n.id, |(k, size)| k == v && *size == n.size, || (v.clone(), n.size), make))
}

/// A layer's end caps (a vector's from its outlines).
fn end_caps(n: &Node) -> Vec<vangogh_schema::EndCap> {
    match vector_paths(n) {
        Some(p) => p.caps.clone(),
        None => n.end_caps(),
    }
}

/// Skia itself, for callers that decode or inspect what this crate renders.
pub use skia_safe;
pub use text::{
    AUTO_LINE_HEIGHT, GlyphRange, GlyphRun, LIST_BULLETS, LIST_GAP_EM, LIST_INDENT_EM, ROMAN_MARKERS, TextInk,
    TextLayout, apply_case, layout as layout_text, lines as text_lines, list_markers, measure as measure_text,
    metrics as text_metrics, uncovered, uncovered_builtin,
};

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("nothing to render")]
    Empty,
    #[error(
        "image too large ({0}×{1} px): exports are at most {MAX_EXPORT_PX} px a side and 64 megapixels; use a smaller scale"
    )]
    TooLarge(i32, i32),
    #[error("could not encode the image")]
    Encode,
}

/// What the renderer reads: nodes and their children. A [`Doc`] is a scene; [`Overlay`] adds
/// uncommitted previews (drags, scrubbing) on top of one.
pub trait Scene {
    fn node(&self, id: NodeId) -> Option<&Node>;
    fn kids(&self, id: NodeId) -> &[NodeId];
    /// Decoded pixels of an image paint's blob (`None` = not available: the paint draws nothing).
    fn image(&self, _hash: &str) -> Option<skia_safe::Image> {
        None
    }
    /// Optional observer for exports that need evidence from an already shaped layer.
    fn text_observer(&self) -> Option<TextObserver<'_>> {
        None
    }

    /// Outline mode (the editor's ⌘Y): every layer as a thin outline, nothing filled.
    fn outline(&self) -> bool {
        false
    }

    /// Leave out exactly this draw, for measuring what it contributes. Nothing else changes.
    fn leaves_out(&self, _draw: Draw) -> bool {
        false
    }
}

/// One draw in a composition: a layer with its subtree, or a single end cap
/// (an arrowhead or other marker) at an authored vertex of a line or vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Draw {
    Layer(NodeId),
    Cap { node: NodeId, vertex: usize },
}

/// Where image paints get their pixels.
pub trait ImageSource {
    fn image(&self, hash: &str) -> Option<skia_safe::Image>;
}

/// Decode an image file: PNG, JPEG, GIF, BMP, ICO and WebP (Skia's codecs; WebP, which this
/// Skia build lacks, through `image-webp`: the first frame of an animation, its colour profile
/// kept). Natively; the browser engine is handed pixels the page decoded.
#[cfg(not(target_os = "emscripten"))]
pub fn decode_image(bytes: &[u8]) -> Option<skia_safe::Image> {
    skia_safe::Image::from_encoded(skia_safe::Data::new_copy(bytes)).or_else(|| decode_webp(bytes))
}

#[cfg(target_os = "emscripten")]
pub fn decode_image(bytes: &[u8]) -> Option<skia_safe::Image> {
    skia_safe::Image::from_encoded(skia_safe::Data::new_copy(bytes))
}

#[cfg(not(target_os = "emscripten"))]
fn decode_webp(bytes: &[u8]) -> Option<skia_safe::Image> {
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).ok()?;
    let (w, h) = decoder.dimensions();
    let mut px = vec![0u8; decoder.output_buffer_size()?];
    decoder.read_image(&mut px).ok()?;
    if !decoder.has_alpha() {
        px = px.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    }
    let space = decoder.icc_profile().ok().flatten().and_then(|icc| skia_safe::ColorSpace::new_icc(&icc));
    let info = skia_safe::ImageInfo::new(
        (w as i32, h as i32),
        skia_safe::ColorType::RGBA8888,
        skia_safe::AlphaType::Unpremul,
        space,
    );
    skia_safe::images::raster_from_data(&info, skia_safe::Data::new_copy(&px), w as usize * 4)
}

/// A host can supply a checked reader without coupling rendering to a storage backend.
pub type BlobReader = fn(&std::path::Path, &str) -> std::io::Result<Vec<u8>>;

type CarriedImages = std::sync::Arc<std::collections::BTreeMap<String, Vec<u8>>>;

/// A project's blob store on disk (`<project>/.vangogh/blobs/<sha256>`), decoded on first use.
pub struct BlobDir {
    dir: std::path::PathBuf,
    reader: BlobReader,
    carried: Option<CarriedImages>,
    issue: std::cell::OnceCell<(String, &'static str)>,
    cache: std::cell::RefCell<HashMap<String, Option<skia_safe::Image>>>,
}

impl BlobDir {
    pub fn new(dir: impl Into<std::path::PathBuf>) -> BlobDir {
        Self::with_reader(dir, |dir, hash| {
            let path = dir.join(hash);
            if !dir.symlink_metadata()?.is_dir() || !path.symlink_metadata()?.is_file() {
                return Err(std::io::Error::other("Expected an image file"));
            }
            std::fs::read(path)
        })
    }

    pub fn with_reader(dir: impl Into<std::path::PathBuf>, reader: BlobReader) -> BlobDir {
        BlobDir { dir: dir.into(), reader, carried: None, issue: Default::default(), cache: Default::default() }
    }

    /// Prefer the design's own verified bytes when a self-contained copy
    /// has been opened outside the project that originally stored them.
    pub fn with_carried(mut self, images: CarriedImages) -> Self {
        self.carried = Some(images);
        self
    }

    /// Only requested images count. An unrelated layer's missing original
    /// cannot prevent rendering an otherwise intact selection.
    pub fn first_error(&self) -> Option<(&str, &'static str)> {
        self.issue.get().map(|(hash, reason)| (hash.as_str(), *reason))
    }

    /// Revisions the renderer actually requested, including nested images.
    pub fn revisions(&self) -> Vec<String> {
        let mut hashes: Vec<_> = self.cache.borrow().keys().cloned().collect();
        hashes.sort_unstable();
        hashes
    }

    pub fn read(&self, hash: &str) -> Option<Vec<u8>> {
        if !vangogh_schema::is_blob_hash(hash) {
            self.issue.get_or_init(|| (hash.to_owned(), "has an invalid revision ID"));
            return None;
        }
        if let Some(bytes) = self.carried.as_ref().and_then(|images| images.get(hash)) {
            return Some(bytes.clone());
        }
        match (self.reader)(&self.dir, hash) {
            Ok(bytes) => Some(bytes),
            Err(e) => {
                let reason =
                    if e.kind() == std::io::ErrorKind::NotFound { "is missing" } else { "is damaged or unreadable" };
                self.issue.get_or_init(|| (hash.to_owned(), reason));
                None
            }
        }
    }
}

impl ImageSource for BlobDir {
    fn image(&self, hash: &str) -> Option<skia_safe::Image> {
        self.cache
            .borrow_mut()
            .entry(hash.to_string())
            .or_insert_with(|| {
                let bytes = self.read(hash)?;
                let image = decode_image(&bytes);
                if image.is_none() {
                    self.issue.get_or_init(|| (hash.to_owned(), "cannot be decoded"));
                }
                image
            })
            .clone()
    }
}

/// Glyph mask contrast and gamma of every surface vanGogh draws on: Chrome's text rendering (its
/// Linux values; plain Skia uses 0 and 0, which draws thinner, lighter text than the browser).
/// The editor's text overlay is drawn by Chrome, so the canvas and exports look like it.
pub const TEXT_CONTRAST: f32 = 0.2;
pub const TEXT_GAMMA: f32 = 1.2;

/// The properties of every surface vanGogh draws on (canvas, offscreen, exports): Chrome's text
/// contrast/gamma ([`TEXT_CONTRAST`], [`TEXT_GAMMA`]).
pub fn surface_props() -> skia_safe::SurfaceProps {
    skia_safe::SurfaceProps::new_with_text_properties(
        skia_safe::SurfacePropsFlags::default(),
        skia_safe::PixelGeometry::Unknown,
        TEXT_CONTRAST,
        TEXT_GAMMA,
    )
}

/// A CPU surface of `size` with vanGogh's [`surface_props`].
pub fn raster_surface(size: impl Into<skia_safe::ISize>) -> Option<skia_safe::Surface> {
    let info = skia_safe::ImageInfo::new_n32_premul(size, None);
    surfaces::raster(&info, None, Some(&surface_props()))
}

/// The Skia colour space of a document's colour profile (P3.8b). The renderer draws the
/// document's colour values as they are (surfaces are untagged); images are converted into this
/// space, and exports are tagged with it.
pub fn color_space(profile: ColorProfile) -> skia_safe::ColorSpace {
    match profile {
        ColorProfile::Srgb => skia_safe::ColorSpace::new_srgb(),
        // Display P3: the P3 primaries with sRGB's transfer curve.
        ColorProfile::DisplayP3 => skia_safe::ColorSpace::new_cicp(
            skia_safe::named_primaries::CicpId::SMPTE_EG_432_1,
            skia_safe::named_transfer_fn::CicpId::IEC61966_2_1,
        )
        .expect("Display P3 is a CICP colour space"),
    }
}

/// `image`'s pixels in `space` (images without a profile are sRGB).
pub fn in_color_space(image: &skia_safe::Image, space: &skia_safe::ColorSpace) -> Option<skia_safe::Image> {
    image.make_color_space(None, Some(space.clone()), Default::default())
}

/// Images from `inner`, converted into a document's colour space.
struct InColorSpace<'a> {
    inner: &'a dyn ImageSource,
    space: skia_safe::ColorSpace,
}

impl ImageSource for InColorSpace<'_> {
    fn image(&self, hash: &str) -> Option<skia_safe::Image> {
        self.inner.image(hash).and_then(|i| in_color_space(&i, &self.space))
    }
}

/// Glyphs reaching the current render's clip before sibling overdraw.
pub type TextObserver<'a> = &'a dyn Fn(&Node, TextInk);

/// A document whose image paints read from an [`ImageSource`].
pub struct WithImages<'a> {
    pub doc: &'a Doc,
    pub images: &'a dyn ImageSource,
    pub observe_text: Option<TextObserver<'a>>,
}

impl Scene for WithImages<'_> {
    fn node(&self, id: NodeId) -> Option<&Node> {
        self.doc.get(id)
    }
    fn kids(&self, id: NodeId) -> &[NodeId] {
        self.doc.children(id)
    }
    fn image(&self, hash: &str) -> Option<skia_safe::Image> {
        self.images.image(hash)
    }
    fn text_observer(&self) -> Option<TextObserver<'_>> {
        self.observe_text
    }
}

impl Scene for Doc {
    fn node(&self, id: NodeId) -> Option<&Node> {
        self.get(id)
    }
    fn kids(&self, id: NodeId) -> &[NodeId] {
        self.children(id)
    }
}

/// A document with some nodes replaced by previewed versions (same ids, same tree).
pub struct Overlay<'a> {
    pub doc: &'a Doc,
    pub nodes: &'a HashMap<NodeId, Node>,
    /// Decoded images by blob hash.
    pub images: &'a HashMap<String, skia_safe::Image>,
    /// Draw in outline mode ([`Scene::outline`]).
    pub outline: bool,
}

impl Scene for Overlay<'_> {
    fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(&id).or_else(|| self.doc.get(id))
    }
    fn kids(&self, id: NodeId) -> &[NodeId] {
        self.doc.children(id)
    }
    fn image(&self, hash: &str) -> Option<skia_safe::Image> {
        self.images.get(hash).cloned()
    }
    fn outline(&self) -> bool {
        self.outline
    }
}

/// The blob hash of an image paint.
fn image_of(scene: &dyn Scene, p: &SchemaPaint) -> Option<skia_safe::Image> {
    match p {
        SchemaPaint::Image { hash, .. } => scene.image(hash),
        _ => None,
    }
}

/// Largest side of an exported image.
pub const MAX_EXPORT_PX: i32 = 16_384;

/// Most pixels in an exported image (64 MP = 256 MB of RGBA; [`RenderError::TooLarge`] says it): a bigger raster takes seconds and
/// gigabytes to draw and encode (H1 R19).
pub const MAX_EXPORT_PIXELS: i64 = 64_000_000;

pub(crate) fn matrix(t: &Affine) -> Matrix {
    Matrix::new_all(t.a as f32, t.c as f32, t.e as f32, t.b as f32, t.d as f32, t.f as f32, 0.0, 0.0, 1.0)
}

pub(crate) fn skia_path(els: &[PathEl]) -> Path {
    let mut p = PathBuilder::new();
    let v = |q: vangogh_geometry::Vec2| Point::new(q.x as f32, q.y as f32);
    for el in els {
        match *el {
            PathEl::MoveTo(a) => {
                p.move_to(v(a));
            }
            PathEl::LineTo(a) => {
                p.line_to(v(a));
            }
            PathEl::CubicTo(a, b, c) => {
                p.cubic_to(v(a), v(b), v(c));
            }
            PathEl::Close => {
                p.close();
            }
        }
    }
    p.detach()
}

/// Corner radius as Figma draws it: never more than half the short side.
fn clamp_radius(n: &Node) -> f32 {
    n.corner_radius.min(n.size.w / 2.0).min(n.size.h / 2.0).max(0.0) as f32
}

/// A rectangle's or frame's smoothed outline (corner smoothing with a radius), if it has one.
fn smoothed_rect(n: &Node) -> Option<Vec<PathEl>> {
    if !n.kind.is_rect_like() {
        return None;
    }
    vangogh_schema::smooth_rect_path(n.size, n.corner_radius, n.corner_smoothing.unwrap_or(0.0))
}

/// An ellipse's pie or ring outline, if it has an arc.
fn ellipse_arc(n: &Node) -> Option<Vec<PathEl>> {
    n.arc.as_ref().filter(|_| n.kind == NodeKind::Ellipse).and_then(|a| vangogh_schema::ellipse_arc_path(n.size, a))
}

/// The closed outline of a shape in local pixels (`None` for lines, groups and text).
pub(crate) fn shape_path(n: &Node) -> Option<Path> {
    let (w, h) = (n.size.w as f32, n.size.h as f32);
    match n.kind {
        k if k.is_rect_like() => {
            if let Some(els) = smoothed_rect(n) {
                return Some(skia_path(&els));
            }
            // Clockwise from the top edge's start, as SVG draws a `<rect>` (Skia's own start is the
            // bottom of the left edge): dashes fall where the exports and the browser put them.
            let r = clamp_radius(n);
            Some(Path::rrect_with_start_index(RRect::new_rect_xy(Rect::from_wh(w, h), r, r), PathDirection::CW, 0))
        }
        NodeKind::Section => Some(Path::rect(Rect::from_wh(w, h), None)),
        NodeKind::Ellipse => Some(match ellipse_arc(n) {
            Some(els) => skia_path(&els),
            None => Path::oval(Rect::from_wh(w, h), None),
        }),
        NodeKind::Polygon | NodeKind::Star => {
            let pts: Vec<Point> =
                polygon_points(n.kind, n.polygon, n.size).iter().map(|p| Point::new(p.x as f32, p.y as f32)).collect();
            Some(Path::polygon(&pts, true, None, None))
        }
        NodeKind::Vector => vector_paths(n)?.shape.clone(),
        _ => None,
    }
}

/// A vector's fill area (Figma; the web's `geometry`): each region filled with its own winding
/// rule, and the union of the regions — one region as is, several combined with a path union.
fn regions_path(fills: &[(WindingRule, Vec<PathEl>)]) -> Option<Path> {
    let mut regions = fills.iter().map(region_path);
    let first = regions.next()?;
    Some(regions.fold(first, |acc, p| acc.op(&p, skia_safe::PathOp::Union).unwrap_or(acc)))
}

fn region_path((rule, els): &(WindingRule, Vec<PathEl>)) -> Path {
    let p = skia_path(els);
    if *rule == WindingRule::Evenodd { p.with_fill_type(PathFillType::EvenOdd) } else { p }
}

/// The path a stroke follows: the outline, a vector's segments, or a line.
fn stroke_geometry(n: &Node) -> Option<Path> {
    match n.kind {
        NodeKind::Vector => Some(vector_paths(n)?.stroke.clone()),
        NodeKind::Line => {
            let mut p = PathBuilder::new();
            p.move_to((0.0, 0.0));
            p.line_to((n.size.w as f32, 0.0));
            Some(p.detach())
        }
        _ => shape_path(n),
    }
}

fn stroke_align(n: &Node) -> StrokeAlign {
    n.stroke_style.as_ref().and_then(|s| s.align).unwrap_or(match n.kind {
        NodeKind::Line | NodeKind::Vector => StrokeAlign::Center,
        _ => StrokeAlign::Inside,
    })
}

/// Rectangles, frames and ellipses as Skia primitives: drawing them directly is much cheaper
/// than building and drawing a path (it matters with thousands of layers on screen).
enum Primitive {
    Rect(Rect),
    RRect(RRect),
    Oval(Rect),
}

fn primitive(n: &Node) -> Option<Primitive> {
    let r = Rect::from_wh(n.size.w as f32, n.size.h as f32);
    match n.kind {
        NodeKind::Section => Some(Primitive::Rect(r)),
        k if k.is_rect_like() => {
            let rad = clamp_radius(n);
            if rad > 0.0 && n.corner_smoothing.is_some_and(|s| s > 0.0) {
                return None;
            }
            Some(if rad > 0.0 { Primitive::RRect(RRect::new_rect_xy(r, rad, rad)) } else { Primitive::Rect(r) })
        }
        NodeKind::Ellipse if n.arc.is_none_or(|a| a.is_full()) => Some(Primitive::Oval(r)),
        _ => None,
    }
}

/// A vector whose regions have their own paints (the paint bucket): each region with its paints,
/// or the layer's; `None` when every region uses the layer's fills (drawn as one area).
fn region_fills(n: &Node) -> Option<Vec<(Path, Vec<SchemaPaint>)>> {
    let paths = vector_paths(n)?;
    let regions = paths.regions.as_ref()?;
    Some(regions.iter().map(|(path, fills)| (path.clone(), fills.clone().unwrap_or_else(|| n.fills.clone()))).collect())
}

/// A layer's area: its shape, or a boolean group's combined outline.
fn outline_of(scene: &dyn Scene, n: &Node) -> Option<Path> {
    if n.kind == NodeKind::BooleanOp { booleans::outline(scene, n.id) } else { shape_path(n) }
}

fn fill_shape(canvas: &Canvas, scene: &dyn Scene, n: &Node) {
    if let Some(regions) = region_fills(n) {
        for (path, paints) in regions {
            for p in paint::visible(&paints) {
                let mut sp = paint::skia_paint_with(p, n.size, image_of(scene, p).as_ref());
                sp.set_style(PaintStyle::Fill);
                canvas.draw_path(&path, &sp);
            }
        }
        return;
    }
    let prim = primitive(n);
    let mut path: Option<Option<Path>> = None;
    let mut path = || path.get_or_insert_with(|| outline_of(scene, n)).clone();
    for p in paint::visible(&n.fills) {
        if let SchemaPaint::Gradient { kind: GradientKind::Diamond, stops, handles, opacity, .. } = p {
            if let Some(path) = path() {
                draw_diamond(canvas, n, &path, stops, handles, *opacity);
            }
            continue;
        }
        let mut sp = paint::skia_paint_with(p, n.size, image_of(scene, p).as_ref());
        sp.set_style(PaintStyle::Fill);
        match &prim {
            Some(Primitive::Rect(r)) => {
                canvas.draw_rect(r, &sp);
            }
            Some(Primitive::RRect(r)) => {
                canvas.draw_rrect(r, &sp);
            }
            Some(Primitive::Oval(r)) => {
                canvas.draw_oval(r, &sp);
            }
            None => {
                if let Some(path) = path() {
                    canvas.draw_path(&path, &sp);
                }
            }
        }
    }
}

/// Diamond gradients: four quadrant gradients around the center, clipped to the shape (as on the web).
fn draw_diamond(
    canvas: &Canvas,
    n: &Node,
    path: &Path,
    stops: &[vangogh_schema::ColorStop],
    handles: &[vangogh_geometry::Vec2],
    opacity: f32,
) {
    let a = paint::axes(handles, n.size);
    canvas.save();
    canvas.clip_path(path, ClipOp::Intersect, true);
    const K: f64 = 64.0;
    for (sx, sy) in [(1.0, 1.0), (-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0)] {
        let at =
            |s: f64, t: f64| Point::new((a.c.x + s * a.u.x + t * a.v.x) as f32, (a.c.y + s * a.u.y + t * a.v.y) as f32);
        let quad =
            Path::polygon(&[at(0.0, 0.0), at(K * sx, 0.0), at(K * sx, K * sy), at(0.0, K * sy)], true, None, None);
        let mut sp = Paint::default();
        sp.set_anti_alias(true);
        if let Some(sh) = paint::diamond_quadrant(stops, handles, opacity, n.size, sx as f32, sy as f32) {
            sp.set_shader(sh);
        }
        canvas.draw_path(&quad, &sp);
    }
    canvas.restore();
}

fn stroke_paint(scene: &dyn Scene, n: &Node, p: &SchemaPaint, width: f32) -> Paint {
    let mut sp = paint::skia_paint_with(p, n.size, image_of(scene, p).as_ref());
    sp.set_style(PaintStyle::Stroke);
    sp.set_stroke_width(width.max(0.01));
    let st = n.stroke_style.clone().unwrap_or_default();
    sp.set_stroke_join(match st.join {
        StrokeJoin::Miter => PaintJoin::Miter,
        StrokeJoin::Round => PaintJoin::Round,
        StrokeJoin::Bevel => PaintJoin::Bevel,
    });
    sp.set_stroke_miter(4.0);
    sp.set_stroke_cap(match st.cap {
        StrokeCap::None => PaintCap::Butt,
        StrokeCap::Round => PaintCap::Round,
        StrokeCap::Square => PaintCap::Square,
    });
    if let Some(e) = dash_effect(&st.dashes) {
        sp.set_path_effect(e);
    }
    sp
}

/// How far caps reach past a layer's ends (px).
fn cap_reach(n: &Node) -> f64 {
    let caps = end_caps(n);
    if n.kind != NodeKind::Line && caps.is_empty() {
        return 0.0;
    }
    // Arrowheads are `s` long; triangles (`vangogh_schema::cap_path`) a little more.
    let s = (n.stroke_weight * 3.5).max(6.0);
    let triangle = caps.iter().any(|c| matches!(c.kind, LineCap::TriangleArrow | LineCap::ReversedTriangle));
    if triangle { s * 0.6 * 3f64.sqrt() } else { s }
}

/// Cap paths placed at their ends, each with whether it is filled (a line arrow is stroked).
fn cap_paths(n: &Node) -> Vec<(Path, bool)> {
    drawn_caps(n, |_| true)
}

/// The caps a scene draws: every cap it does not leave out.
fn drawn_caps(n: &Node, keep: impl Fn(usize) -> bool) -> Vec<(Path, bool)> {
    end_caps(n)
        .into_iter()
        .filter(|cap| keep(cap.vertex))
        .filter_map(|cap| {
            let (els, filled) = vangogh_schema::cap_path(cap.kind, n.stroke_weight)?;
            Some((skia_path(&els).with_transform(&matrix(&cap.transform)), filled))
        })
        .collect()
}

fn scene_caps(scene: &dyn Scene, n: &Node) -> Vec<(Path, bool)> {
    drawn_caps(n, |vertex| !scene.leaves_out(Draw::Cap { node: n.id, vertex }))
}

/// The paint for a cap: filled shapes are filled; line arrows are round, undashed strokes.
fn cap_paint(mut sp: Paint, filled: bool) -> Paint {
    sp.set_path_effect(None);
    if filled {
        sp.set_style(PaintStyle::Fill);
    } else {
        sp.set_stroke_cap(PaintCap::Round);
        sp.set_stroke_join(PaintJoin::Round);
    }
    sp
}

fn stroke_shape(canvas: &Canvas, scene: &dyn Scene, n: &Node) {
    let paints: Vec<&SchemaPaint> = paint::visible(&n.strokes).collect();
    if paints.is_empty() {
        return;
    }
    if n.kind == NodeKind::Line {
        let sw = (n.stroke_weight as f32).max(0.01);
        let caps = n.line.unwrap_or_default();
        let arrows = caps.start_cap == LineCap::Arrow || caps.end_cap == LineCap::Arrow;
        let line = stroke_geometry(n).expect("lines have geometry");
        let heads = scene_caps(scene, n);
        for p in &paints {
            // Arrowheads go past the line's box: gradients use the line's own axis.
            let axis = Node { size: Size::new(n.size.w, n.size.h.max(sw as f64)), ..n.clone() };
            let mut sp = stroke_paint(scene, &axis, p, sw);
            if arrows {
                sp.set_stroke_cap(PaintCap::Round);
            }
            canvas.draw_path(&line, &sp);
            for (head, filled) in &heads {
                canvas.draw_path(head, &cap_paint(sp.clone(), *filled));
            }
        }
        return;
    }
    if n.stroke_weight <= 0.0 {
        return;
    }
    // Per-side weights (rectangles, frames): the stroke is the ring between two rounded rects.
    if let Some(ring) = side_ring(n) {
        for p in &paints {
            let mut sp = paint::skia_paint_with(p, n.size, image_of(scene, p).as_ref());
            sp.set_style(PaintStyle::Fill);
            canvas.draw_path(&ring, &sp);
        }
        return;
    }
    let Some(geom) = (if n.kind == NodeKind::BooleanOp { outline_of(scene, n) } else { stroke_geometry(n) }) else {
        return;
    };
    let outline = outline_of(scene, n);
    let sw = n.stroke_weight as f32;
    let align = stroke_align(n);
    canvas.save();
    let width = match (align, &outline) {
        (StrokeAlign::Inside, Some(o)) => {
            canvas.clip_path(o, ClipOp::Intersect, true);
            sw * 2.0
        }
        (StrokeAlign::Outside, Some(o)) => {
            canvas.clip_path(o, ClipOp::Difference, true);
            sw * 2.0
        }
        _ => sw,
    };
    for p in &paints {
        canvas.draw_path(&geom, &stroke_paint(scene, n, p, width));
    }
    canvas.restore();
    // A vector's open ends: their caps (arrowheads), unclipped.
    let heads = scene_caps(scene, n);
    for p in paints.iter().filter(|_| !heads.is_empty()) {
        let sp = stroke_paint(scene, n, p, sw);
        for (head, filled) in &heads {
            canvas.draw_path(head, &cap_paint(sp.clone(), *filled));
        }
    }
}

/// The ring per-side strokes paint (rectangles and frames with `strokeStyle.weights`).
fn side_ring(n: &Node) -> Option<Path> {
    let w = n.stroke_style.as_ref().and_then(|s| s.weights)?;
    if !n.kind.is_rect_like() {
        return None;
    }
    let (outer, inner) = vangogh_schema::stroke_ring(n.size, n.corner_radius, w, stroke_align(n));
    let rrect = |r: &vangogh_schema::RingRect| {
        let radii = r.radii.map(|[x, y]| skia_safe::Vector::new(x as f32, y as f32));
        RRect::new_rect_radii(Rect::from_xywh(r.x as f32, r.y as f32, r.w.max(0.0) as f32, r.h.max(0.0) as f32), &radii)
    };
    let mut pb = PathBuilder::new();
    pb.add_rrect(rrect(&outer), None, None);
    if let Some(i) = &inner {
        pb.add_rrect(rrect(i), None, None);
    }
    let ring = pb.detach().with_fill_type(PathFillType::EvenOdd);
    let dashes = n.stroke_style.as_ref().map(|s| s.dashes.as_slice()).unwrap_or_default();
    if dashes.is_empty() {
        return Some(ring);
    }
    // Dashed (P3.7a): each side dashed along its own centre line with its own weight, across the
    // ring's full extent, and kept inside the ring (web `sideDashLines`).
    let mut area: Option<Path> = None;
    for (from, to, weight) in vangogh_schema::side_dash_lines(&outer, &w) {
        let mut line = PathBuilder::new();
        line.move_to((from.x as f32, from.y as f32));
        line.line_to((to.x as f32, to.y as f32));
        let mut sp = Paint::default();
        sp.set_style(PaintStyle::Stroke);
        sp.set_stroke_width(weight as f32);
        if let Some(e) = dash_effect(dashes) {
            sp.set_path_effect(e);
        }
        let mut b = PathBuilder::new();
        skia_safe::path_utils::fill_path_with_paint(&line.detach(), &sp, &mut b, None, None);
        let piece = b.detach();
        area = Some(match area {
            Some(a) => a.op(&piece, skia_safe::PathOp::Union).unwrap_or(a),
            None => piece,
        });
    }
    area.and_then(|a| a.op(&ring, skia_safe::PathOp::Intersect))
}

/// Skia's dash effect for a dash pattern (odd lists repeat, as in SVG).
fn dash_effect(dashes: &[f64]) -> Option<PathEffect> {
    let mut d: Vec<f32> = dashes.iter().map(|v| *v as f32).collect();
    if d.len() % 2 == 1 {
        d.extend(d.clone());
    }
    PathEffect::dash(&d, 0.0)
}

/// The area a stroke paints, in the layer's own coordinates — exactly what the canvas draws:
/// alignment, joins, caps, dashes, per-side weights and line arrowheads ("Outline stroke").
pub fn stroke_area(scene: &dyn Scene, n: &Node) -> Option<Path> {
    if n.stroke_weight <= 0.0 {
        return None;
    }
    if let Some(ring) = side_ring(n) {
        return Some(ring);
    }
    let fill = |path: &Path, paint: &Paint| {
        let mut b = PathBuilder::new();
        skia_safe::path_utils::fill_path_with_paint(path, paint, &mut b, None, None);
        b.detach()
    };
    let black = SchemaPaint::solid(vangogh_schema::Color::BLACK);
    let sw = n.stroke_weight as f32;
    if n.kind == NodeKind::Line {
        let caps = n.line.unwrap_or_default();
        let arrows = caps.start_cap == LineCap::Arrow || caps.end_cap == LineCap::Arrow;
        let mut sp = stroke_paint(scene, n, &black, sw.max(0.01));
        if arrows {
            sp.set_stroke_cap(PaintCap::Round);
        }
        let area = fill(&stroke_geometry(n)?, &sp);
        return with_caps(area, n, &sp, &fill);
    }
    let geom = if n.kind == NodeKind::BooleanOp { outline_of(scene, n) } else { stroke_geometry(n) }?;
    let outline = outline_of(scene, n);
    let area = match (stroke_align(n), outline) {
        (StrokeAlign::Inside, Some(o)) => {
            fill(&geom, &stroke_paint(scene, n, &black, sw * 2.0)).op(&o, skia_safe::PathOp::Intersect)
        }
        (StrokeAlign::Outside, Some(o)) => {
            fill(&geom, &stroke_paint(scene, n, &black, sw * 2.0)).op(&o, skia_safe::PathOp::Difference)
        }
        _ => Some(fill(&geom, &stroke_paint(scene, n, &black, sw))),
    }?;
    with_caps(area, n, &stroke_paint(scene, n, &black, sw), &fill)
}

/// A stroke's area with its end caps added.
fn with_caps(mut area: Path, n: &Node, sp: &Paint, fill: &dyn Fn(&Path, &Paint) -> Path) -> Option<Path> {
    for (head, filled) in cap_paths(n) {
        let piece = if filled { head } else { fill(&head, &cap_paint(sp.clone(), false)) };
        area = area.op(&piece, skia_safe::PathOp::Union)?;
    }
    Some(area)
}

fn blend_mode(b: Option<SchemaBlend>) -> BlendMode {
    match b.unwrap_or_default() {
        SchemaBlend::Normal => BlendMode::SrcOver,
        SchemaBlend::Darken => BlendMode::Darken,
        SchemaBlend::Multiply => BlendMode::Multiply,
        SchemaBlend::ColorBurn => BlendMode::ColorBurn,
        SchemaBlend::Lighten => BlendMode::Lighten,
        SchemaBlend::Screen => BlendMode::Screen,
        SchemaBlend::ColorDodge => BlendMode::ColorDodge,
        SchemaBlend::Overlay => BlendMode::Overlay,
        SchemaBlend::SoftLight => BlendMode::SoftLight,
        SchemaBlend::HardLight => BlendMode::HardLight,
        SchemaBlend::Difference => BlendMode::Difference,
        SchemaBlend::Exclusion => BlendMode::Exclusion,
        SchemaBlend::Hue => BlendMode::Hue,
        SchemaBlend::Saturation => BlendMode::Saturation,
        SchemaBlend::Color => BlendMode::Color,
        SchemaBlend::Luminosity => BlendMode::Luminosity,
    }
}

fn cached_text(n: &Node, t: &vangogh_schema::TextData) -> Rc<RefCell<CachedText>> {
    // Image paints decode later. Never reuse them before the image arrives.
    let run_fills = t.runs.iter().flat_map(|r| r.style.fills.iter().flatten());
    if n.fills.iter().chain(run_fills).any(|p| matches!(p, SchemaPaint::Image { .. })) {
        Rc::default()
    } else {
        memo::memo(&TEXT_LAYOUTS, n.id, (t.clone(), n.fills.clone(), n.size, fonts::generation()), Rc::default)
    }
}

fn layout_for(n: &Node, t: &vangogh_schema::TextData, scene: Option<&dyn Scene>) -> TextLayout {
    text::layout(t, n.size.w as f32, n.size.h as f32, &|fills| {
        let p = paint::visible(fills.unwrap_or(&n.fills)).last()?;
        let image = scene.and_then(|s| image_of(s, p));
        Some(paint::skia_paint_with(p, n.size, image.as_ref()))
    })
}

/// Reuse a painted paragraph when present. A measurement alone should
/// not pin a Skia paragraph and its glyph blobs on every worker thread.
pub fn text_ink(node: &Node) -> Option<Rc<TextInk>> {
    let t = node.text.as_ref()?;
    let entry = cached_text(node, t);
    let mut entry = entry.try_borrow_mut().ok()?;
    if entry.ink.is_none() {
        let mut scratch;
        let layout = match &mut entry.layout {
            Some(layout) => layout,
            None => {
                scratch = layout_for(node, t, None);
                &mut scratch
            }
        };
        entry.ink = Some(Rc::new(layout.inspect(t, node.size.h as f32, Some(&node.fills), None)));
    }
    entry.ink.clone()
}

/// Draw one layer (and its children) in its parent's coordinate space.
pub fn draw_node(canvas: &Canvas, doc: &dyn Scene, id: NodeId) {
    if let Some(n) = doc.node(id) {
        draw_layer(canvas, doc, n);
    }
}

fn clip_frame(canvas: &Canvas, n: &Node) {
    if n.clips_content {
        match primitive(n) {
            Some(Primitive::RRect(r)) => {
                canvas.clip_rrect(r, ClipOp::Intersect, true);
            }
            Some(Primitive::Rect(r)) => {
                canvas.clip_rect(r, ClipOp::Intersect, true);
            }
            Some(Primitive::Oval(_)) => {}
            // Smoothed corners clip along their curve.
            None => {
                if let Some(p) = shape_path(n) {
                    canvas.clip_path(&p, ClipOp::Intersect, true);
                }
            }
        }
    }
}

fn draw_layer(canvas: &Canvas, doc: &dyn Scene, n: &Node) {
    if !n.visible || !n.kind.is_scene() || doc.leaves_out(Draw::Layer(n.id)) {
        return;
    }
    canvas.save();
    canvas.concat(&matrix(&n.transform));
    // Culling: skip what can't reach the visible area (in this layer's own space, with room for
    // strokes, arrowheads and effects). Groups and unclipped frames can't be judged by their box
    // — their children are checked one by one.
    let cullable =
        !matches!(n.kind, NodeKind::Group | NodeKind::Section) && (!n.kind.is_frame_like() || n.clips_content);
    if cullable {
        let pad = n.stroke_weight.max(0.0).max(cap_reach(n)) + effects::padding(n) + 1.0;
        let pad = pad as f32;
        let r = Rect::from_xywh(-pad, -pad, n.size.w as f32 + pad * 2.0, n.size.h as f32 + pad * 2.0);
        // Level of detail (P0.8.7): a layer under half a device pixel shows nothing worth drawing.
        if canvas.quick_reject(&r) || (r.width().max(r.height()) - 2.0) * device_scale(canvas) < 0.5 {
            canvas.restore();
            return;
        }
    }
    if doc.outline() {
        draw_outline(canvas, doc, n);
        canvas.restore();
        return;
    }
    effects::background_blur(canvas, n);
    // Opacity, blend and effects apply to the layer as a whole (its children included).
    let filter = effects::image_filter(n, || {
        // The filled area cuts its shadow; a layer that fills nothing cuts by what it draws.
        (n.kind != NodeKind::Text && paint::visible(&n.fills).next().is_some()).then(|| outline_of(doc, n)).flatten()
    });
    let blend = n.blend_mode.filter(|b| *b != SchemaBlend::Normal);
    let layered = n.opacity < 1.0 || blend.is_some() || filter.is_some();
    if layered {
        let mut lp = Paint::default();
        lp.set_alpha_f(n.opacity);
        lp.set_blend_mode(blend_mode(blend));
        if let Some(f) = filter {
            lp.set_image_filter(f);
        }
        canvas.save_layer(&SaveLayerRec::default().paint(&lp));
    }
    match n.kind {
        k if k.is_frame_like() => {
            fill_shape(canvas, doc, n);
            canvas.save();
            clip_frame(canvas, n);
            draw_children(canvas, doc, n);
            canvas.restore();
            // A frame's stroke draws above its content, like Figma.
            stroke_shape(canvas, doc, n);
        }
        NodeKind::Group => {
            draw_children(canvas, doc, n);
        }
        // A section: its fill, what it holds (unclipped), its stroke.
        NodeKind::Section => {
            fill_shape(canvas, doc, n);
            draw_children(canvas, doc, n);
            stroke_shape(canvas, doc, n);
        }
        // A slice is an export area: nothing to draw.
        NodeKind::Slice => {}
        NodeKind::Text => {
            if let Some(t) = n.text.as_ref().filter(|t| greek_lines(t, device_scale(canvas)).is_some()) {
                greek(canvas, doc, n, t);
            } else if let Some(t) = &n.text {
                let entry = cached_text(n, t);
                let mut entry = entry.borrow_mut();
                let layout = entry.layout.get_or_insert_with(|| layout_for(n, t, Some(doc)));
                layout.paint(canvas, t, n.size.h as f32);
                if let Some(observe) = doc.text_observer()
                    && let Some(clip) = canvas.device_clip_bounds()
                    && n.opacity > 0.0
                {
                    let ink = layout.inspect(
                        t,
                        n.size.h as f32,
                        Some(&n.fills),
                        Some((clip.into(), canvas.local_to_device_as_3x3())),
                    );
                    if ink.bounds.is_some() {
                        observe(n, ink);
                    }
                }
            }
        }
        _ => {
            fill_shape(canvas, doc, n);
            stroke_shape(canvas, doc, n);
        }
    }
    if layered {
        canvas.restore();
    }
    canvas.restore();
}

/// Device pixels per local unit at the canvas's current matrix (its area scale).
fn device_scale(canvas: &Canvas) -> f32 {
    let m = canvas.local_to_device_as_3x3();
    (m.scale_x() * m.scale_y() - m.skew_x() * m.skew_y()).abs().sqrt()
}

/// Text smaller than this on screen (device pixels, its largest size) is drawn as gray bars.
const GREEK_PX: f32 = 3.0;

/// When text is too small to read at `scale`: its line height (local units).
fn greek_lines(t: &vangogh_schema::TextData, scale: f32) -> Option<f32> {
    let size = t.runs.iter().filter_map(|r| r.style.font_size).fold(t.font_size, f64::max);
    ((size as f32) * scale < GREEK_PX).then(|| t.line_height_px(size).unwrap_or(size * AUTO_LINE_HEIGHT as f64) as f32)
}

/// Greeked text (P1.1.3): a bar per line in the text's color, half as strong (glyphs cover about
/// half their line), instead of shaping glyphs nobody can read.
fn greek(canvas: &Canvas, scene: &dyn Scene, n: &Node, t: &vangogh_schema::TextData) {
    let Some(lh) = greek_lines(t, device_scale(canvas)).filter(|lh| *lh > 0.0) else { return };
    let Some(p) = paint::visible(&n.fills).last() else { return };
    let mut sp = paint::skia_paint_with(p, n.size, image_of(scene, p).as_ref());
    sp.set_alpha_f(sp.alpha_f() * 0.5);
    let (w, h) = (n.size.w as f32, n.size.h as f32);
    let lines = ((h / lh).round() as usize).max(1);
    for i in 0..lines {
        let y = i as f32 * lh + lh * 0.3;
        let len = if i + 1 == lines && lines > 1 { w * 0.6 } else { w };
        canvas.draw_rect(Rect::from_xywh(0.0, y, len, lh * 0.4), &sp);
    }
}

/// Outline mode's stroke (the web canvas's: #B4B4B4, one device pixel whatever the zoom).
const OUTLINE: Color = Color::from_rgb(0xB4, 0xB4, 0xB4);

/// Draw a layer as outline mode shows it: its outline (text: its glyphs' outlines), its children
/// inside the frame's clip; no fills, effects, opacity or blending.
fn draw_outline(canvas: &Canvas, scene: &dyn Scene, n: &Node) {
    let mut p = Paint::default();
    p.set_anti_alias(true);
    p.set_style(PaintStyle::Stroke);
    p.set_stroke_width(0.0); // hairline
    p.set_color(OUTLINE);
    match n.kind {
        k if k.is_frame_like() => {
            canvas.save();
            if n.clips_content {
                canvas.clip_rect(Rect::from_wh(n.size.w as f32, n.size.h as f32), ClipOp::Intersect, true);
            }
            draw_children(canvas, scene, n);
            canvas.restore();
            if let Some(path) = shape_path(n) {
                canvas.draw_path(&path, &p);
            }
        }
        NodeKind::Group => draw_children(canvas, scene, n),
        NodeKind::Section => {
            if let Some(path) = shape_path(n) {
                canvas.draw_path(&path, &p);
            }
            draw_children(canvas, scene, n);
        }
        NodeKind::Slice => {}
        NodeKind::Text => {
            if let Some(t) = &n.text {
                let stroke = |_: Option<&[SchemaPaint]>| Some(p.clone());
                text::layout(t, n.size.w as f32, n.size.h as f32, &stroke).paint(canvas, t, n.size.h as f32);
            }
        }
        NodeKind::Line | NodeKind::Vector => {
            if let Some(path) = stroke_geometry(n) {
                canvas.draw_path(&path, &p);
            }
        }
        _ => {
            if let Some(path) = outline_of(scene, n) {
                canvas.draw_path(&path, &p);
            }
        }
    }
}

fn draw_children(canvas: &Canvas, scene: &dyn Scene, parent: &Node) {
    draw_siblings(canvas, scene, vangogh_doc::layout::paint_children(parent, scene.kids(parent.id)));
}

/// Each visible mask clips the following siblings up to the next mask in paint order.
/// Outline mode shows every layer's outline instead.
fn draw_siblings(canvas: &Canvas, scene: &dyn Scene, ids: impl Iterator<Item = NodeId>) {
    let outline = scene.outline();
    let mut layers = ids
        .filter_map(|id| scene.node(id))
        .filter(|n| {
            // Transparent masks still delimit a block. Background blur can draw even at zero opacity.
            let draws = n.kind != NodeKind::Slice && (n.opacity > 0.0 || n.effects.is_some());
            n.visible && (outline || n.mask.is_some() || draws)
        })
        .peekable();
    while let Some(n) = layers.next() {
        if outline || n.mask.is_none() {
            draw_layer(canvas, scene, n);
            continue;
        }
        // An empty block needs no offscreen surface, font shaping or image decoding.
        if layers.peek().is_none_or(|next| next.mask.is_some()) {
            continue;
        }
        canvas.save_layer(&SaveLayerRec::default());
        while let Some(child) = layers.next_if(|next| next.mask.is_none()) {
            draw_layer(canvas, scene, child);
        }
        draw_mask(canvas, scene, n);
        canvas.restore();
    }
}

/// Composite the mask over what was drawn in the current layer (destination-in).
fn draw_mask(canvas: &Canvas, scene: &dyn Scene, n: &Node) {
    let mut p = Paint::default();
    p.set_blend_mode(BlendMode::DstIn);
    let kind = n.mask.unwrap_or_default();
    if kind == vangogh_schema::MaskType::Luminance {
        p.set_color_filter(skia_safe::ColorFilter::luma());
    }
    canvas.save_layer(&SaveLayerRec::default().paint(&p));
    match (kind, outline_of(scene, n)) {
        // Vector: the shape's outline, whatever its paint.
        (vangogh_schema::MaskType::Vector, Some(path)) => {
            canvas.save();
            canvas.concat(&matrix(&n.transform));
            let mut solid = Paint::default();
            solid.set_anti_alias(true);
            solid.set_color(Color::BLACK);
            canvas.draw_path(&path, &solid);
            canvas.restore();
        }
        _ => draw_layer(canvas, scene, n),
    }
    canvas.restore();
}

/// Page-space bounds of a page's top-level layers (with room for strokes and effects), for
/// culling whole subtrees in Rust before any Skia call. Keep it current with [`PageBounds::update`]
/// after each transaction.
pub struct PageBounds {
    pub page: NodeId,
    /// The page's layers, bottom to top.
    items: Vec<Item>,
    /// Where each layer is in `items`.
    at: HashMap<NodeId, usize>,
}

struct Item {
    id: NodeId,
    bounds: BRect,
    /// A visible mask: the layers above it (up to the next mask) show only inside it.
    mask: bool,
}

impl PageBounds {
    pub fn new(doc: &Doc, page: NodeId) -> PageBounds {
        let items: Vec<Item> = doc.children(page).iter().filter_map(|id| Self::item(doc, *id)).collect();
        let at = items.iter().enumerate().map(|(i, it)| (it.id, i)).collect();
        PageBounds { page, items, at }
    }

    fn item(doc: &Doc, id: NodeId) -> Option<Item> {
        let n = doc.get(id)?;
        // Groups and unclipped frames can draw outside their box: never cull them here. Any
        // other layer's bounds depend on the layer alone, not on what it holds.
        let open =
            matches!(n.kind, NodeKind::Group | NodeKind::Section) || (n.kind.is_frame_like() && !n.clips_content);
        let bounds = if open {
            BRect::new(f64::MIN / 4.0, f64::MIN / 4.0, f64::MAX / 2.0, f64::MAX / 2.0)
        } else {
            export_bounds(doc, id)?
        };
        Some(Item { id, bounds, mask: n.visible && n.mask.is_some() })
    }

    /// Bring the bounds up to date after a transaction that changed `changes`: re-measure the
    /// page's layers that changed (O(changes)); when the page gains, loses or reorders layers,
    /// list them again.
    pub fn update(&mut self, doc: &Doc, changes: &vangogh_doc::ChangeSummary) {
        let listed = |id: &NodeId| self.at.contains_key(id);
        let on_page = |id: &NodeId| doc.get(*id).is_some_and(|n| n.parent == Some(self.page));
        let restructured = changes.deleted.iter().any(listed)
            || changes.created.iter().chain(&changes.moved).any(|id| listed(id) || on_page(id));
        if restructured {
            *self = PageBounds::new(doc, self.page);
            return;
        }
        for id in changes.updated.keys() {
            if let Some(&i) = self.at.get(id) {
                match Self::item(doc, *id) {
                    Some(it) => self.items[i] = it,
                    None => {
                        *self = PageBounds::new(doc, self.page);
                        return;
                    }
                }
            }
        }
    }
}

/// Draw a page's layers that can reach `visible` (page coordinates), skipping the rest without
/// touching Skia. Layers in `dirty` (previewed) are always drawn.
pub fn draw_page_culled(canvas: &Canvas, scene: &dyn Scene, bounds: &PageBounds, visible: BRect, dirty: &[NodeId]) {
    // Masks stay in the list: they decide what the layers above them show.
    let drawn = bounds
        .items
        .iter()
        .filter(|it| it.mask || it.bounds.intersects(&visible) || dirty.contains(&it.id))
        .map(|it| it.id);
    draw_siblings(canvas, scene, drawn);
}

/// Page bounds of a layer for export: room for outside/centered strokes, arrowheads and effects,
/// and for groups and unclipped frames, what their layers draw (web `exportBounds`).
pub fn export_bounds(doc: &Doc, id: NodeId) -> Option<BRect> {
    let n = doc.get(id)?;
    n.kind.is_scene().then(|| layer_bounds(doc, n, doc.world_transform(id), false))
}

/// Make vanGogh's layout pass (and code export) measure with this renderer: text sizes, the
/// lines a text shows, and paint extents. Once per process; later calls change nothing.
pub fn measure_layout() {
    vangogh_doc::layout::set_layer_measurers(text_metrics, text_lines, paint_bounds);
}

/// Conservative painted extent of a layer in its parent's coordinates.
/// Siblings share the same parent transform. Use their common space, so a
/// rotated frame doesn't turn a gap into an apparent intersection.
pub fn paint_bounds(doc: &Doc, node: &Node) -> BRect {
    layer_bounds(doc, node, node.transform, true)
}

/// The same ink and effects as [`paint_bounds`] in page coordinates.
pub fn page_paint_bounds(doc: &Doc, node: &Node) -> BRect {
    layer_bounds(doc, node, doc.world_transform(node.id), true)
}

fn layer_bounds(doc: &Doc, n: &Node, transform: Affine, include_ink: bool) -> BRect {
    let mut raw = transform.bounds_of(n.size);
    // An export keeps the layer's chosen crop. Paint can continue past it
    // (e.g. reflowed text in a fixed box, unless an ancestor clips).
    if include_ink && let Some(r) = text_ink(n).and_then(|ink| ink.bounds) {
        let glyphs = transform.mul(&Affine::translate(r.x, r.y)).bounds_of(Size::new(r.w, r.h));
        raw = raw.union(&glyphs);
    }
    let has_stroke = paint::visible(&n.strokes).next().is_some();
    let stroke = if has_stroke && n.kind != NodeKind::Line {
        match stroke_align(n) {
            StrokeAlign::Outside => n.stroke_weight,
            StrokeAlign::Center => n.stroke_weight / 2.0,
            StrokeAlign::Inside => 0.0,
        }
    } else {
        0.0
    };
    let edge = cap_reach(n).max(stroke);
    let crop = if include_ink { 0. } else { effects::padding(n).ceil() };
    let mut bounds = if include_ink {
        // A horizontal stretch must not enlarge the vertical stroke.
        let x = edge * (transform.a.abs() + transform.c.abs());
        let y = edge * (transform.b.abs() + transform.d.abs());
        BRect::new(raw.x - x, raw.y - y, raw.w + 2. * x, raw.h + 2. * y)
    } else {
        raw.inflate(crop.max(edge.ceil()))
    };
    // Groups and unclipped frames also show what their layers draw outside the box (strokes,
    // effects, overflow), under their own effects (H1 R15).
    if matches!(n.kind, NodeKind::Group | NodeKind::Section) || (n.kind.is_frame_like() && !n.clips_content) {
        for child in vangogh_doc::layout::bounding_children(doc, n.id)
            .filter_map(|id| doc.get(id))
            .filter(|c| c.visible && c.kind.is_scene())
        {
            let painted = layer_bounds(doc, child, transform.mul(&child.transform), include_ink);
            bounds = bounds.union(&painted.inflate(crop));
        }
    }
    if include_ink { effects::paint_bounds(n, &transform, bounds) } else { bounds }
}

/// Image format for [`render`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpg,
}

/// Draw layers (bottom-first, each in its parent's page transform) with `bounds`' corner at the origin.
fn draw_export(canvas: &Canvas, doc: &Doc, scene: &dyn Scene, ids: &[NodeId], bounds: BRect) {
    canvas.translate((-bounds.x as f32, -bounds.y as f32));
    for id in ids {
        let parent = doc.get(*id).and_then(|n| n.parent);
        canvas.save();
        // A slice exports what lies inside it on its page (P3.9a), slices aside.
        if doc.get(*id).is_some_and(|n| n.kind == NodeKind::Slice)
            && let (Some(page), Some(b)) = (doc.page_of(*id), doc.world_bounds(*id))
        {
            canvas.clip_rect(Rect::from_xywh(b.x as f32, b.y as f32, b.w as f32, b.h as f32), ClipOp::Intersect, true);
            draw_siblings(canvas, scene, doc.children(page).iter().copied());
            canvas.restore();
            continue;
        }
        if let Some(p) = parent {
            canvas.concat(&matrix(&doc.world_transform(p)));
        }
        draw_node(canvas, scene, *id);
        canvas.restore();
    }
}

/// A vector PDF with one page per layer, each sized to its export bounds (1 px = 1 pt, like
/// Figma's PDF export). Text stays text (fonts embedded), shapes stay vectors.
#[cfg(not(target_os = "emscripten"))]
pub fn render_pdf_with(
    doc: &Doc,
    images: &dyn ImageSource,
    ids: &[NodeId],
    title: &str,
) -> Result<Vec<u8>, RenderError> {
    let scene = WithImages { doc, images, observe_text: None };
    let pages: Vec<(NodeId, BRect)> = ids.iter().filter_map(|id| export_bounds(doc, *id).map(|b| (*id, b))).collect();
    if pages.is_empty() {
        return Err(RenderError::Empty);
    }
    let mut out = Vec::new();
    let meta = skia_safe::pdf::Metadata { title: title.to_string(), creator: "vanGogh".into(), ..Default::default() };
    let mut document = skia_safe::pdf::new_document(&mut out, Some(&meta));
    for (id, b) in pages {
        if b.w > MAX_EXPORT_PX as f64 || b.h > MAX_EXPORT_PX as f64 {
            return Err(RenderError::TooLarge(b.w as i32, b.h as i32));
        }
        let mut page = document.begin_page((b.w as f32, b.h as f32), None);
        draw_export(page.canvas(), doc, &scene, &[id], b);
        document = page.end_page();
    }
    document.close();
    Ok(out)
}

pub struct NoImages;

impl ImageSource for NoImages {
    fn image(&self, _: &str) -> Option<skia_safe::Image> {
        None
    }
}

/// Render layers (drawn bottom-first in the order given) into an image of their combined export
/// bounds at `scale`. JPGs get a white background (they have no transparency).
pub fn render(doc: &Doc, ids: &[NodeId], scale: f32, format: ImageFormat) -> Result<Vec<u8>, RenderError> {
    render_with(doc, &NoImages, ids, scale, format)
}

/// [`render`] with image paints drawn from `images`.
pub fn render_with(
    doc: &Doc,
    images: &dyn ImageSource,
    ids: &[NodeId],
    scale: f32,
    format: ImageFormat,
) -> Result<Vec<u8>, RenderError> {
    render_on(doc, images, ids, scale, format, None)
}

/// [`render_with`] over `background` (a colour in the document's space) instead of
/// transparency: a layer pictured on what it sits on (library thumbnails).
pub fn render_on(
    doc: &Doc,
    images: &dyn ImageSource,
    ids: &[NodeId],
    scale: f32,
    format: ImageFormat,
    background: Option<vangogh_schema::Color>,
) -> Result<Vec<u8>, RenderError> {
    let bounds =
        ids.iter().filter_map(|id| export_bounds(doc, *id)).reduce(|a, b| a.union(&b)).ok_or(RenderError::Empty)?;
    render_region(doc, Some(images), ids, bounds, scale, format, background)
}

/// Pixel dimensions before allocation and export limits. Match the
/// canvas's f32 transform, including fractional edges.
pub fn raster_size(bounds: BRect, scale: f32) -> (i32, i32) {
    ((bounds.w as f32 * scale).ceil() as i32, (bounds.h as f32 * scale).ceil() as i32)
}

/// Rasterize only the requested page-space rectangle. Drawing still starts at
/// the supplied roots so their backgrounds, clipping and siblings are intact.
pub fn render_region(
    doc: &Doc,
    images: Option<&dyn ImageSource>,
    ids: &[NodeId],
    bounds: BRect,
    scale: f32,
    format: ImageFormat,
    background: Option<vangogh_schema::Color>,
) -> Result<Vec<u8>, RenderError> {
    WithImages { doc, images: images.unwrap_or(&NoImages), observe_text: None }
        .render_region(ids, bounds, scale, format, background)
}

impl WithImages<'_> {
    pub fn render_region(
        &self,
        ids: &[NodeId],
        bounds: BRect,
        scale: f32,
        format: ImageFormat,
        background: Option<vangogh_schema::Color>,
    ) -> Result<Vec<u8>, RenderError> {
        let doc = self.doc;
        let profile = doc.document().color_profile();
        let images = InColorSpace { inner: self.images, space: color_space(profile) };
        let scene = WithImages { doc, images: &images, observe_text: self.observe_text };
        let (w, h) = raster_size(bounds, scale);
        if w <= 0 || h <= 0 {
            return Err(RenderError::Empty);
        }
        if w > MAX_EXPORT_PX || h > MAX_EXPORT_PX || w as i64 * h as i64 > MAX_EXPORT_PIXELS {
            return Err(RenderError::TooLarge(w, h));
        }
        let mut surface = raster_surface((w, h)).ok_or(RenderError::TooLarge(w, h))?;
        let canvas = surface.canvas();
        match background {
            Some(c) => canvas.clear(paint::color4f(c, 1.0)),
            None => canvas.clear(if format == ImageFormat::Jpg { Color::WHITE } else { Color::TRANSPARENT }),
        };
        canvas.scale((scale, scale));
        draw_export(canvas, doc, &scene, ids, bounds);
        let mut image = surface.image_snapshot();
        if profile != ColorProfile::Srgb {
            // Tagged, so viewers show the values as the document's colours (untagged means sRGB).
            image = image.reinterpret_color_space(color_space(profile)).ok_or(RenderError::Encode)?;
        }
        let (fmt, q) = match format {
            ImageFormat::Png => (EncodedImageFormat::PNG, 100),
            ImageFormat::Jpg => (EncodedImageFormat::JPEG, 92),
        };
        let data = image.encode(None, fmt, q).ok_or(RenderError::Encode)?;
        Ok(data.as_bytes().to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_geometry::Vec2;
    use vangogh_schema::FractionalIndex;

    fn square(id: u32, size: f64) -> Node {
        let p = |x, y| Vec2::new(x, y);
        let els = [
            PathEl::MoveTo(p(0.0, 0.0)),
            PathEl::LineTo(p(10.0, 0.0)),
            PathEl::LineTo(p(10.0, 10.0)),
            PathEl::LineTo(p(0.0, 10.0)),
            PathEl::Close,
        ];
        let mut n = Node::new(NodeId::new(1, id), NodeKind::Vector, None, FractionalIndex::first(), "v");
        n.vector = Some(VectorNetwork::from_path(&els, WindingRule::Nonzero));
        n.size = Size::new(size, size);
        n
    }

    #[test]
    fn a_vectors_outline_is_kept_until_its_network_or_box_changes() {
        let n = square(1, 10.0);
        let first = vector_paths(&n).unwrap();
        assert!(Rc::ptr_eq(&first, &vector_paths(&n).unwrap()), "the next frame reuses it");
        // Resized: the outline follows the box.
        let wide = Node { size: Size::new(40.0, 10.0), ..n.clone() };
        let b = shape_path(&wide).unwrap().bounds().to_owned();
        assert_eq!((b.width(), b.height()), (40.0, 10.0));
        // A new network: its own outline, never the one kept for the old.
        let mut moved = n.clone();
        let net = moved.vector.as_mut().unwrap();
        net.vertices[2].x = 5.0;
        let changed = vector_paths(&moved).unwrap();
        assert!(!Rc::ptr_eq(&first, &changed));
        assert!(changed.shape.as_ref().unwrap().bounds().width() <= 10.0);
        assert!(!Rc::ptr_eq(&changed, &vector_paths(&n).unwrap()), "back to the first network: drawn again");
    }
}
