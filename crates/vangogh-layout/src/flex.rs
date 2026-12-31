//! Horizontal / vertical auto layout: a CSS flexbox subset with Figma semantics.
//!
//! Order of resolution (CSS Flexbox § 9, specialised):
//! 1. Container size on each axis: imposed (`outer`) or, for a vertical stack with an unknown
//!    width that does not wrap, its width is resolved first from the items' max-content widths
//!    (like CSS, where a column flex container's inline size is known before its items are laid
//!    out).
//! 2. Items' hypothetical main sizes: Fixed → stored size, Hug → content, Fill → 0 (flex basis 0,
//!    clamped by min/max). Where the container hugs the main axis, Fill behaves like Hug.
//! 3. Wrap into lines (greedy, by hypothetical outer sizes plus the minimum gap).
//! 4. Resolve Fill sizes per line with CSS's iterative min/max freezing (§ 9.7).
//! 5. Cross sizes: Fixed → stored, Hug → content at the resolved main size, Fill → stretched to the
//!    line. Line cross size: the container's inner cross size for a single line with a known
//!    cross size; otherwise the largest item (baseline-aligned items count by ascent + descent).
//! 6. Positions: main-axis distribution (start / center / end / space-between), line alignment
//!    (`wrap_content_align`), per-item cross alignment including baselines.
//!
//! **RTL** ([`Direction::Rtl`]): solved as LTR with the container's left / right insets and the
//! items' left / right margins swapped, then every x mirrored inside the container. That is CSS:
//! the main-start (rows) or cross-start (columns) edge is the right one, so a row flows right to
//! left, `flex-start` packs right, and a column's wrapped lines advance leftwards. Sizes never
//! depend on the direction.

use crate::style::{Align, AutoLayout, Axes, Axis, Direction, Gap, LayoutMode, MainAlign, Sizing};
use crate::tree::{Baselines, Known, LayoutTree, Placed};
use crate::{Rect, Size};

/// Result of a container pass.
pub(crate) struct ContainerResult {
    pub size: Size,
    pub placed: Vec<Placed>,
    pub baselines: Baselines,
}

#[derive(Debug, Clone, Copy)]
struct Item {
    idx: usize,
    m_start: f64,
    m_end: f64,
    c_start: f64,
    c_end: f64,
    main_sizing: Sizing,
    cross_sizing: Sizing,
    /// Definite cross size used while measuring the main size.
    cross_known: Option<f64>,
    base: f64,
    hyp: f64,
    main: f64,
    frozen: bool,
    cross: f64,
    /// Participates in baseline alignment; `baseline` is its ascent from the border-box top.
    baseline_aligned: bool,
    baseline: f64,
    align: Align,
}

impl Item {
    fn outer_hyp(&self) -> f64 {
        self.hyp + self.m_start + self.m_end
    }
    fn outer_main(&self) -> f64 {
        self.main + self.m_start + self.m_end
    }
    fn outer_cross(&self) -> f64 {
        self.cross + self.c_start + self.c_end
    }
}

