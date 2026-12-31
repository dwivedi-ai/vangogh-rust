//! Snapshot → an intermediate box tree ([`BNode`]): frames, shapes, images and text with their
//! looks, at Chrome's page coordinates. [`crate::doc`] turns it into vanGogh nodes; spike 2
//! ([`crate::autolayout`]) adds verified auto layout to it first.
//!
//! Text: an element whose content is only text and plain inline elements becomes **one rich text
//! layer** (style runs for links, bold, code…) when Skia wraps it exactly where Chrome did
//! ([`Builder::paragraph`]); otherwise each line fragment becomes its own single-line text layer
//! at Chrome's position, so the design always shows the browser's line breaks.

use crate::assets::Assets;
use crate::css;
use crate::fonts::FontResolver;
use crate::snapshot::{NodeType, Page};
use vangogh_geometry::Rect;
use vangogh_schema::{
    AutoLayout, BlendMode, Color, Effect, ImageScaleMode, LayoutItem, Paint, StrokeAlign, StrokeStyle, StrokeWeights,
    TextAlign, TextData, TextDecoration, TextResize, TextRun, TextStyle, text::TextLength,
};

mod paint;
mod text;
use text::baseline_y;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BKind {
    Frame,
    Rect,
    Text,
}

/// A layer to be, at page coordinates.
#[derive(Debug, Clone)]
pub struct BNode {
    pub kind: BKind,
    pub name: String,
    /// The DOM element it comes from (frames, images); text layers: their block.
    pub dom: Option<usize>,
    /// The layout object it comes from (frames: the element's box).
    pub layout: Option<usize>,
    pub rect: Rect,
    pub fills: Vec<Paint>,
    pub strokes: Vec<Paint>,
    pub stroke_weight: f64,
    pub stroke_style: Option<StrokeStyle>,
    pub radius: f64,
    pub effects: Vec<Effect>,
    pub opacity: f32,
    pub clips: bool,
    pub blend: Option<BlendMode>,
    pub text: Option<TextData>,
    pub children: Vec<BNode>,
    /// Chrome's paint order (siblings are drawn in this order).
    pub order: i64,
    pub auto_layout: Option<AutoLayout>,
    pub item: Option<LayoutItem>,
    /// Text: a whole paragraph (verified wrapping) rather than one line fragment.
    pub paragraph: bool,
    /// Text: its line box (where layout puts it); `rect` is nudged onto Chrome's baseline.
    pub flow: Option<Rect>,
    /// A box an inline element draws behind text (not a box of its own in layout).
    pub decoration: bool,
}

impl BNode {
    pub fn new(kind: BKind, name: impl Into<String>, rect: Rect) -> BNode {
        BNode {
            kind,
            name: name.into(),
            dom: None,
            layout: None,
            rect,
            fills: vec![],
            strokes: vec![],
            stroke_weight: 0.0,
            stroke_style: None,
            radius: 0.0,
            effects: vec![],
            opacity: 1.0,
            clips: false,
            blend: None,
            text: None,
            children: vec![],
            order: 0,
            auto_layout: None,
            item: None,
            paragraph: false,
            flow: None,
            decoration: false,
        }
    }

    /// Whether it draws anything itself (or changes how its children draw).
    pub fn paints(&self) -> bool {
        self.fills.iter().any(Paint::visible)
            || (self.stroke_weight > 0.0 && self.strokes.iter().any(Paint::visible))
            || !self.effects.is_empty()
            || self.clips
            || self.opacity < 1.0
            || self.blend.is_some()
    }

    pub fn count(&self) -> usize {
        1 + self.children.iter().map(BNode::count).sum::<usize>()
    }
}

#[derive(Debug, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextStats {
    /// Blocks of text (one per element holding text).
    pub paragraphs: usize,
    /// Blocks kept as one text layer because Skia wraps them where Chrome does.
    pub verified: usize,
    /// Multi-line blocks among `paragraphs`, and how many of those were verified.
    pub multiline: usize,
    pub multiline_verified: usize,
    /// Blocks that fell back to one layer per line fragment, by reason.
    pub fallback_wrap: usize,
    pub fallback_inline_box: usize,
    pub fallback_mixed: usize,
    pub fragments: usize,
}

#[derive(Debug, Default, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildStats {
    pub elements: usize,
    pub images: usize,
    pub svgs: usize,
    pub screenshot_crops: usize,
    pub text: TextStats,
    pub missing_images: usize,
}

pub struct Options {
    /// Keep every element's box as a frame (auto layout needs the containers); otherwise frames
    /// that draw nothing are dissolved into their parent.
    pub keep_structure: bool,
    /// Verify paragraphs with Skia (else every text block becomes line fragments).
    pub paragraphs: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { keep_structure: false, paragraphs: true }
    }
}

pub struct Builder<'a> {
    pub page: &'a Page,
    pub assets: &'a mut Assets,
    pub fonts: &'a FontResolver,
    pub opts: Options,
    pub stats: BuildStats,
    /// The screenshot of this capture, for content only pixels can show (canvas, video, iframes).
    pub shot: Option<std::path::PathBuf>,
}

