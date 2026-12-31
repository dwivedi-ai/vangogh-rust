//! Grid auto layout: placement (CSS Grid § 8.5, sparse, row-major) and track sizing
//! (CSS Grid § 11) specialised to our three track kinds.
//!
//! # Track sizing
//!
//! Our tracks map to CSS as `Fixed(px)` → `<length>`, `Hug` → `max-content`,
//! `Fr(f)` → `minmax(0, <f>fr)`. With these, CSS § 11 reduces to:
//!
//! 1. Fixed tracks are their size; Hug and Fr tracks start at 0. A Hug track's growth limit is
//!    "infinite" until an item sizes it.
//! 2. Items spanning one Hug track (and no Fr track) set it to their largest outer size.
//! 3. Items spanning several tracks (no Fr track), in groups of increasing span: the part of the
//!    item's size not covered by the spanned tracks and inner gaps is split equally among the
//!    spanned Hug tracks that have no size from items yet; if there are none, among all spanned
//!    Hug tracks (CSS "distribute space beyond limits"). Within a group, each track takes the
//!    largest increase any item asks of it. Every Hug track spanned by the group then counts as
//!    sized.
//! 4. Fr tracks: with a definite container size, `fr = max(0, leftover) / max(1, Σ factors)`
//!    (CSS: a factor sum below 1 leaves space unused). With an indefinite size (Hug container),
//!    `fr` is the largest of, for every item crossing Fr tracks,
//!    `(item size − spanned non-Fr tracks − inner gaps) / max(1, Σ spanned factors)`; then the
//!    container size follows and tracks are re-resolved against it (CSS does the same two passes).
//!
//! Items crossing an Fr track never size Hug tracks (CSS § 11.5 step 3 skips them, and step 4 is
//! a no-op because `minmax(0, …)` has a fixed minimum). Every item has a single size contribution:
//! Fixed → its size, Hug → its content size, Fill → its content size (0 for nodes without
//! content). This matches CSS for items whose min-content and max-content sizes agree, which is
//! the case for everything except wrapping text (see the README's deviations table).
//!
//! # RTL
//!
//! Under [`Direction::Rtl`] column 0 is the rightmost (CSS: column lines are numbered from the
//! inline-start edge) and `start` alignment in a cell is its right edge: the grid is solved as
//! LTR with left / right insets and margins swapped, then x is mirrored inside the container.
//! Placement and track sizes do not depend on the direction.

use crate::flex::{ContainerResult, content_size, flow_baselines};
use crate::style::{Align, Axes, Axis, Direction, GridPlacement, MainAlign, Sizing, Track};
use crate::tree::{Known, LayoutTree, Placed};
use crate::{Rect, Size};

#[derive(Debug, Clone, Copy, Default)]
struct Item {
    idx: usize,
    col: usize,
    col_span: usize,
    row: usize,
    row_span: usize,
    req_col: Option<usize>,
    req_row: Option<usize>,
    placed: bool,
    width: f64,
}

impl Item {
    fn new(idx: usize, p: GridPlacement) -> Self {
        Self {
            idx,
            col_span: p.column.span.max(1) as usize,
            row_span: p.row.span.max(1) as usize,
            req_col: p.column.start.map(|v| v as usize),
            req_row: p.row.start.map(|v| v as usize),
            ..Self::default()
        }
    }
}

/// Resolve in-flow children in document order without measuring or sizing tracks.
/// Returns zero-based (column, row) origins. As for a layout tree, callers should
/// bound track counts, starts and spans when reading untrusted documents.
pub fn grid_positions(
    placements: impl IntoIterator<Item = GridPlacement>,
    explicit_columns: usize,
) -> impl Iterator<Item = (usize, usize)> {
    let mut items: Vec<_> = placements.into_iter().enumerate().map(|(i, p)| Item::new(i, p)).collect();
    place(&mut items, explicit_columns, 0);
    items.into_iter().map(|it| (it.col, it.row))
}

/// A grid's placement and track sizes at a given outer size (shared by [`run`] and [`geometry`]).
struct Solved {
    items: Vec<Item>,
    cols: Vec<f64>,
    rows: Vec<f64>,
    size: Size,
}

