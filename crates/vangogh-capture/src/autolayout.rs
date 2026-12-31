//! Spike 2: **verified auto layout**. Flex, grid and block-flow containers are mapped to vanGogh
//! auto layout (the inverse of `vangogh-layout`'s CSS mapping, normalised by Chrome's own boxes:
//! margins become gaps and padding). Then vanGogh's layout engine lays the screen out, and every
//! container whose children don't land within 1 px of Chrome's boxes is repaired (children pinned
//! to Chrome's size) or, failing that, falls back to absolute placement. What is kept is what
//! vanGogh reproduces.

use crate::build::{BKind, BNode};
use crate::css;
use crate::doc::Emitter;
use crate::snapshot::Page;
use std::collections::BTreeMap;
use vangogh_geometry::Rect;
use vangogh_schema::{
    AutoLayout, CrossAlign, GridLine, GridTrack, GridTracks, LayoutItem, LayoutMode, MainAlign, Padding, Sizing,
    TextResize,
};

/// Boxes must match Chrome's within this (px).
pub const TOLERANCE: f64 = 0.5;

#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KindStats {
    /// Containers of this kind with children.
    pub total: usize,
    /// Mapped to auto layout (passed inference).
    pub mapped: usize,
    /// Kept after verification.
    pub kept: usize,
}

#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoLayoutStats {
    /// Flex + grid containers (the exit criterion's denominator) and how many were kept.
    pub containers: usize,
    pub kept: usize,
    pub flex: KindStats,
    pub grid: KindStats,
    /// Block containers whose children stack (CSS normal flow): also vertical auto layout when
    /// they verify.
    pub block: KindStats,
    /// Why containers weren't mapped or were dropped, by reason.
    pub reasons: BTreeMap<String, usize>,
    /// Children pinned to Chrome's size so their container verifies (text Skia measures
    /// differently, Fill/Hug that didn't reproduce).
    pub pinned: usize,
    /// Flex + grid containers kept with none of their children pinned (fully responsive).
    pub kept_unpinned: usize,
    pub rounds: usize,
    pub ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Flex,
    Grid,
    Block,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Flex => "flex",
            Kind::Grid => "grid",
            Kind::Block => "block",
        }
    }
}

#[derive(Debug, Clone)]
struct Cand {
    kind: Kind,
    /// Some children were pinned to Chrome's size for it to verify.
    pinned: bool,
}

struct Ctx<'a> {
    page: &'a Page,
    stats: AutoLayoutStats,
}

fn reason(stats: &mut AutoLayoutStats, r: &str) {
    *stats.reasons.entry(r.to_string()).or_default() += 1;
}

impl Ctx<'_> {
    fn st(&self, li: usize, p: &str) -> &str {
        // Chrome snapshots can serialize flex alignment as flow-start/end.
        // Normalize at the import boundary so flex and grid inference agree.
        match self.page.style(li, p) {
            "flow-start" => "flex-start",
            "flow-end" => "flex-end",
            value => value,
        }
    }
    fn px(&self, li: usize, p: &str) -> f64 {
        css::px(self.st(li, p)).unwrap_or(0.0)
    }
    fn border(&self, li: usize, side: &str) -> f64 {
        if matches!(self.st(li, &format!("border-{side}-style")), "none" | "hidden" | "") {
            0.0
        } else {
            self.px(li, &format!("border-{side}-width"))
        }
    }
    /// Padding + border per side (vanGogh's padding is inside the frame; strokes take no space).
    fn inset(&self, li: usize) -> Padding {
        let s = |side: &str| self.px(li, &format!("padding-{side}")) + self.border(li, side);
        Padding { top: s("top"), right: s("right"), bottom: s("bottom"), left: s("left") }
    }
    fn display_of(&self, b: &BNode) -> &str {
        b.layout.map(|li| self.st(li, "display")).unwrap_or("")
    }
    fn spec(&self, b: &BNode, prop: &str) -> Option<String> {
        b.dom.and_then(|d| self.page.spec(d, prop)).map(str::to_string)
    }
    fn stats_of(&mut self, kind: Kind) -> &mut KindStats {
        match kind {
            Kind::Flex => &mut self.stats.flex,
            Kind::Grid => &mut self.stats.grid,
            Kind::Block => &mut self.stats.block,
        }
    }
    fn fail<T>(&mut self, kind: Kind, why: &str) -> Option<T> {
        reason(&mut self.stats, &format!("{}: {why}", kind.name()));
        None
    }
}

/// The box a child takes in its container: text's line box (its layer is nudged onto Chrome's
/// baseline), else its border box.
fn flow_rect(c: &BNode) -> Rect {
    c.flow.unwrap_or(c.rect)
}

fn is_out_of_flow(ctx: &Ctx, c: &BNode) -> bool {
    if c.kind == BKind::Text {
        // Line fragments and list markers are placed, not laid out.
        return !c.paragraph;
    }
    match c.layout {
        Some(li) => {
            c.decoration
                || matches!(ctx.st(li, "position"), "absolute" | "fixed")
                || c.dom.is_some_and(|d| ctx.page.nodes[d].name.starts_with("::marker"))
        }
        None => true,
    }
}

/// Sizing of a child on one axis from its authored size (Typed OM: `auto`, px, %, keywords).
fn authored_sizing(spec: Option<&str>, has_content: bool) -> Sizing {
    match spec {
        Some("100%") => Sizing::Fill,
        Some("auto" | "max-content" | "fit-content" | "min-content") | None if has_content => Sizing::Hug,
        _ => Sizing::Fixed,
    }
}

