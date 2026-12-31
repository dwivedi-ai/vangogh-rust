import { describe, expect, it } from "vitest";
import { cubicBounds, fmtNum, splitCubic, cubicAt } from "./vectorPath";

describe("vectorPath", () => {
  it("has tight cubic bounds", () => {
    const b = cubicBounds({ p0: { x: 0, y: 0 }, p1: { x: 0, y: -40 }, p2: { x: 100, y: -40 }, p3: { x: 100, y: 0 } });
    expect(b.x).toBeCloseTo(0);
    expect(b.w).toBeCloseTo(100);
    expect(b.y).toBeCloseTo(-30);
    expect(b.h).toBeCloseTo(30);
  });

  it("splits curves on the curve", () => {
    const c = { p0: { x: 0, y: 0 }, p1: { x: 10, y: 30 }, p2: { x: 40, y: -20 }, p3: { x: 50, y: 10 } };
    const [a] = splitCubic(c, 0.3);
    expect(cubicAt(a, 0.5).x).toBeCloseTo(cubicAt(c, 0.15).x);
    expect(a.p3.y).toBeCloseTo(cubicAt(c, 0.3).y);
  });

  // Parsing, arcs, bad data and formatting: the shared cases with Rust (vectorPath.shared.test.ts, H1.MIRR).
  it("rounds numbers for path data", () => {
    expect(fmtNum(1)).toBe("1");
    expect(fmtNum(-0.0001)).toBe("0");
    expect(fmtNum(1.23456)).toBe("1.235");
  });
});
