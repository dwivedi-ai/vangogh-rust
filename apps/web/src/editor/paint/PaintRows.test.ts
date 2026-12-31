import type { Paint } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { paintKey, reorderPaints } from "./PaintRows";

const solid = (r: number, visible = true): Extract<Paint, { type: "solid" }> => ({ type: "solid", color: { r, g: 0, b: 0, a: 1 }, opacity: 1, visible });

describe("paint lists", () => {
  it("reorders by panel rows (top-most first)", () => {
    const [a, b, c] = [solid(0.1), solid(0.2), solid(0.3)]; // bottom → top; panel shows c, b, a
    expect(reorderPaints([a!, b!, c!], 0, 2)).toEqual([c, a, b]); // c to the bottom
    expect(reorderPaints([a!, b!, c!], 2, 0)).toEqual([b, c, a]); // a to the top
    expect(reorderPaints([a!, b!, c!], 1, 1)).toEqual([a, b, c]);
  });

  it("keys lists by color, effective alpha and visibility", () => {
    expect(paintKey([solid(1)])).toBe(paintKey([solid(1)]));
    expect(paintKey([solid(1)])).not.toBe(paintKey([solid(1, false)]));
    expect(paintKey([{ ...solid(1), opacity: 0.5 }])).toBe(paintKey([{ ...solid(1), color: { r: 1, g: 0, b: 0, a: 0.5 } }]));
  });
});