fn opt_px(v: Option<String>) -> Option<f64> {
    v.and_then(|s| css::px(&s)).filter(|v| *v > 0.0 && *v < 100_000.0)
}

fn uniform(gaps: &[f64]) -> Option<f64> {
    let first = *gaps.first()?;
    gaps.iter().all(|g| (g - first).abs() <= 0.5).then_some(first)
}

/// Grid tracks from the authored template (`repeat(3, minmax(0px, 1fr))`, `200px 1fr`, …), or
/// `None` when it uses something vanGogh has no track for.
fn tracks(s: &str) -> Option<Vec<GridTrack>> {
    let s = s.trim();
    if s.is_empty() || s == "none" {
        return Some(vec![]);
    }
    let mut out = vec![];
    for t in css::tokens(s) {
        if let Some(inner) = t.strip_prefix("repeat(").and_then(|r| r.strip_suffix(')')) {
            let (n, what) = inner.split_once(',')?;
            let n: usize = n.trim().parse().ok()?;
            let one = tracks(what)?;
            for _ in 0..n.min(256) {
                out.extend(one.iter().copied());
            }
            continue;
        }
        out.push(track(t)?);
    }
    Some(out)
}

fn track(t: &str) -> Option<GridTrack> {
    let t = t.trim();
    if let Some(fr) = t.strip_suffix("fr") {
        return css::num(fr).map(|fr| GridTrack::Fr { fr });
    }
    if let Some(inner) = t.strip_prefix("minmax(").and_then(|r| r.strip_suffix(')')) {
        let (lo, hi) = inner.split_once(',')?;
        if matches!(lo.trim(), "0px" | "0") && hi.trim().ends_with("fr") {
            return track(hi);
        }
        return None;
    }
    if matches!(t, "max-content" | "auto") {
        return Some(GridTrack::Hug);
    }
    css::px(t).map(|size| GridTrack::Fixed { size })
}

fn grid_line(start: &str, end: &str) -> Option<GridLine> {
    let span_of = |s: &str| s.strip_prefix("span ").and_then(|n| n.trim().parse::<u32>().ok());
    let num = |s: &str| s.trim().parse::<i64>().ok();
    if let (Some(a), Some(b)) = (num(start), num(end))
        && a > 0
        && b > a
    {
        return Some(GridLine { start: Some((a - 1) as u32), span: (b - a) as u32 });
    }
    let span = span_of(end).or_else(|| span_of(start)).unwrap_or(1).max(1);
    let line = num(start).filter(|a| *a > 0).map(|a| (a - 1) as u32);
    if line.is_none() && span == 1 {
        return None;
    }
    Some(GridLine { start: line, span })
}

