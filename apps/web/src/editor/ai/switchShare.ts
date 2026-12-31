import { profile } from "../../adapters";
import type { SessionRun } from "@vangogh/engine";

export interface SwitchShare {
  /** The agent the conversation's latest runs used, when it differs from the destination. */
  from: string | null;
  to: string;
  /** How many earlier runs' outcomes the server may share (`recent_outcomes` in
   * crates/vangogh-server/src/sessions.rs: their file, scoped layer IDs, status and summary). */
  outcomes: number;
}

const MAX_OUTCOMES = 5;

/** Preview what the next request carries into `to` from the loaded transcript `runs`
 * (oldest first). Null when nothing crosses agents: a new session, the same agent
 * continuing, or the offline demo. The server stays authoritative; this only discloses. */
export function switchShare(runs: readonly SessionRun[], to: string | undefined, projectId: string | null, replayMode = profile(to)?.replay): SwitchShare | null {
  if (!to || replayMode === "none" || !runs.length) return null;
  const settled = runs.at(-1)?.status === "running" ? runs.slice(0, -1) : runs;
  const from = settled.at(-1)?.provider ?? null;
  if (!from || from === to) return null;
  // Runs on the destination agent at the end resume natively and are not repeated.
  let replay = 0;
  if (replayMode !== "outcomes") {
    while (replay < settled.length && settled[settled.length - 1 - replay]!.provider === to) replay++;
  }
  const earlier = settled.slice(0, settled.length - replay);
  let outcomes = 0;
  for (const run of [...earlier].reverse().slice(0, MAX_OUTCOMES)) {
    if (projectId && run.projectId && run.projectId !== projectId) break;
    outcomes++;
  }
  return { from, to, outcomes };
}
