import { describe, expect, it } from "vitest";
import { budgetText, parseResearch, researchMatches } from "./researchDraft";

describe("research entry", () => {
  it("reads /research and its question from the composer", () => {
    expect(parseResearch("/research")).toBe("");
    expect(parseResearch("/research  How do readers use the blog? ")).toBe("How do readers use the blog?");
    expect(parseResearch("/researcher")).toBeNull();
    expect(parseResearch("research this")).toBeNull();
    expect(researchMatches("/res")).toBe(true);
    expect(researchMatches("/")).toBe(true);
    expect(researchMatches("/search")).toBe(true);
    expect(researchMatches("/polish")).toBe(false);
  });

  it("shows a budget in real units", () => {
    expect(budgetText({ searches: 5, pageReads: 4, minutes: 5 })).toBe("About 5 searches · 4 page reads · 5 min");
  });
});
