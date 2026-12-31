import type { Node, Paint } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { coloredRuns, hex8, recolorPatch, selectionColors } from "./selectionColors";
import { scene } from "../doc/test-utils";

const solid = (r: number, g: number, b: number, a = 1): Paint => ({ type: "solid", color: { r, g, b, a }, opacity: 1, visible: true });
const blue = solid(0x14 / 255, 0x73 / 255, 0xe6 / 255);

describe("selection colors", () => {
  const doc = scene({
    card: ["frame", { w: 100, h: 100, fills: [blue], children: { a: ["rectangle", { w: 10, h: 10, fills: [blue] }], b: ["rectangle", { w: 10, h: 10, fills: [solid(0, 0, 0, 0.5)] }] } }],
  });

  it("lists colors inside the selection, most used first, alpha included", () => {
    expect(selectionColors(doc, ["card"]).map((c) => [c.hex, c.count])).toEqual([
      ["#1473E6", 2],
      ["#00000080", 1],
    ]);
    expect(hex8({ r: 1, g: 1, b: 1, a: 1 })).toBe("#FFFFFF");
  });

  it("previews a recolor on every layer that uses it", () => {
    const patch = recolorPatch(doc, ["card"], "#1473E6", { r: 1, g: 0, b: 0, a: 1 });
    expect(Object.keys(patch).sort()).toEqual(["a", "card"]);
    expect((patch.a!.fills![0] as Extract<Paint, { type: "solid" }>).color).toEqual({ r: 1, g: 0, b: 0, a: 1 });
    expect((doc.get("a") as Node).fills[0]).toEqual(blue);
  });

  it("counts and recolors parts of a text", () => {
    const text = scene({ t: ["text", { w: 10, h: 10, fills: [solid(0, 0, 0)] }] });
    const node = text.get("t") as Node;
    const runs = [{ start: 0, end: 2, style: { fills: [blue] } }, { start: 3, end: 4, style: { fontWeight: 700 } }];
    const doc = { ...text, get: (id: string) => (id === "t" ? ({ ...node, text: { ...node.text, runs } } as Node) : text.get(id)), children: (id: string) => text.children(id) };
    expect(selectionColors(doc as never, ["t"]).map((c) => c.hex)).toEqual(["#000000", "#1473E6"]);
    const patch = recolorPatch(doc as never, ["t"], "#1473E6", { r: 1, g: 0, b: 0, a: 1 });
    expect(patch.t!.text!.runs!.map((r) => (r.style.fills?.[0] as Extract<Paint, { type: "solid" }>)?.color)).toEqual([{ r: 1, g: 0, b: 0, a: 1 }, undefined]);
    expect(patch.t!.fills).toEqual(node.fills);
    expect(coloredRuns(doc.get("t") as Node)).toEqual(runs);
  });

  it("leaves out the parts an instance's text gets from its main through a text property", () => {
    const text = scene({ t: ["text", { w: 10, h: 10, fills: [solid(0, 0, 0)] }] });
    const node = text.get("t") as Node;
    const runs = [{ start: 0, end: 2, style: { fills: [blue] } }];
    const wired = { ...node, text: { ...node.text, runs }, instanceSource: ["1:2"], componentPropertyReferences: { characters: "Label#1:3" } } as Node;
    const doc = { ...text, get: () => wired, children: () => [] };
    expect(selectionColors(doc as never, ["t"]).map((c) => c.hex)).toEqual(["#000000"]);
    expect(recolorPatch(doc as never, ["t"], "#1473E6", { r: 1, g: 0, b: 0, a: 1 })).toEqual({});
    expect(coloredRuns(wired)).toEqual([]);
    expect(coloredRuns({ ...wired, instanceSource: undefined })).toEqual(runs);
  });
});
