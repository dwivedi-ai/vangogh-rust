import type { LintFinding, Verification } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { deltaLine, hintLabel, isHint, isNote, noteLabel, propertyLabel, verificationLine } from "./lintDelta";

const finding = (rule: string, data: Record<string, unknown>, severity: LintFinding["severity"] = "info"): LintFinding => ({
  rule,
  severity,
  category: "layout",
  nodeId: "1:2",
  pageId: "0:1",
  message: `${rule} message`,
  data,
});

const measure = finding("reading/measure", { skillRule: "read-measure", charsPerLine: 84.4 });
const primary = finding("hierarchy/primary-count", { skillRule: "act-primary", buttons: [{}, {}, {}] });
const contrast = finding("contrast/text", { ratio: 2.1 }, "error");

describe("lint delta line", () => {
  it("names each hint with its number, at the lowest weight", () => {
    expect(isHint(measure)).toBe(true);
    expect(isHint(contrast)).toBe(false);
    expect(hintLabel(measure)).toBe("reading measure 84 ch");
    expect(hintLabel(primary)).toBe("3 primary buttons");
    expect(hintLabel(finding("structure/invisible-separator", { skillRule: "grp-rule", ratio: 1.04 }))).toBe("faint separator 1.04:1");
    expect(hintLabel(finding("contrast/text", { skillRule: "read-contrast", failingShare: 0.4 }))).toBe("text contrast low on 40% of its background");
    expect(deltaLine({ lint: { new: [measure, primary], issues: 0, hints: 2, notes: 0, fixed: 0, layers: 3 } })?.text).toBe("2 hints: reading measure 84 ch · 3 primary buttons");
  });

  it("says honestly what is new and what was fixed", () => {
    expect(deltaLine(undefined)).toBeNull();
    expect(deltaLine({ lint: { new: [], issues: 0, hints: 0, notes: 0, fixed: 0, layers: 2 } })?.text).toBe("No new lint findings");
    expect(deltaLine({ lint: { new: [], issues: 0, hints: 0, notes: 0, fixed: 2, layers: 2 } })?.text).toBe("Fixed 2 design issues, no new ones");
    const line = deltaLine({ lint: { new: [contrast, measure], issues: 1, hints: 1, notes: 0, fixed: 1, layers: 2 } })!;
    expect(line.text).toBe("1 new design issue · 1 hint: reading measure 84 ch · fixed 1");
    expect(line.issues).toEqual([contrast]);
    expect(line.hints).toEqual([measure]);
    expect(line.more).toBe(0);
    // A long delta lists its first findings; the counts stay complete.
    const long = deltaLine({ lint: { new: [contrast, measure], issues: 70, hints: 3, notes: 0, fixed: 0, layers: 90 } })!;
    expect(long.text).toBe("70 new design issues · 3 hints: reading measure 84 ch …");
    expect(long.more).toBe(71);
  });
});

