//! What is drawn under a layer: the composited background a text, separator or button is seen
//! against, built from the fills of the layers painted before it.
//!
//! Two answers, from cheap to thorough:
//! - **Uniform**: every layer under the box that shows through covers the whole box with solid
//!   fills, so the background is one exact color (stacked fills blended by fill and layer
//!   opacity, down to the page).
//! - **Mixed**: the box straddles layers (a card under part of it), or sits on a gradient. The
//!   background is then sampled on a grid inside the box, each sample composited exactly at its
//!   point (gradients evaluated the way the renderer draws them).
//!
//! Images, blend modes and filled shapes whose outline isn't a box or an ellipse (vectors,
//! boolean groups, polygons, stars) are never guessed: they make the background [`Unknown`].
//!
//! Group opacity composites the group as a whole, as the renderer does: a text on a card inside
//! a faded frame is drawn on the card at full strength, and the result is faded over what lies
//! outside the frame. So each backdrop is stacked at its level (the deepest ancestor of the layer
//! it shares), and what a layer's own paint shows as is a [`Seen`].
//!
//! Inside a main component the background is the main's own: only the main and its layers are
//! stacked, never what happens to lie under it on the canvas (the page, a frame it was drawn
//! in), because that is not where it is used. Where the main is see-through behind a layer the
//! background is decided by each instance's placement, so it is [`Unknown::SeeThroughMain`];
//! instances are layers like any other and are composited over what is really under them.

use crate::color::Rgb;
use crate::heuristics::{has_visible_effects, has_visible_stroke};
use crate::index::{Ctx, LintNode};
use crate::spatial::Buckets;
use std::collections::HashMap;
use vangogh_geometry::{Rect, Size, Vec2};
use vangogh_schema::{BlendMode, ColorStop, GradientKind, MaskType, NodeKind, Paint};

/// Why a background (or a text color) can't be computed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Unknown {
    Gradient,
    Image,
    BlendMode,
    Mask,
    /// A filled vector, boolean group, polygon or star: its outline isn't hit-tested.
    Shape,
    /// Inside a main component that doesn't fully cover the layer with solid fills.
    SeeThroughMain,
}

impl Unknown {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Unknown::Gradient => "gradient",
            Unknown::Image => "image",
            Unknown::BlendMode => "blendMode",
            Unknown::Mask => "mask",
            Unknown::Shape => "shape",
            Unknown::SeeThroughMain => "seeThroughMain",
        }
    }

    pub(crate) fn phrase(self) -> &'static str {
        match self {
            Unknown::Gradient => "a gradient",
            Unknown::Image => "an image",
            Unknown::BlendMode => "a layer with a blend mode",
            Unknown::Mask => "a masked area",
            Unknown::Shape => "a filled shape",
            Unknown::SeeThroughMain => "a see-through part of its main component",
        }
    }
}

/// Spatial buckets of the layers that can be a backdrop (filled frames, sections, rectangles and
/// ellipses, and the filled shapes that make a background [`Unknown::Shape`]),
/// so finding what is under a box is O(layers near it) instead of O(n). Built once per run
/// ([`Ctx::underlay`]) over the area the in-scope layers occupy.
pub(crate) struct Underlay {
    buckets: Buckets,
    /// Masked siblings and the visible mask that starts each block, in paint order.
    masks: HashMap<usize, usize>,
}