/// Map one container (and its in-flow children) to auto layout; returns the kind when mapped.
fn map_container(ctx: &mut Ctx, f: &mut BNode) -> Option<Kind> {
    let li = f.layout?;
    if f.kind != BKind::Frame || f.children.is_empty() {
        return None;
    }
    let kind = match ctx.st(li, "display") {
        "flex" | "inline-flex" => Kind::Flex,
        "grid" | "inline-grid" => Kind::Grid,
        "block" | "list-item" | "flow-root" | "inline-block" | "table-cell" => Kind::Block,
        _ => return None,
    };
    let flow: Vec<usize> = (0..f.children.len()).filter(|&i| !is_out_of_flow(ctx, &f.children[i])).collect();
    // A block holding inline text (line fragments) is a paragraph, not a stack.
    let inline_text = f.children.iter().any(|c| c.kind == BKind::Text && !c.paragraph);
    if kind == Kind::Block && (flow.is_empty() || inline_text) {
        return None;
    }
    ctx.stats_of(kind).total += 1;
    if flow.is_empty() {
        return ctx.fail(kind, "no in-flow children");
    }
    if inline_text {
        return ctx.fail(kind, "inline text beside boxes");
    }
    if matches!(ctx.st(li, "overflow-x"), "auto" | "scroll") {
        return ctx.fail(kind, "scroll container");
    }
    let inset = ctx.inset(li);
    let fr = f.rect;
    let mut al = AutoLayout::default();
    let mut items: Vec<(usize, LayoutItem)> = vec![];
    let mut order = flow.clone();
    // Extra space before each in-flow child in visual order (uneven margins), main axis.
    let mut extra: Vec<f64> = vec![];
    // Cross-axis margins of block children (child index → (start, end)).
    let mut insets: BTreeMap<usize, (f64, f64)> = BTreeMap::new();
    // Block children with max-width centred (or pushed to the end) by auto margins.
    let mut aligned: BTreeMap<usize, MainAlign> = BTreeMap::new();
    match kind {
        Kind::Flex | Kind::Block => {
            let (horizontal, wrap) = if kind == Kind::Flex {
                let dir = ctx.st(li, "flex-direction");
                if dir.ends_with("reverse") {
                    return ctx.fail(kind, "reversed direction");
                }
                let wrap = ctx.st(li, "flex-wrap");
                if wrap == "wrap-reverse" {
                    return ctx.fail(kind, "wrap-reverse");
                }
                (dir == "row" || dir.is_empty(), wrap == "wrap")
            } else {
                // Normal flow stacks block-level boxes vertically.
                for &i in &flow {
                    let c = &f.children[i];
                    let d = ctx.display_of(c);
                    let blockish = c.kind == BKind::Text
                        || matches!(d, "block" | "flex" | "grid" | "list-item" | "table" | "flow-root");
                    if !blockish {
                        return ctx.fail(kind, "inline-level children");
                    }
                    if c.layout.is_some_and(|cl| !matches!(ctx.st(cl, "float"), "none" | "")) {
                        return ctx.fail(kind, "floats");
                    }
                }
                (false, false)
            };
            al.mode = if horizontal { LayoutMode::Horizontal } else { LayoutMode::Vertical };
            al.wrap = wrap;
            let main = |r: &Rect| if horizontal { (r.x, r.x + r.w) } else { (r.y, r.y + r.h) };
            let cross = |r: &Rect| if horizontal { (r.y, r.y + r.h) } else { (r.x, r.x + r.w) };
            if wrap {
                // Items flow in document order (paint order may differ).
                order.sort_by_key(|&i| f.children[i].dom.unwrap_or(usize::MAX));
            } else {
                order.sort_by(|&a, &b| {
                    main(&flow_rect(&f.children[a])).0.total_cmp(&main(&flow_rect(&f.children[b])).0)
                });
            }
            // Lines (wrap): items flow in document order; a line ends where the next item goes
            // back to the start.
            let mut lines: Vec<Vec<usize>> = vec![];
            for &i in &order {
                let r = flow_rect(&f.children[i]);
                match lines.last_mut() {
                    Some(l) if !wrap || main(&r).0 >= main(&flow_rect(&f.children[*l.last().unwrap()])).1 - 0.5 => {
                        l.push(i)
                    }
                    _ => lines.push(vec![i]),
                }
            }
            let gaps: Vec<f64> = lines
                .iter()
                .flat_map(|l| {
                    l.windows(2).map(|w| main(&flow_rect(&f.children[w[1]])).0 - main(&flow_rect(&f.children[w[0]])).1)
                })
                .collect();
            let justify = if kind == Kind::Flex { ctx.st(li, "justify-content").to_string() } else { "normal".into() };
            let (fs, fe) = main(&fr);
            let first = flow_rect(&f.children[lines[0][0]]);
            let last = flow_rect(&f.children[*lines[0].last().unwrap()]);
            let (pad_s, pad_e) = if horizontal { (inset.left, inset.right) } else { (inset.top, inset.bottom) };
            match justify.as_str() {
                // (With one item per line it packs at the start, in CSS and in vanGogh alike.)
                "space-between" => {
                    al.main_align = MainAlign::SpaceBetween;
                    al.gap = css::px(ctx.st(li, if horizontal { "column-gap" } else { "row-gap" })).unwrap_or(0.0);
                }
                j => {
                    al.main_align = match j {
                        "center" => MainAlign::Center,
                        "flex-end" | "end" | "right" => MainAlign::End,
                        // Start; space-around/evenly reduce to a start offset and one gap.
                        _ => MainAlign::Start,
                    };
                    let css_gap = css::px(ctx.st(li, if horizontal { "column-gap" } else { "row-gap" })).unwrap_or(0.0);
                    match uniform(&gaps) {
                        Some(g) => al.gap = g,
                        // Unobservable (one item per line): the authored gap.
                        None if gaps.is_empty() => al.gap = css_gap.max(0.0),
                        None if wrap || al.main_align != MainAlign::Start => {
                            return ctx.fail(kind, "uneven gaps (margins)");
                        }
                        None => {
                            // Margins that differ per child: the smallest is the gap; a child with
                            // more space before it gets a wrapper frame whose padding holds it.
                            let g = gaps.iter().copied().fold(f64::MAX, f64::min);
                            if g < -0.5 {
                                return ctx.fail(kind, "negative margins");
                            }
                            al.gap = g.max(0.0);
                            extra = std::iter::once(0.0).chain(gaps.iter().map(|x| x - al.gap)).collect();
                        }
                    }
                }
            }
            if al.gap < 0.0 && kind == Kind::Block {
                return ctx.fail(kind, "negative margins");
            }
            // Main-axis padding: where Chrome put the first and last child (margins included).
            let (ps, pe) = if al.main_align == MainAlign::Start {
                // The end padding is the container's plus the last child's margin (not all the space
                // left: a container wider than its content isn't padded by it).
                let last_li = f.children[*lines[0].last().unwrap()].layout;
                let margin_end = last_li
                    .map(|l| {
                        css::px(ctx.st(l, if horizontal { "margin-right" } else { "margin-bottom" })).unwrap_or(0.0)
                    })
                    .unwrap_or(0.0)
                    .max(0.0);
                ((main(&first).0 - fs).max(0.0), (fe - main(&last).1).max(0.0).min(pad_e + margin_end))
            } else {
                (pad_s, pad_e)
            };
            let (cs, ce) = cross(&fr);
            let (cpad_s, cpad_e) = if horizontal { (inset.top, inset.bottom) } else { (inset.left, inset.right) };
            al.padding = if horizontal {
                Padding { left: ps, right: pe, top: cpad_s, bottom: cpad_e }
            } else {
                Padding { top: ps, bottom: pe, left: cpad_s, right: cpad_e }
            };
            if wrap {
                // Between lines: the authored gap (lines' extents depend on their items' alignment).
                al.cross_gap =
                    css::px(ctx.st(li, if horizontal { "row-gap" } else { "column-gap" })).unwrap_or(0.0).max(0.0);
            }
            let align_items = if kind == Kind::Flex { ctx.st(li, "align-items").to_string() } else { "normal".into() };
            al.cross_align = match align_items.as_str() {
                "center" => CrossAlign::Center,
                "flex-end" | "end" | "self-end" => CrossAlign::End,
                "baseline" | "first baseline" if horizontal => CrossAlign::Baseline,
                _ => CrossAlign::Start,
            };
            for &i in &flow {
                let c = &f.children[i];
                let mut item = c.item.unwrap_or_default();
                let has_content = c.kind == BKind::Text || !c.children.is_empty();
                let (main_prop, cross_prop) = if horizontal { ("width", "height") } else { ("height", "width") };
                let grow = c.layout.map(|cl| css::num(ctx.st(cl, "flex-grow")).unwrap_or(0.0)).unwrap_or(0.0);
                let shrink = c.layout.map(|cl| css::num(ctx.st(cl, "flex-shrink")).unwrap_or(1.0)).unwrap_or(1.0);
                let main_sizing = if kind == Kind::Flex && grow > 0.0 {
                    Sizing::Fill
                } else if kind == Kind::Flex && horizontal && shrink > 0.0 && wrapped_text(c) {
                    // Shrunk below its content (its text wraps): it takes the space left.
                    Sizing::Fill
                } else {
                    let basis = ctx.spec(c, "flex-basis");
                    let spec = match basis {
                        Some(b) if kind == Kind::Flex && b != "auto" && b != "content" => Some(b),
                        _ => ctx.spec(c, main_prop),
                    };
                    authored_sizing(spec.as_deref(), has_content)
                };
                let align_self = c.layout.map(|cl| ctx.st(cl, "align-self").to_string()).unwrap_or_default();
                let cross_spec = ctx.spec(c, cross_prop);
                // `100%` fills like `auto` does in a block (and stretches in a flex line).
                let auto_cross = matches!(cross_spec.as_deref(), Some("auto" | "100%") | None);
                // Cross axis: stretch when the size is auto (block children fill the width).
                let stretches = if kind == Kind::Block {
                    auto_cross
                } else {
                    auto_cross
                        && (align_self == "stretch"
                            || (matches!(align_self.as_str(), "auto" | "normal" | "")
                                && matches!(align_items.as_str(), "normal" | "stretch")))
                };
                let mut cross_sizing =
                    if stretches { Sizing::Fill } else { authored_sizing(cross_spec.as_deref(), has_content) };
                if kind == Kind::Block {
                    // A block child off the content edges: `margin: auto` (centred / at the end).
                    let (a, b) = cross(&flow_rect(c));
                    let (l, r) = (a - cs - cpad_s, ce - cpad_e - b);
                    if l.abs() > 0.5 || r.abs() > 0.5 {
                        let max_w = opt_px(ctx.spec(c, "max-width")).is_some();
                        if auto_cross && !max_w {
                            // Fixed margins: a wrapper's padding holds them, the child fills it.
                            if l < -0.5 || r < -0.5 {
                                return ctx.fail(kind, "negative child margins");
                            }
                            insets.insert(i, (l.max(0.0), r.max(0.0)));
                        } else {
                            cross_sizing = if auto_cross { Sizing::Fill } else { Sizing::Fixed };
                            let at = if (l - r).abs() <= 1.0 {
                                Some(MainAlign::Center)
                            } else if r.abs() <= 0.5 {
                                Some(MainAlign::End)
                            } else {
                                None
                            };
                            if let (Some(at), true) = (at, auto_cross) {
                                // A Fill box capped by max-width, centred by `margin: auto`: a row
                                // wrapper whose main alignment places it.
                                aligned.insert(i, at);
                            } else if at == Some(MainAlign::Center) {
                                item.align_self = Some(CrossAlign::Center);
                            } else if at == Some(MainAlign::End) {
                                item.align_self = Some(CrossAlign::End);
                            } else if l >= -0.5 && !auto_cross {
                                insets.insert(i, (l.max(0.0), 0.0));
                            } else {
                                return ctx.fail(kind, "child margins");
                            }
                        }
                    }
                } else {
                    item.align_self = match align_self.as_str() {
                        "center" => Some(CrossAlign::Center),
                        "flex-end" | "end" | "self-end" => Some(CrossAlign::End),
                        "flex-start" | "start" | "self-start" => Some(CrossAlign::Start),
                        "baseline" if horizontal => Some(CrossAlign::Baseline),
                        _ => None,
                    };
                    // Cross-axis margins at the start edge (or around a stretched child): a wrapper's
                    // padding holds them.
                    let at_start = item.align_self.unwrap_or(al.cross_align) == CrossAlign::Start;
                    if !wrap && (at_start || cross_sizing == Sizing::Fill) {
                        let (a, b) = cross(&flow_rect(c));
                        let l = a - cs - cpad_s;
                        let r = if cross_sizing == Sizing::Fill { ce - cpad_e - b } else { 0.0 };
                        if l > 0.5 || r > 0.5 {
                            insets.insert(i, (l.max(0.0), r.max(0.0)));
                        }
                    }
                }
                let (h, v) = if horizontal { (main_sizing, cross_sizing) } else { (cross_sizing, main_sizing) };
                if c.kind == BKind::Text {
                    // Text sizes itself (auto width / auto height); Fill wins on its axis.
                    item.sizing_h = if h == Sizing::Fill { Sizing::Fill } else { Sizing::Fixed };
                    item.sizing_v = if v == Sizing::Fill { Sizing::Fill } else { Sizing::Fixed };
                } else {
                    item.sizing_h = h;
                    item.sizing_v = v;
                    item.min_w = opt_px(ctx.spec(c, "min-width"));
                    item.max_w = opt_px(ctx.spec(c, "max-width"));
                    item.min_h = opt_px(ctx.spec(c, "min-height"));
                    item.max_h = opt_px(ctx.spec(c, "max-height"));
                    if item.min_w.zip(item.max_w).is_some_and(|(a, b)| a > b) {
                        item.max_w = None;
                    }
                    if item.min_h.zip(item.max_h).is_some_and(|(a, b)| a > b) {
                        item.max_h = None;
                    }
                }
                items.push((i, item));
            }
        }
        Kind::Grid => {
            if ctx.st(li, "grid-auto-flow").contains("column") || ctx.st(li, "grid-auto-flow").contains("dense") {
                return ctx.fail(kind, "auto-flow column/dense");
            }
            let resolved = ctx.st(li, "grid-template-columns").to_string();
            let columns =
                ctx.spec(f, "grid-template-columns").as_deref().and_then(tracks).or_else(|| tracks(&resolved));
            let Some(columns) = columns else { return ctx.fail(kind, "unsupported column tracks") };
            let mut columns = columns;
            let mut rows = ctx.spec(f, "grid-template-rows").as_deref().and_then(tracks).unwrap_or_default();
            // No template: CSS's implicit `auto` tracks stretch over a definite container (vanGogh's
            // implicit tracks hug), so one column (and one row when the height is set) is `1fr`.
            let stretches = |auto: &str, content: &str| {
                ctx.st(li, auto) == "auto" && matches!(ctx.st(li, content), "normal" | "stretch")
            };
            if columns.is_empty() && stretches("grid-auto-columns", "justify-content") {
                columns = vec![GridTrack::Fr { fr: 1.0 }];
            }
            let definite_h = ctx.spec(f, "height").as_deref().and_then(css::px).is_some();
            if rows.is_empty()
                && definite_h
                && flow.len() <= columns.len().max(1)
                && stretches("grid-auto-rows", "align-content")
            {
                rows = vec![GridTrack::Fr { fr: 1.0 }];
            }
            al.mode = LayoutMode::Grid;
            al.padding = inset;
            // Auto-placement follows document order (paint order may differ).
            order.sort_by_key(|&i| f.children[i].dom.unwrap_or(usize::MAX));
            al.grid = Some(GridTracks {
                columns,
                rows,
                column_gap: css::px(ctx.st(li, "column-gap")).unwrap_or(0.0).max(0.0),
                row_gap: css::px(ctx.st(li, "row-gap")).unwrap_or(0.0).max(0.0),
            });
            for &i in &flow {
                let c = &f.children[i];
                // Text is an anonymous item: auto-placed, aligned by the container.
                let cl = c.layout;
                let own = |p: &str| cl.map(|cl| ctx.st(cl, p)).unwrap_or("auto");
                let mut item = c.item.unwrap_or_default();
                item.grid_column = grid_line(own("grid-column-start"), own("grid-column-end"));
                item.grid_row = grid_line(own("grid-row-start"), own("grid-row-end"));
                let has_content = c.kind == BKind::Text || !c.children.is_empty();
                let pick = |own: &str, container: &str| -> String {
                    if matches!(own, "auto" | "normal" | "") { container.to_string() } else { own.to_string() }
                };
                let js = pick(own("justify-self"), ctx.st(li, "justify-items"));
                let als = pick(own("align-self"), ctx.st(li, "align-items"));
                let axis = |v: &str, spec: Option<String>| -> (Sizing, Option<CrossAlign>) {
                    let auto = matches!(spec.as_deref(), Some("auto" | "100%") | None);
                    let own = authored_sizing(spec.as_deref(), has_content);
                    match v {
                        "center" => (own, Some(CrossAlign::Center)),
                        "end" | "flex-end" | "self-end" | "right" => (own, Some(CrossAlign::End)),
                        "start" | "flex-start" | "self-start" | "left" => (own, Some(CrossAlign::Start)),
                        _ if auto => (Sizing::Fill, None),
                        _ => (Sizing::Fixed, None),
                    }
                };
                let (sh, jsa) = axis(&js, ctx.spec(c, "width"));
                let (mut sv, asa) = axis(&als, ctx.spec(c, "height"));
                // Stretching in a content-sized row is the row's content height: hug.
                let row = item.grid_row.and_then(|g| g.start).unwrap_or(u32::MAX) as usize;
                let hug_row = al
                    .grid
                    .as_ref()
                    .is_none_or(|g| !matches!(g.rows.get(row), Some(GridTrack::Fixed { .. } | GridTrack::Fr { .. })));
                if sv == Sizing::Fill && hug_row && has_content {
                    sv = Sizing::Hug;
                }
                if c.kind == BKind::Text {
                    item.sizing_h = if sh == Sizing::Fill { Sizing::Fill } else { Sizing::Fixed };
                    item.sizing_v = if sv == Sizing::Fill { Sizing::Fill } else { Sizing::Fixed };
                } else {
                    item.sizing_h = sh;
                    item.sizing_v = sv;
                }
                item.justify_self = jsa;
                item.align_self = asa;
                items.push((i, item));
            }
        }
    }
    for (i, it) in items {
        f.children[i].item = Some(it);
    }
    for k in 0..f.children.len() {
        if is_out_of_flow(ctx, &f.children[k]) {
            let c = &mut f.children[k];
            c.item = Some(LayoutItem { absolute: true, ..c.item.unwrap_or_default() });
        }
    }
    // In-flow children in visual order (vanGogh lays children out in layer order); their slots
    // among the children keep their places.
    if order != flow {
        let moved: Vec<BNode> = order.iter().map(|&i| f.children[i].clone()).collect();
        for (slot, node) in flow.iter().zip(moved) {
            f.children[*slot] = node;
        }
    }
    // Wrappers for children with extra space around them (margins auto layout can't hold).
    if !extra.is_empty() || !insets.is_empty() {
        let horizontal = al.mode == LayoutMode::Horizontal;
        // After reordering, slot `flow[p]` holds the p-th child in visual order (`order[p]`).
        for (p, &slot) in flow.iter().enumerate() {
            let e = extra.get(p).copied().unwrap_or(0.0).max(0.0);
            let (l, r) = insets.get(&order[p]).copied().unwrap_or((0.0, 0.0));
            if e <= 0.5 && l <= 0.5 && r <= 0.5 {
                continue;
            }
            let child = f.children[slot].clone();
            let cr = flow_rect(&child);
            let rect = if horizontal {
                Rect::new(cr.x - e, cr.y - l, cr.w + e, cr.h + l + r)
            } else {
                Rect::new(cr.x - l, cr.y - e, cr.w + l + r, cr.h + e)
            };
            let mut w = BNode::new(BKind::Frame, format!("{} (spacing)", child.name), rect);
            let it = child.item.unwrap_or_default();
            let hug = |s: Sizing| if s == Sizing::Fill { Sizing::Fill } else { Sizing::Hug };
            w.item = Some(LayoutItem {
                sizing_h: hug(it.sizing_h),
                sizing_v: hug(it.sizing_v),
                align_self: it.align_self,
                ..Default::default()
            });
            let pad = if horizontal {
                Padding { left: e, top: l, bottom: r, right: 0.0 }
            } else {
                Padding { top: e, left: l, right: r, bottom: 0.0 }
            };
            w.auto_layout =
                Some(AutoLayout { mode: al.mode, padding: pad, cross_align: CrossAlign::Start, ..Default::default() });
            let mut inner = child;
            if let Some(i) = &mut inner.item {
                i.align_self = None;
            }
            w.order = inner.order;
            w.children = vec![inner];
            f.children[slot] = w;
        }
    }
    for (p, &slot) in flow.iter().enumerate() {
        let Some(&at) = aligned.get(&order[p]) else { continue };
        let child = f.children[slot].clone();
        let cr = flow_rect(&child);
        let rect = Rect::new(fr.x + inset.left, cr.y, (fr.w - inset.left - inset.right).max(cr.w), cr.h);
        let mut w = BNode::new(BKind::Frame, format!("{} (centring)", child.name), rect);
        let it = child.item.unwrap_or_default();
        w.item = Some(LayoutItem { sizing_h: Sizing::Fill, sizing_v: Sizing::Hug, ..Default::default() });
        w.auto_layout = Some(AutoLayout { mode: LayoutMode::Horizontal, main_align: at, ..Default::default() });
        let mut inner = child;
        inner.item = Some(LayoutItem { sizing_h: Sizing::Fill, sizing_v: it.sizing_v, align_self: None, ..it });
        w.order = inner.order;
        w.children = vec![inner];
        f.children[slot] = w;
    }
    f.auto_layout = Some(al);
    ctx.stats_of(kind).mapped += 1;
    Some(kind)
}

