import type { Node } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { linkedStyle, slotFits, styleSwatch, textStyleDetail } from "./styles";

const n = (extra: Partial<Node>): Node => ({ id: "1:1", kind: "rectangle", parent: null, index: "a", name: "n", visible: true, locked: false, transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }, size: { w: 1, h: 1 }, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false, ...extra }) as Node;

describe("styles model", () => {
  it("reads the linked style per slot across layers", () => {
    expect(linkedStyle([n({ styles: { fill: "5:1" } }), n({ styles: { fill: "5:1" } })], "fill")).toBe("5:1");
    expect(linkedStyle([n({ styles: { fill: "5:1" } }), n({ styles: { fill: "5:2" } })], "fill")).toBe("mixed");
    expect(linkedStyle([n({ styles: { fill: "5:1" } }), n({})], "fill")).toBe("mixed");
    expect(linkedStyle([n({})], "stroke")).toBeNull();
  });

  it("knows which layers take which styles", () => {
    expect(slotFits(n({ kind: "text" }), "text")).toBe(true);
    expect(slotFits(n({}), "text")).toBe(false);
    expect(slotFits(n({ kind: "frame" }), "grid")).toBe(true);
    expect(slotFits(n({}), "grid")).toBe(false);
    expect(slotFits(n({}), "effect")).toBe(true);
  });

  it("describes text styles and previews fill styles", () => {
    const text = n({ kind: "style", style: { styleType: "text", text: { fontFamily: "Geist", fontWeight: 600, italic: false, fontSize: 16, lineHeight: { value: 150, unit: "percent" }, letterSpacing: 0, paragraphSpacing: 0, paragraphIndent: 0, case: "original", decoration: "none", verticalTrim: "standard" } } });
    expect(textStyleDetail(text)).toBe("16/150%");
    const fill = n({ kind: "style", style: { styleType: "fill", paints: [{ type: "solid", color: { r: 1, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }] } });
    expect(styleSwatch(fill)).toContain("rgb");
  });
});