impl Underlay {
    pub(crate) fn build(cx: &Ctx) -> Underlay {
        // Only backdrops that can be under an in-scope layer matter (keeps scoped runs cheap).
        let mut reach: HashMap<usize, Rect> = HashMap::new();
        for n in cx.nodes().iter().filter(|n| n.in_scope && n.visible && n.node.kind.is_scene()) {
            reach.entry(n.page).and_modify(|r| *r = r.union(&n.bounds)).or_insert(n.bounds);
        }
        let mut u = Underlay { buckets: Buckets::default(), masks: HashMap::new() };
        // A boolean group's operands are drawn as its one shape, with its paints.
        let mut skip_until = 0;
        for (i, n) in cx.nodes().iter().enumerate() {
            let k = n.node.kind;
            // Index sibling masks using their local visibility. A screen
            // export can omit an enclosing section, even a hidden one.
            if n.node.visible
                && n.node.mask.is_some()
                && let Some(parent) = n.parent
            {
                skip_until = skip_until.max(n.end);
                u.masks.insert(i, i);
                let mut next = n.end;
                while next < cx.node(parent).end {
                    let sibling = cx.node(next);
                    if sibling.node.visible && sibling.node.mask.is_some() {
                        break;
                    }
                    u.masks.insert(next, i);
                    next = sibling.end;
                }
            }
            if i < skip_until {
                continue;
            }
            if k == NodeKind::BooleanOp {
                skip_until = n.end;
            }
            if !(box_like(k) || is_shape(k))
                || !n.visible
                || n.opacity <= 0.0
                || !n.node.fills.iter().any(Paint::is_drawn)
            {
                continue;
            }
            let r = n.clip_rect.map_or(n.bounds, |c| c.intersection(&n.bounds));
            if !reach.get(&n.page).is_some_and(|area| area.intersects(&r)) {
                continue;
            }
            if r.w > 0.0 && r.h > 0.0 {
                u.buckets.insert(n.page, i, &r);
            }
        }
        u
    }

    pub(crate) fn mask(&self, i: usize) -> Option<usize> {
        self.masks.get(&i).copied()
    }

    /// Only report a numeric contrast when the entire sample box passes through every
    /// enclosing mask unchanged. Complex or partial coverage needs a visual check.
    fn check_masks(&self, cx: &Ctx, mut i: usize, quad: &[Vec2; 4]) -> Result<(), (Unknown, usize)> {
        if self.masks.is_empty() {
            return Ok(());
        }
        loop {
            if let Some(&mask) = self.masks.get(&i)
                && (i == mask || !mask_covers(cx.node(mask), quad))
            {
                return Err((Unknown::Mask, mask));
            }
            let Some(parent) = cx.node(i).parent else { return Ok(()) };
            i = parent;
        }
    }

    /// Backdrop candidates drawn before entry `before` whose (clipped) bounds overlap `area` by
    /// more than a hair, topmost first.
    fn overlapping(&self, cx: &Ctx, page: usize, before: usize, area: &Rect) -> Vec<usize> {
        let mut out = self.buckets.candidates(page, before, area);
        out.retain(|c| {
            let n = cx.node(*c);
            let r = n.clip_rect.map_or(n.bounds, |cl| cl.intersection(&n.bounds));
            overlaps(area.x, area.right(), r.x, r.right()) && overlaps(area.y, area.bottom(), r.y, r.bottom())
        });
        out
    }
}

/// Kinds whose outline [`inside`] knows: boxes (rounded) and ellipses.
fn box_like(k: NodeKind) -> bool {
    k.is_frame_like() || matches!(k, NodeKind::Rectangle | NodeKind::Ellipse | NodeKind::Section)
}

/// Filled kinds drawn as an arbitrary outline: a backdrop that can't be computed.
fn is_shape(k: NodeKind) -> bool {
    matches!(k, NodeKind::Vector | NodeKind::BooleanOp | NodeKind::Polygon | NodeKind::Star)
}

/// Range `b` overlaps range `a` by more than a hair (or contains it, when `a` is a hairline).
fn overlaps(a0: f64, a1: f64, b0: f64, b1: f64) -> bool {
    const HAIR: f64 = 0.5;
    if a1 - a0 > 2.0 * HAIR { a1.min(b1) - a0.max(b0) > HAIR } else { b0 <= a0 + HAIR && b1 >= a1 - HAIR }
}