/// Whether `b` holds text that wraps onto several lines (a flex item shrunk below its content).
fn wrapped_text(b: &BNode) -> bool {
    if let (Some(t), Some(f)) = (&b.text, b.flow) {
        let lh = t.line_height_px(t.font_size).unwrap_or(t.font_size * 1.2);
        return t.resize == TextResize::AutoHeight && f.h > lh * 1.5;
    }
    b.children.iter().any(wrapped_text)
}

/// A container's own height in a parent without auto layout: its content's when CSS's is
/// `auto` (vertical stacks).
fn own_sizing(ctx: &Ctx, b: &mut BNode, parent_al: bool) {
    if !parent_al && b.item.is_none() && b.auto_layout.as_ref().is_some_and(|a| a.mode == LayoutMode::Vertical) {
        let auto_h = matches!(ctx.spec(b, "height").as_deref(), Some("auto") | None);
        if auto_h {
            b.item = Some(LayoutItem { sizing_v: Sizing::Hug, ..Default::default() });
        }
    }
    let al = b.auto_layout.is_some();
    for c in b.children.iter_mut() {
        own_sizing(ctx, c, al);
    }
}

fn map_tree(ctx: &mut Ctx, b: &mut BNode, cands: &mut Vec<Option<Cand>>) {
    let kind = map_container(ctx, b);
    cands.push(kind.map(|kind| Cand { kind, pinned: false }));
    for c in b.children.iter_mut() {
        map_tree(ctx, c, cands);
    }
}

