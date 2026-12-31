import { describe, expect, it } from "vitest";
import { rowAt, rowLayout, rowTop, scrollToRowAt, totalHeight, visibleRows } from "./rowLayout";

// Atelier 419:1: 40 px screens, 32 px layers inside them.
const layout = rowLayout([true, false, false, true, true, false], 32, 40);

describe("layer row layout", () => {
  it("stacks taller screen rows over ordinary rows", () => {
    expect([...layout.offsets]).toEqual([0, 40, 72, 104, 144, 184, 216]);
    expect(totalHeight(layout)).toBe(216);
    expect(rowTop(layout, 3)).toBe(104);
  });

  it("finds the row under a position", () => {
    expect(rowAt(layout, 0)).toBe(0);
    expect(rowAt(layout, 39.5)).toBe(0);
    expect(rowAt(layout, 40)).toBe(1);
    expect(rowAt(layout, 150)).toBe(4);
    expect(rowAt(layout, 9999)).toBe(5);
  });

  it("renders the rows in view plus overscan", () => {
    expect(visibleRows(layout, 72, 40, 0, 0)).toEqual({ start: 2, end: 4 });
    expect(visibleRows(layout, 72, 40, 0, 1)).toEqual({ start: 1, end: 5 });
    expect(visibleRows(rowLayout([], 32, 40), 0, 100)).toEqual({ start: 0, end: 0 });
  });

  it("scrolls the least to reveal a row", () => {
    expect(scrollToRowAt(layout, 0, 100, 1)).toBeNull();
    expect(scrollToRowAt(layout, 0, 100, 4)).toBe(184 - 100);
    expect(scrollToRowAt(layout, 150, 60, 1)).toBe(40);
  });

  it("matches the uniform list when there are no screens", () => {
    const flat = rowLayout([false, false, false], 24, 28);
    expect([...flat.offsets]).toEqual([0, 24, 48, 72]);
  });
});