fn solve(t: &LayoutTree, i: usize, outer: Known) -> Solved {
    let s = t.style_of(i);
    let al = s.layout.as_ref().expect("grid container");
    let g = &al.grid;
    let insets = t.insets(i);
    let (ins_x, ins_y) = (insets.sum(Axis::X), insets.sum(Axis::Y));

    let mut items: Vec<Item> = t
        .children_of(i)
        .iter()
        .filter(|&&c| {
            let cs = t.style_of(c);
            cs.visible && !cs.absolute
        })
        .map(|&c| Item::new(c, t.style_of(c).grid))
        .collect();
    let (ncols, nrows) = place(&mut items, g.columns.len(), g.rows.len());
    let col_tracks = tracks(&g.columns, ncols);
    let row_tracks = tracks(&g.rows, nrows);

    // Columns.
    let col_items: Vec<Contribution> = items
        .iter()
        .map(|it| {
            let m = t.margins(i, it.idx);
            let sizing = t.style_of(it.idx).sizing.x;
            Contribution {
                start: it.col,
                span: it.col_span,
                size: m.sum(Axis::X) + content_size(t, it.idx, Axis::X, sizing, Axes::splat(None)),
            }
        })
        .collect();
    let (out_w, cols) = resolve_axis(&col_tracks, &col_items, g.column_gap, outer.x, ins_x, |v| s.clamp(Axis::X, v));

    // Rows (items know their widths now).
    for it in &mut items {
        let cs = t.style_of(it.idx);
        let m = t.margins(i, it.idx);
        it.width = match cs.sizing.x {
            Sizing::Fill => cs.clamp(Axis::X, span_size(&cols, it.col, it.col_span, g.column_gap) - m.sum(Axis::X)),
            _ => t.measure(it.idx, Axes::splat(None)).width,
        };
    }
    let row_items: Vec<Contribution> = items
        .iter()
        .map(|it| {
            let m = t.margins(i, it.idx);
            let sizing = t.style_of(it.idx).sizing.y;
            Contribution {
                start: it.row,
                span: it.row_span,
                size: m.sum(Axis::Y) + content_size(t, it.idx, Axis::Y, sizing, Axes::new(Some(it.width), None)),
            }
        })
        .collect();
    let (out_h, rows) = resolve_axis(&row_tracks, &row_items, g.row_gap, outer.y, ins_y, |v| s.clamp(Axis::Y, v));

    Solved { items, cols, rows, size: Size::new(out_w, out_h) }
}

/// Columns and rows of a grid container and where its items sit, as laid out at `size`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridGeometry {
    /// Each column's left edge (from the container's left edge, padding included) and width, in
    /// column order: under RTL column 0 is the rightmost.
    pub columns: Vec<(f64, f64)>,
    /// Each row's top edge (from the container's top edge) and height.
    pub rows: Vec<(f64, f64)>,
    /// Space between columns.
    pub column_gap: f64,
    /// Space between rows.
    pub row_gap: f64,
    /// The cell area of each child in the flow (hidden and absolute children have none).
    pub cells: Vec<GridCell>,
}

/// Where one child sits in a grid: 0-based start track and span on each axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridCell {
    /// The child.
    pub child: crate::NodeId,
    /// First column.
    pub column: usize,
    /// Columns spanned (≥ 1).
    pub column_span: usize,
    /// First row.
    pub row: usize,
    /// Rows spanned (≥ 1).
    pub row_span: usize,
}

pub(crate) fn geometry(t: &LayoutTree, i: usize, size: Size) -> GridGeometry {
    let g = &t.style_of(i).layout.as_ref().expect("grid container").grid;
    let dir = t.style_of(i).direction;
    let rtl = dir == Direction::Rtl;
    let insets = t.insets(i).start_first(dir);
    let Solved { items, cols, rows, .. } = solve(t, i, Axes::new(Some(size.width), Some(size.height)));
    let edges = |sizes: &[f64], gap: f64, from: f64| -> Vec<(f64, f64)> {
        (0..sizes.len()).map(|k| (from + track_start(sizes, k, gap), sizes[k])).collect()
    };
    let mut columns = edges(&cols, g.column_gap, insets.left);
    if rtl {
        columns.iter_mut().for_each(|(x, w)| *x = size.width - *x - *w);
    }
    GridGeometry {
        columns,
        rows: edges(&rows, g.row_gap, insets.top),
        column_gap: g.column_gap,
        row_gap: g.row_gap,
        cells: items
            .iter()
            .map(|it| GridCell {
                child: t.id_of(it.idx),
                column: it.col,
                column_span: it.col_span,
                row: it.row,
                row_span: it.row_span,
            })
            .collect(),
    }
}