/// Point `p` (page space) lies inside `c`'s shape (rounded corners, ellipses, rotation) and its
/// clipping, within `eps` px.
fn inside(c: &LintNode, inv: &vangogh_geometry::Affine, p: Vec2, eps: f64) -> bool {
    if let Some(clip) = c.clip_rect
        && !clip.inflate(eps).contains(p)
    {
        return false;
    }
    let (w, h) = (c.node.size.w, c.node.size.h);
    if w <= 0.0 || h <= 0.0 {
        return false;
    }
    let q = inv.apply(p);
    match c.node.kind {
        NodeKind::Ellipse => {
            let (rx, ry) = (w / 2.0 + eps, h / 2.0 + eps);
            let (dx, dy) = ((q.x - w / 2.0) / rx, (q.y - h / 2.0) / ry);
            dx * dx + dy * dy <= 1.0
        }
        _ => {
            if q.x < -eps || q.y < -eps || q.x > w + eps || q.y > h + eps {
                return false;
            }
            let r = c.node.corner_radius.min(w / 2.0).min(h / 2.0);
            if r <= 0.0 {
                return true;
            }
            let dx = (r - q.x).max(q.x - (w - r)).max(0.0);
            let dy = (r - q.y).max(q.y - (h - r)).max(0.0);
            dx == 0.0 || dy == 0.0 || dx * dx + dy * dy <= (r + eps) * (r + eps)
        }
    }
}

/// Conservative coverage for occlusion. Clipping ancestors are checked
/// individually by the caller. Allow only transform roundoff at the edge.
pub(crate) fn covers_exactly(c: &LintNode, quad: &[Vec2; 4]) -> bool {
    box_like(c.node.kind)
        && c.node.arc.is_none()
        && c.node.corner_smoothing.unwrap_or_default() == 0.
        && c.world.invert().is_some_and(|inv| quad.iter().all(|p| inside(c, &inv, *p, 1e-9)))
}

/// Every corner of `quad` (page space) lies inside `c`'s shape and clipping.
fn covers(c: &LintNode, quad: &[Vec2; 4]) -> bool {
    const EPS: f64 = 0.5;
    let Some(inv) = c.world.invert() else { return false };
    quad.iter().all(|p| inside(c, &inv, *p, EPS))
}

fn mask_covers(mask: &LintNode, quad: &[Vec2; 4]) -> bool {
    let n = mask.node;
    if !matches!(n.kind, NodeKind::Rectangle | NodeKind::Ellipse)
        || n.arc.is_some()
        || n.corner_smoothing.unwrap_or_default() > 0.0
        || !covers(mask, quad)
    {
        return false;
    }
    if n.mask == Some(MaskType::Vector) {
        return true;
    }
    let Ok(Some((color, alpha))) = stack(&n.fills) else { return false };
    n.opacity == 1.0
        && !has_visible_effects(n)
        && alpha == 1.0
        && (n.mask == Some(MaskType::Alpha) || (color == Rgb::WHITE && !has_visible_stroke(n)))
}

