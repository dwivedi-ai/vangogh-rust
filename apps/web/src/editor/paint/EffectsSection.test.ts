import type { Effect } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { DEFAULT_SHADOW, retype } from "./EffectsSection";

describe("retype", () => {
  it("keeps the numbers when switching between shadows and between blurs", () => {
    const inner = retype({ ...DEFAULT_SHADOW, x: 3 } as Effect, "innerShadow");
    expect(inner).toEqual({ ...DEFAULT_SHADOW, x: 3, type: "innerShadow" });
    expect(retype(inner, "layerBlur")).toEqual({ type: "layerBlur", blur: 4, visible: true });
    expect(retype({ type: "layerBlur", blur: 10, visible: false }, "dropShadow")).toEqual({ ...DEFAULT_SHADOW, blur: 10, visible: false });
    expect(retype({ type: "backgroundBlur", blur: 0, visible: true }, "layerBlur")).toEqual({ type: "layerBlur", blur: 4, visible: true });
  });
});