pub(crate) fn run(t: &LayoutTree, i: usize, outer: Known, full: bool) -> ContainerResult {
    let s = t.style_of(i);
    let al = s.layout.as_ref().expect("grid container");
    let g = &al.grid;
    let rtl = s.direction == Direction::Rtl;
    let insets = t.insets(i).start_first(s.direction);
    let Solved { items, cols, rows, size } = solve(t, i, outer);
    if !full {
        return ContainerResult { size, placed: Vec::new(), baselines: Default::default() };
    }

    let justify_default = match al.main_align {
        MainAlign::Start | MainAlign::SpaceBetween => Align::Start,
        MainAlign::Center => Align::Center,
        MainAlign::End => Align::End,
    };
    let mut placed = Vec::with_capacity(items.len());
    let mut order: Vec<(usize, usize, usize)> = Vec::with_capacity(items.len());
    for it in &items {
        let cs = t.style_of(it.idx);
        let m = t.margins(i, it.idx).start_first(s.direction);
        let area_x = insets.left + track_start(&cols, it.col, g.column_gap);
        let area_y = insets.top + track_start(&rows, it.row, g.row_gap);
        let area_w = span_size(&cols, it.col, it.col_span, g.column_gap);
        let area_h = span_size(&rows, it.row, it.row_span, g.row_gap);
        let w = it.width;
        let h = match cs.sizing.y {
            Sizing::Fill => cs.clamp(Axis::Y, area_h - m.sum(Axis::Y)),
            _ => t.measure(it.idx, Axes::new(Some(w), None)).height,
        };
        let jx = if cs.sizing.x == Sizing::Fill { Align::Start } else { cs.justify_self.unwrap_or(justify_default) };
        let jy = if cs.sizing.y == Sizing::Fill { Align::Start } else { cs.align_self.unwrap_or(al.cross_align) };
        let mut x = area_x + m.left + offset(jx, area_w - (w + m.sum(Axis::X)));
        if rtl {
            x = size.width - x - w;
        }
        let y = area_y + m.top + offset(jy, area_h - (h + m.sum(Axis::Y)));
        order.push((it.row, it.col, placed.len()));
        placed.push(Placed { child: it.idx, rect: Rect::new(x, y, w, h) });
    }
    order.sort_unstable();
    let row_major: Vec<Placed> = order.iter().map(|&(_, _, k)| placed[k]).collect();
    let baselines = flow_baselines(t, &row_major);
    ContainerResult { size, placed, baselines }
}

fn offset(a: Align, free: f64) -> f64 {
    match a {
        Align::Start | Align::Baseline => 0.0,
        Align::Center => free / 2.0,
        Align::End => free,
    }
}

fn tracks(defined: &[Track], n: usize) -> Vec<Track> {
    let mut v: Vec<Track> = defined.to_vec();
    if v.len() < n {
        v.resize(n, Track::Hug);
    }
    v
}

fn track_start(sizes: &[f64], k: usize, gap: f64) -> f64 {
    sizes[..k].iter().sum::<f64>() + gap * k as f64
}

fn span_size(sizes: &[f64], start: usize, span: usize, gap: f64) -> f64 {
    sizes[start..start + span].iter().sum::<f64>() + gap * (span - 1) as f64
}

/// Size one axis: returns the container's outer size and the track sizes.
fn resolve_axis(
    tracks: &[Track],
    items: &[Contribution],
    gap: f64,
    outer: Option<f64>,
    insets: f64,
    clamp: impl Fn(f64) -> f64,
) -> (f64, Vec<f64>) {
    match outer {
        Some(o) => (o, size_tracks(tracks, items, gap, Some((o - insets).max(0.0)))),
        None => {
            let sizes = size_tracks(tracks, items, gap, None);
            let o = clamp(total(&sizes, gap) + insets);
            (o, size_tracks(tracks, items, gap, Some((o - insets).max(0.0))))
        }
    }
}

