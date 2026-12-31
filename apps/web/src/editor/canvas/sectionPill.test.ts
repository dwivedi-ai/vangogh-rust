import { describe, expect, it } from "vitest";
import { scene } from "../doc/test-utils";
import { PILL_GAP, PILL_H, PILL_INSET, sectionPillColors, sectionPillPlacement } from "./sectionPill";

const solid = (r: number, g: number, b: number, visible = true) => ({ type: "solid" as const, color: { r, g, b, a: 1 }, opacity: 1, visible });

describe("section name pills (UF2.32, Figma)", () => {
  // A section on the page at (100, 50), a frame at (30, 30) in it, and a section nested in it.
  const d = scene({
    s: ["section", { x: 100, y: 50, w: 400, h: 300, children: { f: ["frame", { x: 30, y: 30, w: 200, h: 100 }], n: ["section", { x: 40, y: 160, w: 120, h: 80 }] } }],
  });
  const view = { zoom: 2, panX: 10, panY: 20 };

  it("go above a section on the page, left edges aligned, at most as wide as it", () => {
    const p = sectionPillPlacement(d, "s", view)!;
    expect(p).toEqual({ x: 210, y: 120 - PILL_GAP - PILL_H, maxWidth: 800, outside: true });
    // The pill ends above the section's top edge: clear of the frame label inside it (24 px above
    // the frame at y 30 → screen 120 + 60 − 24 = 156).
    expect(p.y + PILL_H).toBeLessThanOrEqual(120);
  });

  it("sit inside the top-left corner of a nested section", () => {
    expect(sectionPillPlacement(d, "n", view)).toEqual({ x: 290 + PILL_INSET, y: 440 + PILL_INSET, maxWidth: 240 - 2 * PILL_INSET, outside: false });
  });

  it("take the section's topmost visible fill, a darker border, and readable text", () => {
    expect(sectionPillColors([])).toBeNull();
    expect(sectionPillColors([solid(1, 1, 1, false)])).toBeNull();
    // vanGogh's default section fill (#2C2C2C): white text.
    expect(sectionPillColors([solid(44 / 255, 44 / 255, 44 / 255)])).toEqual({ background: "rgb(44 44 44)", border: "rgb(35 35 35)", text: "rgb(255 255 255)" });
    // A light fill on top of a dark one: dark text on the light one.
    const light = sectionPillColors([solid(0, 0, 0), solid(0.95, 0.8, 0.9)])!;
    expect(light.background).toBe("rgb(242 204 230)");
    expect(light.text).toBe("rgb(0 0 0 / 0.9)");
    // Teal: white text (Figma's nested teal pills).
    expect(sectionPillColors([solid(0.1, 0.55, 0.55)])!.text).toBe("rgb(255 255 255)");
  });
});
