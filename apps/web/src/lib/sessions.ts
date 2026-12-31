import type { RunInfo, RunState } from "@vangogh/engine";
import type { RunState as DotState } from "@vangogh/ui";
import type { SessionInfo } from "../api/types";
import { plural } from "./text";

import { repeatModel } from "../adapters";

export function pinnedModel(run: RunInfo): string {
  return run.repeatModel || repeatModel(run.requestedModel, run.model);
}

/** Sessions shown for a search and the archived toggle; tolerant of partial data (a session
 * without the flag counts as active, one without a name matches by its last prompt). */
export function filterSessions(all: readonly SessionInfo[], q: string, archived: boolean): SessionInfo[] {
  const needle = q.trim().toLowerCase();
  return all.filter((s) => !!s.archived === archived && (!needle || (s.name ?? "").toLowerCase().includes(needle) || (s.lastPrompt ?? "").toLowerCase().includes(needle)));
}

/**
 * A session in a few words: "running · 2 steps", "2 to review", "applied · 3 runs", "no messages
 * yet", "fork of “Login”". `live` corrects the stored state with what the file's socket knows now
 * (the editor's Sessions list); `sourceName` names a fork's source when it's known.
 */
export function sessionSummary(
  s: SessionInfo,
  live: { state: string; pending: number; steps: number } = { state: s.state, pending: s.pending, steps: 0 },
  sourceName?: string,
): string {
  if (s.queuedDirection) return s.queuedDirection.issue ? "Direction B needs review" : "Direction B queued";
  if (live.state === "running") return live.steps ? `running · ${plural(live.steps, "step")}` : "running";
  if (live.state === "review") return `${live.pending} to review`;
  if (!s.runCount) return s.forkOf ? (sourceName ? `fork of “${sourceName}”` : "fork, no messages yet") : "no messages yet";
  const last = live.state === "applied" ? "applied" : live.state === "failed" ? "failed" : "idle";
  return `${last} · ${plural(s.runCount, "run")}`;
}

export type OutcomeTone = "review" | "success" | "ai" | "danger" | "neutral";

/**
 * A session's result on its own (Q-04 Sessions): what the person should know before opening it,
 * kept apart from its supporting metadata (files, run count, time). Same states and order as
 * {@link sessionSummary}.
 */
export function sessionOutcome(s: SessionInfo): { label: string; tone: OutcomeTone } {
  if (s.queuedDirection) return s.queuedDirection.issue ? { label: "Direction B needs review", tone: "review" } : { label: "Direction B queued", tone: "ai" };
  if (s.state === "running") return { label: "Running", tone: "ai" };
  if (s.state === "review") return { label: `${s.pending} to review`, tone: "review" };
  if (!s.runCount) return { label: "No messages yet", tone: "neutral" };
  if (s.state === "applied") return { label: "Applied", tone: "success" };
  if (s.state === "failed") return { label: "Failed", tone: "danger" };
  return { label: "Idle", tone: "neutral" };
}

/** Why a run stopped (`RunInfo.stoppedEarly`), short. Runs saved before vanGogh had no limits can
 * name one: "Stopped at its call limit". */
export function stoppedLabel(why: string): string {
  if (/tool calls/.test(why)) return "Stopped at its call limit";
  if (/changes/.test(why)) return "Stopped at its change limit";
  if (/model turns/.test(why)) return "Stopped at its turn limit";
  if (/time limit/.test(why)) return "Stopped at its time limit";
  if (/sent nothing/.test(why)) return "Its agent went quiet";
  return "Stopped early";
}

function stoppedSentence(why: string): string {
  const reason = why.replace(/\.$/, "");
  if (reason === "external agent disconnected") return "The external agent disconnected before finishing";
  if (reason === "stopped by user") return "The run was stopped before it finished";
  return reason.startsWith("its ") ? `I${reason.slice(1)}` : `It ${reason} before finishing`;
}

/** Why a stopped-early run waits for review, in a sentence: not a failure — partial work. */
export function stoppedNote(why: string): string {
  return `${stoppedSentence(why)}, so it waits for your review, even in Apply mode. Keep what's useful.`;
}

/** A stopped-early run whose partial work was applied: its reply may end mid-thought, so say
 * why, and that a follow-up continues it. */
export function stoppedAppliedNote(why: string): string {
  return `${stoppedSentence(why)}. The changes are on the canvas. Send a follow-up to continue.`;
}

/**
 * A session's state, corrected by what this file's socket knows right now (the list itself is
 * refreshed whenever a run's status changes).
 */
export function liveState(s: SessionInfo, live: ReadonlyMap<string, RunState>): { state: DotState; pending: number; steps: number } {
  for (const r of live.values()) {
    if (r.info.sessionId === s.id && r.info.status === "running") {
      return { state: "running", pending: s.pending, steps: r.events.filter((e) => e.kind === "tool").length };
    }
  }
  return { state: s.state, pending: s.pending, steps: 0 };
}
