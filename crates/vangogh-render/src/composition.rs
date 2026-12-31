//! What one draw adds to the final image. Compose the same region of the
//! same export twice, the second time leaving out exactly one draw: a layer
//! with its subtree, or a single end cap. Layout, transforms, clips, masks,
//! effects, text and paint order stay identical, so the pixels that differ
//! are that draw's contribution at the sampled scale. The document is never
//! edited, and no image is encoded.
//!
//! A screen composes as its export does: alone, in page space. Anything else
//! composes in its page's paint order. A page's own colour is the backdrop.
//! An uncoloured page has none the engine can know: exports keep alpha and
//! the person sees the editor's canvas. There a change counts if it is
//! noticeable over white or over black. A restricted reader composes only
//! the layers it may read, so the evidence never depends on a sibling it
//! cannot see.
use super::{
    Draw, ImageSource, InColorSpace, Scene, color_space, draw_node, draw_siblings, matrix, page_paint_bounds, paint,
    raster_size, raster_surface, skia_path,
};
use skia_safe::{AlphaType, Canvas, ColorType, ImageInfo};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use vangogh_doc::Doc;
use vangogh_geometry::Rect;
use vangogh_schema::{Color, Node, NodeId, NodeKind, Paint};

/// Largest region sampled at 1x, in pixels. A larger draw is sampled at a
/// proportionally smaller scale, which bounds the work for any one draw.
const SAMPLE_PIXELS: f64 = 262_144.;

/// How far a miter join can reach from its vertex, in stroke weights: half
/// the renderer's miter limit (4).
const MITER_REACH: f64 = 2.;

/// CIE76 colour difference at which two flat colours are just noticeably
/// different (Sharma, *Digital Color Imaging Handbook*, 2003).
const JUST_NOTICEABLE: f32 = 2.3;

/// The most the editor's renderer and native exports were measured to differ
/// on one pixel of non-text paint: ΔE 0.77–0.84 on the independent sets
/// (docs/notes/2026-12-17-phase4-verification.md, "Native and browser"). A
/// change within this margin of [`JUST_NOTICEABLE`] can be noticeable in one
/// renderer and not in the other.
const RENDERER_MARGIN: f32 = 0.85;

/// Composes layers of one document for contribution measurements.
pub struct Composition<'a> {
    doc: &'a Doc,
    images: &'a dyn ImageSource,
    roots: Option<&'a [NodeId]>,
    scale: f32,
    /// Where each root's direct layers can paint, computed once per root. A
    /// sample skips those that cannot reach it. A layer that does is drawn
    /// with everything inside it.
    reach: RefCell<HashMap<NodeId, Rc<[Reach]>>>,
}

/// A root's layer and the page-space area its paint can reach. A mask
/// shapes the layers after it wherever they are, so it always draws.
struct Reach {
    id: NodeId,
    area: Rect,
    mask: bool,
}

/// The pixels one draw changes in its composed region.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Contribution {
    /// Device pixels per document unit of the sample.
    pub scale: f32,
    /// Pixels whose final colour changes clearly: noticeably in every renderer.
    pub visible: u32,
    /// Pixels whose change is noticeable in some renderers and not in others.
    pub faint: u32,
    /// Pixels that change at all at 8-bit precision.
    pub changed: u32,
}

/// What one end cap shows in the final image.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CapEvidence {
    /// Device pixels per document unit of the sample.
    pub scale: f32,
    /// Pixels the head alone covers at least half, drawn at full strength:
    /// its shape, not what the shaft already covers.
    pub footprint: u32,
    /// Footprint pixels whose final colour changes clearly without it.
    pub visible: u32,
    /// Footprint pixels whose change is noticeable in some renderers only.
    pub faint: u32,
}

/// Why a composition has no pixels to judge a layer by. None of these is
/// evidence that the layer shows, or that it does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unavailable {
    /// It shapes other paint and shows none of its own: a mask, a layer
    /// inside one, or a boolean operation's operand.
    ShapesOthers,
    /// The reader may not read it, or it is not drawn on a page.
    Unreadable,
    /// An image drawn in its region could not be loaded.
    Image,
    /// Its region could not be drawn: no finite size, or no surface.
    Undrawable,
}

