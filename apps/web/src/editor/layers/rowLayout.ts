import type { RowRange } from "../../lib/virtual";

/*
 * Row geometry for the layer tree. Top-level screens get a taller row than the layers inside them
 * (Atelier 419:1, 457:1: 40 px screens over 32 px children), so the virtual list keeps a running
 * offset per row instead of multiplying one height. Both heights are measured from CSS, so density
 * and root text size stay in step with what the rows actually render.
 */

interface RowLayout {
  /** `offsets[i]` is the top of row i; `offsets[count]` is the list's total height. */
  offsets: Float64Array;
}

export function rowLayout(tall: readonly boolean[], rowHeight: number, tallHeight: number): RowLayout {
  const offsets = new Float64Array(tall.length + 1);
  for (let i = 0; i < tall.length; i++) offsets[i + 1] = offsets[i]! + (tall[i] ? tallHeight : rowHeight);
  return { offsets };
}

const rowCount = (l: RowLayout) => l.offsets.length - 1;
export const totalHeight = (l: RowLayout) => l.offsets[l.offsets.length - 1]!;
export const rowTop = (l: RowLayout, i: number) => l.offsets[Math.max(0, Math.min(i, rowCount(l)))]!;

/** The row containing `y` (clamped to the list). */
export function rowAt(l: RowLayout, y: number): number {
  const n = rowCount(l);
  if (n <= 0) return 0;
  let lo = 0;
  let hi = n - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (l.offsets[mid]! <= y) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/** Rows to render for a viewport, with `overscan` rows on both sides. */
export function visibleRows(l: RowLayout, scrollTop: number, viewportHeight: number, offset = 0, overscan = 8): RowRange {
  const n = rowCount(l);
  if (n <= 0 || totalHeight(l) <= 0) return { start: 0, end: 0 };
  const top = scrollTop - offset;
  const first = rowAt(l, top);
  const last = rowAt(l, top + Math.max(viewportHeight, 0)) + 1;
  return { start: Math.max(0, first - overscan), end: Math.min(n, last + overscan) };
}

/** The scrollTop that brings row `index` fully into view with the least movement, or null when it already is. */
export function scrollToRowAt(l: RowLayout, scrollTop: number, viewportHeight: number, index: number, offset = 0): number | null {
  const top = offset + rowTop(l, index);
  const bottom = offset + rowTop(l, index + 1);
  if (top < scrollTop) return top;
  if (bottom > scrollTop + viewportHeight) return bottom - viewportHeight;
  return null;
}
