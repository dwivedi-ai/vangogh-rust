import { DocMirror, type Document, type Node, type NodeKind } from "@vangogh/engine";
import { describe, expect, it, vi } from "vitest";
import { offersModes, relevantCollections } from "./ModePicker";

const node = (id: string, kind: NodeKind, parent: string | null, index: string, extra: Partial<Node> = {}): Node =>
  ({ id, kind, parent, index, name: id, visible: true, locked: false, transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }, size: { w: 10, h: 10 }, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false, ...extra }) as Node;

/** A screen with many layers; the first one uses a variable of Theme {Light, Dark}. */
function doc(layers: number): DocMirror {
  const nodes = [
    node("0:0", "document", null, "a"),
    node("0:1", "page", "0:0", "a", { page: { background: { r: 0, g: 0, b: 0, a: 1 } } } as Partial<Node>),
    node("1:0", "frame", "0:1", "a"),
    ...Array.from({ length: layers }, (_, i) => node(`1:${i + 1}`, "rectangle", "1:0", `a${String(i).padStart(5, "0")}`, i === layers - 1 ? { boundVariables: { "fills.0.color": "2:5" } } : {})),
    node("2:0", "definitions", "0:0", "b"),
    node("2:2", "variableCollection", "2:0", "a", { name: "Theme", variableCollection: { modes: [{ modeId: "2:3", name: "Light" }, { modeId: "2:4", name: "Dark" }], defaultModeId: "2:3" } }),
    node("2:5", "variable", "2:2", "a", { name: "bg", variable: { resolvedType: "color", valuesByMode: { "2:3": { r: 1, g: 1, b: 1, a: 1 }, "2:4": { r: 0, g: 0, b: 0, a: 1 } }, scopes: ["allScopes"] } } as Partial<Node>),
  ];
  return new DocMirror({ version: 0, nodes: Object.fromEntries(nodes.map((n) => [n.id, n])) } as unknown as Document);
}

describe("the mode icon (L5)", () => {
  it("shows when a layer inside uses a multi-mode collection, and stops looking at the first one", () => {
    const d = doc(500);
    expect(relevantCollections(d, ["1:0"], false).map((c) => c.name)).toEqual(["Theme"]);
    const get = vi.spyOn(d, "get");
    expect(offersModes(d, ["1:0"], false)).toBe(true);
    // The walk goes last child first, so the bound layer comes up at once: a few reads, not 500.
    expect(get.mock.calls.length).toBeLessThan(20);
    expect(offersModes(d, ["1:1"], false)).toBe(false); // a layer without variables
    expect(offersModes(d, ["0:1"], true)).toBe(true); // the page: any multi-mode collection
  });
});
