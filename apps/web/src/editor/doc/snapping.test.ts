import { describe, expect, it } from "vitest";
import { equalSpacing, guidesFor, resizeGuides, snapMove, snapResize, snapTargets } from "./snapping";
import { PAGE, scene } from "./test-utils";

describe("snapTargets", () => {
  it("uses siblings and the parent frame, not the moving layers or hidden ones", () => {
    const doc = scene({
      f: ["frame", { x: 0, y: 0, w: 400, h: 300, children: { a: ["rectangle", { x: 10, y: 10, w: 50, h: 50 }], b: ["rectangle", { x: 200, y: 100, w: 40, h: 40 }], h: ["rectangle", { x: 5, y: 5, visible: false }] } }],
      other: ["rectangle", { x: 900, y: 900 }],
    });
    expect(snapTargets(doc, ["a"])).toEqual([
      { x: 0, y: 0, w: 400, h: 300 },
      { x: 200, y: 100, w: 40, h: 40 },
    ]);
    // Top-level layers snap to the other top-level layers (no page bounds).
    expect(snapTargets(doc, ["f"])).toEqual([{ x: 900, y: 900, w: 10, h: 10 }]);
    expect(PAGE).toBe("0:1");
  });
});

describe("snapMove", () => {
  const target = { x: 200, y: 100, w: 40, h: 40 };
  it("snaps an edge within the threshold and reports a guide", () => {
    // Left edge lands 2 px from the target's left edge (its center is 3 px off) → snaps left.
    const r = snapMove({ x: 10, y: 10, w: 50, h: 50 }, 188, 0.4, [target], 5);
    expect(r.dx).toBe(190);
    expect(r.dy).toBe(0); // no y line within 5 px → whole pixels
    expect(r.guides).toEqual([{ axis: "x", at: 200, from: 10, to: 140 }]);
  });

  it("snaps centers and picks the nearest line", () => {
    // Moving center x = 35 + dx; target center 220. dx = 186 → 221 (1 px off) → snaps to 220.
    const r = snapMove({ x: 10, y: 10, w: 50, h: 50 }, 186, 0, [target], 5);
    expect(r.dx).toBe(185);
    expect(r.guides.some((g) => g.axis === "x" && g.at === 220)).toBe(true);
  });

  it("lands exactly on the line, without float noise, wherever the layers are", () => {
    // 311 + (202.217… + (511 − 513.217…)) is 511.00000000000006 in floats.
    const r = snapMove({ x: 311, y: 0, w: 60, h: 60 }, 202.21723978453798, 0, [{ x: 511, y: 150, w: 60, h: 60 }], 5);
    expect(311 + r.dx).toBe(511);
    expect(r.dx).toBe(200);
  });

  it("falls back to whole pixels with no targets nearby", () => {
    expect(snapMove({ x: 0.5, y: 0, w: 10, h: 10 }, 10.2, 3.7, [target], 5)).toEqual({ dx: 10.5, dy: 4, guides: [], spacings: [] });
    expect(snapMove({ x: 0, y: 0, w: 10, h: 10 }, 3, 3, [], 5)).toEqual({ dx: 3, dy: 3, guides: [], spacings: [] });
  });
});

describe("guidesFor", () => {
  it("merges lines shared with several targets into one guide", () => {
    const g = guidesFor({ x: 0, y: 50, w: 10, h: 10 }, [
      { x: 0, y: 0, w: 10, h: 10 },
      { x: 0, y: 200, w: 30, h: 10 },
    ]);
    const left = g.filter((x) => x.axis === "x" && x.at === 0);
    expect(left).toEqual([{ axis: "x", at: 0, from: 0, to: 210 }]);
  });
});

