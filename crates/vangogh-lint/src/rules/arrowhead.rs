//! An arrow tip can disappear into a shape even when the shaft passes a
//! contrast check. Test the entire head, including its stroke.
//!
//! Geometry first: a head under an exact opaque cover, on the same colour or
//! wholly outside its clip does not show. Whether any other head shows is
//! for its pixels to say: the host composes the export with and without the
//! head ([`Provider::caps`]). It shows when a fifth of its pixels change
//! clearly, beyond what renderers differ by, at 1x or 2x. It does not show
//! when under a fifth change noticeably in any renderer at every scale. In
//! between it is too faint to rely on. An end neither can judge gives no
//! finding and no evidence of a repair.
//!
//! On independent labelled sets the rule found 70–75 % of missing heads and
//! flagged no visible one (docs/notes/2026-12-17-phase4-verification.md).
//! Pixels cannot tell a head hidden on purpose from a mistake, so findings
//! are feedback for the author of a change ([`crate::AUTHOR_FEEDBACK`]).

use crate::backdrop::covers_exactly;
use crate::engine::{Issue, Rule, RuleMeta, Sink};
use crate::finding::{Category, Severity};
use crate::heuristics::{has_visible_effects, has_visible_fill, has_visible_stroke};
use crate::index::{Ctx, LintNode};
use crate::provider::CapSample;
use crate::spatial::Buckets;
use serde_json::json;
use std::collections::HashMap;
use vangogh_doc::Doc;
use vangogh_geometry::path::{PathEl, path_bounds, points_bounds};
use vangogh_geometry::{Affine, Rect, Size, Vec2};
use vangogh_schema::{
    BlendMode, Color, EndCap, LineCap, NodeId, NodeKind, Paint, RingRect, StrokeAlign, StrokeWeights, cap_path,
    stroke_ring,
};

pub const ID: &str = "structure/hidden-arrowhead";
pub struct HiddenArrowhead;

/// A head shows when this share of its pixels changes clearly.
const VISIBLE_SHARE: f64 = 0.2;

fn arrow(kind: LineCap) -> bool {
    !matches!(kind, LineCap::None | LineCap::Round | LineCap::Square)
}

/// An edit to a screen can cover or uncover a connector on the canvas.
/// Visit the page-level layers only, pruning entire screens.
pub fn page_connectors(doc: &Doc, page: NodeId) -> Vec<NodeId> {
    let mut marks = Vec::new();
    let mut stack = doc.children(page).to_vec();
    while let Some(id) = stack.pop() {
        let Some(n) = doc.get(id) else { continue };
        if n.line.is_some_and(|l| arrow(l.start_cap) || arrow(l.end_cap))
            || n.vector.as_ref().is_some_and(|v| v.vertices.iter().any(|p| p.cap.is_some_and(arrow)))
        {
            marks.push(id);
        }
        if n.kind.is_container() && !doc.is_screen(id) {
            stack.extend(doc.children(id));
        }
    }
    marks
}

struct Head {
    layer: usize,
    vertex: usize,
    area: Rect,
    /// Last other paint touching this area, even if we can't interpret it.
    top: Option<Hit>,
}

/// Frames draw their stroke after their children. The stroke, or even a
/// partial stroke, obscures every earlier paint in that subtree.
#[derive(Clone, Copy, PartialEq)]
enum Face {
    Body,
    Border,
    PartialBorder,
}

struct Hit {
    layer: usize,
    face: Face,
    cover: Coverage,
}

impl Hit {
    fn above(&self, cx: &Ctx, layer: usize) -> bool {
        if self.face == Face::Body { self.layer > layer } else { cx.node(self.layer).end > layer }
    }
}

fn root(n: &LintNode) -> usize {
    n.screen.unwrap_or(n.page)
}

/// Its export draws the layer: it and every ancestor up to the export root
/// are visible and not fully transparent. A connector that is not drawn at
/// all has no head to lose.
fn drawn(cx: &Ctx, i: usize) -> bool {
    let root = root(cx.node(i));
    std::iter::successors(Some(i), |&j| cx.node(j).parent.filter(|&p| p >= root))
        .all(|j| cx.node(j).node.visible && cx.node(j).node.opacity > 0.)
}