/// Where a draw is composed: a page's paint order, or one layer's subtree.
#[derive(Clone, Copy)]
enum Root {
    Page(NodeId),
    Layer(NodeId),
}

impl<'a> Composition<'a> {
    /// `roots`, when given, are the only layers a restricted reader may see.
    pub fn new(doc: &'a Doc, images: &'a dyn ImageSource, roots: Option<&'a [NodeId]>) -> Self {
        Self { doc, images, roots, scale: 1., reach: RefCell::default() }
    }

    /// Sample at most `scale` device pixels per unit (1 by default; 2 for a
    /// high-density display).
    pub fn at_scale(self, scale: f32) -> Self {
        Self { scale, ..self }
    }

    /// What a layer, with everything inside it, adds to its export, or why
    /// the pixels to judge it by are unavailable.
    pub fn layer(&self, id: NodeId) -> Result<Contribution, Unavailable> {
        let n = self.doc.get(id).filter(|n| n.kind.is_scene()).ok_or(Unavailable::Unreadable)?;
        let root = self.root(id).ok_or(Unavailable::Unreadable)?;
        if self.shapes_others(id, root) {
            return Err(Unavailable::ShapesOthers);
        }
        if !n.visible || (n.opacity <= 0. && n.effects.is_none()) {
            return Ok(Contribution::default());
        }
        self.contribution(root, Draw::Layer(id), page_paint_bounds(self.doc, n))
    }

    /// What the end cap at `vertex` of a line or path shows. `None` when
    /// its export draws no such cap (absent, no stroke, the layer or an
    /// ancestor up to the export root hidden, or a layer that only shapes
    /// others) or the pixels are unavailable.
    /// A cap nobody can see has a footprint and no visible pixels; whether
    /// that is a mistake is for the caller to judge.
    ///
    /// Also `None` when the layer has effects: its shadow or blur is made
    /// from the whole layer, so leaving out the head changes it too, and a
    /// sample measurably disagreed with the whole export there.
    pub fn cap(&self, id: NodeId, vertex: usize) -> Option<CapEvidence> {
        let doc = self.doc;
        let n = doc.get(id).filter(|n| n.effects.is_none() && n.strokes.iter().any(Paint::is_drawn))?;
        let root = self.root(id)?;
        let (Root::Page(top) | Root::Layer(top)) = root;
        // What is above the export root does not draw in it.
        for a in std::iter::once(id).chain(doc.ancestors(id)).take_while(|&a| a != top) {
            doc.get(a).filter(|a| a.visible)?;
        }
        if (matches!(root, Root::Layer(_)) && !doc.get(top)?.visible) || self.shapes_others(id, root) {
            return None;
        }
        let cap = n.end_caps().into_iter().find(|c| c.vertex == vertex)?;
        let (path, _) = vangogh_schema::cap_path(cap.kind, n.stroke_weight)?;
        let outset = (n.stroke_weight / 2.).max(0.) as f32 + 1.;
        let local = skia_path(&path).with_transform(&matrix(&cap.transform)).bounds().with_outset((outset, outset));
        let (b, _) = matrix(&doc.world_transform(id)).map_rect(local);
        let area = Rect::new(b.left.into(), b.top.into(), b.width().into(), b.height().into());
        let scale = self.scale(area)?;
        let draw = Draw::Cap { node: id, vertex };
        // The shape alone, at full strength: the stroke's colour and alpha,
        // opacity, blending and effects decide what shows, not where the
        // head is.
        let ink = vec![Paint::Solid { color: Color::BLACK, opacity: 1., visible: true }];
        let solo = Node { opacity: 1., blend_mode: None, effects: None, strokes: ink, ..n.clone() };
        let alone = |leave_out| {
            let scene = Solo { node: &solo, leave_out };
            raster(area, scale, None, |canvas| {
                if let Some(parent) = n.parent {
                    canvas.concat(&matrix(&doc.world_transform(parent)));
                }
                draw_node(canvas, &scene, id);
                true
            })
        };
        let (shape, shaft) = (alone(None)?, alone(Some(draw))?);
        let (full, without) =
            (self.render(root, None, area, scale).ok()?, self.render(root, Some(draw), area, scale).ok()?);
        let mut evidence = CapEvidence { scale, ..Default::default() };
        for (i, (p, q)) in full.chunks_exact(4).zip(without.chunks_exact(4)).enumerate() {
            if shape[4 * i + 3].saturating_sub(shaft[4 * i + 3]) >= 128 {
                evidence.footprint += 1;
                match if p == q { Change::Unseen } else { change(p, q) } {
                    Change::Clear => evidence.visible += 1,
                    Change::Faint => evidence.faint += 1,
                    Change::Unseen => {}
                }
            }
        }
        (evidence.footprint > 0).then_some(evidence)
    }

