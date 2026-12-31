import { describe, expect, it } from "vitest";
import { mentionQuery, removeMention, searchLayers } from "./mentions";
import { scene } from "../doc/test-utils";

describe("@ mentions", () => {
  it("finds the @query being typed", () => {
    expect(mentionQuery("Make @but", 9)).toEqual({ start: 5, query: "but" });
    expect(mentionQuery("@", 1)).toEqual({ start: 0, query: "" });
    expect(mentionQuery("mail me@home", 12)).toBeNull(); // not after whitespace
    expect(mentionQuery("@button bigger", 14)).toBeNull(); // already past it
    expect(mentionQuery("Make @but", 7)).toEqual({ start: 5, query: "b" });
    expect(mentionQuery("Make @but", -1)).toBeNull();
  });

  it("removes the @query once a layer is picked", () => {
    expect(removeMention("Make @but bigger", { start: 5, query: "but" }, 9)).toEqual({ text: "Make bigger", caret: 5 });
    expect(removeMention("@lo", { start: 0, query: "lo" }, 3)).toEqual({ text: "", caret: 0 });
  });

  it("searches layers: screens and prefix matches first, with where they are", () => {
    const doc = scene({
      login: ["frame", { name: "Login", screen: { device: "phone" }, children: { btn: ["rectangle", { name: "Login button" }], title: ["text", { name: "Title" }] } }],
      home: ["frame", { name: "Home", screen: { device: "desktop" }, children: { cta: ["rectangle", { name: "Primary button" }] } }],
    });
    expect(searchLayers(doc, "log", "0:1").map((m) => [m.name, m.isScreen, m.where])).toEqual([
      ["Login", true, "0:1"],
      ["Login button", false, "Login"],
    ]);
    expect(searchLayers(doc, "button", "0:1").map((m) => m.name)).toEqual(["Login button", "Primary button"]);
    expect(searchLayers(doc, "", "0:1", 2)).toHaveLength(2);
  });
});
