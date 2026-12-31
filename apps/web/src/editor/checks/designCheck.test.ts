import { describe, expect, it } from "vitest";
import type { LintFinding, LintRuleInfo } from "../../api";
import { fixCount, fixesToApply, groupFindings, rulesByCategory, scoreTone, withRule } from "./designCheck";

const finding = (rule: string, category: LintFinding["category"], severity: LintFinding["severity"], nodeId: string, fix?: Partial<NonNullable<LintFinding["fix"]>>): LintFinding => ({
  rule,
  category,
  severity,
  nodeId,
  pageId: "0:1",
  message: `${rule} on ${nodeId}`,
  data: {},
  fix: fix ? { label: "Fix", command: "node.setFill", args: { ids: [nodeId] }, available: true, ...fix } : undefined,
});

describe("groupFindings", () => {
  it("groups by category in panel order, most severe first, and counts fixable", () => {
    const fs = [
      finding("naming/default-names", "naming", "info", "1:9"),
      finding("consistency/type-scale", "consistency", "warning", "1:6", {}),
      finding("contrast/text", "accessibility", "warning", "1:2", {}),
      finding("contrast/text", "accessibility", "error", "1:4", { available: false, reason: "no color fits" }),
      finding("accessibility/tap-target", "accessibility", "warning", "1:5", {}),
    ];
    const groups = groupFindings(fs);
    expect(groups.map((g) => g.category.id)).toEqual(["accessibility", "consistency", "naming"]);
    expect(groups[0]!.findings.map((f) => f.nodeId)).toEqual(["1:4", "1:2", "1:5"]);
    expect(groups.map((g) => g.fixable)).toEqual([2, 1, 0]);
    expect(groupFindings([])).toEqual([]);
  });
});

describe("design-sense hints", () => {
  it("sort after every note in their category and are never fixed from the panel", () => {
    const hint = { ...finding("contrast/text", "accessibility", "info", "1:7", {}), data: { skillRule: "read-contrast" } };
    const fs = [hint, finding("contrast/text", "accessibility", "info", "1:8"), finding("contrast/text", "accessibility", "error", "1:9", {})];
    const [group] = groupFindings(fs);
    expect(group!.findings.map((f) => f.nodeId)).toEqual(["1:9", "1:8", "1:7"]);
    expect(group!.fixable).toBe(1);
    expect(fixesToApply(fs).map((f) => f.args)).toEqual([{ ids: ["1:9"] }]);
  });
});

describe("fixesToApply", () => {
  it("combines only matching checked stacks, leaving single fixes intact", () => {
    const gap = (after: string, order: string, start = "1:1") =>
      finding("consistency/off-scale-spacing", "consistency", "warning", after, {
        command: "node.setStackGaps",
        args: { start, order, gaps: [{ after, from: 11, to: 12 }] },
      });
    const a = gap("1:2", "first");
    const b = gap("1:3", "first");
    const result = fixesToApply([a, gap("1:2", "changed"), b, a, gap("1:4", "first", "1:3")]);
    expect(result.map(fixCount)).toEqual([2, 1, 1]);
    expect(result[0]?.args.gaps).toEqual([{ after: "1:2", from: 11, to: 12 }, { after: "1:3", from: 11, to: 12 }]);
    expect(fixesToApply([a]).map(fixCount)).toEqual([1]);
  });

  it("applies each available fix once", () => {
    const fs = [
      finding("a", "layout", "info", "1:2", { command: "node.translate", args: { ids: ["1:2"], dx: 0.5 } }),
      finding("b", "layout", "info", "1:2", { command: "node.translate", args: { ids: ["1:2"], dx: 0.5 } }),
      finding("c", "layout", "info", "1:3", { available: false }),
      finding("d", "layout", "info", "1:4"),
    ];
    expect(fixesToApply(fs)).toEqual([{ command: "node.translate", args: { ids: ["1:2"], dx: 0.5 } }]);
  });
});

describe("scoreTone", () => {
  it("reads the health score", () => {
    expect([100, 90, 89, 70, 69, 0].map((s) => scoreTone(s).tone)).toEqual(["good", "good", "fair", "fair", "poor", "poor"]);
  });
});

describe("withRule", () => {
  it("turns rules off and back to their defaults, keeping other settings", () => {
    const off = withRule({ spacing: { base: 8 } }, "contrast/text", false);
    expect(off).toEqual({ spacing: { base: 8 }, rules: { "contrast/text": "off" } });
    expect(withRule(off, "contrast/text", true)).toEqual({ spacing: { base: 8 } });
    const two = withRule(withRule({}, "a", false), "b", false);
    expect(withRule(two, "a", true)).toEqual({ rules: { b: "off" } });
    // A severity override is dropped when the rule is switched back on (its default).
    expect(withRule({ rules: { a: "error" } }, "a", true)).toEqual({});
  });
});

describe("rulesByCategory", () => {
  it("lists rules in panel order", () => {
    const rule = (id: string, category: LintRuleInfo["category"]): LintRuleInfo => ({ id, title: id, description: "", category, defaultSeverity: "warning", severity: "warning", enabled: true, options: {} });
    expect(rulesByCategory([rule("n", "naming"), rule("a", "accessibility")]).map((g) => g.category.id)).toEqual(["accessibility", "naming"]);
  });
});
