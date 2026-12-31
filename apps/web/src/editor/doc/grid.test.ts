import { describe, expect, it } from "vitest";
import { cellAt, cellRect, gapBands, gridInsertionIndex, parseTrack, resizedTrack, trackAt, trackLabel, withTrack, type GridGeometry } from "./grid";

// 3 columns (16+100, 124+80, 212+60) × 2 rows (10+40, 56+30): padding 16/10, gaps 8/6.
const G: GridGeometry = {
  columns: [
    [16, 100],
    [124, 80],
    [212, 60],
  ],
  rows: [
    [10, 40],
    [56, 30],
  ],
  columnGap: 8,
  rowGap: 6,
  cells: [
    { id: "1:a", column: 0, columnSpan: 1, row: 0, rowSpan: 1 },
    { id: "1:b", column: 1, columnSpan: 2, row: 0, rowSpan: 1 },
    { id: "1:c", column: 0, columnSpan: 1, row: 1, rowSpan: 1 },
    { id: "1:d", column: 1, columnSpan: 1, row: 1, rowSpan: 1 },
  ],
};

describe("grid geometry helpers (P4.4a)", () => {
  it("finds the track and cell under a point, gaps going to the nearer track", () => {
    expect(trackAt(G.columns, 50)).toBe(0);
    expect(trackAt(G.columns, 117)).toBe(0); // 1 px into the 8 px gap
    expect(trackAt(G.columns, 123)).toBe(1);
    expect(trackAt(G.columns, -5)).toBe(0);
    expect(trackAt(G.columns, 999)).toBe(2);
    expect(cellAt(G, { x: 230, y: 70 })).toEqual({ column: 2, row: 1 });
    expect(cellRect(G, G.cells[1]!)).toEqual({ x: 124, y: 10, w: 148, h: 40 });
    expect(cellRect(G, { column: 5, columnSpan: 1, row: 0, rowSpan: 1 })).toBeNull();
  });

  it("an insertion index in reading order: rows above, then cells to the left, then past the middle", () => {
    const stay = ["1:a", "1:b", "1:c", "1:d"];
    expect(gridInsertionIndex(G, stay, { x: 20, y: 20 })).toBe(0); // left half of a
    expect(gridInsertionIndex(G, stay, { x: 100, y: 20 })).toBe(1); // right half of a
    expect(gridInsertionIndex(G, stay, { x: 150, y: 20 })).toBe(1); // left half of b (it spans 2)
    expect(gridInsertionIndex(G, stay, { x: 260, y: 20 })).toBe(2); // right half of b
    expect(gridInsertionIndex(G, stay, { x: 20, y: 70 })).toBe(2); // second row, left of c's middle
    expect(gridInsertionIndex(G, stay, { x: 250, y: 70 })).toBe(4); // the empty last cell
    // Dragged layers aren't in `staying`.
    expect(gridInsertionIndex(G, ["1:b", "1:c", "1:d"], { x: 250, y: 70 })).toBe(3);
  });

  it("gap bands lie between tracks, across the other axis' tracks", () => {
    expect(gapBands(G, "columns")).toEqual([
      { x: 116, y: 10, w: 8, h: 76 },
      { x: 204, y: 10, w: 8, h: 76 },
    ]);
    expect(gapBands(G, "rows")).toEqual([{ x: 16, y: 50, w: 256, h: 6 }]);
    expect(gapBands({ ...G, rows: [[0, 10]] }, "rows")).toEqual([]);
  });

  it("track edits: replace one, fill implicit ones with hug, resize to fixed px, read and type them", () => {
    const grid = { columns: [{ kind: "fr" as const, fr: 1 }], rows: [], columnGap: 8, rowGap: 6 };
    expect(withTrack(grid, "columns", 2, { kind: "fixed", size: 60 }).columns).toEqual([{ kind: "fr", fr: 1 }, { kind: "hug" }, { kind: "fixed", size: 60 }]);
    expect(withTrack(grid, "rows", 0, { kind: "hug" }).rows).toEqual([{ kind: "hug" }]);
    expect(resizedTrack(80.4, 19.8)).toEqual({ kind: "fixed", size: 100 });
    expect(resizedTrack(10, -50)).toEqual({ kind: "fixed", size: 1 });
    expect([{ kind: "fixed", size: 120 }, { kind: "fr", fr: 1.5 }, { kind: "hug" }].map((t) => trackLabel(t as never))).toEqual(["120", "1.5fr", "Hug"]);
    expect(parseTrack("120")).toEqual({ kind: "fixed", size: 120 });
    expect(parseTrack(" 64px ")).toEqual({ kind: "fixed", size: 64 });
    expect(parseTrack("2fr")).toEqual({ kind: "fr", fr: 2 });
    expect(parseTrack("Auto")).toEqual({ kind: "hug" });
    expect(parseTrack("hug")).toEqual({ kind: "hug" });
    expect(parseTrack("0fr")).toBeNull();
    expect(parseTrack("-3")).toBeNull();
    expect(parseTrack("wide")).toBeNull();
  });
});
