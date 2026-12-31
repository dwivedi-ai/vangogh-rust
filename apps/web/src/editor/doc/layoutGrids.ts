import type { LayoutGrid, Node, NodeId, Rect } from "@vangogh/engine";
import { frameLike } from "./kinds";
import { worldTransform, type SceneDoc } from "./geometry";

/** Where a grid's columns or rows lie across `extent` px: [start, length] each (Rust `bands`). */
export function gridBands(g: LayoutGrid, extent: number): [number, number][] {
  if (g.pattern === "grid") {
    const n = Math.min(10_000, Math.floor(extent / g.size));
    return Array.from({ length: n + 1 }, (_, i) => [i * g.size, 0]);
  }
  const gut = g.gutter;
  const m = g.margin;
  if (g.align === "stretch") {
    const room = extent - 2 * m;
    const count = g.count ?? Math.max(1, Math.floor((room + gut) / (g.size + gut)));
    const w = Math.max(0, (room - gut * (count - 1)) / count);
    return Array.from({ length: count }, (_, i) => [m + i * (w + gut), w]);
  }
  const w = g.size;
  const count = g.count ?? Math.max(1, Math.floor((extent - m + gut) / (w + gut)));
  const total = count * w + (count - 1) * gut;
  const start = g.align === "start" ? m : g.align === "end" ? extent - m - total : (extent - total) / 2;
  return Array.from({ length: count }, (_, i) => [start + i * (w + gut), w]);
}

/** Frames on a page that have visible layout grids. */
export function gridFrames(doc: SceneDoc & { subtree?(id: NodeId): NodeId[] }, pageId: NodeId): NodeId[] {
  const all = doc.subtree ? doc.subtree(pageId) : [];
  return all.filter((id) => {
    const n = doc.get(id);
    return !!n && frameLike(n) && n.visible && !!n.layoutGrids?.some((g) => g.visible);
  });
}

/**
 * The lines a frame's layout grids add to snapping (page space; Figma snaps layers to columns),
 * as zero-width or zero-height rects: each column's or row's edges.
 */
export function gridSnapTargets(doc: SceneDoc, frame: Node): Rect[] {
  const m = worldTransform(doc, frame.id);
  if (Math.abs(m.b) > 1e-9 || Math.abs(m.c) > 1e-9) return [];
  const out: Rect[] = [];
  for (const g of frame.layoutGrids ?? []) {
    if (!g.visible || g.pattern === "grid") continue;
    const cols = g.pattern === "columns";
    for (const [s, l] of gridBands(g, cols ? frame.size.w : frame.size.h)) {
      for (const at of l > 0 ? [s, s + l] : [s]) {
        out.push(cols ? { x: m.e + at * m.a, y: m.f, w: 0, h: frame.size.h * m.d } : { x: m.e, y: m.f + at * m.d, w: frame.size.w * m.a, h: 0 });
      }
    }
  }
  return out;
}