/// The color and alpha of a gradient at local point `q` of a layer of `size`, as the renderer
/// draws it (`vangogh_render::paint::gradient_shader`): stops interpolated unpremultiplied, clamped
/// at the ends.
pub(crate) fn gradient_at(
    kind: GradientKind,
    stops: &[ColorStop],
    handles: &[Vec2],
    size: Size,
    q: Vec2,
) -> (Rgb, f64) {
    let at = |i: usize, fx: f64, fy: f64| {
        let h = handles.get(i).copied().unwrap_or(Vec2::new(fx, fy));
        Vec2::new(h.x * size.w, h.y * size.h)
    };
    let (c, e, w) = (at(0, 0.5, 0.5), at(1, 1.0, 0.5), at(2, 0.5, 1.0));
    let (u, v, d) = (e - c, w - c, q - c);
    // `d` in the (u, v) basis: unit space of radial, angular and diamond gradients.
    let unit = || {
        let det = u.x * v.y - u.y * v.x;
        if det.abs() < 1e-12 {
            return (0.0, 0.0);
        }
        ((d.x * v.y - d.y * v.x) / det, (u.x * d.y - u.y * d.x) / det)
    };
    let t = match kind {
        GradientKind::Linear => {
            let len2 = u.x * u.x + u.y * u.y;
            if len2 < 1e-12 { 0.0 } else { (d.x * u.x + d.y * u.y) / len2 }
        }
        GradientKind::Radial => {
            let (a, b) = unit();
            (a * a + b * b).sqrt()
        }
        GradientKind::Angular => {
            let (a, b) = unit();
            b.atan2(a).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU
        }
        GradientKind::Diamond => {
            let (a, b) = unit();
            a.abs() + b.abs()
        }
    };
    let mut sorted: Vec<&ColorStop> = stops.iter().collect();
    sorted.sort_by(|a, b| a.position.total_cmp(&b.position));
    let t = t.clamp(0.0, 1.0);
    let rgba = |s: &ColorStop| (Rgb::of(s.color), s.color.a as f64);
    let Some(first) = sorted.first() else { return (Rgb::BLACK, 0.0) };
    if t <= first.position as f64 {
        return rgba(first);
    }
    for pair in sorted.windows(2) {
        let (p0, p1) = (pair[0].position as f64, pair[1].position as f64);
        if t <= p1 {
            let k = if p1 - p0 < 1e-9 { 1.0 } else { (t - p0) / (p1 - p0) };
            let ((c0, a0), (c1, a1)) = (rgba(pair[0]), rgba(pair[1]));
            let mix = |x: f64, y: f64| x + (y - x) * k;
            return (Rgb::new(mix(c0.r, c1.r), mix(c0.g, c1.g), mix(c0.b, c1.b)), mix(a0, a1));
        }
    }
    rgba(sorted[sorted.len() - 1])
}

/// The background under a layer, and how the layer's own paint shows on it: through the opacity
/// of the groups (ancestors) it is drawn in. A paint of color `c` at alpha `a` (its paint alpha
/// times the layer's own opacity) shows as `a·(through·c + (1 − through)·outside) + (1 − a)·bg`,
/// where `through` is the product of the ancestors' opacities and `outside` what an opaque paint
/// fades toward (what lies outside the faded groups).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Seen {
    pub bg: Rgb,
    through: f64,
    outside: Rgb,
}

impl Seen {
    /// The color a paint of `c` at alpha `a` shows as.
    pub(crate) fn show(&self, c: Rgb, a: f64) -> Rgb {
        let (alpha, under) = self.paint(a);
        c.over(alpha, under)
    }

    /// A paint at alpha `a` as one alpha over one color: it shows as `c.over(alpha, under)` for
    /// every `c` (what a fix that recolors it searches).
    pub(crate) fn paint(&self, a: f64) -> (f64, Rgb) {
        let a = a.clamp(0.0, 1.0);
        let alpha = a * self.through;
        if 1.0 - alpha < 1e-12 {
            return (alpha, self.bg);
        }
        let w = a * (1.0 - self.through);
        let mix = |o: f64, b: f64| (w * o + (1.0 - a) * b) / (1.0 - alpha);
        (
            alpha,
            Rgb::new(mix(self.outside.r, self.bg.r), mix(self.outside.g, self.bg.g), mix(self.outside.b, self.bg.b)),
        )
    }
}

/// One sampled point of a mixed background.
#[derive(Debug, Clone)]
pub(crate) struct Sample {
    pub seen: Seen,
    /// Entries whose fills show at this point (top first).
    pub layers: Vec<usize>,
}

/// The background under a layer.
#[derive(Debug, Clone)]
pub(crate) enum Ground {
    /// One exact color everywhere under the box; `layers` made it (top first).
    Uniform { seen: Seen, layers: Vec<usize> },
    /// Varies across the box: samples on a grid inside it (row by row).
    Mixed(Vec<Sample>),
}

