import type { Rect } from "@vangogh/engine";

/*
 * Alt-hover measurement (docs/05 § Snapping & measurement, TODO P1.3.3): with a layer selected,
 * holding Alt shows red distance lines to the hovered layer (or, with nothing hovered, to the
 * selection's parent). Pure geometry in page space; the overlay draws and labels the lines.
 */

interface Redline {
  x1: number;
  y1: number;
  x2: number;
  y2: number;
  /** Distance in px (page units). */
  value: number;
}

const within = (a: Rect, b: Rect) => a.x >= b.x && a.y >= b.y && a.x + a.w <= b.x + b.w && a.y + a.h <= b.y + b.h;

/** Middle of the overlap of [a0, a1] and [b0, b1], or of `a` when they don't overlap. */
function mid(a0: number, a1: number, b0: number, b1: number): number {
  const lo = Math.max(a0, b0);
  const hi = Math.min(a1, b1);
  return lo <= hi ? (lo + hi) / 2 : (a0 + a1) / 2;
}

/**
 * Distance lines from `sel` to `target`:
 * - one inside the other → the four gaps between their edges;
 * - apart → the horizontal and/or vertical gap between the nearest edges.
 * Zero-length gaps are skipped.
 */
export function measure(sel: Rect, target: Rect): Redline[] {
  const out: Redline[] = [];
  const push = (l: Redline) => {
    if (l.value > 0.004) out.push({ ...l, value: Math.round(l.value * 100) / 100 });
  };
  const [inner, outer] = within(sel, target) ? [sel, target] : within(target, sel) ? [target, sel] : [null, null];
  if (inner && outer) {
    const cy = inner.y + inner.h / 2;
    const cx = inner.x + inner.w / 2;
    push({ x1: outer.x, y1: cy, x2: inner.x, y2: cy, value: inner.x - outer.x });
    push({ x1: inner.x + inner.w, y1: cy, x2: outer.x + outer.w, y2: cy, value: outer.x + outer.w - (inner.x + inner.w) });
    push({ x1: cx, y1: outer.y, x2: cx, y2: inner.y, value: inner.y - outer.y });
    push({ x1: cx, y1: inner.y + inner.h, x2: cx, y2: outer.y + outer.h, value: outer.y + outer.h - (inner.y + inner.h) });
    return out;
  }
  const y = mid(sel.y, sel.y + sel.h, target.y, target.y + target.h);
  const x = mid(sel.x, sel.x + sel.w, target.x, target.x + target.w);
  if (target.x >= sel.x + sel.w) push({ x1: sel.x + sel.w, y1: y, x2: target.x, y2: y, value: target.x - (sel.x + sel.w) });
  else if (sel.x >= target.x + target.w) push({ x1: target.x + target.w, y1: y, x2: sel.x, y2: y, value: sel.x - (target.x + target.w) });
  if (target.y >= sel.y + sel.h) push({ x1: x, y1: sel.y + sel.h, x2: x, y2: target.y, value: target.y - (sel.y + sel.h) });
  else if (sel.y >= target.y + target.h) push({ x1: x, y1: target.y + target.h, x2: x, y2: sel.y, value: sel.y - (target.y + target.h) });
  return out;
}