/// The `k`-th node of `b` in pre-order.
fn nth_mut(b: &mut BNode, mut k: usize) -> &mut BNode {
    if k == 0 {
        return b;
    }
    k -= 1;
    for c in b.children.iter_mut() {
        let n = c.count();
        if k < n {
            return nth_mut(c, k);
        }
        k -= n;
    }
    panic!("pre-order index out of range")
}

/// Infer auto layout on `tree` and keep what verifies. `tree` is a screen from
/// [`crate::build::Builder::screen`] built with `keep_structure`.
pub fn infer(page: &Page, tree: &mut BNode) -> AutoLayoutStats {
    let t0 = std::time::Instant::now();
    let mut ctx = Ctx { page, stats: AutoLayoutStats::default() };
    let mut cands: Vec<Option<Cand>> = vec![];
    map_tree(&mut ctx, tree, &mut cands);
    own_sizing(&ctx, tree, false);
    // The screen stacks the page: resizing the screen reflows it like a browser window.
    if tree.auto_layout.is_none() {
        tree.auto_layout = Some(AutoLayout { mode: LayoutMode::Vertical, ..Default::default() });
        for c in tree.children.iter_mut() {
            let html = c.dom.is_some_and(|d| page.nodes[d].name == "HTML");
            let it = c.item.unwrap_or_default();
            c.item = Some(if html {
                LayoutItem { sizing_h: Sizing::Fill, ..it }
            } else {
                LayoutItem { absolute: true, ..it }
            });
        }
    }
    let sizes: Vec<usize> = {
        fn walk(b: &BNode, out: &mut Vec<usize>) {
            out.push(b.count());
            for c in &b.children {
                walk(c, out);
            }
        }
        let mut v = vec![];
        walk(tree, &mut v);
        v
    };
    const MAX_ROUNDS: usize = 40;
    let mut rounds = 0;
    loop {
        rounds += 1;
        let (bad, off_size) = verify(tree);
        let mut failing: Vec<usize> = bad.into_iter().filter(|&k| cands[k].is_some()).collect();
        failing.sort();
        failing.dedup();
        if failing.is_empty() {
            break;
        }
        if rounds >= MAX_ROUNDS {
            for k in failing {
                demote(nth_mut(tree, k));
                let kind = cands[k].take().unwrap().kind;
                reason(&mut ctx.stats, &format!("{}: still off after {MAX_ROUNDS} rounds", kind.name()));
            }
            break;
        }
        // Deepest first: a container's failing descendants are repaired before it is judged.
        let deepest: Vec<usize> =
            failing.iter().copied().filter(|&k| !failing.iter().any(|&j| j > k && j < k + sizes[k])).collect();
        for k in deepest {
            let b = nth_mut(tree, k);
            // Pin what came out at the wrong size; give up when there is nothing left to pin.
            let n = pin_children(b, k, &off_size);
            if n > 0 {
                ctx.stats.pinned += n;
                cands[k].as_mut().unwrap().pinned = true;
                continue;
            }
            if std::env::var_os("LENS_DEBUG").is_some() {
                let mut v = vec![];
                let mut kk = 0;
                debug_children(b, &mut kk, &mut v);
                eprintln!(
                    "demote '{}' {:?} at {:?}",
                    b.name,
                    b.auto_layout.as_ref().map(|a| (a.mode, a.gap, a.main_align, a.cross_align)),
                    b.rect
                );
            }
            demote(b);
            let kind = cands[k].take().unwrap().kind;
            reason(&mut ctx.stats, &format!("{}: boxes differ from Chrome's", kind.name()));
        }
    }
    for c in cands.iter().flatten() {
        ctx.stats_of(c.kind).kept += 1;
        if !c.pinned && c.kind != Kind::Block {
            ctx.stats.kept_unpinned += 1;
        }
    }
    ctx.stats.containers = ctx.stats.flex.total + ctx.stats.grid.total;
    ctx.stats.kept = ctx.stats.flex.kept + ctx.stats.grid.kept;
    ctx.stats.rounds = rounds;
    ctx.stats.ms = t0.elapsed().as_secs_f64() * 1000.0;
    ctx.stats
}

