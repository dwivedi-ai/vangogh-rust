import { previewDraft, type RunState } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { PAGE, scene } from "../doc/test-utils";
import { changesLabel, editingLayers, pendingByTopLevel, topLevelOf } from "./layerStatus";

const doc = scene({
  pay: ["frame", { children: { card: ["frame", { children: { name: ["text", {}] } }], cta: ["rectangle", {}] } }],
  cart: ["frame", { children: { list: ["rectangle", {}] } }],
  loose: ["rectangle", {}],
});

describe("layer status", () => {
  it("finds the top-level layer of a nested one", () => {
    expect(topLevelOf(doc, PAGE, "name")).toBe("pay");
    expect(topLevelOf(doc, PAGE, "loose")).toBe("loose");
    expect(topLevelOf(doc, PAGE, "missing")).toBeNull();
  });

  it("counts pending changes per top-level layer, as Review counts them", () => {
    const set = (id: string, path: string, value: unknown) => ({ op: "set" as const, id, path, value });
    const preview = previewDraft(doc, [
      set("loose", "name", "Note"),
      set("cta", "opacity", 0.5),
      // A new card with a child: one change, inside "cart".
      { op: "create", node: { ...doc.get("list")!, id: "new", parent: "cart", index: "b" } },
      { op: "create", node: { ...doc.get("list")!, id: "newChild", parent: "new", index: "a" } },
      // A removed tree: one change, found in the edited document.
      { op: "delete", id: "card" },
    ]);
    expect(Object.fromEntries(pendingByTopLevel(preview, doc, PAGE))).toEqual({ loose: 1, pay: 2, cart: 1 });
    expect(changesLabel(1)).toBe("1 change");
    expect(changesLabel(3)).toBe("3 changes");
  });

  it("marks the layers a running run's latest step changed", () => {
    const run = (events: unknown[]) => ({ events }) as unknown as RunState;
    const runs = [
      run([{ kind: "tool", changed: ["cart"] }, { kind: "tool", changed: ["name", "cta"] }, { kind: "text" }]),
      run([{ kind: "tool", changed: [] }]),
    ];
    expect([...editingLayers(runs)]).toEqual(["name", "cta"]);
  });
});
