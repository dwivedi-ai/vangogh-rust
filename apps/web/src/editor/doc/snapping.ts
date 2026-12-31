import type { NodeId, Rect } from "@vangogh/engine";
import { frameLike } from "./kinds";
import { guideTargets } from "./guides";
import { gridSnapTargets } from "./layoutGrids";
import { useView } from "../viewState";
import { worldBounds, type SceneDoc } from "./geometry";

/*
 * Smart guides (docs/05 § Snapping, TODO P1.3.1): while moving, the selection's edges and center
 * snap to those of nearby layers — its siblings and its parent frame — within a few screen
 * pixels, and red guide lines show what it lines up with. Pure functions; the gesture supplies
 * the zoom-dependent threshold.
 */

/** A guide line in page space: vertical (`axis: "x"`, at x = `at`) or horizontal. */
export interface Guide {
  axis: "x" | "y";
  at: number;
  from: number;
  to: number;
}

/** Screen pixels within which an edge snaps (Figma uses about this much). */
export const SNAP_SCREEN_PX = 5;

const lines = (r: Rect, axis: "x" | "y"): number[] => (axis === "x" ? [r.x, r.x + r.w / 2, r.x + r.w] : [r.y, r.y + r.h / 2, r.y + r.h]);

/**
 * What a moving selection can snap to: the other children of each moving layer's parent, and
 * the parent itself when it is a frame (its edges and center). Hidden layers don't count.
 */
export function snapTargets(doc: SceneDoc, moving: readonly NodeId[]): Rect[] {
  const skip = new Set(moving);
  const parents = new Set<NodeId>();
  for (const id of moving) {
    const p = doc.get(id)?.parent;
    if (p) parents.add(p);
  }
  const out: Rect[] = [];
  const view = useView.getState();
  // Guides, while they show (rulers on), on the page the layers are on (P4.5a).
  const page = moving.length ? pageOf(doc, moving[0]!) : null;
  if (view.rulers && page) out.push(...guideTargets(doc, page));
  for (const p of parents) {
    const pn = doc.get(p);
    // The parent frame's layout grid columns and rows (P4.5b; Figma snaps to them).
    if (view.layoutGrids && pn && frameLike(pn) && pn.layoutGrids?.length) out.push(...gridSnapTargets(doc, pn));
    if (pn && pn.kind !== "page" && pn.kind !== "document" && pn.visible) out.push(worldBounds(doc, p));
    for (const c of doc.children(p)) {
      const n = doc.get(c);
      if (!n || skip.has(c) || !n.visible) continue;
      out.push(worldBounds(doc, c));
    }
  }
  return out;
}

/** The page a layer is on. */
function pageOf(doc: SceneDoc, id: NodeId): NodeId | null {
  let cur = doc.get(id);
  while (cur && cur.kind !== "page") cur = cur.parent ? doc.get(cur.parent) : undefined;
  return cur?.id ?? null;
}

/**
 * Targets bucketed for a drag (one set of targets serves every frame of a gesture): per axis, all
 * their lines sorted (nearest-line lookups are binary searches) and their spans sorted by start
 * (equal-spacing rows come out in order). Built once per targets array.
 */
interface AxisIndex {
  /** Every target line on this axis, ascending, and the target each one belongs to. */
  lines: Float64Array;
  owners: Int32Array;
  spans: Span[];
}
const indexes = new WeakMap<readonly Rect[], { x: AxisIndex; y: AxisIndex }>();

function axisIndex(targets: readonly Rect[], axis: "x" | "y"): AxisIndex {
  let idx = indexes.get(targets);
  if (!idx) {
    const build = (a: "x" | "y"): AxisIndex => {
      const all = targets.flatMap((t, i) => lines(t, a).map((v) => [v, i] as const)).sort((p, q) => p[0] - q[0]);
      return {
        lines: Float64Array.from(all, (e) => e[0]),
        owners: Int32Array.from(all, (e) => e[1]),
        spans: targets.map((t) => span(t, a)).sort((p, q) => p.lo - q.lo || p.hi - q.hi),
      };
    };
    idx = { x: build("x"), y: build("y") };
    indexes.set(targets, idx);
  }
  return idx[axis];
}