pub(crate) fn run(t: &LayoutTree, i: usize, outer: Known, full: bool) -> ContainerResult {
    let s = t.style_of(i);
    let al: &AutoLayout = s.layout.as_ref().expect("flex container");
    let main = if al.mode == LayoutMode::Vertical { Axis::Y } else { Axis::X };
    let cross = main.cross();
    let rtl = s.direction == Direction::Rtl;
    let insets = t.insets(i).start_first(s.direction);
    let ins_main = insets.sum(main);
    let ins_cross = insets.sum(cross);
    let gap = al.gap.min();
    let space_between = matches!(al.gap, Gap::Auto) || al.main_align == MainAlign::SpaceBetween;
    let mut outer_main = outer.on(main);
    let mut outer_cross = outer.on(cross);
    let hug_main = s.sizing.on(main) == Sizing::Hug || outer_main.is_none();

    let mut items: Vec<Item> = Vec::new();
    for &c in t.children_of(i) {
        let cs = t.style_of(c);
        if !cs.visible || cs.absolute {
            continue;
        }
        let m = t.margins(i, c).start_first(s.direction);
        let mut main_sizing = cs.sizing.on(main);
        // In a container that hugs its main axis there's no space to fill: the item takes its
        // content size (step 2: an empty shape's is 0, clamped by min), as CSS's max-content
        // contribution does — never its stored size, which the last layout wrote, or a layout
        // of the result would move it again.
        if main_sizing == Sizing::Fill && hug_main {
            main_sizing = Sizing::Hug;
        }
        let mut align = cs.align_self.unwrap_or(al.cross_align);
        if align == Align::Baseline && main == Axis::Y {
            align = Align::Start;
        }
        items.push(Item {
            idx: c,
            m_start: m.start(main),
            m_end: m.end(main),
            c_start: m.start(cross),
            c_end: m.end(cross),
            main_sizing,
            cross_sizing: cs.sizing.on(cross),
            cross_known: None,
            base: 0.0,
            hyp: 0.0,
            main: 0.0,
            frozen: false,
            cross: 0.0,
            baseline_aligned: false,
            baseline: 0.0,
            align,
        });
    }

    // 1. A vertical stack's unknown width is resolved before its items (CSS column flexbox).
    if main == Axis::Y && outer_cross.is_none() && !al.wrap {
        let content = items
            .iter()
            .map(|it| it.c_start + it.c_end + content_size(t, it.idx, cross, it.cross_sizing, Axes::splat(None)))
            .fold(0.0, f64::max);
        outer_cross = Some(s.clamp(cross, content + ins_cross));
    }
    let inner_main = outer_main.map(|m| (m - ins_main).max(0.0));
    let inner_cross = outer_cross.map(|c| (c - ins_cross).max(0.0));

    // 2. Hypothetical main sizes.
    for it in &mut items {
        let cs = t.style_of(it.idx);
        it.cross_known = match (it.cross_sizing, inner_cross) {
            (Sizing::Fill, Some(ic)) if !al.wrap => Some(cs.clamp(cross, ic - it.c_start - it.c_end)),
            (Sizing::Fill, _) => None,
            _ => t.own_size(it.idx, cross),
        };
        if it.main_sizing == Sizing::Fill {
            it.base = 0.0;
            it.hyp = cs.clamp(main, 0.0);
        } else {
            let mut known: Known = Axes::splat(None);
            *known.get_mut(cross) = it.cross_known;
            it.hyp = content_size(t, it.idx, main, cs.sizing.on(main), known);
            it.base = it.hyp;
        }
    }

    // 3. Lines (ranges into `items`).
    let mut lines: Vec<(usize, usize)> = Vec::new();
    match inner_main {
        Some(limit) if al.wrap && !items.is_empty() => {
            let mut start = 0;
            let mut used = items[0].outer_hyp();
            for (k, it) in items.iter().enumerate().skip(1) {
                let next = used + gap + it.outer_hyp();
                // A 1e-9 px tolerance keeps float noise (e.g. 0.1 + 0.2) from breaking a line
                // that fits exactly.
                if next > limit + 1e-9 {
                    lines.push((start, k));
                    start = k;
                    used = it.outer_hyp();
                } else {
                    used = next;
                }
            }
            lines.push((start, items.len()));
        }
        _ => lines.push((0, items.len())),
    }

    // 4. Main sizes.
    for &(a, b) in &lines {
        let line = &mut items[a..b];
        match inner_main {
            Some(limit) if !hug_main => resolve_flexible(t, main, line, limit, gap),
            _ => line.iter_mut().for_each(|it| it.main = it.hyp),
        }
    }

    // 5. Cross sizes and baselines.
    for it in &mut items {
        it.cross = match it.cross_known {
            Some(v) => v,
            None => {
                let mut known: Known = Axes::splat(None);
                *known.get_mut(main) = Some(it.main);
                content_size(t, it.idx, cross, it.cross_sizing, known)
            }
        };
        it.baseline_aligned = it.align == Align::Baseline && it.cross_sizing != Sizing::Fill;
        if it.baseline_aligned {
            let size = sized(main, it.main, it.cross);
            it.baseline = t.baselines(it.idx, size).first.unwrap_or(it.cross);
        }
    }
    let single = !al.wrap;
    let mut line_cross: Vec<f64> = lines
        .iter()
        .map(|&(a, b)| {
            if single && let Some(ic) = inner_cross {
                return ic;
            }
            let (mut largest, mut above, mut below) = (0.0f64, 0.0f64, 0.0f64);
            for it in &items[a..b] {
                if it.baseline_aligned {
                    let up = it.c_start + it.baseline;
                    above = above.max(up);
                    below = below.max(it.outer_cross() - up);
                } else {
                    largest = largest.max(it.outer_cross());
                }
            }
            let mut l = largest.max(above + below);
            if single {
                if let Some(mx) = s.max.on(cross) {
                    l = l.min(mx - ins_cross);
                }
                if let Some(mn) = s.min.on(cross) {
                    l = l.max(mn - ins_cross);
                }
                l = l.max(0.0);
            }
            l
        })
        .collect();
    // Stretch Fill items to their line.
    for (li, &(a, b)) in lines.iter().enumerate() {
        for it in &mut items[a..b] {
            if it.cross_sizing == Sizing::Fill && it.cross_known.is_none() {
                let cs = t.style_of(it.idx);
                it.cross = cs.clamp(cross, line_cross[li] - it.c_start - it.c_end);
            }
        }
    }

    // Container size.
    let content_main = lines
        .iter()
        .map(|&(a, b)| items[a..b].iter().map(Item::outer_main).sum::<f64>() + gap * (b - a).saturating_sub(1) as f64)
        .fold(0.0, f64::max);
    let content_cross = line_cross.iter().sum::<f64>() + al.cross_gap * lines.len().saturating_sub(1) as f64;
    let out_main = *outer_main.get_or_insert_with(|| s.clamp(main, content_main.max(0.0) + ins_main));
    let out_cross = *outer_cross.get_or_insert_with(|| s.clamp(cross, content_cross + ins_cross));
    let size = sized(main, out_main, out_cross);
    if !full {
        return ContainerResult { size, placed: Vec::new(), baselines: Baselines::default() };
    }

    // 6. Positions.
    let inner_main_f = (out_main - ins_main).max(0.0);
    let inner_cross_f = (out_cross - ins_cross).max(0.0);
    if single {
        line_cross[0] = inner_cross_f;
    }
    let (mut line_pos, line_extra) = if single {
        (0.0, 0.0)
    } else {
        let free = inner_cross_f - content_cross;
        distribute(al.wrap_content_align, free, lines.len())
    };
    let mut placed = Vec::with_capacity(items.len());
    for (li, &(a, b)) in lines.iter().enumerate() {
        let line = &items[a..b];
        let used = line.iter().map(Item::outer_main).sum::<f64>() + gap * (b - a).saturating_sub(1) as f64;
        let free = inner_main_f - used;
        let how = if space_between { MainAlign::SpaceBetween } else { al.main_align };
        let (mut cursor, extra) = distribute(how, free, b - a);
        let lc = line_cross[li];
        let max_above =
            line.iter().filter(|it| it.baseline_aligned).map(|it| it.c_start + it.baseline).fold(0.0, f64::max);
        for it in line {
            let main_pos = cursor + it.m_start;
            cursor += it.outer_main() + gap + extra;
            let cross_off = if it.cross_sizing == Sizing::Fill {
                it.c_start
            } else if it.baseline_aligned {
                max_above - it.baseline
            } else {
                match it.align {
                    Align::Start | Align::Baseline => it.c_start,
                    Align::Center => (lc - it.outer_cross()) / 2.0 + it.c_start,
                    Align::End => lc - it.outer_cross() + it.c_start,
                }
            };
            let mp = insets.start(main) + main_pos;
            let cp = insets.start(cross) + line_pos + cross_off;
            let mut rect = match main {
                Axis::X => Rect::new(mp, cp, it.main, it.cross),
                Axis::Y => Rect::new(cp, mp, it.cross, it.main),
            };
            if rtl {
                rect.x = size.width - rect.x - rect.width;
            }
            placed.push(Placed { child: it.idx, rect });
        }
        line_pos += lc + al.cross_gap + line_extra;
    }

    let baselines = flow_baselines(t, &placed);
    ContainerResult { size, placed, baselines }
}

