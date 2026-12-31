import { describe, expect, it } from "vitest";
import { layerToSvg } from "../export";
import { maskBlocks, masksOf } from "./masks";
import { hitTest } from "./selection";
import { PAGE, scene } from "./test-utils";

const red = [{ type: "solid" as const, color: { r: 1, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }];

describe("masks", () => {
  // A group: circle mask (0–100) under a big rect, a second mask, and a rect above that.
  const doc = scene({
    "1:1": [
      "group",
      {
        w: 400,
        h: 400,
        children: {
          "2:1": ["rectangle", { w: 400, h: 10, fills: red }],
          "2:2": ["ellipse", { w: 100, h: 100, mask: "alpha" }],
          "2:3": ["rectangle", { w: 300, h: 300, fills: red }],
          "2:4": ["rectangle", { x: 200, y: 200, w: 50, h: 50, mask: "vector", visible: false }],
          "2:5": ["rectangle", { x: 150, y: 150, w: 10, h: 10, fills: red }],
          "2:6": ["rectangle", { x: 300, y: 0, w: 50, h: 50, mask: "luminance" }],
          "2:7": ["rectangle", { x: 300, y: 0, w: 100, h: 100, fills: red }],
        },
      },
    ],
  });

  it("groups siblings by the mask under them (hidden masks mask nothing)", () => {
    expect(maskBlocks(doc, doc.children("1:1"))).toEqual([
      { mask: null, kids: ["2:1"] },
      { mask: "2:2", kids: ["2:3", "2:4", "2:5"] },
      { mask: "2:6", kids: ["2:7"] },
    ]);
    expect(masksOf(doc, doc.children("1:1"))).toEqual([null, null, "2:2", "2:2", "2:2", "2:2", "2:6"]);
  });

  it("hits masked layers only where the mask is, and never the mask itself", () => {
    expect(hitTest(doc, PAGE, { x: 50, y: 50 })).toEqual(["1:1", "2:3"]);
    expect(hitTest(doc, PAGE, { x: 250, y: 250 })).toBeNull(); // the big rect, outside the circle
    expect(hitTest(doc, PAGE, { x: 5, y: 5 })).toEqual(["1:1", "2:1"]); // unmasked, below the mask
    expect(hitTest(doc, PAGE, { x: 320, y: 20 })).toEqual(["1:1", "2:7"]);
    expect(hitTest(doc, PAGE, { x: 380, y: 80 })).toBeNull();
  });

  it("exports masks as SVG <mask> elements", () => {
    const svg = layerToSvg(doc, "1:1").svg;
    expect(svg).toContain('<mask id="mask-2_2" maskUnits="userSpaceOnUse"');
    expect(svg).toContain("mask-type:alpha");
    expect(svg).toContain("mask-type:luminance");
    expect(svg).toContain('<g mask="url(#mask-2_2)">');
  });
});
