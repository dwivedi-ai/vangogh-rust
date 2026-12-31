//! Page-local candidates in paint order. Callers test exact intersections.
use std::collections::HashMap;
use std::ops::RangeInclusive;
use vangogh_geometry::Rect;

#[derive(Default)]
pub(crate) struct Buckets {
    cells: HashMap<(usize, i64, i64), Vec<usize>>,
    big: HashMap<usize, Vec<usize>>,
}

/// Bound both work and storage for large layers. A query spanning more
/// cells will visit every occupied bucket of the page.
fn cells(r: &Rect) -> Option<(RangeInclusive<i64>, RangeInclusive<i64>)> {
    const CELL: f64 = 128.0;
    const MAX_CELLS: i64 = 1024;
    let [x0, x1, y0, y1] = [r.x, r.right(), r.y, r.bottom()].map(|v| (v / CELL).floor() as i64);
    let w = x1.saturating_sub(x0).saturating_add(1);
    let h = y1.saturating_sub(y0).saturating_add(1);
    (1..=MAX_CELLS).contains(&w.saturating_mul(h)).then_some((x0..=x1, y0..=y1))
}

impl Buckets {
    /// Insert indices in ascending order.
    pub(crate) fn insert(&mut self, page: usize, i: usize, area: &Rect) {
        let Some((xs, ys)) = cells(area) else {
            self.big.entry(page).or_default().push(i);
            return;
        };
        for x in xs {
            for y in ys.clone() {
                self.cells.entry((page, x, y)).or_default().push(i);
            }
        }
    }

    /// Highest index first. Each entry is returned at most once.
    pub(crate) fn candidates(&self, page: usize, before: usize, area: &Rect) -> Vec<usize> {
        let mut out = vec![];
        let mut take = |list: &[usize]| {
            let cut = list.partition_point(|c| *c < before);
            out.extend_from_slice(&list[..cut]);
        };
        if let Some((xs, ys)) = cells(area) {
            for x in xs {
                for y in ys.clone() {
                    if let Some(list) = self.cells.get(&(page, x, y)) {
                        take(list);
                    }
                }
            }
        } else {
            for ((p, _, _), list) in &self.cells {
                if *p == page {
                    take(list);
                }
            }
        }
        if let Some(list) = self.big.get(&page) {
            take(list);
        }
        out.sort_unstable_by(|a, b| b.cmp(a));
        out.dedup();
        out
    }
}
