import { describe, expect, it } from "vitest";
import type { SkillInfo } from "../../api";
import { matchSkills, parseSlash } from "./skills";

const skill = (name: string): SkillInfo => ({ name, description: "", scope: "selection", mode: "suggest", tools: null, source: "builtin", overrides: null, load: "manual", valid: true, problems: [] });
const skills = [skill("fix-issues"), skill("rename-layers"), skill("make-responsive")];

describe("skills in the composer", () => {
  it("leaves out skills that aren't run with /name", () => {
    const all = [...skills, { ...skill("design-sense"), load: "design" as const }, skill("research-project")];
    expect(matchSkills(all, "/").map((s) => s.name)).toEqual(["fix-issues", "rename-layers", "make-responsive"]);
    expect(parseSlash("/design-sense", all)).toBeNull();
    expect(parseSlash("/research-project now", all)).toBeNull();
  });

  it("matches by prefix first, then by substring", () => {
    expect(matchSkills(skills, "/re").map((s) => s.name)).toEqual(["rename-layers", "make-responsive"]);
    expect(matchSkills(skills, "/").map((s) => s.name)).toEqual(["fix-issues", "rename-layers", "make-responsive"]);
  });

  it("splits /name from extra instructions, only for known skills", () => {
    expect(parseSlash("/fix-issues", skills)).toEqual({ skill: "fix-issues", prompt: "" });
    expect(parseSlash("/rename-layers  in Spanish\nplease", skills)).toEqual({ skill: "rename-layers", prompt: "in Spanish\nplease" });
    expect(parseSlash("/unknown do it", skills)).toBeNull();
    expect(parseSlash("make it pop", skills)).toBeNull();
  });
});