/// The content size of an item on `axis`. Nodes that cannot hug (shapes, plain frames) have no
/// content to size to when they Fill an indefinite cross axis, so they contribute 0 (clamped by
/// min/max), like an empty `align-self: stretch` box in CSS.
pub(crate) fn content_size(t: &LayoutTree, c: usize, axis: Axis, sizing: Sizing, known: Known) -> f64 {
    if sizing == Sizing::Fill && !t.can_hug(c) { t.style_of(c).clamp(axis, 0.0) } else { t.measure(c, known).on(axis) }
}

/// First / last baselines of a flow container: the first (last) in-flow item, in flow order, that
/// has one.
pub(crate) fn flow_baselines(t: &LayoutTree, placed: &[Placed]) -> Baselines {
    let first = placed
        .iter()
        .find_map(|p| t.baselines(p.child, Size::new(p.rect.width, p.rect.height)).first.map(|b| p.rect.y + b));
    let last = placed
        .iter()
        .rev()
        .find_map(|p| t.baselines(p.child, Size::new(p.rect.width, p.rect.height)).last.map(|b| p.rect.y + b));
    Baselines { first, last }
}

fn sized(main: Axis, m: f64, c: f64) -> Size {
    match main {
        Axis::X => Size::new(m, c),
        Axis::Y => Size::new(c, m),
    }
}