/** First index `i` in [0, n) with `at(i)` ≥ `v` (`at` ascending). */
function lowerBound(n: number, v: number, at: (i: number) => number): number {
  let lo = 0;
  let hi = n;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (at(mid) < v) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

/** Offset from `value` to the nearest target line within `threshold`, or null. */
function nearestLine(sorted: Float64Array, value: number, threshold: number): number | null {
  let best: number | null = null;
  for (let i = lowerBound(sorted.length, value - threshold, (k) => sorted[k]!); i < sorted.length && sorted[i]! <= value + threshold; i++) {
    const d = sorted[i]! - value;
    if (best === null || Math.abs(d) < Math.abs(best)) best = d;
  }
  return best;
}

function snapAxis(moving: Rect, targets: readonly Rect[], axis: "x" | "y", threshold: number): number | null {
  const sorted = axisIndex(targets, axis).lines;
  let best: number | null = null;
  for (const ml of lines(moving, axis)) {
    const d = nearestLine(sorted, ml, threshold);
    if (d !== null && (best === null || Math.abs(d) < Math.abs(best))) best = d;
  }
  return best;
}

/** Guides for every line of `r` that coincides with a target's line. */
export function guidesFor(r: Rect, targets: readonly Rect[], eps = 0.01): Guide[] {
  const out: Guide[] = [];
  for (const axis of ["x", "y"] as const) {
    const { lines: sorted, owners } = axisIndex(targets, axis);
    const cross = axis === "x" ? ([r.y, r.y + r.h] as const) : ([r.x, r.x + r.w] as const);
    // One guide per distinct line of `r` (to the 1/100 px), spanning everything it lines up with;
    // in the order the targets come, as they're listed.
    const found = new Map<number, { guide: Guide; first: number; line: number }>();
    lines(r, axis).forEach((ml, line) => {
      for (let i = lowerBound(sorted.length, ml - eps, (k) => sorted[k]!); i < sorted.length && sorted[i]! <= ml + eps; i++) {
        const ti = owners[i]!;
        const t = targets[ti]!;
        const [from, to] = axis === "x" ? [Math.min(cross[0], t.y), Math.max(cross[1], t.y + t.h)] : [Math.min(cross[0], t.x), Math.max(cross[1], t.x + t.w)];
        const key = Math.round(ml * 100);
        const f = found.get(key);
        if (!f) found.set(key, { guide: { axis, at: ml, from, to }, first: ti, line });
        else {
          f.guide.from = Math.min(f.guide.from, from);
          f.guide.to = Math.max(f.guide.to, to);
          if (ti < f.first) f.first = ti;
        }
      }
    });
    out.push(...[...found.values()].sort((a, b) => a.first - b.first || a.line - b.line).map((f) => f.guide));
  }
  return out;
}

/**
 * An equal-spacing marker (docs/05 § Snapping): a gap of `value` px along `axis` between
 * `from` and `to`, drawn at the cross-axis position `at`. Page space.
 */
export interface Spacing {
  axis: "x" | "y";
  from: number;
  to: number;
  at: number;
  value: number;
}

interface Span {
  lo: number;
  hi: number;
  clo: number;
  chi: number;
}

const span = (r: Rect, axis: "x" | "y"): Span =>
  axis === "x" ? { lo: r.x, hi: r.x + r.w, clo: r.y, chi: r.y + r.h } : { lo: r.y, hi: r.y + r.h, clo: r.x, chi: r.x + r.w };

/** Where a gap marker between two spans sits on the cross axis: the middle of their overlap. */
const crossMid = (a: Span, b: Span) => {
  const lo = Math.max(a.clo, b.clo);
  const hi = Math.min(a.chi, b.chi);
  return lo <= hi ? (lo + hi) / 2 : (a.clo + a.chi) / 2;
};

interface SpacingSnap {
  /** Offset to add along the axis. */
  d: number;
  /** Markers for the snapped position (the moving rect is passed in its final place). */
  markers: (final: Rect) => Spacing[];
}

/**
 * Equal-spacing snap along one axis: in the row (or column) of targets the moving rect overlaps
 * on the cross axis, it snaps to repeat an existing gap next to a neighbor pair, or to sit
 * exactly between two neighbors. Targets that contain the rect (its parent frame) don't count.
 */
export function equalSpacing(moving: Rect, original: Rect, targets: readonly Rect[], axis: "x" | "y", threshold: number): SpacingSnap | null {
  const m = span(moving, axis);
  const o = span(original, axis);
  const len = m.hi - m.lo;
  // The row, already in order: targets the moving rect overlaps on the cross axis, except those containing it.
  // Lines (guides, grid edges) have no extent along the axis: they aren't spaced.
  const row = axisIndex(targets, axis).spans.filter((t) => t.hi > t.lo && t.clo < m.chi && t.chi > m.clo && !(o.lo >= t.lo && o.hi <= t.hi && o.clo >= t.clo && o.chi <= t.chi));
  if (row.length < 2) return null;
  const gapMarker = (a: Span, b: Span): Spacing => ({ axis, from: a.hi, to: b.lo, at: crossMid(a, b), value: Math.round((b.lo - a.hi) * 100) / 100 });
  let best: SpacingSnap | null = null;
  // Positions within reach are rare: only they pay for the "is that spot free" scan.
  const consider = (lo: number, free: () => boolean, markers: (f: Span) => Spacing[]) => {
    const d = lo - m.lo;
    if (Math.abs(d) > threshold || (best && Math.abs(d) >= Math.abs(best.d)) || !free()) return;
    best = { d, markers: (final) => markers(span(final, axis)) };
  };
  for (let i = 0; i < row.length; i++) {
    // Neighbor pairs: b is the first span starting after a ends (so nothing sits in between).
    const a = row[i]!;
    const j = Math.max(i + 1, lowerBound(row.length, a.hi, (k) => row[k]!.lo));
    const b = row[j];
    if (!b) continue;
    const g = b.lo - a.hi;
    // Repeat the pair's gap after b or before a, if that spot is free in the row.
    const after = b.hi + g;
    consider(after, () => !row.some((c) => c.lo < after + len && c.hi > b.hi), (f) => [gapMarker(a, b), gapMarker(b, f)]);
    const before = a.lo - g - len;
    consider(before, () => !row.some((c) => c.hi > before && c.lo < a.lo), (f) => [gapMarker(f, a), gapMarker(a, b)]);
    // Center between a and b.
    if (g >= len) consider(a.hi + (g - len) / 2, () => true, (f) => [gapMarker(a, f), gapMarker(f, b)]);
  }
  return best;
}

/**
 * Snap a move of `bounds` by (dx, dy): each axis jumps to the nearest target line (edges and
 * centers) or equal-spacing position within `threshold` (page units), otherwise to whole pixels.
 * Returns the adjusted offset, guide lines and spacing markers.
 */
export function snapMove(
  bounds: Rect,
  dx: number,
  dy: number,
  targets: readonly Rect[],
  threshold: number,
  /** Land on whole pixels when nothing snaps (View ▸ Snap to pixel grid; frames always do). */
  pixel = useView.getState().snapToPixelGrid,
): { dx: number; dy: number; guides: Guide[]; spacings: Spacing[] } {
  const moved = { ...bounds, x: bounds.x + dx, y: bounds.y + dy };
  const pick = (axis: "x" | "y") => {
    const line = targets.length ? snapAxis(moved, targets, axis, threshold) : null;
    const eq = targets.length ? equalSpacing(moved, bounds, targets, axis, threshold) : null;
    // A plain alignment wins ties: it is the more common intent.
    if (eq && (line === null || Math.abs(eq.d) < Math.abs(line) - 1e-9)) return { d: eq.d, eq };
    return { d: line, eq: null };
  };
  const px = pick("x");
  const py = pick("y");
  // A snap lands exactly on its line: `dx + d` carries float noise (511.00000000000006), so take
  // the landing coordinate without it. No snap on an axis → land on whole pixels, like before.
  const land = (from: number, delta: number, d: number | null) =>
    (d !== null ? Math.round((from + delta + d) * 2 ** 20) / 2 ** 20 : pixel ? Math.round(from + delta) : from + delta) - from;
  const ndx = land(bounds.x, dx, px.d);
  const ndy = land(bounds.y, dy, py.d);
  const final = { ...bounds, x: bounds.x + ndx, y: bounds.y + ndy };
  const lineX = px.d !== null && !px.eq;
  const lineY = py.d !== null && !py.eq;
  const guides = lineX || lineY ? guidesFor(final, targets).filter((g) => (g.axis === "x" ? lineX : lineY)) : [];
  const spacings = [...(px.eq?.markers(final) ?? []), ...(py.eq?.markers(final) ?? [])];
  return { dx: ndx, dy: ndy, guides, spacings };
}

/** Which edges a resize handle moves, per axis: -1 = the low edge (left/top), 1 = the high edge. */
function handleEdges(handle: string): { x: -1 | 0 | 1; y: -1 | 0 | 1 } {
  return { x: handle.includes("w") ? -1 : handle.includes("e") ? 1 : 0, y: handle.includes("n") ? -1 : handle.includes("s") ? 1 : 0 };
}

/**
 * Snap a resize of the axis-aligned `bounds` (page space): the edges the handle drags jump to
 * the nearest target line within `threshold`. Returns the adjusted pointer offset.
 */
export function snapResize(bounds: Rect, handle: string, dx: number, dy: number, targets: readonly Rect[], threshold: number): { dx: number; dy: number } {
  const e = handleEdges(handle);
  const nearest = (edge: number, axis: "x" | "y"): number => nearestLine(axisIndex(targets, axis).lines, edge, threshold) ?? 0;
  const ex = e.x === 0 ? null : e.x < 0 ? bounds.x + dx : bounds.x + bounds.w + dx;
  const ey = e.y === 0 ? null : e.y < 0 ? bounds.y + dy : bounds.y + bounds.h + dy;
  return { dx: ex === null ? dx : dx + nearest(ex, "x"), dy: ey === null ? dy : dy + nearest(ey, "y") };
}

/**
 * Guides for the edges a resize moved (from `from` to `final`, page space) that now coincide with
 * a target line. The edge the handle drags moves; with Alt the opposite edge moves too.
 */
export function resizeGuides(from: Rect, final: Rect, handle: string, alt: boolean, targets: readonly Rect[], eps = 0.5): Guide[] {
  if (!targets.length) return [];
  const e = handleEdges(handle);
  const moving = (lo: number, len: number, fromLo: number, fromLen: number, edge: number): number[] => {
    if (edge === 0) return [];
    if (alt) return [lo, lo + len];
    // The fixed edge stays where it was; the other one is the edge being dragged (it may have crossed).
    const fixed = edge > 0 ? fromLo : fromLo + fromLen;
    return [Math.abs(lo - fixed) > Math.abs(lo + len - fixed) ? lo : lo + len];
  };
  const mx = moving(final.x, final.w, from.x, from.w, e.x);
  const my = moving(final.y, final.h, from.y, from.h, e.y);
  return guidesFor(final, targets, eps).filter((g) => (g.axis === "x" ? mx : my).some((v) => Math.abs(g.at - v) <= eps));
}