fn total(sizes: &[f64], gap: f64) -> f64 {
    sizes.iter().sum::<f64>() + gap * sizes.len().saturating_sub(1) as f64
}

/// An item's outer size along one axis and the tracks it spans.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Contribution {
    pub start: usize,
    pub span: usize,
    pub size: f64,
}

/// CSS Grid § 11 for `Fixed` / `Hug` (max-content) / `Fr` (`minmax(0, fr)`) tracks. `avail` is the
/// definite inner size, `None` when the container hugs.
pub(crate) fn size_tracks(tracks: &[Track], items: &[Contribution], gap: f64, avail: Option<f64>) -> Vec<f64> {
    let n = tracks.len();
    let mut size: Vec<f64> = tracks.iter().map(|t| if let Track::Fixed(v) = t { *v } else { 0.0 }).collect();
    // A Hug track's growth limit is finite once an item has sized it.
    let mut sized = vec![false; n];
    let crosses_fr = |c: &Contribution| tracks[c.start..c.start + c.span].iter().any(|t| matches!(t, Track::Fr(_)));

    // Span 1.
    for c in items.iter().filter(|c| c.span == 1 && !crosses_fr(c)) {
        if tracks[c.start] == Track::Hug {
            size[c.start] = size[c.start].max(c.size);
            sized[c.start] = true;
        }
    }
    // Larger spans, grouped by span, ascending.
    let mut spans: Vec<usize> = items.iter().filter(|c| c.span > 1).map(|c| c.span).collect();
    spans.sort_unstable();
    spans.dedup();
    for span in spans {
        let mut planned = vec![0.0f64; n];
        let mut touched = vec![false; n];
        for c in items.iter().filter(|c| c.span == span && !crosses_fr(c)) {
            let range = c.start..c.start + span;
            let hug: Vec<usize> = range.clone().filter(|&k| tracks[k] == Track::Hug).collect();
            if hug.is_empty() {
                continue;
            }
            hug.iter().for_each(|&k| touched[k] = true);
            let extra = c.size - range.map(|k| size[k]).sum::<f64>() - gap * (span - 1) as f64;
            if extra <= 0.0 {
                continue;
            }
            let fresh: Vec<usize> = hug.iter().copied().filter(|&k| !sized[k]).collect();
            let targets = if fresh.is_empty() { hug } else { fresh };
            let share = extra / targets.len() as f64;
            for k in targets {
                planned[k] = planned[k].max(share);
            }
        }
        for k in 0..n {
            size[k] += planned[k];
            sized[k] |= touched[k];
        }
    }

    // Flexible tracks.
    let flex_sum = |range: std::ops::Range<usize>| -> f64 {
        tracks[range].iter().map(|t| if let Track::Fr(f) = t { *f } else { 0.0 }).sum()
    };
    if tracks.iter().any(|t| matches!(t, Track::Fr(_))) {
        let fr = match avail {
            Some(a) => {
                let fixed: f64 = (0..n).filter(|&k| !matches!(tracks[k], Track::Fr(_))).map(|k| size[k]).sum();
                let leftover = a - fixed - gap * n.saturating_sub(1) as f64;
                if leftover <= 0.0 { 0.0 } else { leftover / flex_sum(0..n).max(1.0) }
            }
            None => items
                .iter()
                .filter(|c| crosses_fr(c))
                .map(|c| {
                    let range = c.start..c.start + c.span;
                    let fixed: f64 =
                        range.clone().filter(|&k| !matches!(tracks[k], Track::Fr(_))).map(|k| size[k]).sum();
                    let leftover = c.size - fixed - gap * (c.span - 1) as f64;
                    leftover / flex_sum(range).max(1.0)
                })
                .fold(0.0, f64::max),
        };
        for k in 0..n {
            if let Track::Fr(f) = tracks[k] {
                size[k] = (fr * f).max(0.0);
            }
        }
    }
    size
}