impl Ground {
    /// Every layer that contributes to the background (top first within a sample, deduplicated).
    pub(crate) fn layers(&self) -> Vec<usize> {
        let mut out: Vec<usize> = match self {
            Ground::Uniform { layers, .. } => layers.clone(),
            Ground::Mixed(samples) => samples.iter().flat_map(|s| s.layers.iter().copied()).collect(),
        };
        out.sort_unstable_by(|a, b| b.cmp(a));
        out.dedup();
        out
    }
}

/// Solid paints stacked bottom to top as one color + alpha; `None` when nothing shows.
pub(crate) fn stack(paints: &[Paint]) -> Result<Option<(Rgb, f64)>, Unknown> {
    let mut acc: Option<(Rgb, f64)> = None;
    for p in paints.iter().filter(|p| p.is_drawn()) {
        let (c2, a2) = match p {
            Paint::Solid { color, opacity, .. } => (Rgb::of(*color), (color.a * opacity) as f64),
            Paint::Gradient { .. } => return Err(Unknown::Gradient),
            Paint::Image { .. } => return Err(Unknown::Image),
        };
        acc = Some(match acc {
            None => (c2, a2),
            Some((c1, a1)) => {
                let a = a2 + a1 * (1.0 - a2);
                let mix = |x2: f64, x1: f64| if a > 0.0 { (x2 * a2 + x1 * a1 * (1.0 - a2)) / a } else { 0.0 };
                (Rgb::new(mix(c2.r, c1.r), mix(c2.g, c1.g), mix(c2.b, c1.b)), a)
            }
        });
    }
    Ok(acc)
}

fn page_color(cx: &Ctx, page: usize) -> Rgb {
    let page = cx.node(page).node;
    page.page.as_ref().and_then(|p| p.background).map_or(Rgb::WHITE, |b| Rgb::of(b).over(b.a as f64, Rgb::WHITE))
}

/// Less than this much of the backdrop showing through counts as opaque.
const OPAQUE: f64 = 1e-4;

/// The groups entry `i` is drawn in: its ancestors from the page down, with their own opacities.
struct Chain {
    nodes: Vec<usize>,
    opacity: Vec<f64>,
}

impl Chain {
    fn of(cx: &Ctx, i: usize) -> Chain {
        let mut nodes = vec![];
        let mut at = cx.node(i).parent;
        while let Some(p) = at {
            nodes.push(p);
            at = cx.node(p).parent;
        }
        nodes.reverse();
        let opacity = nodes.iter().map(|n| cx.node(*n).node.opacity as f64).collect();
        Chain { nodes, opacity }
    }

    /// The level of backdrop `c` (the deepest ancestor it shares with the layer) and the factor
    /// its paints are drawn with inside that group: its own opacity and its ancestors' below the
    /// group (1 for the group's own fills).
    fn place(&self, cx: &Ctx, c: usize) -> (usize, f64) {
        let k = (0..self.nodes.len()).rev().find(|&k| (self.nodes[k]..cx.node(self.nodes[k]).end).contains(&c));
        let k = k.unwrap_or(0);
        let mut f = 1.0;
        let mut at = Some(c);
        while let Some(e) = at.filter(|e| *e != self.nodes[k]) {
            f *= cx.node(e).node.opacity as f64;
            at = cx.node(e).parent;
        }
        (k, f)
    }
}

/// Backdrop paints found top down, each at its level of the [`Chain`].
struct Stack<'c> {
    chain: &'c Chain,
    /// (level, color, alpha within its group, entry), top first.
    paints: Vec<(usize, Rgb, f64, usize)>,
}

