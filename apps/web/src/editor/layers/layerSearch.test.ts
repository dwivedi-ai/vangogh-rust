import { describe, expect, it } from "vitest";
import { PAGE, scene } from "../doc/test-utils";
import { filterTree } from "./tree";

const doc = scene({
  login: ["frame", { children: { form: ["frame", { children: { email: ["rectangle", { name: "Email field" }], cta: ["text", { name: "Label", text: { characters: "Sign in", fontFamily: "Geist", fontSize: 16, fontWeight: 400, letterSpacing: 0, align: "left", resize: "autoWidth" } }] } }], logo: ["rectangle", { name: "Logo" }] } }],
  home: ["frame", { children: { hero: ["rectangle", { name: "Hero" }] } }],
});

describe("layer search", () => {
  it("shows matches with their parents for context, across collapsed layers", () => {
    const { rows, matches } = filterTree(doc, PAGE, "email");
    expect(matches).toBe(1);
    expect(rows.map((r) => [r.id, r.depth, !!r.context])).toEqual([
      ["login", 0, true],
      ["form", 1, true],
      ["email", 2, false],
    ]);
  });

  it("matches text content and names, case-insensitively", () => {
    expect(filterTree(doc, PAGE, "SIGN").rows.filter((r) => !r.context).map((r) => r.id)).toEqual(["cta"]);
    expect(filterTree(doc, PAGE, "o").matches).toBeGreaterThan(2);
    expect(filterTree(doc, PAGE, "zzz").rows).toEqual([]);
  });
});