/// CSS Grid § 8.5 auto-placement (sparse, row-major). Returns the implicit grid size.
fn place(items: &mut [Item], explicit_cols: usize, explicit_rows: usize) -> (usize, usize) {
    let mut ncols = explicit_cols;
    for it in items.iter() {
        ncols = ncols.max(it.req_col.unwrap_or(0) + it.col_span);
    }
    let mut occ = Occupancy { cells: Vec::new(), cols: ncols };

    // 1. Fully definite items.
    for it in items.iter_mut() {
        if let (Some(r), Some(c)) = (it.req_row, it.req_col) {
            (it.row, it.col, it.placed) = (r, c, true);
            occ.mark(r, c, it.row_span, it.col_span);
        }
    }
    // 2. Items locked to a row.
    let mut row_cursor: Vec<usize> = Vec::new();
    for it in items.iter_mut() {
        if let (Some(r), None) = (it.req_row, it.req_col) {
            if row_cursor.len() <= r {
                row_cursor.resize(r + 1, 0);
            }
            let mut c = row_cursor[r];
            while !occ.free(r, c, it.row_span, it.col_span) {
                c += 1;
            }
            occ.grow_cols(c + it.col_span);
            (it.row, it.col, it.placed) = (r, c, true);
            occ.mark(r, c, it.row_span, it.col_span);
            row_cursor[r] = c + it.col_span;
        }
    }
    // 4. Everything else, with the auto-placement cursor.
    let (mut cr, mut cc) = (0usize, 0usize);
    for it in items.iter_mut().filter(|it| !it.placed) {
        if let Some(col) = it.req_col {
            if col < cc {
                cr += 1;
            }
            cc = col;
            while !occ.free(cr, cc, it.row_span, it.col_span) {
                cr += 1;
            }
        } else {
            loop {
                if cc + it.col_span > occ.cols {
                    cr += 1;
                    cc = 0;
                    continue;
                }
                if occ.free(cr, cc, it.row_span, it.col_span) {
                    break;
                }
                cc += 1;
            }
        }
        (it.row, it.col, it.placed) = (cr, cc, true);
        occ.mark(cr, cc, it.row_span, it.col_span);
    }
    let nrows = items.iter().map(|it| it.row + it.row_span).fold(explicit_rows, usize::max);
    (occ.cols, nrows)
}

struct Occupancy {
    cells: Vec<Vec<bool>>,
    cols: usize,
}

impl Occupancy {
    fn grow_cols(&mut self, cols: usize) {
        if cols > self.cols {
            self.cols = cols;
            for r in &mut self.cells {
                r.resize(cols, false);
            }
        }
    }

    fn free(&self, r: usize, c: usize, rs: usize, cs: usize) -> bool {
        (r..r + rs)
            .all(|r| (c..c + cs).all(|c| !self.cells.get(r).and_then(|row| row.get(c)).copied().unwrap_or(false)))
    }