    /// The sample scale for `area`: at most the requested scale, and at most
    /// about [`SAMPLE_PIXELS`] in all. A raster is at least one pixel across,
    /// so a sliver is also limited by its length. `None` for a region with no
    /// finite size.
    fn scale(&self, area: Rect) -> Option<f32> {
        let finite = [area.x, area.y, area.w, area.h].iter().all(|v| v.is_finite());
        (finite && area.w > 0. && area.h > 0.).then(|| {
            let fit = (SAMPLE_PIXELS / (area.w * area.h)).sqrt().min(SAMPLE_PIXELS / area.w.max(area.h));
            fit.min(f64::from(self.scale)) as f32
        })
    }

    fn root(&self, id: NodeId) -> Option<Root> {
        let root = composition_root(self.doc, self.roots, id)?;
        Some(if self.doc.get(root)?.kind == NodeKind::Page { Root::Page(root) } else { Root::Layer(root) })
    }

    /// A mask, a layer inside one and a boolean operation's operands shape
    /// other paint and never show their own: leaving one out changes what
    /// they shape, not what they show.
    fn shapes_others(&self, id: NodeId, root: Root) -> bool {
        let (Root::Page(top) | Root::Layer(top)) = root;
        std::iter::once(id)
            .chain(self.doc.ancestors(id))
            .take_while(|&a| a != top)
            .any(|a| self.doc.get(a).is_some_and(|n| n.mask.is_some() || (a != id && n.kind == NodeKind::BooleanOp)))
    }

    fn contribution(&self, root: Root, draw: Draw, area: Rect) -> Result<Contribution, Unavailable> {
        if [area.x, area.y, area.w, area.h].iter().all(|v| v.is_finite()) && (area.w <= 0. || area.h <= 0.) {
            return Ok(Contribution::default());
        }
        let scale = self.scale(area).ok_or(Unavailable::Undrawable)?;
        let full = self.render(root, None, area, scale)?;
        let without = self.render(root, Some(draw), area, scale)?;
        let mut c = Contribution { scale, ..Default::default() };
        // Flat paint changes long runs of pixels the same way.
        let mut last: Option<(&[u8], &[u8], Change)> = None;
        for (p, q) in full.chunks_exact(4).zip(without.chunks_exact(4)) {
            if p == q {
                continue;
            }
            c.changed += 1;
            let seen = match last {
                Some((a, b, seen)) if a == p && b == q => seen,
                _ => change(p, q),
            };
            last = Some((p, q, seen));
            match seen {
                Change::Clear => c.visible += 1,
                Change::Faint => c.faint += 1,
                Change::Unseen => {}
            }
        }
        Ok(c)
    }

    /// The root's direct layers whose paint can reach `area`, in paint
    /// order. A root with effects makes them from all of its layers, and a
    /// boolean operation's outline needs all its operands: those draw every
    /// layer.
    fn reaching(&self, root: NodeId, area: Rect) -> Vec<NodeId> {
        let doc = self.doc;
        if doc.get(root).is_some_and(|n| n.effects.is_some() || n.kind == NodeKind::BooleanOp) {
            return doc.children(root).to_vec();
        }
        let layers = self
            .reach
            .borrow_mut()
            .entry(root)
            .or_insert_with(|| {
                doc.children(root)
                    .iter()
                    .filter_map(|&id| doc.get(id))
                    .map(|n| Reach { id: n.id, area: reach(doc, n), mask: n.mask.is_some() })
                    .collect()
            })
            .clone();
        layers.iter().filter(|l| l.mask || l.area.intersects(&area)).map(|l| l.id).collect()
    }