/// The renderer draws open caps with round joins and round ends, always
/// undashed. Filled caps can project forward from the actual endpoint.
fn footprint(n: &LintNode, cap: EndCap) -> Option<Rect> {
    let (mut els, filled) = cap_path(cap.kind, n.node.stroke_weight)?;
    let t = n.world.mul(&cap.transform);
    for el in &mut els {
        match el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) => *p = t.apply(*p),
            PathEl::CubicTo(a, b, c) => (*a, *b, *c) = (t.apply(*a), t.apply(*b), t.apply(*c)),
            PathEl::Close => {}
        }
    }
    let mut r = path_bounds(&els)?;
    if !filled {
        let radius = n.node.stroke_weight.max(0.01) / 2.;
        let x = radius * t.a.hypot(t.c);
        let y = radius * t.b.hypot(t.d);
        r = Rect::new(r.x - x, r.y - y, r.w + 2. * x, r.h + 2. * y);
    }
    Some(r)
}

/// Only constant opaque colors. Even very similar colors can be intentional.
fn opaque(p: &Paint) -> Option<Color> {
    if p.opacity() != 1. {
        return None;
    }
    let color = match p {
        Paint::Solid { color, .. } => *color,
        Paint::Gradient { stops, .. } if stops.len() >= 2 && stops.iter().all(|s| s.color == stops[0].color) => {
            stops[0].color
        }
        _ => return None,
    };
    (color.a == 1.).then_some(color)
}

fn corners(r: Rect) -> [Vec2; 4] {
    [Vec2::new(r.x, r.y), Vec2::new(r.right(), r.y), Vec2::new(r.right(), r.bottom()), Vec2::new(r.x, r.bottom())]
}

#[derive(Clone, Copy)]
enum Coverage {
    /// The nearest layer applying opacity to a whole group, if any.
    Full(Option<usize>),
    Empty(usize),
    Unknown,
}

/// A layer paints through all its ancestors and through masks on any of
/// those ancestors. A disjoint simple mask or clip removes the whole mark.
fn coverage(cx: &Ctx, root: usize, i: usize, area: Rect) -> Coverage {
    let quad = corners(area);
    let mut full = true;
    let mut group = None;
    let mut clipped = None;
    let mut effects = false;
    for at in std::iter::successors(Some(i), |&j| cx.node(j).parent.filter(|&p| p >= root)) {
        let n = cx.node(at);
        if !n.node.visible
            || n.node.opacity <= 0.
            || (at != root && n.node.mask.is_some())
            || (at != i && n.node.kind == NodeKind::BooleanOp)
        {
            return Coverage::Unknown;
        }
        if n.node.opacity < 1. {
            group.get_or_insert(at);
        }
        // A shadow or blur can extend the mark back through a clip.
        if at != i && n.node.kind.is_frame_like() && n.node.clips_content {
            if !effects && !n.bounds.intersects(&area) {
                clipped = Some(at);
            }
            full &= covers_exactly(n, &quad);
        }
        effects |= has_visible_effects(n.node);
        if effects || n.node.blend_mode.is_some_and(|mode| mode != BlendMode::Normal) {
            full = false;
        }
        if at != root
            && let Some(mask) = cx.underlay().mask(at)
        {
            let m = cx.node(mask);
            if !effects
                && matches!(m.node.kind, NodeKind::Rectangle | NodeKind::Ellipse)
                && !has_visible_effects(m.node)
                && !has_visible_stroke(m.node)
                && !m.bounds.intersects(&area)
            {
                clipped = Some(mask);
            }
            full = false;
        }
    }
    if let Some(mask) = clipped {
        Coverage::Empty(mask)
    } else if full {
        Coverage::Full(group)
    } else {
        Coverage::Unknown
    }
}

fn filled(n: &vangogh_schema::Node) -> bool {
    has_visible_fill(n)
        || n.vector.as_ref().is_some_and(|v| {
            v.regions.iter().any(|r| r.fills.as_ref().is_some_and(|paints| paints.iter().any(Paint::is_drawn)))
        })
}

