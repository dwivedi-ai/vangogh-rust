import { describe, expect, it } from "vitest";
import { ringRectD, strokeRing } from "./shapes";

// The same cases as vangogh_schema::shapes::ring_tests (crates/vangogh-schema/src/shapes.rs).
describe("per-side stroke ring", () => {
  const w = { top: 4, right: 0, bottom: 2, left: 0 };
  it("follows alignment and corners like the Rust renderer", () => {
    let r = strokeRing({ w: 100, h: 50 }, 10, w, "inside");
    expect(r.outer).toEqual({ x: 0, y: 0, w: 100, h: 50, radii: [[10, 10], [10, 10], [10, 10], [10, 10]] });
    // A CSS border's inner edge: each way less its own side (no left or right side here).
    expect(r.inner).toEqual({ x: 0, y: 4, w: 100, h: 44, radii: [[10, 6], [10, 6], [10, 8], [10, 8]] });
    r = strokeRing({ w: 100, h: 50 }, 0, w, "outside");
    expect(r.outer).toMatchObject({ x: 0, y: -4, w: 100, h: 56, radii: [[0, 0], [0, 0], [0, 0], [0, 0]] });
    expect(r.inner?.h).toBe(50);
    r = strokeRing({ w: 100, h: 50 }, 10, w, "center");
    expect(r.outer).toMatchObject({ y: -2, h: 53, radii: [[10, 12], [10, 12], [10, 11], [10, 11]] });
    expect(r.inner?.radii).toEqual([[10, 8], [10, 8], [10, 9], [10, 9]]);
    expect(strokeRing({ w: 100, h: 50 }, 0, { top: 30, right: 0, bottom: 30, left: 0 }, "inside").inner).toBeNull();
    // A side as thick as the radius wears the corner square.
    expect(strokeRing({ w: 100, h: 50 }, 10, { top: 0, right: 0, bottom: 0, left: 10 }, "inside").inner?.radii).toEqual([[0, 0], [10, 10], [10, 10], [0, 0]]);
  });

  it("writes per-corner rounded rects as path data", () => {
    expect(ringRectD({ x: 0, y: 0, w: 10, h: 10, radii: [[0, 0], [0, 0], [0, 0], [0, 0]] })).toBe("M0 0H10V10H0V0Z");
    expect(ringRectD({ x: 0, y: 0, w: 10, h: 10, radii: [[2, 3], [0, 0], [0, 0], [0, 0]] })).toBe("M2 0H10V10H0V3A2 3 0 0 1 2 0Z");
  });
});

import { sidesMode, sidesWeights } from "../../inspector/StrokeSettings";

describe("stroke sides menu", () => {
  it("reads and writes Figma's side modes", () => {
    expect(sidesMode(undefined)).toBe("all");
    expect(sidesMode({ top: 0, right: 0, bottom: 2, left: 0 })).toBe("bottom");
    expect(sidesMode({ top: 1, right: 0, bottom: 2, left: 0 })).toBe("custom");
    expect(sidesWeights("left", 3)).toEqual([0, 0, 0, 3]);
    expect(sidesWeights("all", 3)).toEqual([]);
    expect(sidesWeights("custom", 3, { top: 1, right: 2, bottom: 3, left: 4 })).toEqual([1, 2, 3, 4]);
  });
});
