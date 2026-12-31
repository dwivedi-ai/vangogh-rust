import { DocMirror, type Document, type Node, type NodeKind, type VariableScope, type VariableValue } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { guessCollectionMode, planImport } from "./tokensIO";
import {
  activeModes,
  aliasMakesCycle,
  bindableField,
  collections,
  formatValue,
  groupTree,
  matchesSearch,
  offers,
  resolveValue,
  scopeChecked,
  tableRows,
  toggleScope,
  variablesOf,
} from "./variables";

function node(id: string, kind: NodeKind, parent: string | null, index: string, extra: Partial<Node> = {}): Node {
  return {
    id,
    kind,
    parent,
    index,
    name: id,
    visible: true,
    locked: false,
    transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 },
    size: { w: 10, h: 10 },
    opacity: 1,
    fills: [],
    strokes: [],
    strokeWeight: 0,
    cornerRadius: 0,
    clipsContent: false,
    ...extra,
  } as Node;
}

const white = { r: 1, g: 1, b: 1, a: 1 };
const black = { r: 0, g: 0, b: 0, a: 1 };
const alias = (id: string): VariableValue => ({ type: "variableAlias", id });

/** Primitives {Value} (white, black), Theme {Light, Dark} (bg = alias white / black), a page with a frame. */
function doc(): DocMirror {
  const v = (id: string, parent: string, index: string, name: string, values: Record<string, VariableValue>, scopes: VariableScope[] = ["allScopes"]) =>
    node(id, "variable", parent, index, { name, variable: { resolvedType: typeof Object.values(values)[0] === "number" ? "float" : "color", valuesByMode: values, scopes } });
  const nodes = [
    node("0:0", "document", null, "a"),
    node("0:1", "page", "0:0", "a", { page: { background: black } } as Partial<Node>),
    node("1:1", "frame", "0:1", "a", { explicitVariableModes: { "2:2": "2:4" } }),
    node("1:2", "rectangle", "1:1", "a", { boundVariables: { "fills.0.color": "2:5" } }),
    node("2:0", "definitions", "0:0", "b"),
    node("2:1", "variableCollection", "2:0", "a", { name: "Primitives", variableCollection: { modes: [{ modeId: "2:9", name: "Value" }], defaultModeId: "2:9" } }),
    v("3:1", "2:1", "a", "white", { "2:9": white }),
    v("3:2", "2:1", "b", "black", { "2:9": black }),
    node("2:2", "variableCollection", "2:0", "b", { name: "Theme", variableCollection: { modes: [{ modeId: "2:3", name: "Light" }, { modeId: "2:4", name: "Dark" }], defaultModeId: "2:3" } }),
    v("2:5", "2:2", "a", "color/bg/surface", { "2:3": alias("3:1"), "2:4": alias("3:2") }, ["frameFill", "shapeFill"]),
    v("2:6", "2:2", "b", "color/text", { "2:3": alias("2:5"), "2:4": black }, ["textFill"]),
    v("2:7", "2:2", "c", "space/4", { "2:3": 16, "2:4": 16 }, ["gap"]),
  ];
  const d: Document = { version: 0, nodes: Object.fromEntries(nodes.map((n) => [n.id, n])) } as unknown as Document;
  return new DocMirror(d);
}

