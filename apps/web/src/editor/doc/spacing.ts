import type { AutoLayout, NodeId, Rect } from "@vangogh/engine";
import { worldBounds, worldTransform, type Overrides, type SceneDoc } from "./geometry";
import { gapBands, IMPLICIT_GRID, type GridGeometry } from "./grid";
import { hasAutoLayout } from "./layout";

/*
 * On-canvas padding and gap handles of an auto-layout frame (TODO P4.4 / P4.7, Figma): hover a
 * padding band or the space between layers to see it and its value; drag its handle to change it
 * (Alt: the opposite side too, Shift: every side), live, then one `autoLayout.set`. Wrapped
 * frames also have the gap between rows (`crossGap`); grids the column and row gaps (P4.4a).
 */

type Side = "top" | "right" | "bottom" | "left";

export type SpacingRegion =
  | { kind: "padding"; side: Side; rect: Rect; value: number }
  /**
   * Space between two neighbors; every gap of a kind has the same value: `gap` along the flow,
   * `crossGap` between wrapped rows, `columnGap` / `rowGap` in grids.
   */
  | { kind: "gap"; key: GapKey; axis: "x" | "y"; rect: Rect; value: number };

type GapKey = "gap" | "crossGap" | "columnGap" | "rowGap";

/** A gap's value in an auto layout. */
export function gapValue(al: AutoLayout, key: GapKey): number {
  if (key === "gap") return al.gap;
  if (key === "crossGap") return al.crossGap;
  return al.grid?.[key] ?? 0;
}

/**
 * Every padding band and gap of an auto-layout frame, in page space (null for other layers and
 * rotated frames). A grid's gaps need its geometry (`gridGeometryOf`); without it only its
 * padding shows.
 */
export function spacingRegions(doc: SceneDoc, id: NodeId, ov: Overrides = {}, grid: GridGeometry | null = null): SpacingRegion[] | null {
  const n = doc.get(id);
  const al = (ov[id]?.autoLayout ?? n?.autoLayout) as AutoLayout | null | undefined;
  if (!n || !al || !hasAutoLayout({ ...n, autoLayout: al })) return null;
  const m = worldTransform(doc, id, ov);
  if (Math.abs(m.b) > 1e-9 || Math.abs(m.c) > 1e-9 || m.a <= 0 || m.d <= 0) return null;
  const f = worldBounds(doc, id, ov);
  const p = al.padding;
  const out: SpacingRegion[] = [
    { kind: "padding", side: "top", rect: { x: f.x, y: f.y, w: f.w, h: p.top }, value: p.top },
    { kind: "padding", side: "bottom", rect: { x: f.x, y: f.y + f.h - p.bottom, w: f.w, h: p.bottom }, value: p.bottom },
    { kind: "padding", side: "left", rect: { x: f.x, y: f.y + p.top, w: p.left, h: f.h - p.top - p.bottom }, value: p.left },
    { kind: "padding", side: "right", rect: { x: f.x + f.w - p.right, y: f.y + p.top, w: p.right, h: f.h - p.top - p.bottom }, value: p.right },
  ];
  if (al.mode === "grid") {
    if (!grid) return out;
    for (const [axis, key] of [["columns", "columnGap"], ["rows", "rowGap"]] as const) {
      for (const r of gapBands(grid, axis)) {
        out.push({ kind: "gap", key, axis: axis === "columns" ? "x" : "y", rect: { x: f.x + r.x * m.a, y: f.y + r.y * m.d, w: r.w * m.a, h: r.h * m.d }, value: gapValue(al, key) });
      }
    }
    return out;
  }
  const main = al.mode === "horizontal" ? "x" : "y";
  const cross = main === "x" ? "y" : "x";
  const len = (r: Rect, a: "x" | "y") => (a === "x" ? r.w : r.h);
  const flow = doc
    .children(id)
    .filter((k) => {
      const c = doc.get(k);
      return !!c && c.visible && !c.layout?.absolute;
    })
    .map((k) => worldBounds(doc, k, ov));
  const content: [number, number] = cross === "y" ? [f.y + p.top, f.y + f.h - p.bottom] : [f.x + p.left, f.x + f.w - p.right];
  // Between wrapped rows: the space from one row's far edge to the next row's near edge, across
  // the content box (rows are the runs of layers that share a cross position).
  // Distributed lines keep a minimum. The actual distance isn't a fixed gap to drag.
  if (al.wrap && al.wrapAlign !== "spaceBetween") {
    const rows: [number, number][] = [];
    for (const b of flow) {
      const r: [number, number] = [b[cross], b[cross] + len(b, cross)];
      const last = rows[rows.length - 1];
      if (last && b[cross] < last[1] - 0.5 && r[1] > last[0] + 0.5) last[1] = Math.max(last[1], r[1]);
      else rows.push(r);
    }
    for (let i = 1; i < rows.length; i++) {
      const s0 = rows[i - 1]![1];
      const e0 = rows[i]![0];
      if (e0 - s0 < -0.5) continue;
      // Across the content box along the flow.
      const along: [number, number] = main === "x" ? [f.x + p.left, f.x + f.w - p.right] : [f.y + p.top, f.y + f.h - p.bottom];
      const rect = cross === "y" ? { x: along[0], y: s0, w: along[1] - along[0], h: Math.max(0, e0 - s0) } : { x: s0, y: along[0], w: Math.max(0, e0 - s0), h: along[1] - along[0] };
      out.push({ kind: "gap", key: "crossGap", axis: cross, rect, value: al.crossGap });
    }
  }
  // Gaps: fixed gaps only ("Auto" spreads the layers; its space isn't a value to drag).
  if (al.mainAlign === "spaceBetween") return out;
  for (let i = 1; i < flow.length; i++) {
    const a = flow[i - 1]!;
    const b = flow[i]!;
    const start = a[main] + len(a, main);
    const end = b[main];
    // Wrapped rows: only neighbors in the same row have the gap between them.
    if (al.wrap && Math.abs(a[cross] - b[cross]) > 0.5) continue;
    if (end - start < -0.5) continue;
    const [c0, c1] = al.wrap ? [Math.min(a[cross], b[cross]), Math.max(a[cross] + len(a, cross), b[cross] + len(b, cross))] : content;
    const rect = main === "x" ? { x: start, y: c0, w: Math.max(0, end - start), h: c1 - c0 } : { x: c0, y: start, w: c1 - c0, h: Math.max(0, end - start) };
    out.push({ kind: "gap", key: "gap", axis: main, rect, value: al.gap });
  }
  return out;
}

