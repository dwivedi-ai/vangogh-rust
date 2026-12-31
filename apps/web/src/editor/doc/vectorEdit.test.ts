import { describe, expect, it } from "vitest";
import { networkFromPath, strokeD, loopStart } from "./vector";
import { parseSvgPath } from "./vectorPath";
import {
  bendSegment, deleteVertices, fitFreehand, moveVertices, nearestOnNetwork, penAdd, penConnect, penDragClose, penDragHandle, penStart, penUndo,
  setHandle, simplify, splitSegment, toggleSmooth, vertexAtPoint, vertexHandles,
} from "./vectorEdit";
import type { VectorNetwork } from "@vangogh/engine";

const net = (d: string) => networkFromPath(parseSvgPath(d));
const EMPTY: VectorNetwork = { vertices: [], segments: [], regions: [] };

describe("vector edit operations", () => {
  it("moves vertices with their handles", () => {
    const n = moveVertices(net("M0 0 C0 -10 20 -10 20 0"), [1], 5, 5);
    expect(n.vertices[1]).toEqual({ x: 25, y: 5 });
    expect(n.segments[0]!.tangentEnd).toEqual({ x: 0, y: -10 });
  });

  it("mirrors the opposite handle by angle+length, or frees it with Alt", () => {
    let n = toggleSmooth(net("M0 0 L10 0 L20 0"), 1);
    expect(n.vertices[1]!.mirror).toBe("angleAndLength");
    const hs = vertexHandles(n, 1);
    expect(hs).toHaveLength(2);
    n = setHandle(n, 0, "end", { x: -3, y: 4 });
    expect(n.segments[1]!.tangentStart.x).toBeCloseTo(3);
    expect(n.segments[1]!.tangentStart.y).toBeCloseTo(-4);
    const freed = setHandle(n, 0, "end", { x: -1, y: 0 }, true);
    expect(freed.vertices[1]!.mirror).toBe("none");
    expect(freed.segments[1]!.tangentStart.x).toBeCloseTo(3);
    // Double-click again: back to a sharp corner.
    const sharp = toggleSmooth(n, 1);
    expect(vertexHandles(sharp, 1).every((h) => h.tangent.x === 0 && h.tangent.y === 0)).toBe(true);
    expect(sharp.vertices[1]!.mirror).toBeUndefined();
  });

  it("heals a path when deleting a vertex between two segments", () => {
    const n = deleteVertices(net("M0 0 L10 0 L20 0 L30 0"), [1]);
    expect(strokeD(n)).toBe("M0 0 L20 0 L30 0");
    // Deleting an end drops its segment; a lone vertex left over goes too.
    expect(deleteVertices(net("M0 0 L10 0"), [0])).toEqual(EMPTY);
    // A closed square keeps its region after healing one corner into a triangle.
    const sq = deleteVertices(net("M0 0 H10 V10 H0 Z"), [2]);
    expect(sq.vertices).toHaveLength(3);
    expect(sq.regions).toHaveLength(1);
    expect(loopStart(sq, sq.regions[0]!.loops[0]!)).not.toBeNull();
    // Two neighbours deleted: their segments go, the rest stays connected.
    expect(strokeD(deleteVertices(net("M0 0 L10 0 L20 0 L30 0 L40 0"), [1, 2]))).toBe("M30 0 L40 0");
  });

  it("splits segments, keeping regions closed", () => {
    const sq = net("M0 0 H10 V10 H0 Z");
    const n = splitSegment(sq, 0, 0.5);
    expect(n.vertices[4]).toEqual({ x: 5, y: 0 });
    expect(n.regions[0]!.loops[0]).toHaveLength(5);
    expect(loopStart(n, n.regions[0]!.loops[0]!)).not.toBeNull();
    // Reversed traversal works too.
    const rev = splitSegment(net("M0 0 H10 V10 H0 Z"), 3, 0.25);
    expect(loopStart(rev, rev.regions[0]!.loops[0]!)).not.toBeNull();
    // Curves split into two curves meeting on the original.
    const c = splitSegment(net("M0 0 C0 -10 20 -10 20 0"), 0, 0.5);
    expect(c.vertices[2]!.y).toBeCloseTo(-7.5);
    expect(c.vertices[2]!.mirror).toBe("angle");
  });

  it("finds the nearest point on a segment", () => {
    const hit = nearestOnNetwork(net("M0 0 L100 0"), { x: 30, y: 4 })!;
    expect(hit.seg).toBe(0);
    expect(hit.t).toBeCloseTo(0.3, 3);
    expect(hit.dist).toBeCloseTo(4, 3);
  });

  it("bends a segment through the pointer", () => {
    const n = bendSegment(net("M0 0 L100 0"), 0, 0.5, { x: 0, y: -20 });
    const hit = nearestOnNetwork(n, { x: 50, y: -20 })!;
    expect(hit.dist).toBeLessThan(0.01);
  });

  it("draws with the pen: corners, smooth points, close, undo", () => {
    let s = penStart(EMPTY);
    s = penAdd(s, { x: 0, y: 0 });
    s = penAdd(s, { x: 100, y: 0 });
    s = penDragHandle(s, { x: 0, y: 30 });
    expect(s.net.segments[0]!.tangentEnd).toEqual({ x: -0, y: -30 });
    expect(s.net.vertices[1]!.mirror).toBe("angleAndLength");
    s = penAdd(s, { x: 100, y: 100 });
    expect(s.net.segments[1]!.tangentStart).toEqual({ x: 0, y: 30 });
    const undone = penUndo(s, EMPTY)!;
    expect(undone.net.vertices).toHaveLength(2);
    expect(undone.last).toBe(1);
    expect(undone.out.y).toBeCloseTo(30);
    s = penConnect(s, 0);
    expect(s.last).toBeNull();
    expect(s.net.regions).toEqual([{ windingRule: "nonzero", loops: [[0, 1, 2]] }]);
    expect(penUndo(penStart(EMPTY), EMPTY)).toBeNull();
  });

  it("a closing click-drag bends the chain's own first segment (H1 W18)", () => {
    // An existing open path 0→1 (it *starts* at 0); the pen continues from vertex 0 and closes on it.
    let s = penStart(net("M0 0 L0 100"), 0);
    s = penAdd(s, { x: 100, y: 0 }); // segment 1: 0→2, the chain's first
    s = penAdd(s, { x: 100, y: 100 }); // segment 2
    s = penConnect(s, 0); // segment 3: back to 0
    s = penDragClose(s, 0, { x: 10, y: -10 });
    expect(s.net.segments[3]!.tangentEnd).toEqual({ x: -10, y: 10 });
    expect(s.net.segments[1]!.tangentStart).toEqual({ x: 10, y: -10 });
    // Was: the first segment starting at 0 — the old path's — got the handle.
    expect(s.net.segments[0]!.tangentStart).toEqual({ x: 0, y: 0 });
    // Joining another path's end: its only segment continues past it (whichever way it runs).
    let j = penStart(net("M0 0 L0 100"));
    j = penAdd(j, { x: 50, y: 50 });
    j = penConnect(j, 1);
    j = penDragClose(j, 1, { x: 5, y: 0 });
    expect(j.net.segments[0]!.tangentEnd).toEqual({ x: 5, y: 0 });
  });

  it("after a close, the pen goes on from the closing vertex (UF2.34, Figma)", () => {
    let s = penStart(EMPTY);
    s = penAdd(s, { x: 0, y: 0 });
    s = penAdd(s, { x: 100, y: 0 });
    s = penAdd(s, { x: 100, y: 100 });
    s = penConnect(s, 0);
    // What VectorEditor does once the closed path is committed: start from vertex 0 of it.
    let c = penStart(s.net, 0);
    expect([c.last, c.chainStart]).toEqual([0, 0]);
    c = penAdd(c, { x: -50, y: -50 });
    expect(c.net.segments[3]).toMatchObject({ start: 0, end: 3 });
    // The closed region stays as it was; the new segment is an open branch.
    expect(c.net.regions).toEqual([{ windingRule: "nonzero", loops: [[0, 1, 2]] }]);
    // ⌘Z takes the click back to the committed path.
    expect(penUndo(c, s.net)?.net).toEqual(s.net);
  });

  it("finds vertices", () => {
    const n = net("M0 0 L10 0 L10 10");
    expect(vertexAtPoint(n, { x: 9, y: 1 }, 3)).toBe(1);
    expect(vertexAtPoint(n, { x: 5, y: 5 }, 3)).toBeNull();
  });

  it("fits freehand strokes", () => {
    const pts = Array.from({ length: 50 }, (_, i) => ({ x: i * 2, y: Math.sin(i / 5) * 20 }));
    expect(simplify(pts, 1).length).toBeLessThan(25);
    const n = fitFreehand(pts, 1, 4)!;
    expect(n.regions).toHaveLength(0);
    expect(n.segments.length).toBe(n.vertices.length - 1);
    const circle = Array.from({ length: 41 }, (_, i) => ({ x: 50 + 40 * Math.cos((i / 40) * 2 * Math.PI), y: 50 + 40 * Math.sin((i / 40) * 2 * Math.PI) }));
    const c = fitFreehand(circle, 1, 4)!;
    expect(c.regions).toHaveLength(1);
    expect(c.segments.length).toBe(c.vertices.length);
    expect(fitFreehand([{ x: 0, y: 0 }], 1, 4)).toBeNull();
  });
});