const SKIP: &[&str] =
    &["HEAD", "SCRIPT", "STYLE", "META", "LINK", "TITLE", "NOSCRIPT", "TEMPLATE", "annotation", "BASE"];

fn inline_atomic(tag: &str) -> bool {
    matches!(
        tag,
        "IMG"
            | "svg"
            | "CANVAS"
            | "VIDEO"
            | "IFRAME"
            | "INPUT"
            | "SELECT"
            | "TEXTAREA"
            | "BUTTON"
            | "OBJECT"
            | "EMBED"
            | "math"
    )
}

fn is_block_container(display: &str) -> bool {
    matches!(display, "block" | "list-item" | "inline-block" | "table-cell" | "flow-root" | "table-caption")
}

fn is_flex_or_grid(display: &str) -> bool {
    matches!(display, "flex" | "inline-flex" | "grid" | "inline-grid")
}

fn visible_color(s: &str) -> Option<Color> {
    css::color(s).filter(css::is_visible)
}

impl<'a> Builder<'a> {
    pub fn new(page: &'a Page, assets: &'a mut Assets, fonts: &'a FontResolver, opts: Options) -> Builder<'a> {
        Builder { page, assets, fonts, opts, stats: BuildStats::default(), shot: None }
    }

    fn st(&self, li: usize, prop: &str) -> &'a str {
        self.page.style(li, prop)
    }

    /// Sibling paint order (CSS stacking, simplified): negative z-index, then the flow, then
    /// positioned boxes by z-index; document order within each. (The snapshot's `paintOrders`
    /// number paint layers, not boxes, so they don't order siblings.)
    pub fn order_key(&self, li: usize) -> i64 {
        let node = self.page.layouts[li].node;
        let pos = self.st(li, "position");
        let positioned = !matches!(pos, "static" | "");
        let flex_item = self.page.nodes[node]
            .parent
            .and_then(|p| self.page.nodes[p].layout)
            .is_some_and(|pl| is_flex_or_grid(self.st(pl, "display")));
        let z: Option<i64> = self.st(li, "z-index").parse().ok();
        let (bucket, z) = match z {
            Some(z) if positioned || flex_item => {
                if z < 0 {
                    (0, z)
                } else if z == 0 {
                    (2, 0)
                } else {
                    (3, z)
                }
            }
            _ if positioned => (2, 0),
            _ => (1, 0),
        };
        let z = z.clamp(-(1 << 19), (1 << 19) - 1) + (1 << 19);
        (bucket << 56) | (z << 32) | node as i64
    }

