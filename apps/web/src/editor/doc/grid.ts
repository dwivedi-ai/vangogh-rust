import type { GridTrack, GridTracks, NodeId, Rect } from "@vangogh/engine";
import type { Point } from "./geometry";

/*
 * Grid auto layout on the canvas (TODO P4.4a, Figma): the columns, rows and cells a grid frame
 * was laid out with come from the layout pass itself (`vangogh_doc::layout::grid_geometry`, run in
 * the browser by the layout module, `relayout.ts`), so the handles drawn from them always agree
 * with where layout put the layers. Everything here is in the frame's own space (from its
 * top-left corner, padding included) unless it says page.
 */

interface GridCell {
  id: NodeId;
  column: number;
  columnSpan: number;
  row: number;
  rowSpan: number;
}

export interface GridGeometry {
  /** `[left, width]` of each column. */
  columns: [number, number][];
  /** `[top, height]` of each row. */
  rows: [number, number][];
  columnGap: number;
  rowGap: number;
  cells: GridCell[];
}

export type GridAxis = "columns" | "rows";

/** A stored grid without explicit tracks follows the layout engine's implicit placement. */
export const IMPLICIT_GRID: GridTracks = { columns: [], rows: [], columnGap: 0, rowGap: 0 };

const end = (t: [number, number]) => t[0] + t[1];

/** The track that holds coordinate `v` (in a gap: the nearer one; outside: the first or last). */
export function trackAt(tracks: readonly [number, number][], v: number): number {
  if (!tracks.length) return -1;
  for (let k = 0; k < tracks.length; k++) {
    const t = tracks[k]!;
    if (v < t[0]) return k === 0 ? 0 : v - end(tracks[k - 1]!) < t[0] - v ? k - 1 : k;
    if (v <= end(t)) return k;
  }
  return tracks.length - 1;
}

/** The cell under frame-space point `p`. */
export function cellAt(g: GridGeometry, p: Point): { column: number; row: number } {
  return { column: trackAt(g.columns, p.x), row: trackAt(g.rows, p.y) };
}

/** A cell area's rect (frame space), spans included. */
export function cellRect(g: GridGeometry, c: Pick<GridCell, "column" | "columnSpan" | "row" | "rowSpan">): Rect | null {
  const c0 = g.columns[c.column];
  const c1 = g.columns[c.column + c.columnSpan - 1];
  const r0 = g.rows[c.row];
  const r1 = g.rows[c.row + c.rowSpan - 1];
  if (!c0 || !c1 || !r0 || !r1) return null;
  return { x: c0[0], y: r0[0], w: end(c1) - c0[0], h: end(r1) - r0[0] };
}

/**
 * Where layers dragged inside a grid go among the layers that stay (an index into `staying`, in
 * flow order): every staying layer whose cell comes before the pointer's in reading order (rows
 * above, then cells to the left in its row; the cell under the pointer counts once the pointer is
 * past its middle). Auto-placed grids fill cells in that order, so moving the layers to that
 * index puts them in the cell under the pointer.
 */
export function gridInsertionIndex(g: GridGeometry, staying: readonly NodeId[], p: Point): number {
  const at = cellAt(g, p);
  const byId = new Map(g.cells.map((c) => [c.id, c]));
  let n = 0;
  for (const id of staying) {
    const c = byId.get(id);
    if (!c) continue;
    if (c.row < at.row) n++;
    else if (c.row === at.row) {
      const r = cellRect(g, c);
      if (c.column + c.columnSpan - 1 < at.column || (c.column <= at.column && r && p.x > r.x + r.w / 2)) n++;
    }
  }
  return n;
}

/** The space between neighbouring tracks (frame space): the gap bands the canvas lets you drag. */
export function gapBands(g: GridGeometry, axis: GridAxis): Rect[] {
  const tracks = axis === "columns" ? g.columns : g.rows;
  const across = axis === "columns" ? g.rows : g.columns;
  if (tracks.length < 2 || !across.length) return [];
  const a0 = across[0]![0];
  const a1 = end(across[across.length - 1]!);
  const out: Rect[] = [];
  for (let k = 1; k < tracks.length; k++) {
    const s = end(tracks[k - 1]!);
    const e = tracks[k]![0];
    out.push(axis === "columns" ? { x: s, y: a0, w: e - s, h: a1 - a0 } : { x: a0, y: s, w: a1 - a0, h: e - s });
  }
  return out;
}

/** The tracks of `axis`, at least `n` of them (tracks the layout added beyond them hug). */
export function tracksOf(grid: GridTracks, axis: GridAxis, n = 0): GridTrack[] {
  const t = [...grid[axis]];
  while (t.length < n) t.push({ kind: "hug" });
  return t;
}

/** `grid` with track `k` of `axis` replaced (implicit tracks before it become explicit hugging ones). */
export function withTrack(grid: GridTracks, axis: GridAxis, k: number, track: GridTrack): GridTracks {
  const t = tracksOf(grid, axis, k + 1);
  t[k] = track;
  return { ...grid, [axis]: t };
}

/**
 * Dragging the end of track `k` (Figma's track handles): it becomes a fixed track of its laid-out
 * size plus the drag, never below 1 px. `size` = the size it was laid out at.
 */
export function resizedTrack(size: number, delta: number): GridTrack {
  return { kind: "fixed", size: Math.max(1, Math.round(size + delta)) };
}

/** How a track reads in the panel and on its canvas label: "120", "1fr", "Hug". */
export function trackLabel(t: GridTrack): string {
  if (t.kind === "fixed") return `${Math.round(t.size * 100) / 100}`;
  if (t.kind === "fr") return `${Math.round(t.fr * 100) / 100}fr`;
  return "Hug";
}

/**
 * A typed track: "120" or "120px" = fixed, "2fr" = flexible, "hug" / "auto" = hug; null when it
 * isn't one. `fr` values and sizes must be positive.
 */
export function parseTrack(input: string): GridTrack | null {
  const s = input.trim().toLowerCase();
  if (s === "hug" || s === "auto") return { kind: "hug" };
  const fr = /^(\d*\.?\d+)\s*fr$/.exec(s);
  if (fr) return Number(fr[1]) > 0 ? { kind: "fr", fr: Number(fr[1]) } : null;
  const px = /^(\d*\.?\d+)\s*(px)?$/.exec(s);
  return px && Number(px[1]) > 0 ? { kind: "fixed", size: Number(px[1]) } : null;
}
