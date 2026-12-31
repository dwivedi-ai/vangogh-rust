//! `get_snapshot`: what a layer looks like, as a PNG the model can see (P2.1.3, docs/16 § Context).
//!
//! Rendered natively by vangogh-render from the run's draft (so the model sees its own changes),
//! with image fills drawn from the project's blobs (P3.4e), over the page's background. With
//! `marks`, numbered badges ("set-of-marks") sit on the layers inside, and a legend maps each
//! number to its layer — the badges are drawn as real layers in a throwaway copy of the draft
//! (copy-on-write: cheap), by the same renderer.

use std::{collections::BTreeMap, path::Path, sync::Arc};
use vangogh_doc::{Actor, Doc, IdGen, Op, Transaction};
use vangogh_geometry::{Affine, Rect, Size};
use vangogh_render::{BlobDir, GlyphRange, GlyphRun, fonts, raster_size};
use vangogh_schema::{Color, FractionalIndex, Node, NodeId, NodeKind, Paint, TextAlign, TextData, TextResize};

/// Longest side of a snapshot, px (what vision models read at full detail).
pub const MAX_SIDE: f64 = 1024.0;
/// Most numbered marks on one snapshot.
pub const MAX_MARKS: usize = 40;
/// Layers smaller than this (px on the page) get no mark.
const MIN_MARKED: f64 = 8.0;
const BADGE: f64 = 18.0;

pub struct Snapshot {
    pub png: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// "1 = 3:17 Frame “Header”", one line per mark (empty without marks).
    pub legend: String,
    pub fonts: Vec<String>,
    /// Render inputs used for this view, excluding temporary marks.
    pub(crate) observation: Arc<Observation>,
}

/// Stale evidence belongs to the source text seen through the clip. The
/// rendered font can change the line breaks and the number of glyphs.
#[derive(Debug, PartialEq)]
pub struct Observation {
    pub(crate) plan: Plan,
    pub(crate) images: Vec<String>,
    runs: BTreeMap<NodeId, Vec<GlyphRun>>,
    obscured: std::collections::BTreeSet<NodeId>,
    fonts: Option<Arc<fonts::FontResources>>,
}

