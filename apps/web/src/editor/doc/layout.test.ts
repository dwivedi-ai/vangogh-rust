import type { AutoLayout, Node } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { alignCell, alignFromCell, constrainable, constraintFromWidget, constraintOverrides, effectiveSizing, sizingOptions } from "./layout";

const node = (id: string, extra: Partial<Node> = {}): Node =>
  ({
    id, kind: "rectangle", name: id, parent: null, index: "a", visible: true, locked: false,
    transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }, size: { w: 10, h: 10 }, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false,
    ...extra,
  }) as Node;
const al = (over: Partial<AutoLayout> = {}): AutoLayout => ({
  mode: "horizontal", wrap: false, gap: 8, crossGap: 0, padding: { top: 0, right: 0, bottom: 0, left: 0 },
  mainAlign: "start", crossAlign: "start", wrapAlign: "start", strokesInLayout: false, reverseZ: false, ...over,
});
const lookup = (...nodes: Node[]) => ({ get: (id: string) => nodes.find((n) => n.id === id) });

// The Layout and Constraints panels' helpers. What resizing does to a layer's contents is shared
// with Rust: constraints.shared.test.ts and resizePlacement.shared.test.ts (H1.MIRR).
describe("layout panel helpers", () => {
  it("text hugs through its resize mode; Fill wins", () => {
    const t = (resize: "autoWidth" | "autoHeight" | "fixed", sizingH: "fixed" | "fill" = "fixed") =>
      node("t", { kind: "text", text: { resize } as Node["text"], layout: { sizingH, sizingV: "fixed", absolute: false } });
    expect(effectiveSizing(t("autoWidth"))).toEqual({ h: "hug", v: "hug" });
    expect(effectiveSizing(t("autoHeight"))).toEqual({ h: "fixed", v: "hug" });
    expect(effectiveSizing(t("autoHeight", "fill"))).toEqual({ h: "fill", v: "hug" });
  });

  it("offers Hug only to auto-layout frames and text, Fill only inside auto layout", () => {
    const frame = node("f", { kind: "frame", autoLayout: al() });
    const child = node("c", { parent: "f" });
    const opts = sizingOptions(lookup(frame, child), child, "h");
    expect(opts.find((o) => o.value === "hug")?.disabled).toMatch(/hug/);
    expect(opts.find((o) => o.value === "fill")?.disabled).toBeUndefined();
    const abs = node("a", { parent: "f", layout: { sizingH: "fixed", sizingV: "fixed", absolute: true } });
    expect(sizingOptions(lookup(frame, abs), abs, "v").find((o) => o.value === "fill")?.disabled).toBeTruthy();
    expect(sizingOptions(lookup(frame), frame, "h").find((o) => o.value === "hug")?.disabled).toBeUndefined();
  });

  it("maps the 3×3 grid to main/cross alignment per direction", () => {
    expect(alignCell(al({ mainAlign: "end", crossAlign: "center" }))).toEqual({ col: 2, row: 1 });
    expect(alignCell(al({ mode: "vertical", mainAlign: "end", crossAlign: "center" }))).toEqual({ col: 1, row: 2 });
    expect(alignFromCell(al(), 1, 2)).toEqual({ mainAlign: "center", crossAlign: "end" });
    expect(alignFromCell(al({ mode: "vertical" }), 1, 2)).toEqual({ mainAlign: "end", crossAlign: "center" });
    // Gap Auto keeps space between: only the cross axis changes.
    expect(alignFromCell(al({ mainAlign: "spaceBetween" }), 2, 1)).toEqual({ crossAlign: "center" });
    const stored = { mainAlign: "spaceBetween", crossAlign: "baseline" } as const;
    expect(alignFromCell(al({ ...stored, mode: "grid" }), 2, 0)).toEqual({ mainAlign: "end", crossAlign: "start" });
    expect(alignFromCell(al({ ...stored, mode: "vertical" }), 0, 1)).toEqual({ crossAlign: "start" });
  });

  it("constraints: where they apply and the widget", () => {
    const frame = node("f", { kind: "frame" });
    const stack = node("s", { kind: "frame", autoLayout: al() });
    expect(constrainable(lookup(frame), node("c", { parent: "f" }))).toBe(true);
    expect(constrainable(lookup(stack), node("c", { parent: "s" }))).toBe(false);
    expect(constrainable(lookup(stack), node("c", { parent: "s", layout: { sizingH: "fixed", sizingV: "fixed", absolute: true } }))).toBe(true);
    expect(constraintFromWidget("min", "max", false)).toBe("max");
    expect(constraintFromWidget("min", "max", true)).toBe("stretch");
    expect(constraintFromWidget("stretch", "max", true)).toBe("min");
    expect(constraintFromWidget("max", "center", true)).toBe("center");
    // The resize math itself is shared with Rust: constraints.shared.test.ts.
  });
});

describe("frame resize preview", () => {
  const frame = node("f", { kind: "frame", size: { w: 200, h: 100 } });
  const item = (extra: Partial<Node>) => node("c", {
    parent: "f", size: { w: 80, h: 20 }, constraints: { horizontal: "stretch", vertical: "stretch" }, ...extra,
  });
  const preview = (c: Node, w = 300) => {
    const tree = { ...lookup(frame, c), children: (id: string) => id === "f" ? ["c"] : [] };
    return constraintOverrides(tree, frame.id, frame.size, { w, h: 150 }).c!;
  };

  it("keeps bound dimensions while the other axis follows the frame", () => {
    const child = item({ boundVariables: { "size.w": "token" } });
    expect(preview(child).size).toEqual({ w: 80, h: 70 });
    expect(preview(item({ boundVariables: { "size.h": "token" } })).size).toEqual({ w: 180, h: 20 });
  });

  it("clamps a stretched axis and preserves an untouched dimension", () => {
    const layout = { sizingH: "fixed", sizingV: "fixed", absolute: false, minW: 60, maxW: 130 } as const;
    expect(preview(item({ layout })).size.w).toBe(130);
    expect(preview(item({ layout }), 150).size.w).toBe(60);
    expect(preview(item({ layout: { ...layout, minW: 95 } }), 200).size.w).toBe(80);
  });

  it("leaves natural text axes at their measured sizes until reflow", () => {
    const text = (resize: "autoWidth" | "autoHeight") => item({ kind: "text", text: { resize } as Node["text"] });
    expect(preview(text("autoWidth")).size).toEqual({ w: 80, h: 20 });
    expect(preview(text("autoHeight")).size).toEqual({ w: 180, h: 20 });
  });
});