    /// The composed pixels of `area`, over the page's colour if it has one.
    fn render(&self, root: Root, leave_out: Option<Draw>, area: Rect, scale: f32) -> Result<Vec<u8>, Unavailable> {
        let doc = self.doc;
        let images = InColorSpace { inner: self.images, space: color_space(doc.document().color_profile()) };
        let (Root::Page(id) | Root::Layer(id)) = root;
        let scene = Sample {
            doc,
            images: &images,
            leave_out,
            missing: Cell::new(false),
            root: id,
            near: self.reaching(id, area),
        };
        let backdrop = doc.page_of(id).and_then(|p| doc.get(p)?.page.as_ref()?.background);
        let pixels = raster(area, scale, backdrop, |canvas| {
            match root {
                Root::Page(_) => draw_siblings(canvas, &scene, scene.near.iter().copied()),
                Root::Layer(id) => {
                    if let Some(parent) = doc.get(id).and_then(|n| n.parent) {
                        canvas.concat(&matrix(&doc.world_transform(parent)));
                    }
                    draw_node(canvas, &scene, id);
                }
            }
            true
        });
        if scene.missing.get() {
            return Err(Unavailable::Image);
        }
        pixels.ok_or(Unavailable::Undrawable)
    }
}

/// Where `n` and everything inside it can paint, in page space. Paint bounds
/// allow half a centred stroke, and a miter join reaches further.
fn reach(doc: &Doc, n: &Node) -> Rect {
    let joins = doc
        .subtree(n.id)
        .into_iter()
        .filter_map(|id| doc.get(id))
        .filter(|d| d.visible && d.strokes.iter().any(Paint::is_drawn))
        .map(|d| {
            let t = doc.world_transform(d.id);
            MITER_REACH * d.stroke_weight.max(0.) * t.a.hypot(t.b).max(t.c.hypot(t.d))
        })
        .fold(0., f64::max);
    page_paint_bounds(doc, n).inflate(1. + joins)
}

/// Premultiplied RGBA pixels of `area` in page space at `scale`, over
/// `backdrop` (on white, like an export) or transparent. `draw` paints in
/// page space and says whether the result is complete. The surface is the
/// one exports draw on: Skia blends other pixel formats differently.
fn raster(
    area: Rect,
    scale: f32,
    backdrop: Option<vangogh_schema::Color>,
    draw: impl FnOnce(&Canvas) -> bool,
) -> Option<Vec<u8>> {
    let (w, h) = raster_size(area, scale);
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut surface = raster_surface((w, h))?;
    let canvas = surface.canvas();
    canvas.clear(skia_safe::Color::TRANSPARENT);
    if let Some(background) = backdrop {
        canvas.clear(skia_safe::Color::WHITE);
        canvas.draw_color(paint::color4f(background, 1.), skia_safe::BlendMode::SrcOver);
    }
    canvas.scale((scale, scale));
    canvas.translate((-area.x as f32, -area.y as f32));
    if !draw(canvas) {
        return None;
    }
    let info = ImageInfo::new((w, h), ColorType::RGBA8888, AlphaType::Premul, None);
    let mut pixels = vec![0; info.compute_min_byte_size()];
    surface.read_pixels(&info, &mut pixels, info.min_row_bytes(), (0, 0)).then_some(pixels)
}

