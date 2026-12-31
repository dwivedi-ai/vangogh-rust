import type { AutoLayout, Node } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { gridPacked, gridSwap, packed, smartGrid, smartRow, swapOrder } from "./smartSelection";

const node = (id: string, x: number, y: number, w = 40, h = 40, extra: Partial<Node> = {}): Node =>
  ({
    id, kind: "rectangle", name: id, parent: "f", index: "a", visible: true, locked: false,
    transform: { a: 1, b: 0, c: 0, d: 1, e: x, f: y }, size: { w, h }, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false,
    ...extra,
  }) as Node;
function scene(kids: Node[], frame: Partial<Node> = {}) {
  const all = [node("p", 0, 0, 0, 0, { kind: "page", parent: null }), node("f", 0, 0, 500, 500, { kind: "frame", parent: "p", ...frame }), ...kids];
  return { get: (id: string) => all.find((n) => n.id === id), children: (id: string) => all.filter((n) => n.parent === id).map((n) => n.id) };
}

describe("smart selection (P4.5)", () => {
  it("recognizes evenly spaced rows and columns, in order along the axis", () => {
    const doc = scene([node("c", 120, 0), node("a", 0, 0), node("b", 60, 5, 40, 30)]);
    expect(smartRow(doc, ["a", "b", "c"])).toMatchObject({ axis: "x", ids: ["a", "b", "c"], gap: 20 });
    const col = scene([node("a", 0, 0), node("b", 10, 50), node("c", 0, 100)]);
    expect(smartRow(col, ["c", "a", "b"])).toMatchObject({ axis: "y", ids: ["a", "b", "c"], gap: 10 });
  });

  it("ignores uneven spacing, diagonals, two layers, mixed parents and auto layout", () => {
    expect(smartRow(scene([node("a", 0, 0), node("b", 60, 0), node("c", 130, 0)]), ["a", "b", "c"])).toBeNull();
    expect(smartRow(scene([node("a", 0, 0), node("b", 60, 60), node("c", 120, 120)]), ["a", "b", "c"])).toBeNull();
    expect(smartRow(scene([node("a", 0, 0), node("b", 60, 0)]), ["a", "b"])).toBeNull();
    const al = { mode: "horizontal" } as AutoLayout;
    expect(smartRow(scene([node("a", 0, 0), node("b", 60, 0), node("c", 120, 0)], { autoLayout: al }), ["a", "b", "c"])).toBeNull();
    const other = scene([node("a", 0, 0), node("b", 60, 0), node("c", 120, 0, 40, 40, { parent: "p" })]);
    expect(smartRow(other, ["a", "b", "c"])).toBeNull();
  });

  it("re-spaces and reorders by packing the row from its start", () => {
    const doc = scene([node("a", 0, 0), node("b", 60, 0, 20), node("c", 100, 0)]);
    const row = smartRow(doc, ["a", "b", "c"])!;
    expect(row.gap).toBe(20);
    const wider = packed(row, row.ids, 30);
    expect([...wider.values()]).toEqual([{ x: 0, y: 0 }, { x: 10, y: 0 }, { x: 20, y: 0 }]);
    // a dragged past c: b c a — b starts the row, a ends it.
    const order = swapOrder(row, "a", { x: 130, y: 10 });
    expect(order).toEqual(["b", "c", "a"]);
    const moved = packed(row, order, row.gap);
    expect(moved.get("b")).toEqual({ x: -60, y: 0 });
    expect(moved.get("c")).toEqual({ x: -60, y: 0 });
    expect(moved.get("a")).toEqual({ x: 100, y: 0 });
    expect(swapOrder(row, "a", { x: 5, y: 0 })).toEqual(["a", "b", "c"]);
  });

  it("recognizes a 2D grid (P4.5d), re-spaces it per axis and swaps cells", () => {
    const doc = scene([node("d", 60, 50), node("a", 0, 0), node("b", 60, 0), node("c", 0, 50, 40, 30)]);
    const g = smartGrid(doc, ["a", "b", "c", "d"])!;
    expect(g).toMatchObject({ rows: 2, cols: 2, ids: ["a", "b", "c", "d"], colGap: 20, rowGap: 10 });
    // A single row or uneven columns are not grids.
    expect(smartGrid(scene([node("a", 0, 0), node("b", 60, 0), node("c", 120, 0), node("d", 180, 0)]), ["a", "b", "c", "d"])).toBeNull();
    expect(smartGrid(scene([node("a", 0, 0), node("b", 60, 0), node("c", 0, 50), node("d", 70, 50)]), ["a", "b", "c", "d"])).toBeNull();
    const moved = gridPacked(g, g.ids, 30, 0);
    expect(moved.get("b")).toEqual({ x: 10, y: 0 });
    expect(moved.get("c")).toEqual({ x: 0, y: -10 });
    expect(gridSwap(g, "a", { x: 80, y: 70 })).toEqual(["d", "b", "c", "a"]);
  });

  it("packs uneven tracks from the grid origin after a cross-row swap", () => {
    const doc = scene([
      node("a", 10, 20, 20), node("b", 40, 20, 30), node("c", 80, 20, 50),
      node("d", 10, 65, 20), node("e", 40, 65, 30), node("last", 80, 65, 50),
    ]);
    const grid = smartGrid(doc, ["last", "b", "d", "e", "a", "c"])!;
    const moves = gridPacked(grid, gridSwap(grid, "a", { x: 105, y: 85 }), 15, 10);
    expect(moves.get("a")).toEqual({ x: 80, y: 50 });
    expect(moves.get("e")).toEqual({ x: 5, y: 5 });
    expect(moves.get("last")).toEqual({ x: -70, y: -45 });
  });
});
