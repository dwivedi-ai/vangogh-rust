import { describe, expect, it } from "vitest";
import { scene } from "../doc/test-utils";
import { allMains, enclosingMain, slotCount, variantProblems, exposedInstances, instanceProperties, mainLabel, nestedInstancesOf, orderedProperties, parseVariantName, propertyName, propertyOwner, toggleValues } from "./properties";

function doc() {
  return scene({
    "1:1": [
      "componentSet",
      {
        name: "Button",
        component: {
          componentPropertyDefinitions: {
            "Label#2:9": { type: "text", defaultValue: "Button" },
            State: { type: "variant", defaultValue: "Default", variantOptions: ["Default", "Hover"] },
            "Icon#2:3": { type: "boolean", defaultValue: true },
            Size: { type: "variant", defaultValue: "Sm", variantOptions: ["Sm", "Lg"] },
          },
        },
        children: {
          "1:2": ["component", { name: "Size=Sm, State=Default", children: { "1:3": ["text", { name: "Label" }], "1:4": ["instance", { name: "Glyph", instance: { componentId: "1:8", isExposedInstance: true } }] } }],
          "1:5": ["component", { name: "Size=Lg, State=Default" }],
        },
      },
    ],
    "1:8": ["component", { name: "Icons/Star" }],
    "1:9": [
      "instance",
      {
        instance: { componentId: "1:5", componentProperties: { "Label#2:9": "Buy" } },
        children: { "1:10": ["instance", { instanceSource: ["1:4"], instance: { componentId: "1:8", isExposedInstance: true } }] },
      },
    ],
  });
}

describe("component properties", () => {
  it("reads keys and variant names", () => {
    expect(propertyName("Label#12:3")).toBe("Label");
    expect(propertyName("Size")).toBe("Size");
    expect(parseVariantName("Size=Sm, State=Hover")).toEqual([
      ["Size", "Sm"],
      ["State", "Hover"],
    ]);
    expect(parseVariantName("Button")).toBeNull();
    expect(toggleValues(["False", "True"])).toEqual({ on: "True", off: "False" });
    expect(toggleValues(["On", "Off"])).toEqual({ on: "On", off: "Off" });
    expect(toggleValues(["Sm", "Lg"])).toBeNull();
  });

  it("orders variants first (as the default variant's name lists them), then by creation", () => {
    const d = doc();
    const owner = propertyOwner(d, "1:2")!;
    expect(owner.id).toBe("1:1");
    expect(orderedProperties(d, owner).map((p) => p.name)).toEqual(["Size", "State", "Icon", "Label"]);
  });

  it("puts the other properties in propertyOrder (ids) when they were dragged, unlisted ones after", () => {
    const d = doc();
    const owner = d.get("1:1")!;
    const moved = { ...owner, component: { ...owner.component!, propertyOrder: ["2:9", "7:7"] } };
    expect(orderedProperties(d, moved).map((p) => p.name)).toEqual(["Size", "State", "Label", "Icon"]);
  });

  it("gives an instance's values: its variant from its main's name, its own or the defaults", () => {
    const d = doc();
    const props = instanceProperties(d, d.get("1:9")!);
    expect(props.map((p) => [p.name, p.value])).toEqual([
      ["Size", "Lg"],
      ["State", "Default"],
      ["Icon", true],
      ["Label", "Buy"],
    ]);
    expect(props[0]!.options).toEqual(["Sm", "Lg"]);
  });

  it("finds nested and exposed instances, the main around a layer, and the swap list", () => {
    const d = doc();
    expect(nestedInstancesOf(d, "1:2").map((n) => n.id)).toEqual(["1:4"]);
    expect(exposedInstances(d, "1:9").map((n) => n.id)).toEqual(["1:10"]);
    expect(enclosingMain(d, "1:3")?.id).toBe("1:2");
    expect(enclosingMain(d, "1:10")).toBeUndefined();
    expect(allMains(d).map((m) => m.id)).toEqual(["1:2", "1:5", "1:8"]);
    expect(mainLabel(d, d.get("1:2")!)).toEqual({ group: "Button", label: "Size=Sm, State=Default" });
    expect(mainLabel(d, d.get("1:8")!)).toEqual({ group: "Icons", label: "Star" });
  });

  it("finds corrupted and conflicting variants", () => {
    const set = (names: string[]) =>
      scene({
        "1:1": [
          "componentSet",
          {
            component: { componentPropertyDefinitions: { Size: { type: "variant", defaultValue: "Sm", variantOptions: ["Sm", "Lg"] }, State: { type: "variant", defaultValue: "On", variantOptions: ["On", "Off"] } } },
            children: Object.fromEntries(names.map((name, i) => [`2:${i}`, ["component", { name }]])),
          },
        ],
      });
    const problems = (names: string[]) => {
      const d = set(names);
      const p = variantProblems(d, d.get("1:1")!);
      return { corrupted: p.corrupted.map((n) => n.name), conflicts: p.conflicts.map((c) => [c.values, c.variants.length]) };
    };
    expect(problems(["Size=Sm, State=On", "Size=Lg, State=On"])).toEqual({ corrupted: [], conflicts: [] });
    expect(problems(["Size=Sm, State=On", "State=On, Size=Sm", "Size=Lg, State=Off"])).toEqual({ corrupted: [], conflicts: [["Size=Sm, State=On", 2]] });
    expect(problems(["Button", "Size=Sm", "Size=Sm, State=On, Tone=Dark", "Size=Sm, Size=Lg", "Size=Xl, State=On"]).corrupted).toEqual(["Button", "Size=Sm", "Size=Sm, State=On, Tone=Dark", "Size=Sm, Size=Lg"]);
  });

  it("words a slot's layer count and flags limit breaches", () => {
    expect(slotCount(0, {})).toEqual({ label: "Empty", breach: false });
    expect(slotCount(2, { minChildren: 1, maxChildren: 3 })).toEqual({ label: "2 layers", breach: false });
    expect(slotCount(0, { minChildren: 1 }).breach).toBe(true);
    expect(slotCount(4, { maxChildren: 3 })).toMatchObject({ label: "4 layers · max 3", breach: true });
  });
});
