import { describe, expect, it } from "vitest";
import {
  parentDelta, rectFromPoints, rectsIntersect, rectToScreen, screenToWorld, selectionBounds, toLocal, unionRects, worldBounds,
  worldCorners, worldToScreen, worldTransform,
} from "./geometry";
import { scene } from "./test-utils";

const doc = scene({
  screen: ["frame", { x: 100, y: 50, w: 400, h: 800, children: { card: ["rectangle", { x: 10, y: 20, w: 30, h: 40 }] } }],
  scaled: ["group", { transform: { a: 2, b: 0, c: 0, d: 2, e: 0, f: 0 }, children: { inner: ["rectangle", { x: 5, y: 5, w: 10, h: 10 }] } }],
});

describe("world geometry", () => {
  it("composes transforms down the tree (pages contribute nothing)", () => {
    expect(worldTransform(doc, "card")).toMatchObject({ e: 110, f: 70 });
    expect(worldBounds(doc, "card")).toEqual({ x: 110, y: 70, w: 30, h: 40 });
    expect(worldBounds(doc, "inner")).toEqual({ x: 10, y: 10, w: 20, h: 20 });
  });

  it("applies previews along the ancestor chain", () => {
    const ov = { screen: { transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 } }, card: { size: { w: 1, h: 2 } } };
    expect(worldBounds(doc, "card", ov)).toEqual({ x: 10, y: 20, w: 1, h: 2 });
  });

  it("corners go clockwise from the local origin", () => {
    expect(worldCorners(doc, "card")).toEqual([
      { x: 110, y: 70 },
      { x: 140, y: 70 },
      { x: 140, y: 110 },
      { x: 110, y: 110 },
    ]);
  });

  it("converts page points and offsets into local / parent space", () => {
    expect(toLocal(doc, "card", { x: 115, y: 75 })).toEqual({ x: 5, y: 5 });
    expect(parentDelta(doc, "card", 10, 10)).toEqual({ x: 10, y: 10 });
    expect(parentDelta(doc, "inner", 10, 10)).toEqual({ x: 5, y: 5 }); // the parent is scaled 2×
    expect(parentDelta(doc, "screen", 3, 4)).toEqual({ x: 3, y: 4 });
  });

  it("unions selection bounds", () => {
    expect(selectionBounds(doc, ["card", "inner"])).toEqual({ x: 10, y: 10, w: 130, h: 100 });
    expect(selectionBounds(doc, [])).toBeNull();
    expect(unionRects([])).toBeNull();
    const box = { x: -3, y: 5, w: 9, h: 8 };
    expect(unionRects(Array(150_000).fill(box))).toEqual(box);
  });
});

describe("rect helpers", () => {
  it("normalizes, intersects and bounds", () => {
    expect(rectFromPoints({ x: 5, y: 9 }, { x: 1, y: 3 })).toEqual({ x: 1, y: 3, w: 4, h: 6 });
    expect(rectsIntersect({ x: 0, y: 0, w: 10, h: 10 }, { x: 10, y: 10, w: 5, h: 5 })).toBe(true);
    expect(rectsIntersect({ x: 0, y: 0, w: 10, h: 10 }, { x: 11, y: 0, w: 5, h: 5 })).toBe(false);
  });

  it("maps between screen and page space", () => {
    const v = { zoom: 2, panX: 100, panY: 50 };
    expect(worldToScreen(v, { x: 10, y: 10 })).toEqual({ x: 120, y: 70 });
    expect(screenToWorld(v, { x: 120, y: 70 })).toEqual({ x: 10, y: 10 });
    expect(rectToScreen(v, { x: 0, y: 0, w: 10, h: 5 })).toEqual({ x: 100, y: 50, w: 20, h: 10 });
  });
});

describe("rotation", () => {
  it("reads rotation like Figma and rotates around the center", async () => {
    const { rotationDegrees, rotatedTransform, worldBounds: wb } = await import("./geometry");
    const { scene } = await import("./test-utils");
    const doc = scene({ r: ["rectangle", { x: 0, y: 0, w: 100, h: 50 }] });
    const t = rotatedTransform(doc, "r", 90);
    expect(rotationDegrees(t)).toBeCloseTo(90);
    doc.apply({ id: "t", ops: [{ op: "set", id: "r", path: "transform", value: t }], actor: { type: "system" }, label: "", origin: "local", timestamp: 0 } as never);
    const b = wb(doc, "r");
    expect([b.x, b.y, b.w, b.h].map((v) => Math.round(v))).toEqual([25, -25, 50, 100]);
    expect(rotationDegrees({ a: -1, b: 0, c: 0, d: -1, e: 0, f: 0 })).toBe(180);
  });
});