impl<'c> Stack<'c> {
    fn new(chain: &'c Chain) -> Stack<'c> {
        Stack { chain, paints: vec![] }
    }

    /// How much of something drawn at `level`, below every paint stacked so far, still shows.
    fn transmittance(&self, level: usize) -> f64 {
        let m = self.chain.nodes.len().saturating_sub(1);
        let mut covered = 0.0;
        for l in (level..=m).rev() {
            // The deeper group, faded as a whole, then this level's own paints.
            let mut t = if l < m { 1.0 - self.chain.opacity[l + 1] * covered } else { 1.0 };
            for (_, _, a, _) in self.paints.iter().filter(|p| p.0 == l) {
                t *= 1.0 - a;
            }
            covered = 1.0 - t;
        }
        1.0 - covered
    }

    /// The composited color with `top` (a paint of the layer, alpha within its parent) drawn last.
    fn compose(&self, base: Rgb, top: Option<(Rgb, f64)>) -> Rgb {
        // Premultiplied color and coverage of a group's content.
        type Px = (f64, f64, f64, f64);
        let over = |(r, g, b, a): Px, under: Px| -> Px {
            (r + under.0 * (1.0 - a), g + under.1 * (1.0 - a), b + under.2 * (1.0 - a), a + under.3 * (1.0 - a))
        };
        let paint = |c: Rgb, a: f64| -> Px { (c.r * a, c.g * a, c.b * a, a) };
        let m = self.chain.nodes.len().saturating_sub(1);
        let mut inner: Px = (0.0, 0.0, 0.0, 0.0);
        for l in (0..=m).rev() {
            let mut buf: Px = if l == 0 { paint(base, 1.0) } else { (0.0, 0.0, 0.0, 0.0) };
            for (_, c, a, _) in self.paints.iter().rev().filter(|p| p.0 == l) {
                buf = over(paint(*c, *a), buf);
            }
            if l == m {
                if let Some((c, a)) = top {
                    buf = over(paint(c, a), buf);
                }
            } else {
                let o = self.chain.opacity[l + 1];
                buf = over((inner.0 * o, inner.1 * o, inner.2 * o, inner.3 * o), buf);
            }
            inner = buf;
        }
        Rgb::new(inner.0, inner.1, inner.2)
    }

    fn seen(&self, base: Rgb) -> Seen {
        let bg = self.compose(base, None);
        let through: f64 = self.chain.opacity.iter().skip(1).product();
        let outside = if through < 1.0 - 1e-12 {
            let k = self.compose(base, Some((Rgb::BLACK, 1.0)));
            let d = 1.0 - through;
            Rgb::new((k.r / d).clamp(0.0, 1.0), (k.g / d).clamp(0.0, 1.0), (k.b / d).clamp(0.0, 1.0))
        } else {
            bg
        };
        Seen { bg, through, outside }
    }

    fn entries(&self) -> Vec<usize> {
        let mut ids: Vec<usize> = self.paints.iter().map(|p| p.3).collect();
        ids.dedup();
        ids
    }
}

/// The background under entry `i`: what the layers drawn before it show inside its box.
/// `Err` names what can't be computed and the layer that has it (for a see-through main, the
/// main).
pub(crate) fn ground(cx: &Ctx, i: usize) -> Result<Ground, (Unknown, usize)> {
    let n = cx.node(i);
    let quad = n.quad();
    let mut area = Rect::new(quad[0].x, quad[0].y, 0.0, 0.0);
    for p in &quad[1..] {
        area = area.union(&Rect::new(p.x, p.y, 0.0, 0.0));
    }
    let underlay = cx.underlay();
    underlay.check_masks(cx, i, &quad)?;
    let mut cands = underlay.overlapping(cx, n.page, i, &area);
    if let Some(m) = n.main {
        let end = cx.node(m).end;
        cands.retain(|c| (m..end).contains(c));
    }
    let chain = Chain::of(cx, i);
    // Fast path: layers that cover the whole box with solid fills, top down, until opaque.
    let mut stack = Stack::new(&chain);
    let mut mixed = false;
    'walk: for &c in &cands {
        let cn = cx.node(c);
        let (level, factor) = chain.place(cx, c);
        if stack.transmittance(level) < OPAQUE {
            continue; // hidden by what its group draws above it
        }
        underlay.check_masks(cx, c, &quad)?;
        if is_shape(cn.node.kind) {
            return Err((Unknown::Shape, c));
        }
        if !covers(cn, &quad) {
            mixed = true;
            break;
        }
        if cn.node.blend_mode.is_some_and(|b| b != BlendMode::Normal) {
            return Err((Unknown::BlendMode, c));
        }
        for p in cn.node.fills.iter().rev().filter(|p| p.is_drawn()) {
            match p {
                Paint::Solid { color, opacity, .. } => {
                    let a = (color.a as f64 * *opacity as f64 * factor).clamp(0.0, 1.0);
                    stack.paints.push((level, Rgb::of(*color), a, c));
                }
                Paint::Gradient { .. } => {
                    mixed = true;
                    break 'walk;
                }
                Paint::Image { .. } => return Err((Unknown::Image, c)),
            }
            if stack.transmittance(0) < OPAQUE {
                break 'walk;
            }
        }
    }
    if !mixed {
        if let Some(m) = n.main
            && stack.transmittance(0) >= OPAQUE
        {
            return Err((Unknown::SeeThroughMain, m));
        }
        return Ok(Ground::Uniform { seen: stack.seen(page_color(cx, n.page)), layers: stack.entries() });
    }
    let samples = sample(cx, n, &chain, &cands)?;
    // Partly-overlapping shapes may not reach any sample (a rounded corner): one color is uniform.
    let first = &samples[0];
    let same = |s: &Sample| {
        let (a, b) = (s.seen.bg, first.seen.bg);
        (a.r - b.r).abs() < 1e-6 && (a.g - b.g).abs() < 1e-6 && (a.b - b.b).abs() < 1e-6
    };
    if samples.iter().all(same) {
        let mut layers: Vec<usize> = samples.iter().flat_map(|s| s.layers.iter().copied()).collect();
        layers.sort_unstable_by(|a, b| b.cmp(a));
        layers.dedup();
        return Ok(Ground::Uniform { seen: first.seen, layers });
    }
    Ok(Ground::Mixed(samples))
}

