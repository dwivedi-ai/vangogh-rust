import type { DecisionInput } from "../../api";

export const REMEMBER_ENTRY = { name: "remember", description: "Save a decision or personal default without starting an agent", source: "builtin" };

/** Only a slash command in the user's own composer can write directly. */
export function parseRemember(text: string): string | null {
  const match = /^\/remember(?:\s+([\s\S]*))?$/i.exec(text.trim());
  return match ? (match[1] ?? "").trim() : null;
}

/** IDs keep the source unambiguous across renames. Avoid copying prompts or image payloads. */
export function decisionContext(fileId: string, sessionId: string | null, layers: readonly string[], runId?: string): Pick<DecisionInput, "source" | "scope" | "layers"> {
  const extra = layers.length > 10 ? ` and ${layers.length - 10} more` : "";
  return {
    ...(extra && { layers }),
    source: [sessionId && `Thread ${sessionId}`, runId && `Run ${runId}`, `File ${fileId}`].filter(Boolean).join(" · "),
    scope: layers.length ? `File ${fileId} · Layers ${layers.slice(0, 10).join(", ")}${extra}` : undefined,
  };
}

/** Suggest one visible excerpt for review. Leave rationale blank unless the answer gives one. */
export function suggestDecision(answer: string): Pick<DecisionInput, "text" | "reason"> {
  const lines = answer.trim().split(/\r?\n/).map((line) => line.trim().replace(/^[-*]\s+/, ""));
  const decision = lines.find((line) => /^(decision|preference|recommendation):\s*\S/i.test(line));
  const text = decision?.replace(/^[^:]+:\s*/, "") ?? lines.find((line) => /^(always|avoid|keep|prefer|use|never)\s/i.test(line)) ?? lines.at(-1) ?? "";
  const reason = lines.find((line) => /^(reason|rationale):\s*\S/i.test(line))?.replace(/^[^:]+:\s*/, "");
  return { text, reason };
}

/** Only offer a visible, labelled recommendation with its own rationale.
 * The designer can still choose an excerpt from any completed answer. */
export function preference(answer: string): DecisionInput | undefined {
  const line = answer.match(/^\s*(?:[-*]\s+)?(?:preference|recommendation):[ \t]*(\S.*)$/im)?.[1];
  if (!line) return;
  const { reason } = suggestDecision(answer);
  if (!reason) return;
  const scope = answer.match(/^\s*(?:[-*]\s+)?scope:[ \t]*(\S.*)$/im)?.[1];
  const source = answer.match(/^\s*(?:[-*]\s+)?evidence:[ \t]*(R-\d{3,}|asset:[a-z0-9]{26}@[a-f0-9]{64})[ \t]*$/im)?.[1];
  // File, thread and layer identities come from the editor. Treat the
  // suggestion as a descriptive label, even if it resembles a target.
  const label = scope?.trim().replace(/^(File|Thread|Layers) /, "Applies to $&");
  return { text: line.trim(), reason, scope: label, source };
}

/** Remember only reviewed run identities locally, never answer text. */
export function reviewedPreference(run: string, mark = false): boolean {
  const key = "vangogh.reviewedPreferences";
  try {
    const data: unknown = JSON.parse(localStorage.getItem(key) ?? "[]");
    const ids = Array.isArray(data) ? data.filter((id): id is string => typeof id === "string") : [];
    if (ids.includes(run)) return true;
    if (mark) localStorage.setItem(key, JSON.stringify([...ids.slice(-255), run]));
  } catch {
    // Private browsing may disable persistence. The component still keeps the dismissal.
  }
  return false;
}