/// A conservative bound is enough to disqualify a backdrop. The format
/// also permits text and shadows to paint outside a layer's own box.
fn paint_extent(cx: &Ctx, n: &LintNode, reach: Rect) -> Option<Rect> {
    let node = n.node;
    let mut r = n.bounds;
    if has_visible_effects(node) {
        r = cx.provider.painted_bounds(cx.doc, node).unwrap_or(reach);
    } else if node.kind == NodeKind::Text {
        match cx.rendered_text(n.id()) {
            Some(text) => {
                if let Some(b) = text.bounds {
                    let glyphs = n.world.mul(&Affine::translate(b.x, b.y)).bounds_of(Size::new(b.w, b.h));
                    r = r.union(&glyphs);
                }
            }
            None => r = reach,
        }
    } else if matches!(node.kind, NodeKind::Group | NodeKind::Slice) || !(filled(node) || has_visible_stroke(node)) {
        return None;
    }
    if has_visible_stroke(node) {
        // The renderer limits miters to four times the half-width.
        // An outside stroke uses twice the authored width before clipping.
        let pad = match node.kind {
            // A single straight shaft has no joins.
            NodeKind::Line => node.stroke_weight.max(0.01) / 2.,
            k if k.is_rect_like() => {
                node.stroke_style.as_ref().and_then(|s| s.weights).map_or(node.stroke_weight, |w| w.max())
            }
            _ => node.stroke_weight * 4.,
        };
        let x = pad * (n.world.a.abs() + n.world.c.abs());
        let y = pad * (n.world.b.abs() + n.world.d.abs());
        r = Rect::new(r.x - x, r.y - y, r.w + 2. * x, r.h + 2. * y);
        // The cap can be wider than a thin line's entire layout box.
        for cap in node.end_caps() {
            if let Some(head) = footprint(n, cap) {
                r = r.union(&head);
            }
        }
    }
    (r.w > 0. && r.h > 0. && reach.intersects(&r)).then_some(r)
}

/// Index the heads under their export roots. A screen snapshot paints
/// that subtree in world space, without any sibling or enclosing section.
/// A page-level connector sees the whole page, including its screens.
fn find_paint(cx: &Ctx, heads: &mut [Head]) {
    let mut buckets = Buckets::default();
    let mut reach = HashMap::<usize, Rect>::new();
    for (k, h) in heads.iter().enumerate() {
        let root = root(cx.node(h.layer));
        reach.entry(root).and_modify(|r| *r = r.union(&h.area)).or_insert(h.area);
        buckets.insert(root, k, &h.area);
    }
    for (root, r) in reach {
        let mut skip_until = root;
        for i in root..cx.node(root).end {
            let n = cx.node(i);
            if i < skip_until || !n.node.kind.is_scene() {
                continue;
            }
            if !n.node.visible
                || (i != root && n.node.mask.is_some())
                || (n.node.opacity <= 0. && !has_visible_effects(n.node))
            {
                skip_until = n.end;
                continue;
            }
            if n.node.kind == NodeKind::BooleanOp {
                skip_until = n.end;
            }
            let Some(bounds) = paint_extent(cx, n, r) else { continue };
            for k in buckets.candidates(root, usize::MAX, &bounds) {
                let h = &mut heads[k];
                if i == h.layer || !bounds.intersects(&h.area) || h.top.as_ref().is_some_and(|hit| hit.above(cx, i)) {
                    continue;
                }
                let cover = coverage(cx, root, i, h.area);
                if matches!(cover, Coverage::Empty(_)) {
                    continue;
                }
                let face = face(n, h.area);
                if face == Face::Body
                    && (n.node.kind.is_rect_like() || n.node.kind == NodeKind::Section)
                    && !(has_visible_fill(n.node) || has_visible_effects(n.node))
                {
                    continue;
                }
                h.top = Some(Hit { layer: i, face, cover });
            }
        }
    }
}

/// Only certify a solid rectangular edge, away from rounded or dashed gaps.
fn face(n: &LintNode, area: Rect) -> Face {
    let node = n.node;
    if !(node.kind.is_rect_like() || node.kind == NodeKind::Section) || !has_visible_stroke(node) {
        return Face::Body;
    }
    let Some(inv) = n.world.invert() else { return Face::PartialBorder };
    let Some(local) = points_bounds(&corners(area).map(|p| inv.apply(p))) else { return Face::PartialBorder };
    let style = node.stroke_style.as_ref();
    let align = style.and_then(|s| s.align).unwrap_or(StrokeAlign::Inside);
    let w = node.stroke_weight;
    let weights = style.and_then(|s| s.weights).filter(|_| node.kind.is_rect_like()).unwrap_or(StrokeWeights {
        top: w,
        right: w,
        bottom: w,
        left: w,
    });
    let (outer, inner) = stroke_ring(node.size, node.corner_radius, weights, align);
    let rect = |r: RingRect| Rect::new(r.x, r.y, r.w, r.h);
    if inner.is_some_and(|r| rect(r).inflate(-node.corner_radius).contains_rect(&local))
        || !rect(outer).intersects(&local)
    {
        return Face::Body;
    }
    if node.corner_radius == 0.
        && style.is_none_or(|s| s.dashes.is_empty())
        && Rect::new(0., 0., node.size.w, node.size.h).contains_rect(&local)
        && inner.is_none_or(|r| !rect(r).intersects(&local))
    {
        Face::Border
    } else {
        Face::PartialBorder
    }
}

