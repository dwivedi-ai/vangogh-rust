import { useEffect, useLayoutEffect, useState, type RefObject } from "react";

/*
 * A small fixed-row-height list virtualizer for the layer tree (TODO P1.6.2): only the rows in
 * (or near) the viewport are rendered, with spacers above and below that keep the scroll height
 * right. Pure range math is exported for tests; `useScrollWindow` tracks the viewport.
 */

export interface RowRange {
  /** First rendered row (inclusive). */
  start: number;
  /** Last rendered row (exclusive). */
  end: number;
}

/**
 * Rows to render for a viewport. `offset` is the list's distance from the top of the scroll
 * content (headers or padding above the first row); `overscan` rows are added on both sides.
 */
export function visibleRange(scrollTop: number, viewportHeight: number, rowHeight: number, count: number, offset = 0, overscan = 8): RowRange {
  if (count <= 0 || rowHeight <= 0) return { start: 0, end: 0 };
  const top = scrollTop - offset;
  const first = Math.floor(top / rowHeight);
  const last = Math.ceil((top + Math.max(viewportHeight, 0)) / rowHeight);
  return { start: Math.max(0, Math.min(count, first - overscan)), end: Math.max(0, Math.min(count, last + overscan)) };
}

/**
 * The scrollTop that brings row `index` fully into view with the least movement, or null when it
 * is already visible.
 */
export function scrollToRow(scrollTop: number, viewportHeight: number, rowHeight: number, index: number, offset = 0): number | null {
  const rowTop = offset + index * rowHeight;
  const rowBottom = rowTop + rowHeight;
  if (rowTop < scrollTop) return rowTop;
  if (rowBottom > scrollTop + viewportHeight) return rowBottom - viewportHeight;
  return null;
}

/** Measure the actual CSS row, including root font scale and density changes.
 * A hidden row avoids layout reads during scrolling or pointer gestures. */
export function useRowHeight(metric: RefObject<HTMLElement | null>) {
  const [height, setHeight] = useState(0);
  useLayoutEffect(() => {
    const row = metric.current;
    if (!row) return;
    const measure = () => setHeight(row.getBoundingClientRect().height);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(row);
    return () => observer.disconnect();
  }, [metric]);
  return height;
}

/** Scroll position and height of a scroll container, updated on scroll and resize. */
export function useScrollWindow(ref: RefObject<HTMLElement | null>): { scrollTop: number; height: number } {
  const [win, setWin] = useState({ scrollTop: 0, height: 0 });
  useLayoutEffect(() => {
    const el = ref.current;
    if (el) setWin({ scrollTop: el.scrollTop, height: el.clientHeight });
  }, [ref]);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    let frame = 0;
    const read = () => {
      frame = 0;
      setWin((w) => (w.scrollTop === el.scrollTop && w.height === el.clientHeight ? w : { scrollTop: el.scrollTop, height: el.clientHeight }));
    };
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(read);
    };
    // Scrolling reads right away (no blank rows); resizes are coalesced per frame.
    el.addEventListener("scroll", read, { passive: true });
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(schedule) : null;
    ro?.observe(el);
    return () => {
      el.removeEventListener("scroll", read);
      ro?.disconnect();
      if (frame) cancelAnimationFrame(frame);
    };
  }, [ref]);
  return win;
}
