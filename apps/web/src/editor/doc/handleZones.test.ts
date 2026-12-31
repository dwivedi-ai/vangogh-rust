import { describe, expect, it } from "vitest";
import type { Handle } from "./commands";
import { HANDLE_REACH, handleCursor, handleZones, inwardReach } from "./handleZones";
import { insidePolygon } from "./polygon";
import type { Point } from "./geometry";

const box = (x: number, y: number, w: number, h: number) => [
  { x, y },
  { x: x + w, y },
  { x: x + w, y: y + h },
  { x, y: y + h },
];
const HANDLES: readonly Handle[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];
/** Which handles a press at `p` would grab. */
const grabbed = (corners: ReturnType<typeof box>, p: { x: number; y: number }) => {
  const zones = handleZones(corners);
  return HANDLES.filter((h) => insidePolygon(zones[h], p));
};

describe("handleZones", () => {
  it("big boxes: corners and edges reach fully in and out", () => {
    const c = box(100, 100, 200, 120);
    expect(grabbed(c, { x: 100, y: 100 })).toContain("nw");
    expect(grabbed(c, { x: 100 + HANDLE_REACH - 0.5, y: 100 + HANDLE_REACH - 0.5 })).toContain("nw");
    expect(grabbed(c, { x: 100 - HANDLE_REACH + 0.5, y: 100 - HANDLE_REACH + 0.5 })).toContain("nw");
    expect(grabbed(c, { x: 200, y: 98 })).toEqual(["n"]);
    expect(grabbed(c, { x: 302, y: 160 })).toEqual(["e"]);
    expect(grabbed(c, { x: 200, y: 160 }), "the middle moves").toEqual([]);
  });

  it("small boxes keep their middle movable (P1.2.5: a 60×60 layer at 23%)", () => {
    const c = box(500, 300, 14, 14);
    expect(grabbed(c, { x: 507, y: 307 })).toEqual([]);
    // Most of the box moves: everything more than a quarter of the side from the edges.
    for (const p of [
      { x: 504, y: 307 },
      { x: 510, y: 304 },
      { x: 506, y: 309 },
    ]) {
      expect(grabbed(c, p)).toEqual([]);
    }
    // The corners still resize, from the corner itself and from just outside.
    expect(grabbed(c, { x: 500, y: 300 })).toContain("nw");
    expect(grabbed(c, { x: 495, y: 296 })).toContain("nw");
    expect(grabbed(c, { x: 515, y: 315 })).toContain("se");
  });

  it("tiny boxes: handles only from outside, the whole box moves", () => {
    const c = box(0, 0, 6, 6);
    for (const p of [
      { x: 0.5, y: 0.5 },
      { x: 3, y: 3 },
      { x: 5.5, y: 5.5 },
    ]) {
      expect(grabbed(c, p)).toEqual([]);
    }
    expect(grabbed(c, { x: -3, y: -3 })).toEqual(["nw"]);
    expect(grabbed(c, { x: 9, y: 9 })).toEqual(["se"]);
  });

  it("follow the box's rotation", () => {
    // A 100×40 box rotated 90° clockwise on screen: its "n" edge is on the right.
    const c = [
      { x: 140, y: 0 },
      { x: 140, y: 100 },
      { x: 100, y: 100 },
      { x: 100, y: 0 },
    ];
    expect(grabbed(c, { x: 142, y: 50 })).toEqual(["n"]);
    expect(grabbed(c, { x: 98, y: 50 })).toEqual(["s"]);
    expect(grabbed(c, { x: 120, y: 50 })).toEqual([]);
    expect(grabbed(c, { x: 143, y: -3 })).toContain("nw");
  });

  it("a flat box (a line's box, 0 high) still gets zones", () => {
    const zones = handleZones(box(0, 0, 50, 0));
    expect(Object.values(zones).every((z) => z.every((p) => Number.isFinite(p.x) && Number.isFinite(p.y)))).toBe(true);
    expect(insidePolygon(zones.nw, { x: -3, y: 0 }) || insidePolygon(zones.sw, { x: -3, y: 0 })).toBe(true);
  });

  it("inward reach shrinks with the box", () => {
    expect([200, 28, 20, 12, 9.9, 0].map(inwardReach)).toEqual([7, 7, 5, 3, 0, 0]);
  });
});

describe("resize cursors follow the box's rotation (UF2.26 #15)", () => {
  const box = (deg: number): Point[] => {
    const r = (deg * Math.PI) / 180;
    const rot = (x: number, y: number) => ({ x: x * Math.cos(r) - y * Math.sin(r), y: x * Math.sin(r) + y * Math.cos(r) });
    return [rot(-50, -30), rot(50, -30), rot(50, 30), rot(-50, 30)];
  };
  it("matches the unrotated cursors at 0°", () => {
    expect([handleCursor("e", box(0)), handleCursor("n", box(0)), handleCursor("se", box(0)), handleCursor("ne", box(0))]).toEqual(["ew-resize", "ns-resize", "nwse-resize", "nesw-resize"]);
  });
  it("turns with the box: at 90° the side handles swap, at 45° the edges go diagonal", () => {
    expect([handleCursor("e", box(90)), handleCursor("n", box(90))]).toEqual(["ns-resize", "ew-resize"]);
    expect([handleCursor("e", box(45)), handleCursor("se", box(45))]).toEqual(["nwse-resize", "ns-resize"]);
  });
});
