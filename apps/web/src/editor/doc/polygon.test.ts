import { describe, expect, it } from "vitest";
import { insidePolygon, pointsAttr, polygonPoints } from "./polygon";

const size = { w: 100, h: 100 };

describe("polygon geometry", () => {
  it("a triangle fills its box: apex at the top center, base on the bottom edge", () => {
    expect(pointsAttr(polygonPoints({ kind: "polygon", size, polygon: { pointCount: 3 } }))).toBe("50,0 100,100 0,100");
  });

  it("a square polygon is a diamond touching every edge", () => {
    expect(pointsAttr(polygonPoints({ kind: "polygon", size, polygon: { pointCount: 4 } }))).toBe("50,0 100,50 50,100 0,50");
  });

  it("stars alternate outer and inner points and fill the box", () => {
    const pts = polygonPoints({ kind: "star", size: { w: 200, h: 100 }, polygon: { pointCount: 5, innerRadius: 0.5 } });
    expect(pts).toHaveLength(10);
    expect(pts[0]!.x).toBeCloseTo(100);
    expect(pts[0]!.y).toBeCloseTo(0);
    expect(Math.min(...pts.map((p) => p.x))).toBeCloseTo(0);
    expect(Math.max(...pts.map((p) => p.x))).toBeCloseTo(200);
    expect(Math.max(...pts.map((p) => p.y))).toBeCloseTo(100);
  });

  it("hit tests by the shape, not the box", () => {
    const tri = polygonPoints({ kind: "polygon", size, polygon: { pointCount: 3 } });
    expect(insidePolygon(tri, { x: 50, y: 60 })).toBe(true);
    expect(insidePolygon(tri, { x: 5, y: 10 })).toBe(false);
    const star = polygonPoints({ kind: "star", size, polygon: { pointCount: 5, innerRadius: 0.382 } });
    expect(insidePolygon(star, { x: 50, y: 50 })).toBe(true);
    expect(insidePolygon(star, { x: 50, y: 95 })).toBe(false); // between the two bottom points
  });
});