enum Evidence {
    Hidden(&'static str, usize),
    Unknown,
}

/// What the composed image shows of a head. A share is of its pixels that
/// change clearly, at the first scale sampled.
#[derive(Clone, Copy, PartialEq)]
enum Rendered {
    Shown,
    Hidden(f64),
    Faint(f64),
}

/// Composed evidence for the heads geometry could not judge, at 1x and, for
/// a head 1x does not show, at 2x.
fn rendered(cx: &Ctx, ends: &[(NodeId, usize)]) -> Vec<Option<Rendered>> {
    let judge = |s: Option<CapSample>| {
        s.map(|s| {
            let share = |pixels: u32| f64::from(pixels) / f64::from(s.footprint.max(1));
            match (share(s.visible), share(s.visible + s.faint)) {
                (clear, _) if clear >= VISIBLE_SHARE => Rendered::Shown,
                (clear, any) if any < VISIBLE_SHARE => Rendered::Hidden(clear),
                (clear, _) => Rendered::Faint(clear),
            }
        })
    };
    let one: Vec<_> = cx.provider.caps(cx.doc, ends, 1.).into_iter().map(judge).collect();
    // A thin or partly covered head can show only at higher density.
    let unsettled: Vec<usize> = (0..ends.len()).filter(|&i| one[i] != Some(Rendered::Shown)).collect();
    let picked: Vec<_> = unsettled.iter().map(|&i| ends[i]).collect();
    let mut two = vec![None; ends.len()];
    for (i, sample) in unsettled.into_iter().zip(cx.provider.caps(cx.doc, &picked, 2.)) {
        two[i] = judge(sample);
    }
    one.into_iter()
        .zip(two)
        .map(|(one, two)| {
            let mut scales = [one, two].into_iter().flatten();
            Some(match one.or(two)? {
                _ if scales.clone().any(|r| r == Rendered::Shown) => Rendered::Shown,
                // Hidden only when no renderer could show it at any scale.
                Rendered::Hidden(share) | Rendered::Faint(share)
                    if !scales.all(|r| matches!(r, Rendered::Hidden(_))) =>
                {
                    Rendered::Faint(share)
                }
                first => first,
            })
        })
        .collect()
}

fn evidence(cx: &Ctx, h: &Head) -> Evidence {
    let n = cx.node(h.layer);
    let group = match coverage(cx, root(n), h.layer, h.area) {
        Coverage::Empty(id) => {
            let reason = if cx.node(id).node.mask.is_some() { "mask" } else { "clip" };
            return Evidence::Hidden(reason, id);
        }
        Coverage::Unknown => return Evidence::Unknown,
        Coverage::Full(group) => group,
    };
    let Some(hit) = &h.top else { return Evidence::Unknown };
    let next = cx.node(hit.layer);
    // An enclosing opacity fades the composite, not the layers in it.
    if !matches!(hit.cover, Coverage::Full(g) if group == g) {
        return Evidence::Unknown;
    }
    let paint = match hit.face {
        Face::Border => &next.node.strokes,
        Face::Body
            if covers_exactly(next, &corners(h.area))
                && !(next.node.kind == NodeKind::Ellipse && has_visible_stroke(next.node)) =>
        {
            &next.node.fills
        }
        _ => return Evidence::Unknown,
    };
    let Some(fill) = paint.iter().rfind(|p| p.is_drawn()).and_then(opaque) else { return Evidence::Unknown };
    if hit.above(cx, h.layer) {
        return Evidence::Hidden(if hit.face == Face::Border { "border" } else { "covered" }, hit.layer);
    }
    if n.node.kind == NodeKind::Vector && filled(n.node) {
        return Evidence::Unknown;
    }
    // Stacked strokes can leave a differently colored antialiased fringe.
    let mut strokes = n.node.strokes.iter().filter(|p| p.is_drawn());
    let Some(ink) = strokes.next().and_then(opaque) else { return Evidence::Unknown };
    if strokes.next().is_some() {
        return Evidence::Unknown;
    }
    if ink == fill {
        return Evidence::Hidden("samePaint", hit.layer);
    }
    // Whether a different colour shows, in every renderer, is for the
    // composed pixels to say.
    Evidence::Unknown
}

impl Rule for HiddenArrowhead {
    fn meta(&self) -> RuleMeta {
        RuleMeta {
            id: ID,
            title: "Hidden arrowhead",
            description: "Checks whether each arrowhead shows in the rendered design: clipped, covered, masked, faded or painted in its backdrop's color. Only the author of a change sees it, and may leave a head hidden on purpose, such as one replaced by a custom marker.",
            severity: Severity::Warning,
            category: Category::Structure,
        }
    }
    fn check(&self, cx: &Ctx, out: &mut Sink) {
        let mut heads = Vec::new();
        for (layer, n) in cx.nodes().iter().enumerate() {
            if !n.in_scope
                || !matches!(n.node.kind, NodeKind::Line | NodeKind::Vector)
                || !has_visible_stroke(n.node)
                || !drawn(cx, layer)
            {
                continue;
            }
            for cap in n.node.end_caps() {
                if !arrow(cap.kind) {
                    continue;
                }
                if let Some(area) = footprint(n, cap) {
                    heads.push(Head { layer, vertex: cap.vertex, area, top: None });
                }
            }
        }
        if heads.is_empty() {
            return;
        }
        find_paint(cx, &mut heads);
        let found: Vec<_> = heads.iter().map(|h| evidence(cx, h)).collect();
        let unknown: Vec<usize> = (0..heads.len()).filter(|&i| matches!(found[i], Evidence::Unknown)).collect();
        let ends: Vec<_> = unknown.iter().map(|&i| (cx.node(heads[i].layer).id(), heads[i].vertex)).collect();
        let mut composed: HashMap<usize, Rendered> = HashMap::new();
        if !ends.is_empty() {
            composed = unknown.into_iter().zip(rendered(cx, &ends)).filter_map(|(i, r)| Some((i, r?))).collect();
        }
        for (i, (h, found)) in heads.into_iter().zip(found).enumerate() {
            let n = cx.node(h.layer);
            let endpoint = || {
                if n.node.kind == NodeKind::Line {
                    if h.vertex == 0 { "start".to_owned() } else { "end".to_owned() }
                } else {
                    format!("vertex {}", h.vertex)
                }
            };
            let what = |endpoint: &str| {
                if n.node.kind == NodeKind::Line {
                    format!("{endpoint} arrowhead")
                } else {
                    format!("arrowhead at {endpoint}")
                }
            };
            let (reason, source) = match (found, composed.get(&i)) {
                (Evidence::Unknown, Some(Rendered::Shown) | None) => continue,
                (Evidence::Unknown, Some(&rendered @ (Rendered::Hidden(share) | Rendered::Faint(share)))) => {
                    let endpoint = endpoint();
                    let shown = (share * 100.).round();
                    let faint = matches!(rendered, Rendered::Faint(_));
                    let message = if faint {
                        format!(
                            "The {} is too faint to rely on: {shown}% of its pixels clearly change when it is \
                             drawn, and renderers can disagree at this contrast. Raise its contrast with what is \
                             behind it. If it is faint on purpose, leave it.",
                            what(&endpoint)
                        )
                    } else {
                        format!(
                            "The {} does not show in the rendered design: {shown}% of its pixels visibly change \
                             when it is drawn. Check what covers, clips, masks, fades or matches it. If it is \
                             hidden on purpose, leave it.",
                            what(&endpoint)
                        )
                    };
                    let reason = if faint { "faint" } else { "rendered" };
                    out.push(Issue::new(
                        n.id(),
                        message,
                        json!({"endpoint": endpoint, "reason": reason, "visibleShare": share}),
                    ));
                    continue;
                }
                (Evidence::Hidden(reason, source), _) => (reason, source),
            };
            let endpoint = endpoint();
            let what = what(&endpoint);
            let layer = cx.node(source).id();
            let why = match reason {
                "border" => "is completely covered by the border of",
                "covered" => "is completely covered by",
                "samePaint" => "blends completely into the matching paint on",
                "mask" => "is entirely outside the mask on",
                _ => "is entirely outside the clip on",
            };
            out.push(Issue::new(
                n.id(),
                format!(
                    "The {what} {why} {layer}. Inspect the two layers together. If it is hidden on purpose, leave it."
                ),
                json!({"endpoint":endpoint,"reason":reason,"paintLayer":layer}),
            ));
        }
    }
}