    fn mark(&mut self, r: usize, c: usize, rs: usize, cs: usize) {
        self.grow_cols(c + cs);
        if self.cells.len() < r + rs {
            self.cells.resize(r + rs, vec![false; self.cols]);
        }
        for row in &mut self.cells[r..r + rs] {
            for cell in &mut row[c..c + cs] {
                *cell = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(start: usize, span: usize, size: f64) -> Contribution {
        Contribution { start, span, size }
    }

    #[test]
    fn fixed_hug_fr() {
        let t = [Track::Fixed(50.0), Track::Hug, Track::Fr(1.0), Track::Fr(3.0)];
        let s = size_tracks(&t, &[c(1, 1, 30.0), c(1, 1, 40.0), c(2, 1, 999.0)], 10.0, Some(400.0));
        // leftover = 400 - 50 - 40 - 30 = 280 → fr = 70.
        assert_eq!(s, vec![50.0, 40.0, 70.0, 210.0]);
    }

    #[test]
    fn spanning_item_prefers_tracks_without_items() {
        // CSS: A is sized by its own item (frozen at its growth limit), B gets all the extra.
        let t = [Track::Hug, Track::Hug];
        let s = size_tracks(&t, &[c(0, 1, 50.0), c(0, 2, 200.0)], 0.0, None);
        assert_eq!(s, vec![50.0, 150.0]);
    }

    #[test]
    fn spanning_item_beyond_limits_splits_equally() {
        let t = [Track::Hug, Track::Hug];
        let s = size_tracks(&t, &[c(0, 1, 50.0), c(1, 1, 10.0), c(0, 2, 110.0)], 10.0, None);
        // extra = 110 - 60 - 10 = 40 → +20 each.
        assert_eq!(s, vec![70.0, 30.0]);
    }

    #[test]
    fn spanning_over_fixed_counts_fixed_size() {
        let t = [Track::Fixed(30.0), Track::Hug];
        let s = size_tracks(&t, &[c(0, 2, 100.0)], 5.0, None);
        assert_eq!(s, vec![30.0, 65.0]);
    }

    #[test]
    fn items_crossing_fr_do_not_size_hug_tracks() {
        let t = [Track::Hug, Track::Fr(1.0)];
        let s = size_tracks(&t, &[c(0, 2, 100.0)], 0.0, Some(60.0));
        assert_eq!(s, vec![0.0, 60.0]);
    }

    #[test]
    fn indefinite_fr_fits_content() {
        let t = [Track::Fr(1.0), Track::Fr(2.0)];
        // fr = max(40/1, 50/2) = 40 → 40, 80.
        let s = size_tracks(&t, &[c(0, 1, 40.0), c(1, 1, 50.0)], 0.0, None);
        assert_eq!(s, vec![40.0, 80.0]);
    }

    #[test]
    fn fr_factor_sum_below_one_leaves_space() {
        let s = size_tracks(&[Track::Fr(0.5)], &[], 0.0, Some(100.0));
        assert_eq!(s, vec![50.0]);
    }

    #[test]
    fn overflowing_fixed_tracks_zero_fr() {
        let s = size_tracks(&[Track::Fixed(80.0), Track::Fr(1.0)], &[], 10.0, Some(50.0));
        assert_eq!(s, vec![80.0, 0.0]);
    }

    fn item(col: Option<usize>, cs: usize, row: Option<usize>, rs: usize) -> Item {
        Item {
            idx: 0,
            col: 0,
            col_span: cs,
            row: 0,
            row_span: rs,
            req_col: col,
            req_row: row,
            placed: false,
            width: 0.0,
        }
    }

    #[test]
    fn auto_flow_row_major_with_spans_and_definite_items() {
        let mut items = vec![
            item(Some(1), 1, Some(0), 1), // definite at (0,1)
            item(None, 1, None, 1),       // → (0,0)
            item(None, 2, None, 1),       // (0,2) can't fit 2 wide in 3 cols → (1,0)
            item(None, 1, None, 2),       // → (1,2), spans rows 1–2
            item(None, 1, None, 1),       // → (2,0)
        ];
        let (cols, rows) = place(&mut items, 3, 0);
        let got: Vec<(usize, usize)> = items.iter().map(|i| (i.row, i.col)).collect();
        assert_eq!(got, vec![(0, 1), (0, 0), (1, 0), (1, 2), (2, 0)]);
        assert_eq!((cols, rows), (3, 3));
    }

    #[test]
    fn definite_column_moves_cursor_forward_rows() {
        let mut items = vec![item(None, 1, None, 1), item(None, 1, None, 1), item(Some(0), 1, None, 1)];
        place(&mut items, 2, 0);
        // Cursor is at column 1 after the second item; column 0 < 1 → next row.
        assert_eq!((items[2].row, items[2].col), (1, 0));
    }

    #[test]
    fn row_locked_items_and_implicit_columns() {
        let mut items = vec![item(None, 1, Some(1), 1), item(None, 1, Some(1), 1), item(Some(4), 1, None, 1)];
        let (cols, _) = place(&mut items, 2, 0);
        assert_eq!((items[0].row, items[0].col), (1, 0));
        assert_eq!((items[1].row, items[1].col), (1, 1));
        assert_eq!((items[2].row, items[2].col), (0, 4));
        assert_eq!(cols, 5);
    }

    #[test]
    fn auto_items_wider_than_grid_create_columns() {
        let mut items = vec![item(None, 3, None, 1)];
        let (cols, rows) = place(&mut items, 1, 0);
        assert_eq!((cols, rows), (3, 1));
    }
}
