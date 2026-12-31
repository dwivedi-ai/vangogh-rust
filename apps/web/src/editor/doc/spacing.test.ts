import type { AutoLayout, Node } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { spacingDrag, spacingRegions, withSettings } from "./spacing";

const node = (id: string, extra: Partial<Node> = {}): Node =>
  ({
    id, kind: "rectangle", name: id, parent: null, index: "a", visible: true, locked: false,
    transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }, size: { w: 40, h: 40 }, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false,
    ...extra,
  }) as Node;
const al = (over: Partial<AutoLayout> = {}): AutoLayout => ({
  mode: "horizontal", wrap: false, gap: 10, crossGap: 10, padding: { top: 8, right: 16, bottom: 8, left: 16 },
  mainAlign: "start", crossAlign: "start", wrapAlign: "start", strokesInLayout: false, reverseZ: false, ...over,
});
const at = (x: number, y: number) => ({ transform: { a: 1, b: 0, c: 0, d: 1, e: x, f: y } });

/** Frame f at (100, 50), 132 × 56, holding a and b (40 × 40) at 16 and 66, 8 down. */
function scene(layout: AutoLayout, extra: Node[] = []) {
  const all = [
    node("p", { kind: "page" }),
    node("f", { kind: "frame", parent: "p", ...at(100, 50), size: { w: 132, h: 56 }, autoLayout: layout }),
    node("a", { parent: "f", ...at(16, 8) }),
    node("b", { parent: "f", ...at(66, 8) }),
    ...extra,
  ];
  return { get: (id: string) => all.find((n) => n.id === id), children: (id: string) => all.filter((n) => n.parent === id).map((n) => n.id) };
}

