import type { RunInfo } from "@vangogh/engine";
import { plural } from "../../lib/text";

/*
 * What a run's message leads with (Atelier A-08 · Chat attention): the answer, then its
 * consequence. The recorded summary is the result of a run that changed the canvas; the
 * streamed text before it is narration, kept in the run's details. A question's answer is its
 * text. A failure leads with its error.
 */

interface RunPresentation {
  /** The substantive response or recorded result, shown first at reading size. */
  answer: string | null;
  /** Preliminary narration when it differs from the answer; shown in the details. */
  narration: string | null;
}

export function runPresentation(status: RunInfo["status"], text: string, summary: string | null | undefined, error: string | null | undefined): RunPresentation {
  const t = text.trim() || null;
  const s = summary?.trim() || null;
  if (status === "running" || status === "completed") return { answer: t ?? s, narration: null };
  if (status === "failed") return { answer: error?.trim() || "The run failed.", narration: t ?? s };
  return { answer: s ?? t, narration: s && t && t !== s ? t : null };
}

function tokens(info: Pick<RunInfo, "usage">): string | null {
  const t = (info.usage?.inputTokens ?? 0) + (info.usage?.outputTokens ?? 0);
  if (!t) return null;
  return t >= 1000 ? `${(t / 1000).toFixed(1)}k tokens` : `${t} tokens`;
}

/** The details disclosure's one line: "3 steps · 3s · 5.2k tokens", or "Details" without steps. */
export function detailsLabel(steps: number, duration: string | null, info: Pick<RunInfo, "usage">): string {
  return [steps ? plural(steps, "step") : "Details", duration, tokens(info)].filter(Boolean).join(" · ");
}

/* A-09b: ordinary chat names an operation in words; the raw tool name and its diagnostic stay
 * in the row's tooltip and, for a failure, under it. Unknown tools keep a truthful fallback. */
const OPERATIONS: Record<string, string> = {
  get_outline: "Read the layers",
  get_node: "Inspect a layer",
  get_snapshot: "Look at the canvas",
  find_layers: "Find layers",
  find_fonts: "Find fonts",
  run_lint: "Run the design check",
  generate_code: "Generate code",
  find_commands: "Look up commands",
  run_command: "Run a command",
  markup_apply: "Apply markup",
  web_search: "Search the web",
  web_fetch: "Read a web page",
  read_project_file: "Read a project file",
  propose_plan: "Propose a plan",
  save_note: "Save a note",
};
const NAMESPACES = new Set(["node", "text", "shape", "frame", "page", "screen"]);
const NOUN: Record<string, string> = { node: "layer", text: "text", shape: "shape", frame: "frame", page: "page", screen: "screen" };

/** "setFill" → "set fill". */
const words = (s: string) => s.replace(/([a-z0-9])([A-Z])/g, "$1 $2").toLowerCase();

/** `get_outline` → "Read the layers", `node_setFill` → "Set fill", `text_create` → "Create text";
 * `finish` says whether the run left changes to review. Anything else keeps its own name. */
export function operationLabel(tool: string, review = false): string {
  if (tool === "finish") return review ? "Submit for review" : "Finish";
  const known = OPERATIONS[tool];
  if (known) return known;
  const i = tool.indexOf("_");
  const ns = i > 0 ? tool.slice(0, i) : "";
  if (!NAMESPACES.has(ns)) return tool;
  const verb = words(tool.slice(i + 1));
  const text = /\s/.test(verb) ? verb : `${verb} ${NOUN[ns]}`;
  return text.charAt(0).toUpperCase() + text.slice(1);
}

/** A failed step's diagnostic without the protocol prefix, or null when it adds nothing. */
export function operationDetail(summary: string): string | null {
  const s = summary.replace(/^(ok|error|err|finish refused):\s*/i, "").trim();
  return s || null;
}