impl Observation {
    /// A removed or replaced image no longer contributes to the current
    /// design. A slice can depend on a sibling elsewhere on its page.
    pub fn active_images<'a>(&'a self, doc: &'a Doc) -> impl Iterator<Item = &'a str> {
        let region = self.plan.region;
        let root = match doc.get(region.root) {
            Some(node) if node.kind == NodeKind::Slice => region.page,
            _ => region.root,
        };
        self.images.iter().filter_map(move |hash| {
            let mut users = doc.users_of(&vangogh_doc::Ref::Image(hash.clone()));
            users.any(|id| id == root || doc.is_ancestor(root, id)).then_some(hash.as_str())
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.runs.is_empty()
    }

    fn affected<'a>(&'a self, doc: &'a Doc) -> impl Iterator<Item = (NodeId, GlyphRange)> + 'a {
        let old = self.fonts.as_ref().filter(|f| f.generation != fonts::generation());
        old.into_iter().flat_map(move |old| {
            let current = fonts::resources();
            self.runs
                .iter()
                .filter(|&(&id, _)| {
                    doc.get(id).and_then(|n| n.text.as_ref()).is_some_and(|t| !t.characters.is_empty())
                        && std::iter::once(id)
                            .chain(doc.ancestors(id))
                            .all(|id| doc.get(id).is_some_and(|n| n.visible && n.opacity > 0.0))
                })
                .flat_map(|(&id, runs)| runs.iter().map(move |run| (id, run)))
                .filter(move |(_, run)| run.families.iter().any(|name| current.changed(old, name)))
                .map(|(id, run)| (id, run.range))
        })
    }

    /// Intersect stale ranges with the gaps in later crops. A narrower
    /// view must show each affected glyph in full. Revisiting a clipped
    /// design at its original extent can confirm that same partial view.
    pub(crate) fn unrefreshed<'a>(
        &self,
        doc: &Doc,
        later: impl Iterator<Item = &'a Self>,
    ) -> impl Iterator<Item = NodeId> {
        let mut pending = BTreeMap::<NodeId, Vec<GlyphRange>>::new();
        for (id, range) in self.affected(doc) {
            pending.entry(id).or_default().push(range);
        }
        for next in later {
            if pending.is_empty() {
                break;
            }
            let covers_view = self.plan.region.root == next.plan.region.root
                && next.plan.region.bounds.contains_rect(&self.plan.region.bounds);
            pending.retain(|id, ranges| {
                let Some(runs) = next.runs.get(id) else { return true };
                // A mark may cover the very glyph that changed. Require an
                // unobstructed view when the original exposed the whole label.
                if next.obscured.contains(id) && !self.obscured.contains(id) {
                    return true;
                }
                let mut previous = ranges.drain(..).peekable();
                let mut left = vec![];
                for gap in runs.iter().filter(|r| r.families.is_empty() || r.partial && !covers_view).map(|r| r.range) {
                    while let Some(old) = previous.peek() {
                        if (old.paragraph, old.marker, old.first) > (gap.paragraph, gap.marker, gap.last) {
                            break;
                        }
                        if (old.paragraph, old.marker, old.last) >= (gap.paragraph, gap.marker, gap.first) {
                            left.push(GlyphRange {
                                first: old.first.max(gap.first),
                                last: old.last.min(gap.last),
                                ..gap
                            });
                            if old.last > gap.last {
                                break;
                            }
                        }
                        previous.next();
                    }
                }
                drop(previous);
                *ranges = left;
                !ranges.is_empty()
            });
        }
        pending.into_keys()
    }
}

/// Render `root` as the model would see it on the canvas.
pub fn snapshot(doc: &Doc, root: NodeId, marks: bool, blobs: Option<&Path>) -> Result<Snapshot, String> {
    let images = blobs.map(BlobDir::new);
    let view = View { marks, ..View::new(root) };
    view.plan(doc)?.render(doc, images.as_ref())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct View {
    pub node: NodeId,
    #[serde(default)]
    marks: bool,
    crop: Option<NodeId>,
    #[serde(default)]
    padding: f64,
    scale: Option<f64>,
    #[serde(default)]
    pub resend: bool,
}

/// What a request inspects, independent of its resolution. Two targets can
/// have the same bounds, and a marked image can hide part of the design.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Region {
    root: NodeId,
    page: NodeId,
    bounds: Rect,
    crop: Option<NodeId>,
    padding: f64,
    marks: bool,
    background: Color,
    profile: vangogh_schema::ColorProfile,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    region: Region,
    pub(crate) scale: f32,
}

impl View {
    fn new(node: NodeId) -> Self {
        Self { node, marks: false, crop: None, padding: 0.0, scale: None, resend: false }
    }