describe("equal spacing", () => {
  // Two siblings 20 px apart in a row: a [0,40], b [60,100], all y ∈ [0,40].
  const a = { x: 0, y: 0, w: 40, h: 40 };
  const b = { x: 60, y: 0, w: 40, h: 40 };
  const box = { x: 300, y: 0, w: 40, h: 40 };

  it("repeats a neighbor gap after the pair, with markers on both gaps", () => {
    // Moving left edge to 122 → 2 px from the equal-gap spot at 120.
    const r = snapMove(box, -178, 0, [a, b], 5);
    expect(r.dx).toBe(-180);
    expect(r.spacings).toEqual([
      { axis: "x", from: 40, to: 60, at: 20, value: 20 },
      { axis: "x", from: 100, to: 120, at: 20, value: 20 },
    ]);
    // Equal spacing replaces the edge guide on that axis; y still aligns with the row (top edges).
    expect(r.guides.every((g) => g.axis === "y")).toBe(true);
  });

  it("repeats the gap before the pair and centers between two neighbors", () => {
    expect(snapMove(box, -357, 0, [a, b], 5).dx).toBe(-360); // x = -60: gap 20 before a
    const wide = { x: 200, y: 0, w: 40, h: 40 };
    // Between b [60,100] and wide [200,240]: free gap 100, box 40 → x = 130 (30 px each side).
    const r = snapMove(box, -168, 0, [a, b, wide], 5);
    expect(r.dx).toBe(-170);
    expect(r.spacings.map((s) => s.value)).toEqual([30, 30]);
  });

  it("ignores layers outside the row and the parent frame", () => {
    const parent = { x: -100, y: -100, w: 1000, h: 1000 };
    const below = { x: 0, y: 500, w: 40, h: 40 };
    expect(equalSpacing({ ...box, x: 122 }, box, [parent, below, a], "x", 5)).toBeNull();
  });

  it("prefers an edge alignment on a tie", () => {
    // A target whose left edge sits exactly at the equal-spacing spot (120): plain guide wins.
    const r = snapMove(box, -178, 0, [a, b, { x: 120, y: 300, w: 10, h: 10 }], 5);
    expect(r.dx).toBe(-180);
    expect(r.spacings).toEqual([]);
    expect(r.guides.some((g) => g.axis === "x" && g.at === 120)).toBe(true);
  });
});

describe("resize snapping", () => {
  const target = { x: 200, y: 100, w: 40, h: 40 };
  const box = { x: 0, y: 0, w: 100, h: 100 };

  it("snaps the dragged edges only", () => {
    // East edge 100 + 97 = 197 → snaps to 200; the y axis isn't touched by an "e" handle.
    expect(snapResize(box, "e", 97, 3, [target], 5)).toEqual({ dx: 100, dy: 3 });
    // South-west: west edge 0 - 3 is nowhere near; south edge 100 + 2 → 100 (target top).
    expect(snapResize(box, "sw", -3, 2, [target], 5)).toEqual({ dx: -3, dy: 0 });
  });

  it("reports guides for moved edges, not the fixed ones", () => {
    const final = { x: 0, y: 0, w: 200, h: 100 };
    // Bottom edge (y = 100) touches the target's top too, but only the east handle moved.
    const g = resizeGuides(box, final, "e", false, [target]);
    expect(g).toEqual([{ axis: "x", at: 200, from: 0, to: 140 }]);
    expect(resizeGuides(box, final, "e", false, [])).toEqual([]);
    // Alt moves both x edges.
    expect(resizeGuides(box, { x: -100, y: 0, w: 300, h: 100 }, "e", true, [{ x: -100, y: 300, w: 10, h: 10 }]).map((x) => x.at)).toEqual([-100]);
  });
});

describe("snapping at scale (H1 W12)", () => {
  it("snaps to the last target in a 10k grid or row", () => {
    // 10k 10×10 layers on a 12 px grid, and 10k in one row (one long equal-spacing row).
    const grid = Array.from({ length: 10_000 }, (_, i) => ({ x: (i % 100) * 12, y: Math.floor(i / 100) * 12, w: 10, h: 10 }));
    const row = Array.from({ length: 10_000 }, (_, i) => ({ x: i * 12, y: 0, w: 10, h: 10 }));
    const moving = { x: 3, y: 3, w: 10, h: 10 };
    for (const targets of [grid, row]) {
      const last = targets.at(-1)!;
      const snapped = snapMove(moving, last.x - 2.5, last.y - 2.5, targets, 1);
      expect(moving.x + snapped.dx).toBe(last.x);
      expect(moving.y + snapped.dy).toBe(last.y);
      expect(snapped.guides.length).toBeGreaterThan(0);
    }
  });
});
