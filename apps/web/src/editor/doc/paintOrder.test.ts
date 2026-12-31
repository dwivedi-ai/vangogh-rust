import type { AutoLayout, Op, Transaction } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { layerToSvg, paintOrder } from "../export";
import { childIndex, noteChanges } from "./hitIndex";
import { containerAt, hitTest, layersAt, siblingSelection } from "./selection";
import { PAGE, scene } from "./test-utils";

const stack: AutoLayout = { mode: "horizontal", wrap: false, gap: -10, crossGap: 0, padding: { top: 0, right: 0, bottom: 0, left: 0 }, mainAlign: "start", crossAlign: "start", wrapAlign: "start", strokesInLayout: false, reverseZ: true };
const red = [{ type: "solid" as const, color: { r: 1, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }];
const blue = [{ ...red[0]!, color: { r: 0, g: 0, b: 1, a: 1 } }];

describe("first child on top", () => {
  it("agrees across nested frames, selection, SVG and previews without changing tree order", () => {
    const doc = scene({
      outer: ["frame", { autoLayout: stack, children: {
        inner: ["frame", { autoLayout: stack, children: {
          a: ["rectangle", { fills: red }],
          b: ["rectangle", { fills: blue }],
        } }],
        c: ["frame", {}],
      } }],
    });
    const p = { x: 5, y: 5 };
    expect(hitTest(doc, PAGE, p)).toEqual(["outer", "inner", "a"]);
    expect(containerAt(doc, PAGE, p)).toBe("inner");
    expect(layersAt(doc, PAGE, p)).toEqual(["outer", "c", "inner", "b", "a"]);
    expect(paintOrder(doc, ["b", "a", "c"])).toEqual(["c", "b", "a"]);
    const { svg } = layerToSvg(doc, "outer");
    expect(svg).toMatch(/rgb\(0 0 255\).*rgb\(255 0 0\)/);
    expect(hitTest(doc, PAGE, p, { inner: { autoLayout: { ...stack, reverseZ: false } } })).toEqual(["outer", "inner", "b"]);
    expect(doc.children("inner")).toEqual(["a", "b"]);

    const edit = (op: Op) => noteChanges(doc, doc.apply({ ops: [op], actor: { type: "system" }, label: "edit", id: "t" } as Transaction));
    const index = childIndex(doc, "inner");
    edit({ op: "set", id: "a", path: "locked", value: true });
    expect(childIndex(doc, "inner")).toBe(index);
    expect(hitTest(doc, PAGE, p)).toEqual(["outer", "inner", "b"]);
    edit({ op: "set", id: "outer", path: "autoLayout", value: { ...stack, reverseZ: false } });
    expect(hitTest(doc, PAGE, p)).toEqual(["outer", "c"]);
    expect(containerAt(doc, PAGE, p)).toBe("c");
  });

  it.each([true, false])("applies only visible masks to higher siblings in hits and exports (visible=%s)", (visible) => {
    const doc = scene({
      f: ["frame", { w: 30, clipsContent: false, autoLayout: stack, children: {
        r: ["frame", { w: 80, fills: red }],
        m: ["frame", { x: 10, mask: "alpha", visible, fills: blue }],
      } }],
    });
    const inside = { x: 15, y: 5 };
    const outside = { x: 25, y: 5 };
    for (const pick of [hitTest, layersAt]) {
      expect(pick(doc, PAGE, inside)).toEqual(["f", "r"]);
      expect(pick(doc, PAGE, outside)).toEqual(visible ? ["f"] : ["f", "r"]);
    }
    expect(containerAt(doc, PAGE, inside)).toBe("r");
    expect(containerAt(doc, PAGE, outside)).toBe(visible ? "f" : "r");
    expect(containerAt(doc, PAGE, inside, { f: { autoLayout: { ...stack, reverseZ: false } } })).toBe("r");
    const { svg, width } = layerToSvg(doc, "f");
    expect(width).toBe(visible ? 30 : 80);
    if (visible) expect(svg).toMatch(/<g mask="url\(#mask-m\)">.*rgb\(255 0 0\)/);
    else expect(svg).not.toContain("<mask");
  });

  it.each(["component", "instance"] as const)("exports a clipped %s inside a masked slice and keeps Tab in panel order", (kind) => {
    const doc = scene({
      window: ["rectangle", { x: 20, mask: "vector" }],
      f: [kind, { x: 20, clipsContent: true, autoLayout: stack, children: {
        x: ["rectangle", { fills: red }],
        y: ["rectangle", { fills: blue }],
        z: ["rectangle", {}],
      } }],
      slice: ["slice", { x: 20 }],
    });
    expect(siblingSelection(doc, ["x"], 1)).toEqual(["z"]);
    expect(paintOrder(doc, ["x", "y", "z"])).toEqual(["z", "y", "x"]);
    const { svg } = layerToSvg(doc, "slice");
    expect(svg).toContain("translate(-20 0)");
    expect(svg).toContain('<g mask="url(#mask-window)">');
    expect(svg).toContain('<clipPath id="clip-f"><rect');
    expect(svg).toMatch(/rgb\(0 0 255\).*rgb\(255 0 0\)/);
  });
});
