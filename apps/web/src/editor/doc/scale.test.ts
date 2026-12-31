import { describe, expect, it } from "vitest";
import { scaledProps, scaleFactor, scaleOrigin } from "./scale";
import { scene } from "./test-utils";

// What the commands do is shared with Rust: scale.shared.test.ts (scaled properties) and
// scalePlacement.shared.test.ts (where each layer lands; H1.MIRR). Here: the Scale tool's gesture.
describe("scale tool gesture", () => {
  const doc = scene({ "1:1": ["frame", { x: 100, y: 100, w: 200, h: 100 }] });

  it("previews per-vertex radii at their committed scale without moving the network", () => {
    const vertices = [{ x: 0, y: 0 }, { x: 5, y: 5, cornerRadius: 3 }, { x: 10, y: 0, cornerRadius: 60_000 }];
    const vector = { vertices, segments: [], regions: [] };
    const preview = scaledProps({ ...doc.get("1:1")!, kind: "vector", vector }, 2);
    expect(preview.vector?.vertices).toEqual([{ x: 0, y: 0 }, { x: 5, y: 5, cornerRadius: 6 }, { x: 10, y: 0, cornerRadius: 100_000 }]);
    expect(vertices[1]!.cornerRadius).toBe(3);
  });

  it("scales about the opposite handle (or the center with Alt)", () => {
    const so = scaleOrigin(doc, ["1:1"], "se", false)!;
    expect(so.origin).toEqual({ x: 100, y: 100 });
    expect(scaleOrigin(doc, ["1:1"], "w", false)!.origin).toEqual({ x: 300, y: 150 });
    expect(scaleOrigin(doc, ["1:1"], "ne", true)!.origin).toEqual({ x: 200, y: 150 });
    expect(scaleFactor("se", so.bounds, 200, 10, false)).toBe(2);
    expect(scaleFactor("e", so.bounds, 100, 0, true)).toBe(2);
    expect(scaleFactor("n", so.bounds, 0, 500, false)).toBe(0.01);
  });
});