fn debug_children(_b: &BNode, _k: &mut usize, _v: &mut Vec<String>) {}

/// Give up auto layout on `b`: its children stay exactly where Chrome put them.
fn demote(b: &mut BNode) {
    b.auto_layout = None;
    for c in b.children.iter_mut() {
        let hug = |s: Sizing, al: bool| if s == Sizing::Hug && al { Sizing::Hug } else { Sizing::Fixed };
        let al = c.auto_layout.is_some();
        c.item = c
            .item
            .map(|it| LayoutItem {
                sizing_h: hug(it.sizing_h, al),
                sizing_v: hug(it.sizing_v, al),
                ..Default::default()
            })
            .filter(|it| !it.is_default());
    }
}

/// Pin those of `b`'s in-flow children whose size came out different from Chrome's (text Skia
/// measures differently, Fill/Hug that didn't reproduce) to Chrome's size. `k` is `b`'s
/// pre-order index; `off_size` the pre-order indexes of nodes whose size was off. Returns how
/// many changed.
fn pin_children(b: &mut BNode, k: usize, off_size: &std::collections::HashSet<usize>) -> usize {
    let mut n = 0;
    let mut ck = k + 1;
    for c in b.children.iter_mut() {
        let idx = ck;
        ck += c.count();
        if c.item.is_some_and(|it| it.absolute) || !off_size.contains(&idx) {
            continue;
        }
        if let Some(t) = &mut c.text
            && t.resize != TextResize::Fixed
        {
            t.resize = TextResize::Fixed;
            if let Some(f) = c.flow {
                // A pinned text layer is exactly its line box.
                c.rect = Rect::new(c.rect.x, c.rect.y, f.w, f.h);
            }
            n += 1;
        }
        let it = c.item.unwrap_or_default();
        let pinned = LayoutItem { sizing_h: Sizing::Fixed, sizing_v: Sizing::Fixed, ..it };
        if pinned != it {
            c.item = Some(pinned);
            n += 1;
        }
    }
    n
}