    fn tag(&self, i: usize) -> &'a str {
        &self.page.nodes[i].name
    }

    /// The whole page as one screen-sized frame (the canvas background as its fill).
    pub fn screen(&mut self) -> BNode {
        let f = &self.page.file;
        let mut root = BNode::new(BKind::Frame, "Screen", Rect::new(0.0, 0.0, f.width, f.doc_height.max(1.0)));
        root.clips = true;
        let html = self.page.html();
        let body = self.page.body();
        // CSS: the root's background paints the canvas; if it has none, the body's does.
        let bg_of = |i: Option<usize>| {
            i.and_then(|i| self.page.nodes[i].layout).and_then(|li| visible_color(self.st(li, "background-color")))
        };
        let (canvas, from) = match (bg_of(html), bg_of(body)) {
            (Some(c), _) => (c, html),
            (None, Some(c)) => (c, body),
            _ => (Color::WHITE, None),
        };
        root.fills = vec![Paint::solid(Color { a: 1.0, ..canvas })];
        if canvas.a < 1.0 {
            root.fills.insert(0, Paint::solid(Color::WHITE));
        }
        if let Some(h) = html {
            let mut kids = self.element(h);
            strip_canvas_fill(&mut kids, from);
            root.children = kids;
        }
        root.children.sort_by_key(|c| c.order);
        root
    }

    /// Layers for element `i` (several when it dissolves into its children, none when hidden).
    pub fn element(&mut self, i: usize) -> Vec<BNode> {
        let page = self.page;
        let n = &page.nodes[i];
        if n.kind != NodeType::Element || SKIP.contains(&n.name.as_str()) {
            return vec![];
        }
        let Some(li) = n.layout else {
            // `display: contents` (or a box-less wrapper): its children still have boxes.
            return self.children_of(i, None);
        };
        if self.st(li, "display") == "none" {
            return vec![];
        }
        self.stats.elements += 1;
        let b = page.layouts[li].bounds;
        let tag = n.name.as_str();
        let order = self.order_key(li);
        let hidden = matches!(self.st(li, "visibility"), "hidden" | "collapse");
        let mut node = BNode::new(BKind::Frame, layer_name(page, i), b);
        node.dom = Some(i);
        node.layout = Some(li);
        node.order = order;
        if !hidden {
            self.paint_box(li, &mut node);
        }
        match tag {
            "IMG" => {
                if !hidden {
                    self.image_fill(i, li, &mut node);
                }
                node.kind = BKind::Rect;
                return vec![node];
            }
            "svg" => {
                if !hidden {
                    self.svg_fill(i, &mut node);
                }
                node.kind = BKind::Rect;
                return vec![node];
            }
            "CANVAS" | "VIDEO" | "IFRAME" | "OBJECT" | "EMBED" => {
                if !hidden {
                    self.embed_fill(i, tag, &mut node);
                }
                node.kind = BKind::Rect;
                return vec![node];
            }
            "::marker" => {
                return self.marker(i, li).into_iter().collect();
            }
            _ => {}
        }
        let mut kids = vec![];
        if matches!(tag, "INPUT" | "TEXTAREA" | "SELECT") {
            kids.extend(self.form_value(i, li));
        } else if self.opts.paragraphs && self.is_paragraph_root(i) {
            kids.extend(self.paragraph(i, li));
        } else {
            kids.extend(self.children_of(i, Some(li)));
        }
        if hidden {
            // Children may be visible again (`visibility: visible` inside).
            kids.retain(|k| k.kind != BKind::Text || !k.name.is_empty());
        }
        kids.sort_by_key(|k| k.order);
        node.children = kids;
        let clipped_empty = node.clips && node.children.is_empty() && !node.paints_besides_clip();
        if node.children.is_empty() {
            // Empty boxes go, unless structure is kept (a zero-width Fill box is still a layer).
            let empty = (b.w <= 0.0 || b.h <= 0.0) && !self.opts.keep_structure;
            if !node.paints() || clipped_empty || empty {
                return vec![];
            }
            node.kind = BKind::Rect;
            node.clips = false;
            return vec![node];
        }
        if !self.opts.keep_structure && !node.paints() {
            return node.children;
        }
        vec![node]
    }

    /// The layers of `i`'s children: elements, and its text nodes as line fragments.
    fn children_of(&mut self, i: usize, li: Option<usize>) -> Vec<BNode> {
        let mut out = vec![];
        let kids = self.page.nodes[i].children.clone();
        for c in kids {
            match self.page.nodes[c].kind {
                NodeType::Text => {
                    if let Some(tl) = self.page.nodes[c].layout {
                        let mut frags = self.fragments(tl, li.unwrap_or(tl));
                        if frags.is_empty() {
                            continue;
                        }
                        self.stats.text.paragraphs += 1;
                        // In a flex or grid container a text run is an anonymous item of its own:
                        // one line of it is a whole (auto-width) text layer.
                        let anonymous_item = li.is_some_and(|l| is_flex_or_grid(self.st(l, "display")));
                        if anonymous_item && frags.len() == 1 {
                            let f = &mut frags[0];
                            if let (Some(t), Some(g)) = (&f.text, f.flow) {
                                let lh = css::px(self.st(tl, "line-height")).unwrap_or(g.h);
                                f.flow = Some(Rect::new(g.x, g.y - (lh - g.h) / 2.0, g.w, lh));
                                let mut t = t.clone();
                                t.line_height = Some(TextLength::Px(lh));
                                if let Some(y) = baseline_y(&t, None, g.y) {
                                    f.rect.y = y;
                                }
                                f.rect.h = lh;
                                f.text = Some(t);
                                f.paragraph = true;
                                self.stats.text.verified += 1;
                                self.stats.text.fragments -= 1;
                            }
                        } else {
                            self.stats.text.fallback_mixed += 1;
                        }
                        out.extend(frags);
                    }
                }
                NodeType::Element => out.extend(self.element(c)),
                NodeType::Other => {}
            }
        }
        out
    }
}
impl BNode {
    fn paints_besides_clip(&self) -> bool {
        self.fills.iter().any(Paint::visible)
            || (self.stroke_weight > 0.0 && self.strokes.iter().any(Paint::visible))
            || !self.effects.is_empty()
    }
}

thread_local! {
    /// (verify s, baseline s) for LENS_PROFILE.
    pub static PROF: std::cell::RefCell<(f64, f64, f64)> = const { std::cell::RefCell::new((0.0, 0.0, 0.0)) };
}

/// Remove the canvas background from the element that gave it (CSS draws it once, on the
/// canvas).
fn strip_canvas_fill(kids: &mut [BNode], from: Option<usize>) {
    let Some(from) = from else { return };
    for k in kids.iter_mut() {
        if k.dom == Some(from) {
            k.fills.retain(|p| !matches!(p, Paint::Solid { .. }));
            return;
        }
        strip_canvas_fill(&mut k.children, Some(from));
    }
}

fn text_name(s: &str) -> String {
    let s: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = s.chars().take(40).collect();
    if s.chars().count() > 40 {
        out.push('…');
    }
    out
}

/// A layer name from the element: its tag, plus its id or first meaningful class.
pub fn layer_name(page: &Page, i: usize) -> String {
    let n = &page.nodes[i];
    let tag = n.name.trim_start_matches("::").to_ascii_lowercase();
    if let Some(label) = n.attr("aria-label").filter(|l| !l.is_empty()) {
        return format!("{tag} · {}", text_name(label));
    }
    if let Some(id) = n.attr("id").filter(|l| !l.is_empty()) {
        return format!("{tag}#{id}");
    }
    tag
}