/// Start offset and extra spacing between `n` items for `free` space.
fn distribute(how: MainAlign, free: f64, n: usize) -> (f64, f64) {
    match how {
        MainAlign::Start => (0.0, 0.0),
        MainAlign::Center => (free / 2.0, 0.0),
        MainAlign::End => (free, 0.0),
        MainAlign::SpaceBetween => {
            if free > 0.0 && n > 1 {
                (0.0, free / (n - 1) as f64)
            } else {
                (0.0, 0.0)
            }
        }
    }
}

/// CSS Flexbox § 9.7 "Resolving Flexible Lengths" for one line. Fill items have
/// `flex: 1 1 0`; everything else is inflexible at its hypothetical size.
fn resolve_flexible(t: &LayoutTree, main: Axis, line: &mut [Item], inner: f64, gap: f64) {
    let gaps = gap * line.len().saturating_sub(1) as f64;
    let sum_hyp: f64 = line.iter().map(Item::outer_hyp).sum();
    let growing = sum_hyp + gaps < inner;
    for it in line.iter_mut() {
        // Fill items have a zero flex basis, so their scaled shrink factor (`shrink × basis`) is 0:
        // when shrinking, nothing is flexible and every item keeps its hypothetical size.
        it.frozen = it.main_sizing != Sizing::Fill || !growing || it.base > it.hyp;
        it.main = if it.frozen { it.hyp } else { it.base };
    }
    let outer_sum = |line: &[Item]| -> f64 {
        line.iter().map(|it| if it.frozen { it.outer_main() } else { it.base + it.m_start + it.m_end }).sum()
    };
    loop {
        if line.iter().all(|it| it.frozen) {
            break;
        }
        let remaining = inner - outer_sum(line) - gaps;
        // Every Fill item has grow factor 1, so the factor sum is ≥ 1 and CSS's "sum of factors
        // below 1" adjustment never applies; shares are equal.
        let factors = line.iter().filter(|it| !it.frozen).count() as f64;
        let mut violation = 0.0;
        let mut flags: Vec<i8> = vec![0; line.len()];
        for (k, it) in line.iter_mut().enumerate() {
            if it.frozen {
                continue;
            }
            let target = it.base + remaining / factors;
            let clamped = t.style_of(it.idx).clamp(main, target);
            violation += clamped - target;
            flags[k] = if clamped > target {
                1
            } else if clamped < target {
                -1
            } else {
                0
            };
            it.main = clamped;
        }
        for (k, it) in line.iter_mut().enumerate() {
            if it.frozen {
                continue;
            }
            if violation == 0.0 || (violation > 0.0 && flags[k] > 0) || (violation < 0.0 && flags[k] < 0) {
                it.frozen = true;
            }
        }
    }
}
