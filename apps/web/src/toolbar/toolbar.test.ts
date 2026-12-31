import { describe, expect, it } from "vitest";
import quickEdit from "./sets/quick-edit.json";
import { allToolbarSets, checkCustomSet, customCopy, getToolbarSet, listToolbarSets, parseToolbarSet, toolsInSet } from "./toolbar";

describe("toolbar sets", () => {
  it("parses every built-in set", () => {
    const sets = listToolbarSets();
    expect(sets.map((s) => s.id)).toEqual(["quick-edit", "design", "review"]);
  });

  it("Quick Edit follows the Atelier tool dock and retains all tools", () => {
    const r = parseToolbarSet(quickEdit);
    if (!r.ok) throw new Error(r.errors.join());
    expect(toolsInSet(r.set).slice(0, 5)).toEqual(["move", "scale", "eyedropper", "measure", "hand"]);
    expect(toolsInSet(r.set)).toEqual(expect.arrayContaining(["select-elements", "visual-edits", "interact"]));
    expect(toolsInSet(r.set)).toContain("ask-ai");
    expect(r.set.groups.at(-1)?.kind).toBe("overflow");
  });

  it("reports unknown tools, duplicates and malformed groups without throwing", () => {
    const r = parseToolbarSet({
      id: "Bad Id",
      name: "",
      groups: [{ kind: "single", items: ["move", "hand"] }, { kind: "dropdown", items: ["warp-drive"] }, { kind: "single", items: ["move"] }, { kind: "nope" }],
    });
    expect(r.ok).toBe(false);
    if (r.ok) return;
    expect(r.errors.join("\n")).toMatch(/kebab-case/);
    expect(r.errors.join("\n")).toMatch(/non-empty string/);
    expect(r.errors.join("\n")).toMatch(/exactly one tool/);
    expect(r.errors.join("\n")).toMatch(/unknown tool "warp-drive"/);
    expect(r.errors.join("\n")).toMatch(/more than once/);
    expect(r.errors.join("\n")).toMatch(/kind must be/);
  });

  it("rejects non-objects", () => {
    expect(parseToolbarSet(null).ok).toBe(false);
    expect(parseToolbarSet({ id: "x", name: "X", groups: [] }).ok).toBe(false);
  });

  it("adds valid custom sets after the built-ins and skips broken or clashing ones", () => {
    const mine = JSON.stringify({ id: "mine", name: "Mine", groups: [{ kind: "single", items: ["move"] }, { kind: "single", items: ["ask-ai"], accent: "ai" }] });
    const clash = JSON.stringify({ id: "design", name: "Fake", groups: [{ kind: "single", items: ["move"] }] });
    const sets = allToolbarSets([mine, "{nope", clash]);
    expect(sets.map((s) => `${s.set.id}${s.custom ? "*" : ""}`)).toEqual(["quick-edit", "design", "review", "mine*"]);
    expect(getToolbarSet("mine", [mine]).name).toBe("Mine");
    expect(getToolbarSet("gone", [mine]).id).toBe("quick-edit");
  });

  it("copies a set for editing and validates edits", () => {
    const design = getToolbarSet("design");
    const text = customCopy(design, ["design", "design-custom"]);
    const r = checkCustomSet(text, ["quick-edit", "design", "review"]);
    expect(r.ok && r.set.id).toBe("design-custom-2");
    expect(r.ok && toolsInSet(r.set)).toEqual(toolsInSet(design));
    expect(checkCustomSet(text.replace("design-custom-2", "review"), ["review"])).toEqual({ ok: false, errors: ['`id` "review" is already used by another set'] });
    const bad = checkCustomSet("{", []);
    expect(!bad.ok && bad.errors[0]).toMatch(/^Not valid JSON/);
  });
});
