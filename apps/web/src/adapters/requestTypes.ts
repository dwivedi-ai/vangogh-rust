/*
 * What a native agent request asks, in plain words (Atelier A-04b). Every value comes from the
 * request itself and stays inert text; the raw request is only shown under "Request details".
 * Decisions mirror exactly what the protocol offers: nothing is invented, nothing is dropped.
 */

export type RequestIcon = "command" | "file" | "permission" | "trust" | "plan" | "tool" | "question" | "secret" | "unknown";

export interface Decision { label: string; result: unknown }

export interface RequestView {
  attention: "permission" | "question" | "review";
  icon: RequestIcon;
  title: string;
  /** The literal operation: command, path, permissions or tool and target. */
  literal: string | null;
  consequence: string;
  /** Shown before any decision, e.g. a missing patch. */
  warning?: string;
  /** One-time decisions: the safe one first, the grant last (the primary action). */
  lead: Decision[];
  /** Session-wide grants and Cancel turn, below a divider. */
  more: Decision[];
  /** Offered decisions vanGogh has no plain label for; each needs an explicit review. */
  unusual: { details: unknown; consequence: string; result: unknown }[];
  /** When the lead is only a refusal, the offered grants move behind "Other decisions". */
  hideMore?: boolean;
  /** The card's own controls instead of buttons. */
  form?: "questions" | "mcp-form" | "custom" | "none";
  /** Permissions also take a custom native response. */
  custom?: boolean;
}

export function emptyDecisions(attention: RequestView["attention"]): Pick<RequestView, "attention" | "lead" | "more" | "unusual"> {
  return { attention, lead: [], more: [], unusual: [] };
}

export const record = (v: unknown): v is Record<string, unknown> => !!v && typeof v === "object" && !Array.isArray(v);
export const text = (v: unknown): string | null => (typeof v === "string" && v.trim() ? v : null);
