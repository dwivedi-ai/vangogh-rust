import { describe, expect, it } from "vitest";
import { groupResize } from "./groupTransform";
import { scene } from "./test-utils";

describe("groupResize", () => {
  it("scales positions and sizes relative to the selection bounds", () => {
    const doc = scene({
      a: ["rectangle", { x: 0, y: 0, w: 10, h: 10 }],
      f: ["frame", { x: 50, y: 0, w: 100, h: 100, children: { b: ["rectangle", { x: 0, y: 40, w: 50, h: 10 }] } }],
    });
    // Bounds of a + b: (0,0)–(100,50). Double the width, keep the height.
    const items = groupResize(doc, ["a", "b"], { x: 0, y: 0, w: 100, h: 50 }, { x: 0, y: 0, w: 200, h: 50 });
    const a = items.find((i) => i.id === "a")!;
    const b = items.find((i) => i.id === "b")!;
    expect(a.size).toEqual({ w: 20, h: 10 });
    expect(a.transform.e).toBe(0);
    expect(b.size).toEqual({ w: 100, h: 10 });
    // b's page x was 50 → 100; it stays in its frame, so its local x is 100 − 50 = 50.
    expect(b.transform.e).toBe(50);
    expect(b.transform.f).toBe(40);
  });

  it("swaps factors for layers turned by 90°", () => {
    const doc = scene({ r: ["rectangle", { w: 40, h: 10, transform: { a: 0, b: 1, c: -1, d: 0, e: 10, f: 0 } }] });
    const [r] = groupResize(doc, ["r"], { x: 0, y: 0, w: 10, h: 40 }, { x: 0, y: 0, w: 20, h: 40 });
    expect(r!.size).toEqual({ w: 40, h: 20 });
  });

  it("flips through zero: each layer is mirrored about the new bounds' centre (UF2.26 #16)", () => {
    const doc = scene({
      a: ["rectangle", { x: 0, y: 0, w: 10, h: 10 }],
      b: ["rectangle", { x: 90, y: 40, w: 10, h: 10 }],
    });
    // E handle dragged past the W edge: the bounds now span (−100,0)–(0,50), mirrored.
    const items = groupResize(doc, ["a", "b"], { x: 0, y: 0, w: 100, h: 50 }, { x: -100, y: 0, w: 100, h: 50 }, { x: true });
    const a = items.find((i) => i.id === "a")!;
    const b = items.find((i) => i.id === "b")!;
    // a (left) lands on the right, mirrored: its origin is its right edge at x = 0.
    expect(a.transform).toEqual({ a: -1, b: 0, c: 0, d: 1, e: 0, f: 0 });
    expect(b.transform).toEqual({ a: -1, b: 0, c: 0, d: 1, e: -90, f: 40 });
    expect(a.size).toEqual({ w: 10, h: 10 });
    const [v] = groupResize(doc, ["a"], { x: 0, y: 0, w: 10, h: 10 }, { x: 0, y: -20, w: 10, h: 20 }, { y: true });
    expect(v!.transform).toEqual({ a: 1, b: 0, c: 0, d: -1, e: 0, f: 0 });
    expect(v!.size).toEqual({ w: 10, h: 20 });
  });
});
