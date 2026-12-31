import type { LintCategory, LintConfig, LintFinding, LintRuleInfo, LintSeverity } from "../../api";
import { isHint } from "./lintDelta";

/*
 * Design check (TODO P5.8.1 / P8.4): the pure parts of the panel — grouping findings, the score's
 * tone, which fixes "Fix all" applies, and turning rule switches into a `lint.json`.
 */

const CATEGORIES: { id: LintCategory; label: string; blurb: string }[] = [
  { id: "accessibility", label: "Accessibility", blurb: "Contrast, tap targets and semantics: can everyone use it?" },
  { id: "consistency", label: "Consistency", blurb: "Spacing, type and color that follow the design system." },
  { id: "layout", label: "Layout", blurb: "Clipped text and edges off the pixel grid." },
  { id: "structure", label: "Structure", blurb: "Empty, hidden and invisible layers." },
  { id: "naming", label: "Naming", blurb: "Layer names that say what a layer is." },
];

const SEVERITY_RANK: Record<LintSeverity, number> = { error: 0, warning: 1, info: 2 };

export type FindingGroup = { category: (typeof CATEGORIES)[number]; findings: LintFinding[]; fixable: number };

/** How a finding sorts: by severity, design-sense hints after every note (the lowest weight). */
const rank = (f: LintFinding) => SEVERITY_RANK[f.severity] + (isHint(f) ? 1 : 0);

/** Findings by category (in panel order, empty ones dropped), most severe first (hints last), else as reported. */
export function groupFindings(findings: readonly LintFinding[]): FindingGroup[] {
  return CATEGORIES.map((category) => {
    const mine = findings
      .map((f, i) => ({ f, i }))
      .filter(({ f }) => f.category === category.id)
      .sort((a, b) => rank(a.f) - rank(b.f) || a.i - b.i)
      .map(({ f }) => f);
    return { category, findings: mine, fixable: mine.filter(canFix).length };
  }).filter((g) => g.findings.length > 0);
}

/** Hints are taste the owner may keep: never fixed from the panel, even one with a suggestion. */
export const canFix = (f: LintFinding) => !!f.fix?.available && !isHint(f);

export type CheckFix = { command: string; args: Record<string, unknown> };

export function fixCount({ command, args }: CheckFix): number {
  return command === "node.setStackGaps" && Array.isArray(args.gaps) ? args.gaps.length : 1;
}

/** De-duplicate identical suggestions and move each stack once, only on "Fix all". */
export function fixesToApply(findings: readonly LintFinding[]): CheckFix[] {
  const seen = new Set<string>();
  const stacks = new Map<string, unknown[]>();
  const out: CheckFix[] = [];
  for (const f of findings) {
    if (!f.fix?.available || isHint(f)) continue;
    const key = `${f.fix.command} ${JSON.stringify(f.fix.args)}`;
    if (seen.has(key)) continue;
    seen.add(key);
    const command = f.fix.command;
    const args = (f.fix.args ?? {}) as Record<string, unknown>;
    if (command === "node.setStackGaps" && Array.isArray(args.gaps)) {
      const stack = `${args.start}/${args.order}`;
      const batch = stacks.get(stack);
      if (batch) batch.push(...args.gaps);
      else {
        const gaps = args.gaps.slice();
        stacks.set(stack, gaps);
        out.push({ command, args: { ...args, gaps } });
      }
    } else out.push({ command, args });
  }
  return out;
}

type ScoreTone = "good" | "fair" | "poor";

/** How the health score reads: ≥ 90 good, ≥ 70 fair, else poor. */
export function scoreTone(score: number): { tone: ScoreTone; label: string } {
  if (score >= 90) return { tone: "good", label: "Looks good" };
  if (score >= 70) return { tone: "fair", label: "A few things to fix" };
  return { tone: "poor", label: "Needs work" };
}

/** `config` with rule `id` switched on or off. On = back to the rule's default (its entry removed). */
export function withRule(config: LintConfig, id: string, enabled: boolean): LintConfig {
  const rules = { ...(config.rules ?? {}) };
  if (enabled) delete rules[id];
  else rules[id] = "off";
  const next: LintConfig = { ...config, rules };
  if (Object.keys(rules).length === 0) delete next.rules;
  return next;
}

/** Rules by category, in panel order. */
export function rulesByCategory(rules: readonly LintRuleInfo[]): { category: (typeof CATEGORIES)[number]; rules: LintRuleInfo[] }[] {
  return CATEGORIES.map((category) => ({ category, rules: rules.filter((r) => r.category === category.id) })).filter((g) => g.rules.length > 0);
}