/// The layer whose composition decides what `id` shows: the screen it is
/// exported with, else its page. A restricted reader (`roots`) who cannot
/// read that export composes the widest part of it they may read. Anything
/// composed under the same root can cover or reveal it. A layer is never its
/// own root, since leaving out the root leaves nothing to compare, unless the
/// reader may see nothing around it. `None` when `id` is unreadable or on no
/// page.
pub fn composition_root(doc: &Doc, roots: Option<&[NodeId]>, id: NodeId) -> Option<NodeId> {
    let export =
        doc.ancestors(id).find(|&a| doc.get(a).is_some_and(|n| n.kind == NodeKind::Page) || doc.is_screen(a))?;
    let Some(roots) = roots else { return Some(export) };
    if std::iter::once(export).chain(doc.ancestors(export)).any(|a| roots.contains(&a)) {
        return Some(export);
    }
    std::iter::once(id).chain(doc.ancestors(id).take_while(|&a| a != export)).filter(|a| roots.contains(a)).last()
}

/// One layer alone, with at most one draw left out. An image paint draws
/// nothing here, so it adds no footprint.
struct Solo<'a> {
    node: &'a Node,
    leave_out: Option<Draw>,
}

impl Scene for Solo<'_> {
    fn node(&self, id: NodeId) -> Option<&Node> {
        (id == self.node.id).then_some(self.node)
    }
    fn kids(&self, _: NodeId) -> &[NodeId] {
        &[]
    }
    fn leaves_out(&self, draw: Draw) -> bool {
        self.leave_out == Some(draw)
    }
}

/// The document, with at most one draw left out. Records an image paint it
/// could not supply: a composition without those pixels proves nothing.
struct Sample<'a> {
    doc: &'a Doc,
    images: &'a dyn ImageSource,
    leave_out: Option<Draw>,
    missing: Cell<bool>,
    /// The composed root and those of its layers that reach the sample.
    root: NodeId,
    near: Vec<NodeId>,
}

impl Scene for Sample<'_> {
    fn node(&self, id: NodeId) -> Option<&Node> {
        self.doc.get(id)
    }
    fn kids(&self, id: NodeId) -> &[NodeId] {
        if id == self.root { &self.near } else { self.doc.children(id) }
    }
    fn image(&self, hash: &str) -> Option<skia_safe::Image> {
        let image = self.images.image(hash);
        self.missing.set(self.missing.get() || image.is_none());
        image
    }
    fn leaves_out(&self, draw: Draw) -> bool {
        self.leave_out == Some(draw)
    }
}

/// How one pixel's change reads in every renderer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Change {
    Unseen,
    /// Within [`RENDERER_MARGIN`] of the threshold: noticeable in some renderers only.
    Faint,
    Clear,
}

/// How two premultiplied pixels differ over a white or a black canvas,
/// whichever shows more. Opaque pixels look the same over both.
fn change(a: &[u8], b: &[u8]) -> Change {
    let difference = if a[3] == 255 && b[3] == 255 {
        delta_e(&[a[0], a[1], a[2]], &[b[0], b[1], b[2]])
    } else {
        let over = |px: &[u8], canvas: u8| {
            let show = u16::from(255 - px[3]) * u16::from(canvas) / 255;
            [0, 1, 2].map(|i| (u16::from(px[i]) + show).min(255) as u8)
        };
        [255, 0].into_iter().map(|canvas| delta_e(&over(a, canvas), &over(b, canvas))).fold(0., f32::max)
    };
    if difference >= JUST_NOTICEABLE + RENDERER_MARGIN {
        Change::Clear
    } else if difference >= JUST_NOTICEABLE - RENDERER_MARGIN {
        Change::Faint
    } else {
        Change::Unseen
    }
}

/// CIE76 difference of two opaque sRGB colours (D65).
fn delta_e(a: &[u8; 3], b: &[u8; 3]) -> f32 {
    let (p, q) = (lab(a), lab(b));
    ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
}

