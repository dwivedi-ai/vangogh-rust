import type { NodeId, Rect } from "@vangogh/engine";
import { worldBounds, worldTransform, type Point, type SceneDoc } from "./geometry";
import { cellRect, gridInsertionIndex, type GridGeometry } from "./grid";
import { gridGeometryOf } from "./gridEngine";
import { hasAutoLayout } from "./layout";

/*
 * Reordering inside auto layout by dragging (TODO P4.4, Figma): while the pointer stays over the
 * frame, the dragged layers follow it and their siblings close up around the place they would go;
 * on release one `node.move` puts them there. The preview runs the server's layout pass
 * (`relayout.ts`) on the new order, so what you see is what the commit stores. In grids the order
 * is the reading order the cells fill in, and the place is the cell under the pointer (P4.4a).
 */

/** A drag that reorders inside an auto-layout frame. */
interface FlowDrag {
  parent: NodeId;
  /** The frame's flow direction (grids: rows of cells, read left to right). */
  axis: "x" | "y";
  wrap: boolean;
  grid?: boolean;
}

/**
 * The auto-layout frame the dragged layers flow in, if a drag reorders them: they share one
 * horizontal or vertical auto-layout parent and none of them is absolutely positioned.
 */
export function flowDrag(doc: SceneDoc, ids: readonly NodeId[]): FlowDrag | null {
  const first = ids.length ? doc.get(ids[0]!) : undefined;
  const flow = first?.parent ? flowOf(doc, first.parent) : null;
  if (!flow || ids.some((id) => doc.get(id)?.parent !== flow.parent || doc.get(id)?.layout?.absolute)) return null;
  return flow;
}

/** The flow of an auto-layout frame (layers dropped into it go in at an index). */
export function flowOf(doc: SceneDoc, frame: NodeId): FlowDrag | null {
  const f = doc.get(frame);
  if (!hasAutoLayout(f)) return null;
  if (f.autoLayout.mode === "grid") return { parent: f.id, axis: "x", wrap: true, grid: true };
  return { parent: f.id, axis: f.autoLayout.mode === "horizontal" ? "x" : "y", wrap: f.autoLayout.wrap };
}

/** A grid flow's geometry and the frame-space point of page point `p` (null without the layout module or for rotated frames). */
function gridAt(doc: SceneDoc, flow: FlowDrag, p?: Point): { g: GridGeometry; local: Point; toPage: (x: number, y: number) => Point } | null {
  if (!flow.grid) return null;
  const g = gridGeometryOf(doc, flow.parent);
  const m = worldTransform(doc, flow.parent);
  if (!g || Math.abs(m.b) > 1e-9 || Math.abs(m.c) > 1e-9 || m.a <= 0 || m.d <= 0) return null;
  const local = p ? { x: (p.x - m.e) / m.a, y: (p.y - m.f) / m.d } : { x: 0, y: 0 };
  return { g, local, toPage: (x, y) => ({ x: m.e + x * m.a, y: m.f + y * m.d }) };
}

/** The layers that stay in the flow (in order): not dragged, not absolute, visible. */
function staying(doc: SceneDoc, flow: FlowDrag, moved: readonly NodeId[]): NodeId[] {
  return doc.children(flow.parent).filter((id) => {
    const n = doc.get(id);
    return !!n && !moved.includes(id) && !n.layout?.absolute && n.visible;
  });
}

/**
 * Where the dragged layers go among the layers that stay: how many of those come before the
 * pointer along the flow (in wrapped frames, rows above it count, then the ones before it in its
 * row). Uses the stored layout, so the index doesn't flicker as the preview moves things.
 */
export function insertionIndex(doc: SceneDoc, flow: FlowDrag, moved: readonly NodeId[], p: Point): number {
  const grid = gridAt(doc, flow, p);
  if (grid) return gridInsertionIndex(grid.g, staying(doc, flow, moved), grid.local);
  const main = flow.axis;
  const cross = main === "x" ? "y" : "x";
  const size = (r: Rect, a: "x" | "y") => (a === "x" ? r.w : r.h);
  const boxes = staying(doc, flow, moved).map((id) => worldBounds(doc, id));
  let n = 0;
  for (const b of boxes) {
    const mid = b[main] + size(b, main) / 2;
    if (flow.wrap) {
      // A row (or column, when vertical) is the band the layer spans across the flow.
      const above = p[cross] >= b[cross] + size(b, cross);
      const inRow = p[cross] >= b[cross] && !above;
      if (above || (inRow && p[main] > mid)) n++;
    } else if (p[main] > mid) {
      n++;
    }
  }
  return n;
}

/**
 * The frame's children in their new order: the dragged layers (keeping their own order) placed
 * before the `index`-th staying layer, or after the last one. Absolute and hidden layers keep their
 * places around them.
 */
export function flowOrder(doc: SceneDoc, flow: FlowDrag, moved: readonly NodeId[], index: number): NodeId[] {
  const kids = doc.children(flow.parent);
  const block = kids.filter((id) => moved.includes(id));
  const rest = kids.filter((id) => !moved.includes(id));
  const at = insertPosition(doc, flow, moved, index);
  return [...rest.slice(0, at), ...block, ...rest.slice(at)];
}

/**
 * Where the `index`-th flow place is among the frame's layers that don't move (`node.move`'s
 * position): before the `index`-th staying layer, else right after the last one (so absolute
 * layers above stay above).
 */
