import { describe, expect, it } from "vitest";
import { measure } from "./measure";

describe("measure", () => {
  it("measures the four gaps to a containing frame", () => {
    const lines = measure({ x: 20, y: 30, w: 60, h: 40 }, { x: 0, y: 0, w: 100, h: 100 });
    expect(lines.map((l) => l.value)).toEqual([20, 20, 30, 30]);
    expect(lines[0]).toEqual({ x1: 0, y1: 50, x2: 20, y2: 50, value: 20 });
  });

  it("measures the gap to a layer beside it, along the overlap", () => {
    const [l] = measure({ x: 0, y: 0, w: 50, h: 50 }, { x: 80, y: 20, w: 30, h: 60 });
    expect(l).toEqual({ x1: 50, y1: 35, x2: 80, y2: 35, value: 30 });
  });

  it("measures both gaps to a diagonal neighbour, and skips touching edges", () => {
    expect(measure({ x: 0, y: 0, w: 10, h: 10 }, { x: 30, y: 50, w: 10, h: 10 }).map((l) => l.value)).toEqual([20, 40]);
    expect(measure({ x: 0, y: 0, w: 10, h: 10 }, { x: 10, y: 0, w: 10, h: 10 })).toEqual([]);
    expect(measure({ x: 0, y: 0, w: 10, h: 10 }, { x: 10.123, y: 0, w: 10, h: 10 })[0]!.value).toBe(0.12);
  });
});
