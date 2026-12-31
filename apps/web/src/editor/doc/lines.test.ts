import { describe, expect, it } from "vitest";
import { lineGeometry, snapAngle } from "./lines";

describe("lines", () => {
  it("places a line between two points", () => {
    const g = lineGeometry(10, 10, 10, 60);
    expect(g.length).toBe(50);
    expect(g.transform.e).toBe(10);
    expect(Math.round(g.transform.b)).toBe(1); // pointing down: turned 90° clockwise on screen
  });

  it("snaps to 45° steps", () => {
    const p = snapAngle({ x: 0, y: 0 }, { x: 100, y: 8 });
    expect([Math.round(p.x), Math.round(p.y)]).toEqual([100, 0]);
    const d = snapAngle({ x: 0, y: 0 }, { x: 60, y: 50 });
    expect(Math.round(d.x)).toBe(Math.round(d.y));
  });
});