/// Sample spacing in px, and the most samples per axis.
const STEP: f64 = 12.0;
const MAX_PER_AXIS: usize = 16;

/// The background at points on a grid inside entry `n`'s box (cell centers, so edges that only
/// graze the box don't count). Points its clipping ancestors hide show nothing of it.
fn sample(cx: &Ctx, n: &LintNode, chain: &Chain, cands: &[usize]) -> Result<Vec<Sample>, (Unknown, usize)> {
    let Size { w, h } = n.node.size;
    let count = |len: f64| ((len / STEP).round() as usize).clamp(1, MAX_PER_AXIS);
    let (nx, ny) = (count(w), count(h));
    let invs: Vec<Option<vangogh_geometry::Affine>> = cands.iter().map(|c| cx.node(*c).world.invert()).collect();
    let quad = n.quad();
    let places: Vec<_> = cands.iter().map(|&c| (chain.place(cx, c), cx.underlay().check_masks(cx, c, &quad))).collect();
    let base = page_color(cx, n.page);
    let grid = (0..ny)
        .flat_map(|j| (0..nx).map(move |k| (j, k)))
        .map(|(j, k)| n.world.apply(Vec2::new((k as f64 + 0.5) / nx as f64 * w, (j as f64 + 0.5) / ny as f64 * h)));
    let mut points: Vec<Vec2> = grid.clone().filter(|p| n.clip_rect.is_none_or(|c| c.contains(*p))).collect();
    if points.is_empty() {
        // A visible sliver between grid points: sample the whole box as before.
        points = grid.collect();
    }
    let mut out = Vec::with_capacity(points.len());
    for p in points {
        let mut stack = Stack::new(chain);
        'walk: for (ci, &c) in cands.iter().enumerate() {
            let cn = cx.node(c);
            let Some(inv) = invs[ci] else { continue };
            let ((level, factor), coverage) = places[ci];
            if !inside(cn, &inv, p, 0.0) || stack.transmittance(level) < OPAQUE {
                continue;
            }
            coverage?;
            if is_shape(cn.node.kind) {
                return Err((Unknown::Shape, c));
            }
            if cn.node.blend_mode.is_some_and(|b| b != BlendMode::Normal) {
                return Err((Unknown::BlendMode, c));
            }
            for paint in cn.node.fills.iter().rev().filter(|p| p.is_drawn()) {
                let (rgb, a) = match paint {
                    Paint::Solid { color, opacity, .. } => (Rgb::of(*color), color.a as f64 * *opacity as f64),
                    Paint::Gradient { kind, stops, handles, opacity, .. } => {
                        let (rgb, a) = gradient_at(*kind, stops, handles, cn.node.size, inv.apply(p));
                        (rgb, a * *opacity as f64)
                    }
                    Paint::Image { .. } => return Err((Unknown::Image, c)),
                };
                let a = (a * factor).clamp(0.0, 1.0);
                stack.paints.push((level, rgb, a, c));
                if stack.transmittance(0) < OPAQUE {
                    break 'walk;
                }
            }
        }
        if let Some(m) = n.main
            && stack.transmittance(0) >= OPAQUE
        {
            return Err((Unknown::SeeThroughMain, m));
        }
        out.push(Sample { seen: stack.seen(base), layers: stack.entries() });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vangogh_schema::Color;

    fn stop(position: f32, c: Color) -> ColorStop {
        ColorStop { position, color: c }
    }

    #[test]
    fn gradients_evaluate_like_the_renderer() {
        let size = Size::new(100.0, 200.0);
        let stops = [stop(0.0, Color::BLACK), stop(1.0, Color::WHITE)];
        // Linear, top to bottom: halfway is mid gray.
        let lin = [Vec2::new(0.5, 0.0), Vec2::new(0.5, 1.0), Vec2::new(0.0, 0.0)];
        let (c, a) = gradient_at(GradientKind::Linear, &stops, &lin, size, Vec2::new(10.0, 100.0));
        assert!((c.r - 0.5).abs() < 1e-9 && a == 1.0);
        // Clamped past the ends.
        assert_eq!(gradient_at(GradientKind::Linear, &stops, &lin, size, Vec2::new(0.0, -50.0)).0, Rgb::BLACK);
        // Radial from the center to the right edge: the edge midpoint is the last stop.
        let rad = [Vec2::new(0.5, 0.5), Vec2::new(1.0, 0.5), Vec2::new(0.5, 1.0)];
        let (c, _) = gradient_at(GradientKind::Radial, &stops, &rad, size, Vec2::new(100.0, 100.0));
        assert!((c.r - 1.0).abs() < 1e-9);
        let (c, _) = gradient_at(GradientKind::Radial, &stops, &rad, size, Vec2::new(50.0, 150.0));
        assert!((c.r - 0.5).abs() < 1e-9, "{c:?}");
        // Diamond: |a| + |b| in unit space.
        let (c, _) = gradient_at(GradientKind::Diamond, &stops, &rad, size, Vec2::new(75.0, 150.0));
        assert!((c.r - 1.0).abs() < 1e-9, "{c:?}");
        // Angular: a quarter turn (clockwise, y down) from the end handle.
        let (c, _) = gradient_at(GradientKind::Angular, &stops, &rad, size, Vec2::new(50.0, 180.0));
        assert!((c.r - 0.25).abs() < 1e-9, "{c:?}");
        // Unsorted stops and alpha interpolate unpremultiplied.
        let fade = [stop(1.0, Color::rgba(0.0, 0.0, 0.0, 0.0)), stop(0.0, Color::BLACK)];
        let (c, a) = gradient_at(GradientKind::Linear, &fade, &lin, size, Vec2::new(0.0, 50.0));
        assert!(c == Rgb::BLACK && (a - 0.75).abs() < 1e-9);
    }
}
