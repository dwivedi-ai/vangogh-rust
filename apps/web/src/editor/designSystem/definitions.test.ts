import { describe, expect, it } from "vitest";
import { scene } from "../doc/test-utils";
import { definitionsClosure } from "./definitions";

const doc = () =>
  scene({
    defs: ["definitions" as never, { children: {
      col: ["variableCollection", { name: "Color", variableCollection: { modes: [{ modeId: "m1", name: "Light" }], defaultModeId: "m1" } as never, children: {
        base: ["variable", { name: "blue", variable: { resolvedType: "color", valuesByMode: { m1: { r: 0, g: 0, b: 1, a: 1 } } } as never }],
        action: ["variable", { name: "action", variable: { resolvedType: "color", valuesByMode: { m1: { type: "variableAlias", id: "base" } } } as never }],
        unused: ["variable", { name: "unused", variable: { resolvedType: "color", valuesByMode: { m1: { r: 1, g: 1, b: 1, a: 1 } } } as never }],
      } }],
      body: ["style", { name: "Body", style: { styleType: "text" } as never }],
    } }],
    set: ["componentSet", { name: "Button", children: {
      v1: ["component", { name: "Kind=Primary", children: { l1: ["text", { name: "Label" }] } }],
      v2: ["component", { name: "Kind=Secondary" }],
    } }],
    icon: ["component", { name: "Icon" }],
    s: ["frame", { name: "Screen", explicitVariableModes: { col: "m1" }, children: {
      i: ["instance", { instance: { componentId: "v2", componentProperties: { "Icon#1:1": "icon" } } }],
      r: ["rectangle", { boundVariables: { "fills.0.color": "action" } }],
      t: ["text", { styles: { text: "body" } }],
    } }],
  });

describe("definitions a copy needs", () => {
  it("brings mains with their set, variables with collection and aliases, styles, swap targets — in creation order", () => {
    const ids = definitionsClosure(doc(), ["i", "r", "t"]).map((n) => n.id);
    expect(ids[0]).toBe("col");
    expect(new Set(ids.slice(1, 3))).toEqual(new Set(["action", "base"]));
    expect(ids[3]).toBe("body");
    expect(new Set(ids.slice(4))).toEqual(new Set(["set", "v1", "l1", "v2", "icon"]));
    expect(ids.indexOf("set")).toBeLessThan(ids.indexOf("v1"));
    expect(ids).not.toContain("unused");
  });

  it("leaves out definitions that are among the copied layers, and needs nothing for plain layers", () => {
    expect(definitionsClosure(doc(), ["set"]).map((n) => n.id)).toEqual([]);
    expect(definitionsClosure(doc(), ["l1"]).map((n) => n.id)).toEqual([]);
  });

  it("the screen's mode choice brings its collection", () => {
    expect(definitionsClosure(doc(), ["s"]).map((n) => n.id)[0]).toBe("col");
  });
});