    /// Resolve the view before allocating a surface, generating marks or
    /// fetching originals. All capacity checks use the actual raster size.
    pub fn plan(&self, doc: &Doc) -> Result<Plan, String> {
        let root = self.node;
        let page = doc.page_of(root).filter(|p| *p != root).ok_or("snapshot a layer, not a page or the document")?;
        let bounds = vangogh_render::export_bounds(doc, root).ok_or_else(|| format!("{root} draws nothing"))?;
        if bounds.w <= 0.0 || bounds.h <= 0.0 {
            return Err(format!("{root} is empty"));
        }
        let requested = self.scale.unwrap_or(2.0);
        if !requested.is_finite() || requested <= 0.0 || !self.padding.is_finite() || self.padding < 0.0 {
            return Err("invalid_args: use a positive scale and non-negative padding".into());
        }
        let bounds = if let Some(target) = self.crop {
            if target != root && !doc.is_ancestor(root, target) {
                return Err("invalid_args: crop must be within the snapshot layer".into());
            }
            let area = vangogh_render::export_bounds(doc, target).ok_or("crop draws nothing")?.inflate(self.padding);
            let (x, y) = (bounds.x.max(area.x), bounds.y.max(area.y));
            let (right, bottom) = (bounds.right().min(area.right()), bounds.bottom().min(area.bottom()));
            if x >= right || y >= bottom {
                return Err("crop is outside the visible bounds".into());
            }
            Rect::new(x, y, right - x, bottom - y)
        } else {
            if self.padding != 0.0 {
                return Err("invalid_args: padding needs a crop target".into());
            }
            bounds
        };
        let background = doc.get(page).and_then(|p| p.page.as_ref()?.background).unwrap_or(Color::WHITE);
        let region = Region {
            root,
            page,
            bounds,
            crop: self.crop,
            padding: self.padding,
            marks: self.marks,
            background,
            profile: doc.document().color_profile(),
        };
        let mut scale = (MAX_SIDE / bounds.w.max(bounds.h)).min(requested) as f32;
        let longest = bounds.w.max(bounds.h) as f32;
        if !scale.is_finite() || !longest.is_finite() {
            return Err("invalid_args: view is outside the supported coordinate range".into());
        }
        // The f64 limit can round up at *both* casts in the raster transform.
        while longest * scale > MAX_SIDE as f32 {
            scale = scale.next_down();
        }
        let plan = Plan { region, scale };
        if plan.pixels() == 0 {
            return Err("invalid_args: scale is too small to render this view".into());
        }
        Ok(plan)
    }
}

impl Plan {
    pub(crate) fn marked(&self) -> bool {
        self.region.marks
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        let (w, h) = raster_size(self.region.bounds, self.scale);
        (w as u32, h as u32)
    }

    pub(crate) fn pixels(&self) -> u64 {
        let (w, h) = self.size();
        u64::from(w) * u64::from(h)
    }