/** The `autoLayout.set` settings a drag of `region`'s handle by (dx, dy) page units makes, from `al` (the frame's auto layout when the drag began). */
export function spacingDrag(al: AutoLayout, region: SpacingRegion, dx: number, dy: number, mods: { alt: boolean; shift: boolean }): Record<string, number> {
  const clamp = (v: number) => Math.max(0, Math.round(v));
  if (region.kind === "gap") return { [region.key]: clamp(gapValue(al, region.key) + (region.axis === "x" ? dx : dy)) };
  // Dragging a band's handle inward makes it thicker; from the value when the drag began (`al`),
  // not the live region's (that already shows the drag).
  const delta = { top: dy, bottom: -dy, left: dx, right: -dx }[region.side];
  const v = clamp(al.padding[region.side] + delta);
  const key = (s: Side) => `padding${s[0]!.toUpperCase()}${s.slice(1)}`;
  if (mods.shift) return { paddingTop: v, paddingRight: v, paddingBottom: v, paddingLeft: v };
  const opposite: Record<Side, Side> = { top: "bottom", bottom: "top", left: "right", right: "left" };
  return mods.alt ? { [key(region.side)]: v, [key(opposite[region.side])]: v } : { [key(region.side)]: v };
}

/** The frame's auto layout with `autoLayout.set` settings applied (for the live preview). */
export function withSettings(al: AutoLayout, s: Record<string, number>): AutoLayout {
  const next = {
    ...al,
    padding: {
      top: s.paddingTop ?? al.padding.top,
      right: s.paddingRight ?? al.padding.right,
      bottom: s.paddingBottom ?? al.padding.bottom,
      left: s.paddingLeft ?? al.padding.left,
    },
  };
  if (al.mode === "grid") {
    if (s.gap !== undefined || s.columnGap !== undefined || s.rowGap !== undefined) {
      const grid = al.grid ?? IMPLICIT_GRID;
      next.grid = { ...grid, columnGap: s.columnGap ?? s.gap ?? grid.columnGap, rowGap: s.rowGap ?? s.gap ?? grid.rowGap };
    }
  } else {
    if (s.gap !== undefined) {
      next.gap = s.gap;
      if (al.mainAlign === "spaceBetween") next.mainAlign = "start";
    }
    if (s.crossGap !== undefined) {
      next.crossGap = s.crossGap;
      if (al.wrapAlign === "spaceBetween") next.wrapAlign = "start";
    }
  }
  return next;
}
