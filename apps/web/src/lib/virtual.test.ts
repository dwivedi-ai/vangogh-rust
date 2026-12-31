import { describe, expect, it } from "vitest";
import { scrollToRow, visibleRange } from "./virtual";

describe("visibleRange", () => {
  it("renders the rows in the viewport plus overscan, clamped to the list", () => {
    // 32 px rows, 4 px list padding, viewport 320 px tall scrolled to 3200.
    expect(visibleRange(3200, 320, 32, 100_000, 4, 5)).toEqual({ start: 94, end: 115 });
    expect(visibleRange(0, 320, 32, 100_000, 4, 5)).toEqual({ start: 0, end: 15 });
    expect(visibleRange(0, 320, 32, 3, 4, 5)).toEqual({ start: 0, end: 3 });
    // Scrolled past the end (list shrank): nothing out of bounds.
    expect(visibleRange(10_000, 320, 32, 10, 4, 2)).toEqual({ start: 10, end: 10 });
  });

  it("handles empty lists and zero heights", () => {
    expect(visibleRange(0, 320, 32, 0)).toEqual({ start: 0, end: 0 });
    expect(visibleRange(0, 0, 32, 50, 0, 0)).toEqual({ start: 0, end: 0 });
  });

  it("keeps 100k rows to a few dozen DOM nodes", () => {
    const r = visibleRange(1_600_000, 900, 32, 100_000, 4, 10);
    expect(r.end - r.start).toBeLessThanOrEqual(50);
  });
});

describe("scrollToRow", () => {
  it("scrolls the least amount needed, or not at all", () => {
    // Row 50 spans 1604–1636 with 4 px padding.
    expect(scrollToRow(0, 320, 32, 50, 4)).toBe(1636 - 320);
    expect(scrollToRow(5000, 320, 32, 50, 4)).toBe(1604);
    expect(scrollToRow(1500, 320, 32, 50, 4)).toBeNull();
  });
});
