import type { DetachedCopy, LintFinding, UnboundColor, Verification } from "@vangogh/engine";
import { plural } from "../../lib/text";

/*
 * A suggestion's lint delta (verify before show, S4.6b): the design-lint findings an AI run's
 * changes introduce and how many they fix, as one calm line on its review card. Hints
 * (design-sense, `data.skillRule`) never nag: no red, no counters, no popups — a line that says
 * what and how much. Notes (other `info` findings: a contrast that can't be verified, a default
 * name) are worth a look, not problems: listed with the hints, never counted as issues.
 */

type Data = Record<string, unknown>;
const data = (f: LintFinding): Data => (f.data && typeof f.data === "object" ? (f.data as Data) : {});
const num = (v: unknown): number | null => (typeof v === "number" && Number.isFinite(v) ? v : null);

/** A design-sense hint (taste the owner may keep), not a problem. */
export const isHint = (f: LintFinding): boolean => typeof data(f).skillRule === "string";

/** A note: an `info` finding that isn't a hint — worth a look, not a problem. */
export const isNote = (f: LintFinding): boolean => f.severity === "info" && !isHint(f);

/** A problem: a warning or error that isn't a hint. */
const isIssue = (f: LintFinding): boolean => f.severity !== "info" && !isHint(f);

/** Why a contrast can't be verified, in a few words (the lint's `data.reason`). */
const UNVERIFIABLE: Record<string, string> = {
  seeThroughMain: "see-through component",
  gradient: "gradient",
  image: "image",
  blendMode: "blend mode",
};

/** A note in a few words: "contrast can't be verified — see-through component". */
export function noteLabel(f: LintFinding): string {
  const d = data(f);
  if (f.rule.startsWith("contrast/") && d.verifiable === false) {
    const why = typeof d.reason === "string" ? UNVERIFIABLE[d.reason] : undefined;
    return why ? `contrast can't be verified — ${why}` : "contrast can't be verified";
  }
  if (f.rule === "naming/default-names") return "default layer name";
  return f.rule.split("/").pop()?.replace(/-/g, " ") ?? f.rule;
}

/** A hint in a few words, with its number: "reading measure 84 ch". */
export function hintLabel(f: LintFinding): string {
  const d = data(f);
  switch (f.rule) {
    case "reading/measure": {
      const cpl = num(d.charsPerLine);
      return cpl === null ? "reading measure" : `reading measure ${Math.round(cpl)} ch`;
    }
    case "structure/invisible-separator": {
      const ratio = num(d.ratio);
      return ratio === null ? "faint separator" : `faint separator ${ratio.toFixed(2)}:1`;
    }
    case "hierarchy/primary-count": {
      const n = Array.isArray(d.buttons) ? d.buttons.length : 0;
      return n ? `${n} primary buttons` : "several primary buttons";
    }
    case "contrast/text": {
      const share = num(d.failingShare);
      return share === null ? "text contrast varies" : `text contrast low on ${Math.round(share * 100)}% of its background`;
    }
    default:
      return f.rule.split("/").pop()?.replace(/-/g, " ") ?? f.rule;
  }
}

/** The line, and the listed findings (problems first, then hints, then notes; `more` = new ones not listed). */
type DeltaLine = { text: string; issues: LintFinding[]; hints: LintFinding[]; notes: LintFinding[]; more: number };

/** "2 hints: a · b", naming the listed ones ("…" when the count goes past them). */
function named(count: number, word: string, listed: LintFinding[], label: (f: LintFinding) => string): string {
  const names = listed.length ? `: ${listed.map(label).join(" · ")}${count > listed.length ? " …" : ""}` : "";
  return `${plural(count, word)}${names}`;
}

