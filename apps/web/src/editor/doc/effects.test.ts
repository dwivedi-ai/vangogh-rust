import type { Effect } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { effectFilter, effectPadding, effectsCss, filterMarkup, type FilterNode } from "./effects";

const shadow: Effect = { type: "dropShadow", color: { r: 0, g: 0, b: 0, a: 0.25 }, x: 0, y: 4, blur: 4, spread: 0, visible: true };
const layer = (n: Partial<FilterNode>): FilterNode => ({ kind: "rectangle", size: { w: 100, h: 50 }, clipsContent: false, strokes: [], strokeWeight: 0, ...n });
const black = [{ type: "solid" as const, color: { r: 0, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }];

describe("effects", () => {
  it("draws nothing without visible effects", () => {
    expect(effectFilter(layer({}))).toBeNull();
    expect(effectFilter(layer({ effects: [{ ...shadow, visible: false }] }))).toBeNull();
    expect(effectFilter(layer({ effects: [{ type: "backgroundBlur", blur: 10, visible: true }] }))).toBeNull();
  });

  it("puts drop shadows under the layer and inner shadows over it, padded to fit", () => {
    const f = effectFilter(layer({ effects: [shadow, { ...shadow, type: "innerShadow", x: 2 }] }))!;
    expect(f.x).toBe(-12); // |y| 4 + 1.5 × blur 4 + 2
    expect(f.width).toBe(124);
    const merge = f.prims.find((p) => p.tag === "feMerge")!;
    expect(merge.attrs.nodes).toBe("fx0 SourceGraphic fx1");
    const markup = filterMarkup("f", f);
    expect(markup).toContain('<feMergeNode in="fx0"/><feMergeNode in="SourceGraphic"/><feMergeNode in="fx1"/>');
    expect(markup).toContain('stdDeviation="2"');
    expect(markup).toContain('flood-opacity="0.25"');
  });

  it("cuts drop shadows out by the shape's coverage: its outline, else what the layer draws (CAT.2)", () => {
    const out = (f: ReturnType<typeof effectFilter>) => f!.prims.find((p) => p.attrs.operator === "out" && p.attrs.result === "fx0")!;
    // With an outline: an anti-aliased picture of it, in the layer's box (never a binarised alpha).
    const cut = effectFilter(layer({ effects: [shadow] }), { d: "M0 0 L100 0 L100 100 Z", evenodd: false })!;
    const image = cut.prims.find((p) => p.tag === "feImage")!;
    expect(out(cut).attrs.in2).toBe("fxshape");
    expect(image.attrs).toMatchObject({ x: 0, y: 0, width: 100, height: 50, preserveAspectRatio: "none", result: "fxshape" });
    expect(decodeURIComponent(String(image.attrs.href))).toContain('<path d="M0 0 L100 0 L100 100 Z"/>');
    // Without one: the layer's own pixels.
    const own = effectFilter(layer({ effects: [shadow] }))!;
    expect(out(own).attrs.in2).toBe("SourceAlpha");
    expect(own.prims.some((p) => p.tag === "feColorMatrix")).toBe(false);
    // Shown behind the layer: nothing cuts it.
    expect(effectFilter(layer({ effects: [{ ...shadow, showShadowBehindNode: true }] }), { d: "M0 0", evenodd: false })!.prims.some((p) => p.tag === "feImage")).toBe(false);
  });

  it("spreads with morphology and blurs the whole layer last", () => {
    const f = effectFilter(layer({ effects: [{ ...shadow, spread: 3 }, { type: "layerBlur", blur: 8, visible: true }] }))!;
    expect(f.prims[0]).toEqual({ tag: "feMorphology", attrs: { in: "SourceAlpha", operator: "dilate", radius: 3, result: "fx0m" } });
    expect(f.prims.at(-1)).toEqual({ tag: "feGaussianBlur", attrs: { in: "fxall", stdDeviation: 4 } });
    const blurOnly = effectFilter(layer({ effects: [{ type: "layerBlur", blur: 8, visible: true }] }))!;
    expect(blurOnly.prims).toEqual([{ tag: "feGaussianBlur", attrs: { in: "SourceGraphic", stdDeviation: 4 } }]);
  });

  it("regions hold strokes, arrowheads and a container's layers; padding follows Rust (H1 W14 = D6)", () => {
    // Rust's export rule: drop shadows and layer blur reach out, inner shadows don't.
    expect(effectPadding(layer({ effects: [{ ...shadow, y: 4, blur: 8 }] }))).toBe(18); // was 16 in export
    expect(effectPadding(layer({ effects: [{ ...shadow, type: "innerShadow" }] }))).toBe(0); // was 16
    // …but its filter region holds the outside it's made from (offset + 1.5 × blur + spread), or a
    // rectangle's inner shadow fades out at its straight edges (the SVG export vs Skia mismatch).
    const inner = effectFilter(layer({ effects: [{ ...shadow, type: "innerShadow", x: 3, y: 6, blur: 10, spread: -2 }] }))!;
    expect(inner.x).toBe(-25); // 6 + 15 + 2 + 2
    expect(inner.width).toBe(150);
    // An outside stroke draws past the box: the region covers it (was cut at the effect padding).
    const stroked = effectFilter(layer({ effects: [{ ...shadow, type: "innerShadow" }], strokes: black, strokeWeight: 10, strokeStyle: { align: "outside", dashes: [], join: "miter", cap: "none" } }))!;
    expect(stroked.x).toBeLessThanOrEqual(-10);
    const arrow = effectFilter(layer({ kind: "line", size: { w: 100, h: 0 }, effects: [shadow], strokes: black, strokeWeight: 4 }))!;
    expect(arrow.y).toBeLessThanOrEqual(-(14 + 12)); // arrowhead 3.5 × 4 + the shadow's 12
    // Groups and unclipped frames draw their layers wherever they are: no edge to cut them at.
    for (const n of [layer({ kind: "group", effects: [shadow] }), layer({ kind: "frame", clipsContent: false, effects: [shadow] })]) {
      expect(effectFilter(n)!.x).toBeLessThanOrEqual(-100_000);
    }
    expect(effectFilter(layer({ kind: "frame", clipsContent: true, effects: [shadow] }))!.x).toBe(-12);
  });

  it("writes CSS for Inspect", () => {
    expect(effectsCss({ effects: [shadow, { ...shadow, type: "innerShadow" }, { type: "backgroundBlur", blur: 20, visible: true }] })).toEqual([
      "box-shadow: inset 0px 4px 4px 0px rgb(0 0 0 / 0.25), 0px 4px 4px 0px rgb(0 0 0 / 0.25);",
      "backdrop-filter: blur(10px);",
    ]);
  });
});