export function insertPosition(doc: SceneDoc, flow: FlowDrag, moved: readonly NodeId[], index: number): number {
  const rest = doc.children(flow.parent).filter((id) => !moved.includes(id));
  const stay = staying(doc, flow, moved);
  const before = stay[index];
  return before ? rest.indexOf(before) : stay.length ? rest.indexOf(stay[stay.length - 1]!) + 1 : rest.length;
}

/**
 * The blue line showing where layers dropped into the frame from outside will go (Figma), in page
 * space: across the flow, midway in the gap before the `index`-th staying layer (or after the
 * last; at the padding edge of an empty frame), as long as that layer (or the frame's content).
 */
export function insertionLine(doc: SceneDoc, flow: FlowDrag, moved: readonly NodeId[], index: number): { x1: number; y1: number; x2: number; y2: number } {
  const grid = gridAt(doc, flow);
  if (grid) {
    // Before the cell of the `index`-th staying layer (or after the last one), as tall as its row.
    const { g, toPage } = grid;
    const stay = staying(doc, flow, moved);
    const cell = (id: NodeId | undefined) => {
      const c = id ? g.cells.find((k) => k.id === id) : undefined;
      return c ? cellRect(g, c) : null;
    };
    const next = cell(stay[index]);
    const prev = cell(stay[index - 1]);
    const half = g.columnGap / 2;
    const r = next ?? prev;
    const at = next ? next.x - half : prev ? prev.x + prev.w + half : (g.columns[0]?.[0] ?? 0);
    const [y0, y1] = r ? [r.y, r.y + r.h] : [g.rows[0]?.[0] ?? 0, (g.rows[0]?.[0] ?? 0) + (g.rows[0]?.[1] ?? 0)];
    const a = toPage(at, y0);
    const b = toPage(at, y1);
    return { x1: a.x, y1: a.y, x2: b.x, y2: b.y };
  }
  const main = flow.axis;
  const cross = main === "x" ? "y" : "x";
  const len = (r: Rect, a: "x" | "y") => (a === "x" ? r.w : r.h);
  const frame = doc.get(flow.parent)!;
  const al = frame.autoLayout!;
  const box = worldBounds(doc, flow.parent);
  const pad = al.padding;
  const half = Math.max(al.gap, 0) / 2;
  const stay = staying(doc, flow, moved).map((id) => worldBounds(doc, id));
  const next = stay[index];
  const prev = stay[index - 1];
  let at: number;
  let span: [number, number];
  if (next && (!prev || !flow.wrap || Math.abs(prev[cross] - next[cross]) < 0.5)) {
    at = prev ? (prev[main] + len(prev, main) + next[main]) / 2 : next[main] - half;
    span = [next[cross], next[cross] + len(next, cross)];
  } else if (prev) {
    at = prev[main] + len(prev, main) + half;
    span = [prev[cross], prev[cross] + len(prev, cross)];
  } else {
    // An empty frame: at the start of its content box.
    at = main === "x" ? box.x + pad.left : box.y + pad.top;
    span = main === "x" ? [box.y + pad.top, box.y + box.h - pad.bottom] : [box.x + pad.left, box.x + box.w - pad.right];
    if (span[1] - span[0] < 1) span = main === "x" ? [box.y, box.y + box.h] : [box.x, box.x + box.w];
  }
  return main === "x" ? { x1: at, y1: span[0], x2: at, y2: span[1] } : { x1: span[0], y1: at, x2: span[1], y2: at };
}

/** `node.move`'s position for that order (its index among the layers that don't move), or null when nothing changes. */
export function movePosition(doc: SceneDoc, flow: FlowDrag, moved: readonly NodeId[], order: readonly NodeId[]): number | null {
  const kids = doc.children(flow.parent);
  if (kids.length === order.length && kids.every((id, i) => order[i] === id)) return null;
  // The block is contiguous, so its first index is its position among the layers that stay.
  return order.findIndex((id) => moved.includes(id));
}

/**
 * Creating a layer inside an auto-layout frame (Figma C6, confirmed by the user): it goes to the
 * place in the flow under the pointer, shown by the same blue line as a drop. `position` is the
 * create commands' `position`; null outside auto layout, where layers go on top.
 */
export function creationSlot(doc: SceneDoc, parent: NodeId, p: Point): { position: number; line: { x1: number; y1: number; x2: number; y2: number } } | null {
  const flow = flowOf(doc, parent);
  if (!flow) return null;
  const index = insertionIndex(doc, flow, [], p);
  return { position: insertPosition(doc, flow, [], index), line: insertionLine(doc, flow, [], index) };
}

/**
 * Arrow keys inside auto layout (Figma M12): `node.move` that takes the layers one place earlier
 * (`step` -1) or later (+1) in the flow, or null when they are already at that end.
 */
export function flowStepCommand(doc: SceneDoc, flow: FlowDrag, moved: readonly NodeId[], step: number): { command: string; args: Record<string, unknown> } | null {
  const kids = doc.children(flow.parent);
  const stay = staying(doc, flow, moved);
  const first = kids.findIndex((id) => moved.includes(id));
  const before = stay.filter((id) => kids.indexOf(id) < first).length;
  const next = before + step;
  if (next < 0 || next > stay.length) return null;
  const position = movePosition(doc, flow, moved, flowOrder(doc, flow, moved, next));
  return position === null ? null : { command: "node.move", args: { ids: [...moved], parent: flow.parent, position } };
}