/** The review card's line: "2 hints: reading measure 84 ch · 3 primary buttons", "1 new issue · fixed 2". */
export function deltaLine(v: Verification | null | undefined): DeltaLine | null {
  if (!v) return null;
  const { new: found, fixed } = v.lint;
  const hints = found.filter(isHint);
  const issues = found.filter(isIssue);
  const notes = found.filter(isNote);
  // The counts are the server's (complete); the list may stop at its cap.
  const parts: string[] = [];
  if (v.lint.issues) parts.push(plural(v.lint.issues, "new design issue"));
  if (v.lint.hints) parts.push(named(v.lint.hints, "hint", hints, hintLabel));
  if (v.lint.notes) parts.push(named(v.lint.notes, "note", notes, noteLabel));
  if (fixed) parts.push(parts.length ? `fixed ${fixed}` : `Fixed ${plural(fixed, "design issue")}, no new ones`);
  if (!parts.length) parts.push("No new lint findings");
  return { text: parts.join(" · "), issues, hints, notes, more: v.lint.issues + v.lint.hints + v.lint.notes - found.length };
}

/** A share 0–1 as a whole percent. */
const pct = (v: number) => `${Math.round(v * 100)}%`;

/** "fills.0.color" → "Fill", "strokes.1.color" → "Stroke 2", "text.runs.2.fills.0.color" → "Text fill". */
export function propertyLabel(path: string): string {
  const [list, i] = path.split(".");
  const n = Number(i);
  if (list === "fills") return n ? `Fill ${n + 1}` : "Fill";
  if (list === "strokes") return n ? `Stroke ${n + 1}` : "Stroke";
  if (list === "text") return "Text fill";
  return path;
}

/**
 * The verification record (D32, 5.13) as one calm line: the lint delta, then how the suggestion
 * uses the design system — colours it leaves off the variables, detached copies, and the shares
 * that moved ("components 40% → 62%"). Nothing red, nothing counted up as a badge.
 */
export function verificationLine(v: Verification | null | undefined): (DeltaLine & { system: SystemParts | null }) | null {
  if (!v) return null;
  const sys = v.system;
  // A lint finding whose fix an unbound colour offers is that colour: said (and listed) once, as the colour.
  const key = (f: { command: string; args: unknown }) => `${f.command}:${JSON.stringify(f.args)}`;
  const colourFixes = new Set(sys?.unbound.flatMap((u) => (u.fix ? [key(u.fix)] : [])));
  const dup = v.lint.new.filter((f) => f.fix && colourFixes.has(key(f.fix)));
  const lint = deltaLine(
    dup.length
      ? { ...v, lint: { ...v.lint, new: v.lint.new.filter((f) => !dup.includes(f)), issues: v.lint.issues - dup.filter(isIssue).length, hints: v.lint.hints - dup.filter(isHint).length, notes: v.lint.notes - dup.filter(isNote).length } }
      : v,
  )!;
  if (!sys) return { ...lint, system: null };
  const parts: string[] = [];
  if (sys.unboundCount) parts.push(plural(sys.unboundCount, "unbound color"));
  if (sys.detached.length) parts.push(plural(sys.detached.length, "detached copy", "detached copies"));
  const shares: SystemParts["shares"] = [];
  function share(short: string, label: string, value: { before: number; after: number }) {
    const before = pct(value.before);
    const after = pct(value.after);
    if (before === after) return;
    const change = `${before} → ${after}`;
    parts.push(`${short} ${change}`);
    shares.push([label, change]);
  }
  share("components", "Layers from components", sys.componentShare);
  share("bound colors", "Colors bound to variables", sys.boundColors);
  const text = [lint.text, ...parts].join(" · ");
  return { ...lint, text, system: { unbound: sys.unbound, unboundMore: sys.unboundCount - sys.unbound.length, detached: sys.detached, shares } };
}

interface SystemParts {
  unbound: UnboundColor[];
  /** Unbound colours not listed (the server lists the first 50). */
  unboundMore: number;
  detached: DetachedCopy[];
  shares: [label: string, change: string][];
}