fn lab(px: &[u8; 3]) -> [f32; 3] {
    static LINEAR: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|v| {
            let c = v as f32 / 255.;
            if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        })
    });
    let [r, g, b] = px.map(|v| LINEAR[usize::from(v)]);
    let x = (0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = (0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883;
    let f = |t: f32| if t > 216. / 24389. { t.cbrt() } else { (24389. / 27. * t + 16.) / 116. };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    [116. * fy - 16., 500. * (fx - fy), 200. * (fy - fz)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ImageFormat, NoImages, export_bounds, render};
    use vangogh_doc::{Actor, IdGen};

    fn doc(markup: &str) -> (Doc, NodeId) {
        let mut doc = Doc::new_with_page("Page 1");
        let mut ids = IdGen::for_session(1, &doc);
        let (_, sel) = vangogh_commands::Registry::standard()
            .exec(&mut doc, &mut ids, Actor::System, "markup.apply", serde_json::json!({ "markup": markup }))
            .unwrap();
        (doc, sel.unwrap()[0])
    }

    fn decoded(png: &[u8]) -> (i32, Vec<u8>) {
        let image = skia_safe::Image::from_encoded(skia_safe::Data::new_copy(png)).unwrap();
        let info = ImageInfo::new(image.dimensions(), ColorType::RGBA8888, AlphaType::Premul, None);
        let mut px = vec![0; (image.width() * image.height() * 4) as usize];
        let row = (image.width() * 4) as usize;
        assert!(image.read_pixels(&info, &mut px, row, (0, 0), skia_safe::image::CachingHint::Allow));
        (image.width(), px)
    }

    /// A sample is what the product's region renderer draws, at 1x and 2x:
    /// clips, masks, rotation, text and effects that reach in from outside.
    /// Skia picks its edge antialiasing per path from the raster size, so a
    /// shape's edge pixels can differ from the whole export's. Effects and
    /// fills away from such edges are the export's own pixels.
    #[test]
    fn samples_are_the_region_renderers_pixels() {
        let (doc, screen) = doc(r##"<Screen w=200 h=100 fill="#FFFFFF">
            <Rect x=10 y=10 w=50 h=50 fill="#FFFFFF" shadow="44 6 6 0 #1460CC"/>
            <Frame x=100 y=-10 w=110 h=70 clip fill="#F4D35E" rotation=8><Text x=6 y=8 size=28 weight=700>Clipped glyphs</Text></Frame>
            <Rect x=120 y=60 w=90 h=50 fill="#FFFFFF" mask/><Ellipse x=110 y=50 w=70 h=60 fill="#C0392B"/>
            <Line x1=0 y1=96 x2=196 y2=60 stroke="#222222" strokeWeight=3 endCap="arrow"/>
        </Screen>"##);
        let b = export_bounds(&doc, screen).unwrap();
        let sampler = Composition::new(&doc, &NoImages, None);
        for scale in [1f32, 2.] {
            let (width, whole) = decoded(&render(&doc, &[screen], scale, ImageFormat::Png).unwrap());
            for (x, y, w, h) in [(0., 0., 24., 24.), (64., 8., 32., 40.), (176., 76., 24., 24.), (96., 0., 104., 64.)] {
                let area = Rect::new(b.x + x, b.y + y, w, h);
                let sample = sampler.render(Root::Layer(screen), None, area, scale).unwrap();
                let region = crate::render_region(&doc, None, &[screen], area, scale, ImageFormat::Png, None).unwrap();
                assert!(decoded(&region).1 == sample, "{scale}x area {x},{y}");
                // The shadow reaches into this region from a layer outside it.
                if (x, y) == (64., 8.) {
                    let (cols, rows) = raster_size(area, scale);
                    for r in 0..rows {
                        let at =
                            4 * ((r + (y * f64::from(scale)) as i32) * width + (x * f64::from(scale)) as i32) as usize;
                        let row = 4 * (r * cols) as usize;
                        assert_eq!(
                            sample[row..row + 4 * cols as usize],
                            whole[at..at + 4 * cols as usize],
                            "{scale}x row {r}"
                        );
                    }
                }
            }
        }
    }

    /// A sample draws whatever paints into it from outside its area: a miter
    /// join reaching past half the stroke, and a root's shadow, which is made
    /// from all of the root's layers.
    #[test]
    fn a_sample_keeps_paint_that_reaches_it_from_outside() {
        let (doc, screen) = doc(r##"<Screen w=200 h=120 fill="#FFFFFF">
            <Polygon x=40 y=40 w=40 h=40 points=3 fill="none" stroke="#222222" strokeWeight=10 strokeAlign="center"/>
            <Group name="Shadowed" shadow="0 60 0 0 #C0392B"><Rect x=120 y=0 w=40 h=20 fill="#1460CC"/><Rect x=170 y=90 w=10 h=10 fill="#1460CC"/></Group>
        </Screen>"##);
        let group = doc.children(screen)[1];
        let sampler = Composition::new(&doc, &NoImages, None);
        let b = export_bounds(&doc, screen).unwrap();
        for (root, id, (x, y, w, h)) in
            [(Root::Layer(screen), screen, (50., 24., 20., 9.)), (Root::Layer(group), group, (120., 62., 40., 16.))]
        {
            let area = Rect::new(b.x + x, b.y + y, w, h);
            let sample = sampler.render(root, None, area, 1.).unwrap();
            let region = crate::render_region(&doc, None, &[id], area, 1., ImageFormat::Png, None).unwrap();
            let painted = sample.chunks_exact(4).filter(|p| p[3] > 0 && p[..3] != [255, 255, 255]).count();
            assert!(painted > 0, "{x},{y}: nothing reaches the area");
            assert!(decoded(&region).1 == sample, "{x},{y}");
        }
    }

    #[test]
    fn a_sliver_is_sampled_within_the_pixel_budget() {
        let doc = Doc::new_with_page("Page 1");
        let sampler = Composition::new(&doc, &NoImages, None).at_scale(2.);
        let pixels = |area: Rect| {
            let (w, h) = raster_size(area, sampler.scale(area).unwrap());
            f64::from(w) * f64::from(h)
        };
        assert!(pixels(Rect::new(0., 0., 1e8, 1e-3)) <= SAMPLE_PIXELS + 1.);
        assert!(pixels(Rect::new(0., 0., 1e-3, 1e8)) <= SAMPLE_PIXELS + 1.);
        assert_eq!(pixels(Rect::new(0., 0., 512., 512.)), SAMPLE_PIXELS);
        assert_eq!(pixels(Rect::new(0., 0., 10., 10.)), 400., "small areas keep the requested scale");
    }

    #[test]
    fn colour_difference_matches_reference_values() {
        assert_eq!(delta_e(&[255, 255, 255], &[255, 255, 255]), 0.);
        // White against black spans the whole lightness axis.
        assert!((delta_e(&[255, 255, 255], &[0, 0, 0]) - 100.).abs() < 0.01);
        // One 8-bit step off white is far below a noticeable difference;
        // #F5F5F5 on white is just above it.
        assert!(delta_e(&[255, 255, 255], &[254, 254, 254]) < 0.5);
        assert!(delta_e(&[255, 255, 255], &[245, 245, 245]) > JUST_NOTICEABLE);
    }

    #[test]
    fn an_unknown_canvas_shows_paint_that_either_extreme_would_show() {
        let (clear, white, black) = ([0, 0, 0, 0], [255, 255, 255, 255], [0, 0, 0, 255]);
        assert_eq!(change(&white, &clear), Change::Clear, "white on a dark canvas");
        assert_eq!(change(&black, &clear), Change::Clear, "black on a light canvas");
        assert_eq!(change(&clear, &clear), Change::Unseen);
        assert_eq!(
            change(&[255, 255, 255, 255], &[254, 254, 254, 255]),
            Change::Unseen,
            "opaque: the canvas cannot show"
        );
        assert_eq!(change(&[1, 1, 1, 1], &clear), Change::Unseen, "almost transparent");
    }

    /// Clear beyond the renderers' measured difference, faint within it.
    #[test]
    fn a_change_within_the_renderer_margin_is_faint() {
        // ΔE 3.46, 3.12, 1.73 and 1.38 from white.
        let on_white = |v: u8| change(&[255, 255, 255, 255], &[v, v, v, 255]);
        assert_eq!([245, 246, 250, 251].map(on_white), [Change::Clear, Change::Faint, Change::Faint, Change::Unseen]);
    }
}