describe("notes (info findings that aren't hints)", () => {
  const seeThrough = finding("contrast/text", { verifiable: false, reason: "seeThroughMain", backgroundNode: "1:1" });

  it("are labelled honestly and never counted as issues", () => {
    expect(isNote(seeThrough)).toBe(true);
    expect(isNote(measure)).toBe(false);
    expect(isNote(contrast)).toBe(false);
    expect(noteLabel(seeThrough)).toBe("contrast can't be verified — see-through component");
    expect(noteLabel(finding("contrast/text", { verifiable: false, reason: "gradient" }))).toBe("contrast can't be verified — gradient");
    expect(noteLabel(finding("naming/default-names", {}))).toBe("default layer name");
    const line = deltaLine({ lint: { new: [seeThrough], issues: 0, hints: 0, notes: 1, fixed: 0, layers: 4 } })!;
    expect(line.text).toBe("1 note: contrast can't be verified — see-through component");
    expect(line.issues).toEqual([]);
    expect(line.notes).toEqual([seeThrough]);
  });

  it("come after the issues and hints, and count toward what isn't listed", () => {
    const line = deltaLine({ lint: { new: [contrast, measure, seeThrough], issues: 1, hints: 1, notes: 3, fixed: 2, layers: 4 } })!;
    expect(line.text).toBe("1 new design issue · 1 hint: reading measure 84 ch · 3 notes: contrast can't be verified — see-through component … · fixed 2");
    expect([line.issues, line.hints, line.notes]).toEqual([[contrast], [measure], [seeThrough]]);
    expect(line.more).toBe(2);
    expect(deltaLine({ lint: { new: [seeThrough], issues: 0, hints: 0, notes: 1, fixed: 1, layers: 4 } })?.text).toBe("1 note: contrast can't be verified — see-through component · fixed 1");
  });

  it("an unbound colour that a note's fix names is said once, as the colour", () => {
    const fix = { label: "Bind", command: "variable.bind", args: { ids: ["1:2"], path: "fills.0.color", variable: "5:1" }, available: true };
    const note = { ...seeThrough, fix };
    const sys = { screens: ["1:1"], contrast: 0, unbound: [{ nodeId: "1:2", property: "fills.0.color", color: "#F5A623", fix }], unboundCount: 1, detached: [], componentShare: { before: 0.4, after: 0.4 }, boundColors: { before: 0.9, after: 0.9 } };
    const v = verificationLine({ lint: { new: [note], issues: 0, hints: 0, notes: 1, fixed: 0, layers: 1 }, system: sys })!;
    expect(v.text).toBe("No new lint findings · 1 unbound color");
    expect(v.notes).toEqual([]);
  });
});

describe("verification line (D32)", () => {
  const sys = (over: Partial<NonNullable<Verification["system"]>> = {}): NonNullable<Verification["system"]> => ({
    screens: ["1:1"],
    contrast: 0,
    unbound: [],
    unboundCount: 0,
    detached: [],
    componentShare: { before: 0.4, after: 0.4 },
    boundColors: { before: 0.9, after: 0.9 },
    ...over,
  });
  const lint = { new: [], issues: 0, hints: 0, notes: 0, fixed: 0, layers: 3 };

  it("adds what the suggestion does to the design system, only what moved", () => {
    expect(verificationLine({ lint, system: sys() })?.text).toBe("No new lint findings");
    expect(verificationLine({ lint })?.system).toBeNull();
    const v = verificationLine({
      lint,
      system: sys({ unbound: [{ nodeId: "1:2", property: "fills.0.color", color: "#FF0000" }], unboundCount: 3, detached: [{ nodeId: "1:3", component: "2:1" }], componentShare: { before: 0.4, after: 0.62 }, boundColors: { before: 0.9, after: 0.75 } }),
    })!;
    expect(v.text).toBe("No new lint findings · 3 unbound colors · 1 detached copy · components 40% → 62% · bound colors 90% → 75%");
    expect(v.system?.unboundMore).toBe(2);
    expect(verificationLine({ lint: { ...lint, new: [contrast], issues: 1 }, system: sys({ componentShare: { before: 0.4, after: 0.404 } }) })?.text).toBe("1 new design issue");
  });

  it("names properties the way the panel does", () => {
    expect(propertyLabel("fills.0.color")).toBe("Fill");
    expect(propertyLabel("strokes.1.color")).toBe("Stroke 2");
    expect(propertyLabel("text.runs.2.fills.0.color")).toBe("Text fill");
  });

  it("says a finding an unbound colour already names once, as the colour", () => {
    const fix = { label: "Bind", command: "variable.bind", args: { ids: ["1:2"], path: "fills.0.color", variable: "5:1" }, available: true };
    const unboundFinding = { ...contrast, rule: "consistency/unbound-color", severity: "warning" as const, fix };
    const v = verificationLine({ lint: { new: [unboundFinding], issues: 1, hints: 0, notes: 0, fixed: 0, layers: 1 }, system: sys({ unbound: [{ nodeId: "1:2", property: "fills.0.color", color: "#F5A623", fix }], unboundCount: 1 }) })!;
    expect(v.text).toBe("No new lint findings · 1 unbound color");
    expect(v.issues).toEqual([]);
  });
});