describe("padding and gap handles (P4.4, P4.7)", () => {
  it("finds the four padding bands and the gap between layers, in page space", () => {
    const r = spacingRegions(scene(al()), "f")!;
    expect(r.filter((x) => x.kind === "padding").map((x) => [x.kind === "padding" && x.side, x.rect, x.value])).toEqual([
      ["top", { x: 100, y: 50, w: 132, h: 8 }, 8],
      ["bottom", { x: 100, y: 98, w: 132, h: 8 }, 8],
      ["left", { x: 100, y: 58, w: 16, h: 40 }, 16],
      ["right", { x: 216, y: 58, w: 16, h: 40 }, 16],
    ]);
    expect(r.find((x) => x.kind === "gap")).toEqual({ kind: "gap", key: "gap", axis: "x", rect: { x: 156, y: 58, w: 10, h: 40 }, value: 10 });
  });

  it("has no gap handles for Auto spacing, grids without their geometry, or absolute and hidden layers", () => {
    expect(spacingRegions(scene(al({ mainAlign: "spaceBetween" })), "f")!.some((x) => x.kind === "gap")).toBe(false);
    expect(spacingRegions(scene(al({ mode: "grid" })), "f")!.some((x) => x.kind === "gap")).toBe(false);
    const abs = node("x", { parent: "f", ...at(200, 0), layout: { sizingH: "fixed", sizingV: "fixed", absolute: true } });
    const hidden = node("h", { parent: "f", ...at(300, 0), visible: false });
    expect(spacingRegions(scene(al(), [abs, hidden]), "f")!.filter((x) => x.kind === "gap")).toHaveLength(1);
    expect(spacingRegions(scene(al()), "a")).toBeNull();
  });

  it("follows the preview (a dragged padding moves the bands live)", () => {
    const ov = { f: { autoLayout: withSettings(al(), { paddingTop: 20 }) } };
    expect(spacingRegions(scene(al()), "f", ov)![0]!.rect.h).toBe(20);
  });

  it("drags bands inward to thicken them; Alt does the opposite side too, Shift every side", () => {
    const top = spacingRegions(scene(al()), "f")![0]!;
    const right = spacingRegions(scene(al()), "f")![3]!;
    const gap = spacingRegions(scene(al()), "f")![4]!;
    const plain = { alt: false, shift: false };
    expect(spacingDrag(al(), top, 0, 6.4, plain)).toEqual({ paddingTop: 14 });
    expect(spacingDrag(al(), top, 0, -30, plain)).toEqual({ paddingTop: 0 }); // never negative
    expect(spacingDrag(al(), right, -4, 0, plain)).toEqual({ paddingRight: 20 }); // right band: inward is left
    expect(spacingDrag(al(), top, 0, 2, { alt: true, shift: false })).toEqual({ paddingTop: 10, paddingBottom: 10 });
    expect(spacingDrag(al(), top, 0, 2, { alt: false, shift: true })).toEqual({ paddingTop: 10, paddingRight: 10, paddingBottom: 10, paddingLeft: 10 });
    expect(spacingDrag(al(), gap, 5, 3, plain)).toEqual({ gap: 15 });
    expect(withSettings(al(), { gap: 15, paddingLeft: 4 })).toMatchObject({ gap: 15, padding: { top: 8, right: 16, bottom: 8, left: 4 } });
    // Mid-drag the regions show the preview (top 14 already): the drag still counts from where it began.
    const live = spacingRegions(scene(al()), "f", { f: { autoLayout: withSettings(al(), { paddingTop: 14 }) } })![0]!;
    expect(spacingDrag(al(), live, 0, 7, plain)).toEqual({ paddingTop: 15 });
  });

  it("wrapped rows have the cross gap between them (P4.4a)", () => {
    // a and b in row 1 (y 8–48); c in row 2 at y 60: a 12 px band across the content box.
    const c = node("c", { parent: "f", ...at(16, 60) });
    const r = spacingRegions(scene(al({ wrap: true, crossGap: 12 }), [c]), "f")!;
    expect(r.filter((x) => x.kind === "gap" && x.key === "crossGap")).toEqual([
      { kind: "gap", key: "crossGap", axis: "y", rect: { x: 116, y: 98, w: 100, h: 12 }, value: 12 },
    ]);
    // Only a and b share a row: one main-axis gap.
    expect(r.filter((x) => x.kind === "gap" && x.key === "gap")).toHaveLength(1);
    const band = r.find((x) => x.kind === "gap" && x.key === "crossGap")!;
    expect(spacingDrag(al({ crossGap: 12 }), band, 0, 5, { alt: false, shift: false })).toEqual({ crossGap: 17 });
    expect(withSettings(al(), { crossGap: 17 }).crossGap).toBe(17);
    const distributed = al({ wrap: true, wrapAlign: "spaceBetween" });
    const fixed = spacingRegions(scene(distributed, [c]), "f")!.filter((x) => x.kind === "gap");
    expect(fixed).toHaveLength(1);
    expect(fixed[0]).toMatchObject({ key: "gap" });
    expect(withSettings(distributed, { crossGap: 16 })).toMatchObject({ crossGap: 16, wrapAlign: "start" });
    expect(withSettings(distributed, { paddingTop: 12 }).wrapAlign).toBe("spaceBetween");
  });

  it("grids have column and row gaps from their geometry (P4.4a)", () => {
    const grid = { columns: [{ kind: "fr" as const, fr: 1 }, { kind: "fr" as const, fr: 1 }], rows: [{ kind: "hug" as const }, { kind: "hug" as const }], columnGap: 10, rowGap: 6 };
    const g = { columns: [[16, 45], [71, 45]] as [number, number][], rows: [[8, 20], [34, 14]] as [number, number][], columnGap: 10, rowGap: 6, cells: [] };
    const r = spacingRegions(scene(al({ mode: "grid", grid })), "f", {}, g)!;
    expect(r.filter((x) => x.kind === "gap").map((x) => x.kind === "gap" && [x.key, x.rect, x.value])).toEqual([
      ["columnGap", { x: 161, y: 58, w: 10, h: 40 }, 10],
      ["rowGap", { x: 116, y: 78, w: 100, h: 6 }, 6],
    ]);
    const col = r.find((x) => x.kind === "gap" && x.key === "columnGap")!;
    expect(spacingDrag(al({ mode: "grid", grid }), col, -3, 0, { alt: false, shift: false })).toEqual({ columnGap: 7 });
    expect(withSettings(al({ mode: "grid", grid }), { rowGap: 2 }).grid).toEqual({ ...grid, rowGap: 2 });
    const saved = al({ mode: "grid", grid, mainAlign: "spaceBetween", wrap: true, wrapAlign: "spaceBetween" });
    expect(withSettings(saved, { gap: 8, rowGap: 16 })).toEqual({ ...saved, grid: { ...grid, columnGap: 8, rowGap: 16 } });
    expect(withSettings(al({ mode: "grid" }), { rowGap: 7 }).grid).toEqual({ columns: [], rows: [], columnGap: 0, rowGap: 7 });
  });
});
