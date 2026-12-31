import { Button } from "@vangogh/ui";
import type { AiStatus } from "../../api";
import { providerName } from "../../state/app";

interface StatusRow {
  text: string;
  /** Attention blocks Send; info does not. */
  tone: "attention" | "info";
  action?: { label: string; kind: StatusKind };
  /** A quieter second action: ask the agent again after fixing it outside vanGogh. */
  secondary?: { label: string; kind: StatusKind };
}
export type StatusKind = "sign-in" | "switch" | "settings" | "remove-missing" | "recheck";

/** The one line at the top of the composer box that says why it can't send yet, and the
 * single action that fixes it. Manual editing is never affected. */
export function composerStatus(s: {
  remember: boolean | "personal";
  writeIssue: string | null | undefined;
  routeIssue: string | null | undefined;
  provider: string | undefined;
  runtime: AiStatus | undefined;
  alternatives: boolean;
  missingChips: number;
  invalidScope: boolean;
  incompatible: boolean;
  memoryError: string | null;
}): StatusRow | null {
  if (s.writeIssue) return { text: s.writeIssue, tone: "attention" };
  if (s.memoryError) return { text: s.memoryError, tone: "attention" };
  if (s.remember === "personal") return { text: "Review before saving across projects in this browser profile.", tone: "info" };
  if (s.remember) return { text: "Saves to project memory. No agent runs.", tone: "info" };
  if (s.routeIssue) {
    if (s.runtime?.checking) return { text: `Checking ${providerName(s.provider)}…`, tone: "info" };
    // The agent's own message names what to fix; Check again asks it once more afterwards.
    const recheck = { label: "Check again", kind: "recheck" } as const;
    if (s.runtime?.auth === "signed_out") {
      return { text: s.routeIssue, tone: "attention", action: { label: "Sign in", kind: "sign-in" }, secondary: recheck };
    }
    return { text: s.routeIssue, tone: "attention", action: s.alternatives ? { label: "Switch", kind: "switch" } : { label: "Settings", kind: "settings" },
      secondary: s.runtime ? recheck : undefined };
  }
  if (s.missingChips) return { text: s.missingChips === 1 ? "Missing layer" : `${s.missingChips} missing layers`, tone: "attention", action: { label: "Remove", kind: "remove-missing" } };
  if (s.invalidScope) return { text: "Nothing to change in this scope. Select layers or change it.", tone: "attention" };
  if (s.incompatible) return { text: "This model accepts text only", tone: "attention", action: { label: "Switch", kind: "switch" } };
  return null;
}

export function ComposerStatus({ row, act }: { row: StatusRow | null; act: (kind: StatusKind) => void }) {
  if (!row) return null;
  return (
    <div className="composer__status" data-tone={row.tone} role={row.tone === "attention" ? "alert" : "status"}>
      <span className="u-truncate" title={row.text}>{row.text}</span>
      {row.secondary && <Button size="sm" variant="ghost" onClick={() => act(row.secondary!.kind)}>{row.secondary.label}</Button>}
      {row.action && <Button size="sm" variant="secondary" onClick={() => act(row.action!.kind)}>{row.action.label}</Button>}
    </div>
  );
}
