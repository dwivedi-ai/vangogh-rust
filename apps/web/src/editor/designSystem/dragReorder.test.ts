import { describe, expect, it } from "vitest";
import { dropSlot, isNoMove, moveToSlot } from "./dragReorder";

describe("drag to reorder", () => {
  const spans = [
    [0, 20],
    [20, 40],
    [40, 60],
  ] as const;

  it("drops before the item whose first half the pointer is in, after the last past them", () => {
    expect(dropSlot(spans, -5)).toBe(0);
    expect(dropSlot(spans, 9)).toBe(0);
    expect(dropSlot(spans, 11)).toBe(1);
    expect(dropSlot(spans, 45)).toBe(2);
    expect(dropSlot(spans, 55)).toBe(3);
    expect(dropSlot([], 5)).toBe(0);
  });

  it("moves one or several items to a slot, keeping their order", () => {
    const l = ["a", "b", "c", "d"];
    expect(moveToSlot(l, [0], 4)).toEqual(["b", "c", "d", "a"]);
    expect(moveToSlot(l, [3], 0)).toEqual(["d", "a", "b", "c"]);
    expect(moveToSlot(l, [1], 3)).toEqual(["a", "c", "b", "d"]);
    expect(moveToSlot(l, [0, 2], 4)).toEqual(["b", "d", "a", "c"]);
    expect(moveToSlot(l, [1, 3], 0)).toEqual(["b", "d", "a", "c"]);
  });

  it("a drop next to the dragged items is no move", () => {
    expect(isNoMove([1], 1)).toBe(true);
    expect(isNoMove([1], 2)).toBe(true);
    expect(isNoMove([1], 3)).toBe(false);
    expect(isNoMove([1, 2], 3)).toBe(true);
    expect(isNoMove([0, 2], 1)).toBe(false);
  });
});
