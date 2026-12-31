import type { NodeId, Rect } from "@vangogh/engine";
import { worldBounds, worldTransform, type Overrides, type Point, type SceneDoc } from "./geometry";
import { hasAutoLayout } from "./layout";

/*
 * Smart selection (TODO P4.5, docs/05, Figma): three or more layers of one plain parent, evenly
 * spaced in a row or a column (what Tidy up makes), get spacing handles between them — drag one to
 * re-space them all — and a dot on each to drag it to another place in the row (the others shift).
 * One `node.setGeometry` on release.
 */

export interface SmartRow {
  axis: "x" | "y";
  /** In order along the axis. */
  ids: NodeId[];
  /** Their page boxes, same order. */
  boxes: Rect[];
  /** The space between neighbors (equal for all of them). */
  gap: number;
}

const TOLERANCE = 0.5;
const len = (r: Rect, a: "x" | "y") => (a === "x" ? r.w : r.h);

/** Rows and grids require siblings in an unrotated, freely positioned selection. */
function selectable(doc: SceneDoc, ids: readonly NodeId[], ov: Overrides): boolean {
  const parent = doc.get(ids[0]!)?.parent;
  return !!parent && !hasAutoLayout(doc.get(parent)) && ids.every((id) => {
    if (doc.get(id)?.parent !== parent) return false;
    const m = worldTransform(doc, id, ov);
    return Math.abs(m.b) <= 1e-9 && Math.abs(m.c) <= 1e-9;
  });
}

/** The selection as an evenly spaced row or column, if it is one. */
export function smartRow(doc: SceneDoc, ids: readonly NodeId[], ov: Overrides = {}): SmartRow | null {
  if (ids.length < 3 || !selectable(doc, ids, ov)) return null;
  const layers = ids.map((id) => ({ id, box: worldBounds(doc, id, ov) }));
  for (const axis of ["x", "y"] as const) {
    const cross = axis === "x" ? "y" : "x";
    const items = layers.slice().sort((a, b) => a.box[axis] - b.box[axis]);
    const gaps = items.slice(1).map((it, i) => it.box[axis] - (items[i]!.box[axis] + len(items[i]!.box, axis)));
    const gap = gaps[0]!;
    if (gap < -TOLERANCE || gaps.some((g) => Math.abs(g - gap) > TOLERANCE)) continue;
    // A row: each layer overlaps its neighbor across the axis.
    const lined = items.slice(1).every((it, i) => {
      const a = items[i]!.box;
      const b = it.box;
      return a[cross] < b[cross] + len(b, cross) && b[cross] < a[cross] + len(a, cross);
    });
    if (lined) return { axis, ids: items.map((i) => i.id), boxes: items.map((i) => i.box), gap: Math.max(0, Math.round(gap * 100) / 100) };
  }
  return null;
}

/**
 * Page-space offsets that lay the row out in `order` (ids of `row`) with `gap` between neighbors,
 * starting where the row starts; cross positions don't change.
 */
export function packed(row: SmartRow, order: readonly NodeId[], gap: number): Map<NodeId, Point> {
  const a = row.axis;
  let at = row.boxes[0]![a];
  const out = new Map<NodeId, Point>();
  const boxes = new Map(row.ids.map((id, i) => [id, row.boxes[i]!]));
  for (const id of order) {
    const box = boxes.get(id)!;
    const d = at - box[a];
    out.set(id, a === "x" ? { x: d, y: 0 } : { x: 0, y: d });
    at += len(box, a) + gap;
  }
  return out;
}

/** The row's order with `dragged` moved to where the pointer is along the axis (by neighbors' centers). */
export function swapOrder(row: SmartRow, dragged: NodeId, pointer: Point): NodeId[] {
  const a = row.axis;
  const rest = row.ids.filter((id) => id !== dragged);
  const before = row.boxes.filter((b, i) => row.ids[i] !== dragged && pointer[a] > b[a] + len(b, a) / 2).length;
  return [...rest.slice(0, before), dragged, ...rest.slice(before)];
}

/**
 * A 2D smart selection (P4.5d; Figma: tidied rows and columns): every row has the same number of
 * layers, the columns line up, and the gaps between columns (and between rows) are all equal.
 * Cells are row-major; columns are as wide as their widest layer, rows as tall as their tallest.
 */