/// Lay the screen out with vanGogh and return the pre-order indexes of auto-layout containers whose
/// own box or whose children's boxes differ from Chrome's by more than [`TOLERANCE`].
pub fn verify(tree: &BNode) -> (Vec<usize>, std::collections::HashSet<usize>) {
    let mut em = Emitter::new("verify");
    em.screen(crate::doc::ScreenSpec {
        name: "verify".into(),
        tree,
        at: (0.0, 0.0),
        device: vangogh_schema::Device::Desktop,
        variant_of: None,
    });
    let placed = em.placed.clone();
    let Ok(doc) = em.finish() else { return ((0..placed.len()).collect(), Default::default()) };
    let actual: Vec<Rect> = placed
        .iter()
        .map(|(id, _, _)| {
            let n = doc.get(*id).unwrap();
            let t = doc.world_transform(*id).translation();
            Rect::new(t.x, t.y, n.size.w, n.size.h)
        })
        .collect();
    let mut bad = vec![];
    let mut k = 0;
    check(tree, &placed, &actual, &mut k, None, &mut bad);
    let off_size = placed
        .iter()
        .zip(&actual)
        .enumerate()
        .filter(|(_, ((_, e, kind), a))| {
            // Small differences add up along a row (Skia rounds text up to whole pixels).
            let _ = kind;
            (a.w - e.w).abs() > 0.25 || (a.h - e.h).abs() > 0.25
        })
        .map(|(i, _)| i)
        .collect();
    (bad, off_size)
}