    pub(crate) fn render(&self, doc: &Doc, images: Option<&BlobDir>) -> Result<Snapshot, String> {
        let Region { root, page, bounds, marks, background, .. } = self.region;
        let mut drawn = vec![root];
        let mut legend = vec![];
        let mut badges = vec![];
        let mut scratch = None;
        if marks {
            let session = doc
                .document()
                .nodes
                .keys()
                .map(|id| id.session)
                .max()
                .unwrap_or(0)
                .checked_add(1)
                .ok_or("no mark IDs available")?;
            let mut ids = IdGen::for_session(session, doc);
            let mut ops = vec![];
            for (k, id) in marked(doc, root, bounds).into_iter().enumerate() {
                let n = doc.get(id).expect("marked layers exist");
                let at = doc.world_bounds(id).expect("scene layers have bounds");
                // Inside the snapshot, at the layer's top-left corner.
                let x = at.x.clamp(bounds.x, (bounds.x + bounds.w - BADGE).max(bounds.x));
                let y = at.y.clamp(bounds.y, (bounds.y + bounds.h - BADGE).max(bounds.y));
                badges.push((x + BADGE / 2.0, y + BADGE / 2.0));
                let index = FractionalIndex::first();
                let mut badge = Node::new(ids.next_id(), NodeKind::Ellipse, Some(page), index.clone(), "Mark");
                badge.transform = Affine::translate(x, y);
                badge.size = Size::new(BADGE, BADGE);
                badge.fills = vec![Paint::solid(Color { r: 0.86, g: 0.15, b: 0.15, a: 1.0 })];
                badge.strokes = vec![Paint::solid(Color::WHITE)];
                badge.stroke_weight = 1.0;
                let mut label = Node::new(ids.next_id(), NodeKind::Text, Some(page), index, "Mark number");
                label.transform = Affine::translate(x, y + 2.0);
                label.size = Size::new(BADGE, BADGE - 4.0);
                label.fills = vec![Paint::solid(Color::WHITE)];
                label.text = Some(TextData {
                    characters: (k + 1).to_string(),
                    font_size: 10.0,
                    font_weight: 700,
                    align: TextAlign::Center,
                    resize: TextResize::Fixed,
                    ..TextData::default()
                });
                drawn.extend([badge.id, label.id]);
                ops.extend([Op::create(badge), Op::create(label)]);
                legend.push(format!("{} = {id} {:?} “{}”", k + 1, n.kind, n.name));
            }
            if !ops.is_empty() {
                scratch
                    .insert(doc.clone())
                    .apply(Transaction::new(ops, Actor::System, "snapshot"))
                    .map_err(|e| e.message)?;
            }
        }
        let fonts = std::cell::RefCell::new(std::collections::BTreeMap::<_, Vec<NodeId>>::new());
        let text = std::cell::RefCell::new(BTreeMap::new());
        let obscured = std::cell::RefCell::new(std::collections::BTreeSet::new());
        let observe = |n: &Node, ink: vangogh_render::TextInk| {
            // The render may include temporary marks or an entirely transparent ancestor.
            if doc.get(n.id).is_none() || doc.ancestors(n.id).any(|id| doc.get(id).is_some_and(|a| a.opacity <= 0.0)) {
                return;
            }
            if !badges.is_empty()
                && let Some(b) = ink.bounds
            {
                let at = doc.world_transform(n.id).mul(&Affine::translate(b.x, b.y)).bounds_of(Size::new(b.w, b.h));
                if badges.iter().any(|&(x, y)| {
                    let dx = x - x.clamp(at.x, at.right());
                    let dy = y - y.clamp(at.y, at.bottom());
                    dx * dx + dy * dy <= ((BADGE + 1.0) / 2.0).powi(2)
                }) {
                    obscured.borrow_mut().insert(n.id);
                }
            }
            let actual = ink.families();
            let mut requested: Vec<_> = ink.runs.iter().filter_map(|r| r.families.first()).collect();
            requested.sort_unstable();
            requested.dedup();
            let mut notices = fonts.borrow_mut();
            if requested.len() != actual.len() || !requested.iter().zip(&actual).all(|(a, b)| a.eq_ignore_ascii_case(b))
            {
                let note = format!("Font families requested {requested:?}, rendered {actual:?}");
                notices.entry(note).or_default().push(n.id);
            }
            if !ink.coverage.missing.is_empty() {
                let note = vangogh_lint::rules::MissingGlyphs::summary(&ink.coverage.missing);
                notices.entry(note).or_default().push(n.id);
            }
            text.borrow_mut().insert(n.id, ink.runs);
        };
        let scene = vangogh_render::WithImages {
            doc: scratch.as_ref().unwrap_or(doc),
            images: images.map(|s| s as &dyn vangogh_render::ImageSource).unwrap_or(&vangogh_render::NoImages),
            observe_text: Some(&observe),
        };
        let png = scene
            .render_region(&drawn, bounds, self.scale, vangogh_render::ImageFormat::Png, Some(background))
            .map_err(|e| format!("could not render {root}: {e}"))?;
        if let Some((hash, reason)) = images.and_then(BlobDir::first_error) {
            return Err(format!(
                "Cannot verify {root}. Image {hash} {reason}. Restore its revision or replace the fill."
            ));
        }
        let (width, height) = png_size(&png).ok_or("the renderer made no PNG")?;
        if (width, height) != self.size() {
            return Err("rendered snapshot dimensions changed during capture".into());
        }
        let fonts = crate::fonts::notices(fonts.into_inner().into_iter());
        let runs = text.into_inner();
        let observation = Arc::new(Observation {
            plan: *self,
            images: images.map(BlobDir::revisions).unwrap_or_default(),
            obscured: obscured.into_inner(),
            fonts: (!runs.is_empty()).then(fonts::resources),
            runs,
        });
        Ok(Snapshot { png, width, height, legend: legend.join("\n"), fonts, observation })
    }
}

/// The visible layers inside `root` worth a mark: its children, then theirs, in order, while
/// there are marks left, skipping tiny ones.
fn marked(doc: &Doc, root: NodeId, bounds: Rect) -> Vec<NodeId> {
    let mut out = vec![];
    let drawn = |id| doc.get(id).is_some_and(|n| n.visible && n.opacity > 0.0);
    if !drawn(root) {
        return out;
    }
    let mut level = vec![root];
    for _ in 0..3 {
        let next: Vec<NodeId> =
            level.iter().flat_map(|p| doc.children(*p).iter().copied()).filter(|c| drawn(*c)).collect();
        for id in &next {
            if out.len() == MAX_MARKS {
                return out;
            }
            if doc.world_bounds(*id).is_some_and(|b| b.w >= MIN_MARKED && b.h >= MIN_MARKED && bounds.intersects(&b)) {
                out.push(*id);
            }
        }
        level = next;
    }
    out
}

/// Width and height from a PNG's header.
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let w = u32::from_be_bytes(png.get(16..20)?.try_into().ok()?);
    let h = u32::from_be_bytes(png.get(20..24)?.try_into().ok()?);
    Some((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use vangogh_commands::Registry;

    #[test]
    fn fractional_bounds_and_thin_crops_obey_the_advertised_raster_limits() {
        let mut doc = Doc::new_with_page("Page");
        let mut ids = IdGen::for_session(1, &doc);
        let reg = Registry::standard();
        for (w, h) in [(532.02, 120.07), (120.07, 532.02), (733.5, 511.5), (25000., 2.5), (0.01, 1420.)] {
            let (_, picked) =
                reg.exec(&mut doc, &mut ids, Actor::System, "frame.create", json!({"w":w,"h":h})).unwrap();
            let id = picked.unwrap()[0];
            let plan = View::new(id).plan(&doc).unwrap();
            let full = plan.render(&doc, None).unwrap();
            assert_eq!(full.width.max(full.height), 1024);
            assert_eq!(plan.pixels(), u64::from(full.width) * u64::from(full.height));
            assert!(View { scale: Some(1.0e-60), ..View::new(id) }.plan(&doc).is_err());
        }
    }

    #[test]
    fn a_snapshot_is_a_png_of_the_layer_with_numbered_marks() {
        let mut doc = Doc::new_with_page("P");
        let reg = Registry::standard();
        let mut ids = IdGen::for_session(1, &doc);
        let run = |doc: &mut Doc, ids: &mut IdGen, cmd: &str, args: serde_json::Value| {
            reg.exec(doc, ids, Actor::System, cmd, args).unwrap().1.unwrap()[0]
        };
        let screen = run(&mut doc, &mut ids, "frame.create", json!({"w": 400, "h": 300, "name": "Card"}));
        run(
            &mut doc,
            &mut ids,
            "shape.createRectangle",
            json!({"parent": screen.to_string(), "name": "Box", "x": 20, "y": 20, "w": 100, "h": 50}),
        );
        run(
            &mut doc,
            &mut ids,
            "text.create",
            json!({"parent": screen.to_string(), "x": 20, "y": 120, "characters": "Hello"}),
        );
        let before = doc.document().clone();
        let s = snapshot(&doc, screen, true, None).unwrap();
        assert_eq!(&s.png[1..4], b"PNG");
        assert_eq!((s.width, s.height), (800, 600), "2× for a small layer");
        assert_eq!(s.legend.lines().count(), 2);
        assert!(s.legend.starts_with("1 = 1:2 Rectangle “Box”"), "{}", s.legend);
        let crop = |id| {
            View { marks: true, crop: Some(id), padding: 5.0, scale: Some(1.0), ..View::new(screen) }
                .plan(&doc)?
                .render(&doc, None)
        };
        let detail = crop(doc.children(screen)[0]).unwrap();
        assert_eq!((detail.width, detail.height), (110, 60));
        assert_eq!(detail.legend.lines().count(), 1);
        assert!(detail.legend.contains("Box") && crop(doc.pages()[0]).is_err());
        assert_eq!(doc.document(), &before, "the marks are drawn on a copy");
        // A big layer fits in MAX_SIDE; a page can't be snapshot.
        let wide = run(&mut doc, &mut ids, "frame.create", json!({"w": 4000, "h": 1000, "x": 1000}));
        let s = snapshot(&doc, wide, false, None).unwrap();
        assert_eq!((s.width, s.height, s.legend.as_str()), (1024, 256, ""));
        assert!(snapshot(&doc, doc.pages()[0], false, None).is_err());
    }

    #[test]
    fn font_evidence_belongs_to_the_glyphs_that_reach_the_crop() {
        let reg = Registry::standard();
        let missing = '\u{10fffe}';
        let glyph = format!("Visible {missing}");
        for (text, attrs, visible, warning) in [
            ("Short", r#"font="VG Missing 413""#, true, Some("VG Missing 413")),
            ("Short", r#"font="VG Missing 413" fill="none""#, false, None),
            ("Short", r##"font="VG Missing 413" fill="#ffff0000""##, false, None),
            ("  ", r#"font="VG Missing 413""#, false, None),
            (r#"Short<span font="VG Missing 413"> suffix</span>"#, "", true, Some("VG Missing 413")),
            (r##"Short<span fill="#00000000" font="VG Missing 413"> suffix</span>"##, "", true, None),
            (
                r#"First
Second<span font="VG Missing 413"> suffix</span>"#,
                "truncate",
                true,
                None,
            ),
            (glyph.as_str(), "", true, Some("U+10FFFE")),
        ] {
            let mut doc = Doc::new_with_page("P");
            let mut ids = IdGen::for_session(1, &doc);
            let markup = format!(
                r##"<Frame name="Panel" w=540 h=88 clip fill="#fff">
                <Text x=8 y=8 size=24 w=512 h=30 resize="fixed" {attrs}>{text}</Text>
                <Rect x=440 y=10 w=88 h=60 fill="none"/>
            </Frame>"##
            );
            let (_, picked) =
                reg.exec(&mut doc, &mut ids, Actor::System, "markup.apply", json!({"markup":markup})).unwrap();
            let root = picked.unwrap()[0];
            let [label, crop] = doc.children(root) else { panic!("expected a label and a crop") };
            let full = snapshot(&doc, root, false, None).unwrap();
            assert_eq!(
                full.observation.runs.keys().copied().collect::<Vec<_>>(),
                if visible { vec![*label] } else { vec![] },
                "{markup}"
            );
            if let Some(warning) = warning {
                assert!(full.fonts.iter().any(|s| s.contains(warning)), "{markup}: {:?}", full.fonts);
            } else {
                assert!(full.fonts.is_empty(), "{markup}: {:?}", full.fonts);
            }
            let detail = View { crop: Some(*crop), ..View::new(root) }.plan(&doc).unwrap().render(&doc, None).unwrap();
            assert!(detail.observation.is_empty() && detail.fonts.is_empty(), "{markup}: {:?}", detail.fonts);
        }
    }

    #[test]
    fn image_fills_are_drawn_from_the_blobs() {
        // P3.4e: the AI sees the pictures in a design, not just their boxes.
        let mut doc = Doc::new_with_page("P");
        let reg = Registry::standard();
        let mut ids = IdGen::for_session(1, &doc);
        let red = {
            let mut d = Doc::new_with_page("P");
            let r = reg.exec(
                &mut d,
                &mut ids,
                Actor::System,
                "shape.createRectangle",
                json!({"w": 4, "h": 4, "fill": "#FF0000"}),
            );
            vangogh_render::render(&d, &r.unwrap().1.unwrap(), 1.0, vangogh_render::ImageFormat::Png).unwrap()
        };
        let blobs = tempfile::tempdir().unwrap();
        let hash = "ab".repeat(32);
        std::fs::write(blobs.path().join(&hash), &red).unwrap();
        let args = json!({"hash": hash, "width": 4, "height": 4, "w": 40, "h": 40});
        let image = reg.exec(&mut doc, &mut ids, Actor::System, "image.place", args).unwrap().1.unwrap()[0];
        let seen = snapshot(&doc, image, false, Some(blobs.path())).unwrap();
        let blind = snapshot(&doc, image, false, None).unwrap();
        assert_ne!(seen.png, blind.png, "the picture is drawn");
        std::fs::remove_file(blobs.path().join(&hash)).unwrap();
        let missing = snapshot(&doc, image, false, Some(blobs.path())).err().unwrap();
        assert!(missing.contains(&hash) && missing.contains("missing"), "{missing}");
    }
}