describe("variables model", () => {
  it("lists collections and their variables in order", () => {
    const d = doc();
    expect(collections(d).map((c) => c.name)).toEqual(["Primitives", "Theme"]);
    expect(variablesOf(d, "2:2").map((v) => v.name)).toEqual(["color/bg/surface", "color/text", "space/4"]);
  });

  it("resolves values in a layer's modes, aliases in their own collection", () => {
    const d = doc();
    expect(activeModes(d, "1:2")).toEqual({ "2:1": "2:9", "2:2": "2:4" });
    expect(resolveValue(d, "2:5", activeModes(d, "1:2"))).toEqual(black);
    expect(resolveValue(d, "2:5")).toEqual(white);
    expect(resolveValue(d, "2:6")).toEqual(white); // alias of an alias
    expect(resolveValue(d, "2:5", {}, "2:4")).toEqual(black); // a mode column
  });

  it("refuses alias cycles", () => {
    const d = doc();
    expect(aliasMakesCycle(d, "2:5", "2:3", "2:6")).toBe(true); // text → surface already in Light
    expect(aliasMakesCycle(d, "2:5", "2:3", "2:5")).toBe(true);
    expect(aliasMakesCycle(d, "2:6", "2:3", "3:2")).toBe(false);
  });

  it("lets two variables follow each other in different modes", () => {
    expect(aliasMakesCycle(doc(), "2:5", "2:4", "2:6")).toBe(false); // in Dark, text is black
  });

  it("groups names into a sidebar tree and table rows", () => {
    expect(groupTree(["color/bg/surface", "color/text", "space/4"]).map((g) => [g.path, g.count, g.children.map((c) => c.path)])).toEqual([
      ["color", 2, ["color/bg"]],
      ["space", 1, []],
    ]);
    const d = doc();
    expect(tableRows(variablesOf(d, "2:2")).map((r) => (r.kind === "group" ? `# ${r.path}` : r.id))).toEqual(["# color/bg", "2:5", "# color", "2:6", "# space", "2:7"]);
  });

  it("knows bindable fields and their scopes (Rust bindable_field)", () => {
    expect(bindableField("rectangle", "fills.0.color")).toEqual({ type: "color", scope: "shapeFill" });
    expect(bindableField("frame", "fills.1.color")).toEqual({ type: "color", scope: "frameFill" });
    expect(bindableField("text", "fills.0.color")).toEqual({ type: "color", scope: "textFill" });
    expect(bindableField("rectangle", "fills.0.stops.1.color")).toEqual({ type: "color", scope: "shapeFill" });
    expect(bindableField("rectangle", "cornerRadius")).toEqual({ type: "float", scope: "cornerRadius" });
    expect(bindableField("ellipse", "cornerRadius")).toBeNull();
    expect(bindableField("frame", "autoLayout.padding.left")).toEqual({ type: "float", scope: "gap" });
    expect(bindableField("rectangle", "autoLayout.gap")).toBeNull();
    expect(bindableField("text", "text.characters")).toEqual({ type: "string", scope: "textContent" });
    expect(bindableField("style", "style.text.characters")).toBeNull();
    expect(bindableField("rectangle", "visible")).toEqual({ type: "boolean", scope: null });
    expect(bindableField("variable", "fills.0.color")).toBeNull();
  });

  it("offers variables by scope (all, all fills, one)", () => {
    const shape = bindableField("rectangle", "fills.0.color")!;
    expect(offers(shape, ["allScopes"])).toBe(true);
    expect(offers(shape, ["allFills"])).toBe(true);
    expect(offers(shape, ["textFill"])).toBe(false);
    expect(offers(bindableField("frame", "cornerRadius")!, ["gap"])).toBe(false);
    expect(offers(bindableField("frame", "visible")!, [])).toBe(true);
  });

  it("toggles scopes like Figma's Scope tab", () => {
    expect(toggleScope("float", ["allScopes"], "allScopes", false)).toEqual([]);
    expect(toggleScope("float", [], "cornerRadius", true)).toEqual(["cornerRadius"]);
    // From "all", unticking one keeps the others.
    const most = toggleScope("float", ["allScopes"], "opacity", false);
    expect(most).not.toContain("opacity");
    expect(most).toContain("cornerRadius");
    // Ticking it back makes "all" again.
    expect(toggleScope("float", most, "opacity", true)).toEqual(["allScopes"]);
    // Fill stands for its three children.
    expect(toggleScope("color", ["frameFill", "shapeFill"], "textFill", true)).toEqual(["allFills"]);
    expect(toggleScope("color", ["allFills"], "textFill", false)).toEqual(["frameFill", "shapeFill"]);
    expect(scopeChecked(["allFills"], "shapeFill")).toBe(true);
  });

  it("formats and searches values", () => {
    const d = doc();
    expect(formatValue({ r: 0.0784, g: 0.451, b: 0.902, a: 1 })).toBe("1473E6");
    expect(formatValue(1.005)).toBe("1");
    expect(formatValue(true)).toBe("True");
    const theme = d.get("2:2")!.variableCollection!.modes;
    expect(matchesSearch(d, d.get("2:5")!, "bg", theme)).toBe(true);
    expect(matchesSearch(d, d.get("2:5")!, "white", theme)).toBe(true); // an alias by its target's name
    expect(matchesSearch(d, d.get("2:7")!, "16", theme)).toBe(true);
    expect(matchesSearch(d, d.get("2:7")!, "nope", theme)).toBe(false);
  });
});

describe("token import plans", () => {
  it("guesses collection and mode from file names", () => {
    expect(guessCollectionMode("theme.dark.tokens.json")).toEqual({ collection: "Theme", mode: "Dark" });
    expect(guessCollectionMode("brand-colors.tokens.json")).toEqual({ collection: "Brand Colors", mode: "Mode 1" });
  });

  it("imports one file as it is and several as DTCG per mode", () => {
    expect(planImport([{ name: "site.css", text: ":root{}" }])).toMatchObject({ kind: "one", format: "css" });
    expect(planImport([{ name: "v.json", text: '{"meta":{"variableCollections":{}}}' }])).toMatchObject({ kind: "one", format: "figma" });
    expect(planImport([{ name: "t.tokens.json", text: "{}" }])).toMatchObject({ kind: "one", format: "dtcg" });
    const many = planImport([
      { name: "theme.light.tokens.json", text: "{}" },
      { name: "theme.dark.tokens.json", text: "{}" },
    ]);
    expect(many).toMatchObject({ kind: "perMode", files: [{ collection: "Theme", mode: "Light" }, { collection: "Theme", mode: "Dark" }] });
    expect(planImport([{ name: "a.json", text: "{}" }, { name: "b.css", text: "" }])).toHaveProperty("error");
  });
});
