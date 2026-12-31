import type { VectorNetwork } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { bucketToggle, bucketWouldFill, faceAt, lassoVertices, networkFaces, segmentCrossings, snapHandleAngle, snapToGeometry } from "./vectorEdit";
import { endCaps, fillPaths, networkFromPath, roundedNetwork } from "./vector";
import { parseSvgPath } from "./vectorPath";

const net = (d: string): VectorNetwork => networkFromPath(parseSvgPath(d));
/** Two 10×10 squares side by side sharing the edge (10,0)–(10,10), plus `extra` segments. */
function twoSquares(spur = false): VectorNetwork {
  const n = net("M0 0 L10 0 L20 0 L20 10 L10 10 L0 10 Z");
  n.segments.push({ start: 1, end: 4, tangentStart: { x: 0, y: 0 }, tangentEnd: { x: 0, y: 0 } });
  if (spur) {
    n.vertices.push({ x: 30, y: 5 });
    n.segments.push({ start: 3, end: 6, tangentStart: { x: 0, y: 0 }, tangentEnd: { x: 0, y: 0 } });
  }
  return n;
}

describe("snap to geometry (P3.1a)", () => {
  const n = net("M0 0 L100 0 L100 100 M0 100 L100 0");
  it("prefers vertices and crossings, then segments", () => {
    expect(snapToGeometry(n, { x: 97, y: 2 }, 5)).toMatchObject({ kind: "vertex", point: { x: 100, y: 0 } });
    const s = snapToGeometry(n, { x: 50, y: 3 }, 5)!;
    expect(s.kind).toBe("segment");
    expect(s.point.x).toBeCloseTo(50, 3);
    expect(s.point.y).toBeCloseTo(0, 3);
    expect(snapToGeometry(n, { x: 50, y: 30 }, 5)).toBeNull();
    // A vertex being dragged doesn't snap to itself or to its own segments.
    expect(snapToGeometry(n, { x: 99, y: 1 }, 5, new Set([1]))).toMatchObject({ kind: "vertex", point: { x: 100, y: 0 } });
    expect(snapToGeometry(n, { x: 99, y: 1 }, 5, new Set([1, 4]))).toBeNull();
  });
  it("finds where segments cross", () => {
    const x = net("M0 0 L10 10 M0 10 L10 0");
    expect(segmentCrossings(x)).toEqual([{ x: 5, y: 5 }]);
    expect(snapToGeometry(x, { x: 6, y: 4 }, 3)).toMatchObject({ kind: "intersection", point: { x: 5, y: 5 } });
  });
});

describe("handle angles (P3.1f)", () => {
  it("snap to 45° steps and keep their length", () => {
    expect(snapHandleAngle({ x: 10, y: 1 })).toEqual({ x: Math.hypot(10, 1), y: 0 });
    const d = snapHandleAngle({ x: 10, y: 9 });
    expect(d.x).toBeCloseTo(d.y, 9);
    expect(Math.hypot(d.x, d.y)).toBeCloseTo(Math.hypot(10, 9), 9);
    expect(snapHandleAngle({ x: 0, y: 0 })).toEqual({ x: 0, y: 0 });
  });
});

describe("areas and the paint bucket (P3.1c)", () => {
  it("finds the closed areas of a network, with holes from other pieces", () => {
    expect(networkFaces(net("M0 0 L10 0 L10 10 L0 10 Z"))).toHaveLength(1);
    // Two squares sharing an edge: two areas, plus a spur that closes nothing.
    const two = twoSquares(true);
    const faces = networkFaces(two);
    expect(faces.map((f) => f.area).sort()).toEqual([100, 100]);
    expect(faceAt(faces, { x: 15, y: 5 })!.area).toBe(100);
    expect(faceAt(faces, { x: 25, y: 5 })).toBeNull();
    // A square inside a square: the outer area has the inner one as a hole.
    const ring = networkFaces(net("M0 0 L30 0 L30 30 L0 30 Z M10 10 L20 10 L20 20 L10 20 Z"));
    expect(ring).toHaveLength(2);
    const outer = faceAt(ring, { x: 5, y: 5 })!;
    expect(outer.loops).toHaveLength(2);
    expect(outer.area).toBe(800);
    expect(faceAt(ring, { x: 15, y: 15 })!.area).toBe(100);
  });

  it("fills an empty area and empties a filled one", () => {
    const n = twoSquares();
    const faces = networkFaces(n);
    const left = faceAt(faces, { x: 5, y: 5 })!;
    // The layer has fills, and without regions every chain is filled: the bucket empties the left half.
    expect(bucketWouldFill(n, left, true)).toBe(false);
    const a = bucketToggle(n, faces, left, true);
    expect(a.regions).toHaveLength(2);
    const at = (net2: VectorNetwork, x: number) => fillPaths(net2).findIndex((_, i) => net2.regions[i] && faceAt([faces[i]!], { x, y: 5 }));
    expect(a.regions[at(a, 5)]!.fills).toEqual([]);
    expect(a.regions[at(a, 15)]!.fills).toBeUndefined();
    // Again: filled with the layer's fills.
    const b = bucketToggle(a, faces, left, true);
    expect(b.regions.every((r) => r.fills === undefined)).toBe(true);
    // A layer without fills gets the default gray in the clicked area only.
    const c = bucketToggle(n, faces, left, false);
    expect(c.regions[at(c, 5)]!.fills?.[0]).toMatchObject({ type: "solid" });
    expect(c.regions[at(c, 15)]!.fills).toEqual([]);
  });
});

describe("lasso (P3.1e)", () => {
  it("selects the points inside", () => {
    const n = net("M0 0 L10 0 L10 10 L0 10");
    expect(lassoVertices(n, [{ x: -1, y: -1 }, { x: 11, y: -1 }, { x: 11, y: 5 }, { x: -1, y: 5 }])).toEqual([0, 1]);
  });
});

describe("rounded points and caps", () => {
  it("rounds only corners between straight segments, and keeps regions closed", () => {
    const n = net("M0 0 L10 0 L10 10 Z");
    n.vertices[1]!.cornerRadius = 2;
    const r = roundedNetwork(n);
    expect(r.vertices).toHaveLength(4);
    expect(r.regions[0]!.loops[0]).toHaveLength(4);
    expect(n.vertices).toHaveLength(3);
    const curve = net("M0 0 C5 -5 10 -5 10 0 L20 0");
    curve.vertices[1]!.cornerRadius = 5;
    expect(roundedNetwork(curve)).toBe(curve);
  });
  it("points caps out of the path", () => {
    const n = net("M0 0 L10 0");
    n.vertices[0]!.cap = "arrow";
    n.vertices[1]!.cap = "none";
    expect(endCaps(n)).toEqual([{ pos: { x: 0, y: 0 }, dir: { x: -1, y: -0 }, cap: "arrow" }]);
  });
});