/// Walk in pre-order. An auto-layout container fails when a child's box, relative to the
/// container, or its own size differs from Chrome's (so a container that is merely misplaced by
/// its parent doesn't fail itself); its own size being off also fails its auto-layout parent.
fn check(
    b: &BNode,
    placed: &[(vangogh_schema::NodeId, Rect, BKind)],
    actual: &[Rect],
    k: &mut usize,
    al_parent: Option<usize>,
    bad: &mut Vec<usize>,
) {
    let me = *k;
    *k += 1;
    let debug = std::env::var_os("LENS_DEBUG").is_some_and(|v| v == "all");
    let (e, a) = (placed[me].1, actual[me]);
    let slack = |c: &BNode| if c.kind == BKind::Text { 1.0 } else { 0.0 };
    if b.auto_layout.is_some() {
        let own_off = (a.w - e.w).abs() > TOLERANCE || (a.h - e.h).abs() > TOLERANCE;
        // Wrong size with its children in place: its parent sized it (a stretch vanGogh doesn't
        // reproduce), so the parent answers for it; without an auto-layout parent, it does.
        let mut fail = own_off && al_parent.is_none();
        if own_off {
            if let Some(p) = al_parent {
                bad.push(p);
            }
            if debug {
                eprintln!("  size: '{}' expected {:.1}×{:.1} got {:.1}×{:.1}", b.name, e.w, e.h, a.w, a.h);
            }
        }
        let mut ck = me + 1;
        for c in &b.children {
            let (ce, ca) = (placed[ck].1, actual[ck]);
            let sl = slack(c);
            let off = ((ca.x - a.x) - (ce.x - e.x)).abs() > TOLERANCE + sl
                || ((ca.y - a.y) - (ce.y - e.y)).abs() > TOLERANCE + sl
                || (ca.w - ce.w).abs() > TOLERANCE + sl
                || (ca.h - ce.h).abs() > TOLERANCE + sl;
            if off {
                fail = true;
                if debug {
                    eprintln!(
                        "  in '{}' {:?}: {:?} '{}' expected +({:.1},{:.1}) {:.1}×{:.1} got +({:.1},{:.1}) {:.1}×{:.1} item {:?}",
                        b.name,
                        b.auto_layout.as_ref().map(|l| (l.mode, l.gap, l.main_align)),
                        c.kind,
                        c.name,
                        ce.x - e.x,
                        ce.y - e.y,
                        ce.w,
                        ce.h,
                        ca.x - a.x,
                        ca.y - a.y,
                        ca.w,
                        ca.h,
                        c.item.map(|i| (i.sizing_h, i.sizing_v, i.absolute)),
                    );
                }
            }
            ck += c.count();
        }
        if fail {
            bad.push(me);
        }
    }
    let next = if b.auto_layout.is_some() { Some(me) } else { None };
    for c in &b.children {
        check(c, placed, actual, k, next, bad);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_tracks_parse() {
        assert_eq!(
            tracks("repeat(3, minmax(0px, 1fr))").unwrap(),
            vec![GridTrack::Fr { fr: 1.0 }, GridTrack::Fr { fr: 1.0 }, GridTrack::Fr { fr: 1.0 }]
        );
        assert_eq!(
            tracks("200px 1fr max-content").unwrap(),
            vec![GridTrack::Fixed { size: 200.0 }, GridTrack::Fr { fr: 1.0 }, GridTrack::Hug]
        );
        assert!(tracks("minmax(200px, 1fr)").is_none());
        assert_eq!(grid_line("auto", "span 2"), Some(GridLine { start: None, span: 2 }));
        assert_eq!(grid_line("2", "4"), Some(GridLine { start: Some(1), span: 2 }));
        assert_eq!(grid_line("auto", "auto"), None);
    }

    #[test]
    fn gaps() {
        assert_eq!(uniform(&[8.0, 8.2, 7.9]), Some(8.0));
        assert_eq!(uniform(&[8.0, 16.0]), None);
    }
}
