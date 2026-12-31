import type { LibraryUpdates, NodeId } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { scene } from "../doc/test-utils";
import { copiedComponents, copyOf, reviewVariant, updateForInstance, updatesOnPage, usesOf } from "./model";
import { reviewedChoice, toggleChange } from "./PublishView";

const tag = (fileKey: string, key: string) => ({ library: { fileKey, key, version: "1" } });

// A file with a library set (Button, two variants), a library variable, a pasted component, and
// on its page an instance of the Button and a rectangle bound to the variable.
const doc = () => {
  const d = scene({
    "9:1": ["definitions", { children: {
      "9:2": ["componentSet", { name: "Button", ...tag("lib", "1:2"), children: {
        "9:3": ["component", { name: "Size=Sm", ...tag("lib", "1:3") }],
        "9:4": ["component", { name: "Size=Lg", ...tag("lib", "1:4") }],
      } }],
      "9:5": ["variableCollection", { name: "Colors", children: { "9:6": ["variable", { name: "brand", ...tag("lib", "1:6") }] } }],
      "9:7": ["component", { name: "Card", ...tag("other", "5:1") }],
    } }],
    "2:1": ["instance", { instance: { componentId: "9:4" } }],
    "2:2": ["rectangle", { boundVariables: { "fills/0/color": "9:6" } }],
  });
  // Definitions hang off the document, not a page.
  d.applyLenient([{ op: "move", id: "9:1", parent: "0:0", index: "b" }]);
  return d;
};

const updates: LibraryUpdates[] = [
  { file: "lib", fileName: "DS", version: 3, items: [
    { key: "1:2", name: "Button", kind: "componentSet", from: "1", change: "changed" },
    { key: "1:6", name: "brand", kind: "variable", from: "1", change: "changed" },
    { key: "1:8", name: "Badge", kind: "component", from: "1", change: "removed" },
  ] },
];

describe("libraries in a file", () => {
  it("finds a library item's copy and the update an instance's main has", () => {
    const d = doc();
    expect(copyOf(d, "lib", "1:2")?.id).toBe("9:2");
    expect(copyOf(d, "lib", "9:9")).toBeUndefined();
    // A variant's instance: the update of its set.
    expect(updateForInstance(d, "2:1", updates)?.item.key).toBe("1:2");
    expect(updateForInstance(d, "2:2", updates)).toBeNull();
  });

  it("keeps the current page's updates: instances of a set's variants, bound variables", () => {
    const d = doc();
    expect(updatesOnPage(d, "0:1", updates)[0]!.items.map((i) => i.key)).toEqual(["1:2", "1:6"]);
    d.applyLenient([{ op: "delete", id: "2:1" }]);
    expect(updatesOnPage(d, "0:1", updates)[0]!.items.map((i) => i.key)).toEqual(["1:6"]);
    expect(usesOf(d, "0:1", "9:6")).toEqual(["2:2"]);
  });

  it("walks Definitions once for the page's updates, however many items there are (review #10)", () => {
    const d = doc();
    const defs = d.definitions()!;
    const walk = d.subtree.bind(d);
    let walked = 0;
    d.subtree = (id: NodeId) => {
      if (id === defs) walked++;
      return walk(id);
    };
    expect(updatesOnPage(d, "0:1", updates)[0]!.items.map((i) => i.key)).toEqual(["1:2", "1:6"]);
    expect(walked).toBe(1);
  });

  it("pictures one variant of a set in a review: the selected instance's, the page's, else the default", () => {
    const d = doc();
    expect(reviewVariant(d, "9:2", "0:1", ["2:1"])?.id).toBe("9:4");
    expect(reviewVariant(d, "9:2", "0:1", [])?.id).toBe("9:4");
    d.applyLenient([{ op: "delete", id: "2:1" }]);
    // No use: the top-left variant (Lg sits left of Sm here).
    d.applyLenient([{ op: "set", id: "9:3", path: "transform", value: { a: 1, b: 0, c: 0, d: 1, e: 200, f: 0 } }]);
    expect(reviewVariant(d, "9:2", "0:1", [])?.id).toBe("9:4");
    d.applyLenient([{ op: "set", id: "9:3", path: "transform", value: { a: 1, b: 0, c: 0, d: 1, e: 0, f: -10 } }]);
    expect(reviewVariant(d, "9:2", null, [])?.id).toBe("9:3");
  });

  it("lists components pasted from other files, except those of listed libraries", () => {
    const d = doc();
    expect([...copiedComponents(d, new Set(["lib"]))].map(([f, ns]) => [f, ns.map((n) => n.name)])).toEqual([["other", ["Card"]]]);
    expect([...copiedComponents(d, new Set())].map(([f]) => f).sort()).toEqual(["lib", "other"]);
  });
});

describe("publish checklist", () => {
  it("publishes the changes as reviewed: the explicit list with their hashes, all chosen or not (review #7)", () => {
    const list = [
      { key: "a", kind: "component" as const, name: "Button", change: "changed" as const, requires: [], why: [], hash: "h1" },
      { key: "b", kind: "style" as const, name: "Ink", change: "added" as const, requires: [], why: [], hash: "h2" },
    ];
    expect(reviewedChoice(list, new Set(["a", "b"]))).toEqual([{ key: "a", hash: "h1" }, { key: "b", hash: "h2" }]);
    expect(reviewedChoice(list, new Set(["b"]))).toEqual([{ key: "b", hash: "h2" }]);
  });

  const changes = [
    { key: "a", kind: "component" as const, name: "Button", change: "changed" as const, requires: ["v"], why: ["Uses brand, so they publish together."], hash: "" },
    { key: "v", kind: "variable" as const, name: "brand", change: "changed" as const, requires: [], why: [], hash: "" },
    { key: "c", kind: "component" as const, name: "Card", change: "added" as const, requires: ["a"], why: ["Uses Button, so they publish together."], hash: "" },
  ];
  it("checking a change checks what it uses; unchecking one unchecks what uses it", () => {
    expect([...toggleChange(changes, new Set(), "c", true)].sort()).toEqual(["a", "c", "v"]);
    expect([...toggleChange(changes, new Set(["a", "c", "v"]), "v", false)]).toEqual([]);
    expect([...toggleChange(changes, new Set(["a", "c", "v"]), "c", false)].sort()).toEqual(["a", "v"]);
  });
});