export interface SmartGrid {
  rows: number;
  cols: number;
  /** Row-major cell order. */
  ids: NodeId[];
  /** Page boxes, same order. */
  boxes: Rect[];
  colGap: number;
  rowGap: number;
  /** The grid's top-left (page). */
  origin: Point;
  colWidths: number[];
  rowHeights: number[];
}

/** The selection as an evenly spaced grid of at least 2×2, if it is one. */
export function smartGrid(doc: SceneDoc, ids: readonly NodeId[], ov: Overrides = {}): SmartGrid | null {
  if (ids.length < 4 || !selectable(doc, ids, ov)) return null;
  const items = ids.map((id) => ({ id, box: worldBounds(doc, id, ov) })).sort((a, b) => a.box.y - b.box.y || a.box.x - b.box.x);
  // Rows: layers whose vertical extents overlap the row's first layer.
  const rows: (typeof items)[] = [];
  for (const it of items) {
    const row = rows.find((r) => it.box.y < r[0]!.box.y + r[0]!.box.h && r[0]!.box.y < it.box.y + it.box.h);
    if (row) row.push(it);
    else rows.push([it]);
  }
  const cols = rows[0]!.length;
  if (rows.length < 2 || cols < 2 || rows.some((r) => r.length !== cols)) return null;
  rows.forEach((r) => r.sort((a, b) => a.box.x - b.box.x));
  const colX = Array.from({ length: cols }, (_, c) => Math.min(...rows.map((r) => r[c]!.box.x)));
  const colWidths = Array.from({ length: cols }, (_, c) => Math.max(...rows.map((r) => r[c]!.box.w)));
  const rowY = rows.map((r) => Math.min(...r.map((it) => it.box.y)));
  const rowHeights = rows.map((r) => Math.max(...r.map((it) => it.box.h)));
  // Columns line up (each layer at its column's left) and rows at their tops.
  if (rows.some((r, i) => r.some((it, c) => Math.abs(it.box.x - colX[c]!) > TOLERANCE || Math.abs(it.box.y - rowY[i]!) > TOLERANCE))) return null;
  const colGaps = colX.slice(1).map((x, c) => x - (colX[c]! + colWidths[c]!));
  const rowGaps = rowY.slice(1).map((y, r) => y - (rowY[r]! + rowHeights[r]!));
  const even = (g: number[]) => g[0]! >= -TOLERANCE && g.every((v) => Math.abs(v - g[0]!) <= TOLERANCE);
  if (!even(colGaps) || !even(rowGaps)) return null;
  const flat = rows.flat();
  const round = (v: number) => Math.max(0, Math.round(v * 100) / 100);
  return {
    rows: rows.length,
    cols,
    ids: flat.map((i) => i.id),
    boxes: flat.map((i) => i.box),
    colGap: round(colGaps[0]!),
    rowGap: round(rowGaps[0]!),
    origin: { x: colX[0]!, y: rowY[0]! },
    colWidths,
    rowHeights,
  };
}

/** Page-space offsets that put `order` (row-major ids of `g`) into the cells with these gaps. */
export function gridPacked(g: SmartGrid, order: readonly NodeId[], colGap: number, rowGap: number): Map<NodeId, Point> {
  const out = new Map<NodeId, Point>();
  // Precompute the start of each track once per drag update.
  const starts = (origin: number, sizes: number[], gap: number) => {
    let sum = 0;
    return sizes.map((size, i) => {
      const start = origin + sum + i * gap;
      sum += size;
      return start;
    });
  };
  const xs = starts(g.origin.x, g.colWidths, colGap);
  const ys = starts(g.origin.y, g.rowHeights, rowGap);
  const boxes = new Map(g.ids.map((id, i) => [id, g.boxes[i]!]));
  order.forEach((id, i) => {
    const box = boxes.get(id)!;
    out.set(id, { x: xs[i % g.cols]! - box.x, y: ys[Math.floor(i / g.cols)]! - box.y });
  });
  return out;
}

/** The order with `dragged` swapped with the layer in the cell under `pointer` (page). */
export function gridSwap(g: SmartGrid, dragged: NodeId, pointer: Point): NodeId[] {
  let best = 0;
  let bestD = Infinity;
  g.boxes.forEach((b, i) => {
    const d = Math.hypot(b.x + b.w / 2 - pointer.x, b.y + b.h / 2 - pointer.y);
    if (d < bestD) {
      bestD = d;
      best = i;
    }
  });
  const order = g.ids.slice();
  const from = order.indexOf(dragged);
  [order[from], order[best]] = [order[best]!, order[from]!];
  return order;
}
