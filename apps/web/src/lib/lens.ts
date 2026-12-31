import type { QueryClient } from "@tanstack/react-query";
import { create } from "zustand";
import { keys } from "../api/queries";
import type { LensPlan, LensRun, LensStatus } from "../api/types";

/*
 * Lens runs as the app keeps them (docs/api § Lens): a file's runs live in the query cache under
 * `keys.lensRuns(fileId)`, read over REST and kept current by the sync socket's `lens.progress`.
 * Which runs the person watched (and which lines they put away) is kept here, for this tab only.
 */

/** Statuses a run moves on from by itself or with an answer; the rest are where it ended. */
const ACTIVE: ReadonlySet<LensStatus> = new Set(["probing", "starting", "capturing", "needsUrl"]);

export const isActive = (run: Pick<LensRun, "status"> | null | undefined): boolean => !!run && ACTIVE.has(run.status);

/** How long "66 screens" (or "Stopped. 12 screens kept.") stays before the line steps back. */
export const SETTLE_MS = 6000;

export const useLensWatch = create<{ watched: ReadonlySet<string>; dismissed: ReadonlySet<string> }>()(() => ({ watched: new Set(), dismissed: new Set() }));

/** The person saw run `id` while it was working: its end is news to them (the line shows it, then steps back). */
export function watchRun(id: string): void {
  const { watched } = useLensWatch.getState();
  if (!watched.has(id)) useLensWatch.setState({ watched: new Set(watched).add(id) });
}

/** Put run `id`'s line away. */
export function dismissRun(id: string): void {
  const { dismissed } = useLensWatch.getState();
  if (!dismissed.has(id)) useLensWatch.setState({ dismissed: new Set(dismissed).add(id) });
}

/** Keep `run` in its file's list (newest first): replace it, or put a new one first. */
export function upsertRun(qc: QueryClient, run: LensRun): void {
  const queryKey = keys.lensRuns(run.fileId);
  // A read started before this progress event can otherwise overwrite it on arrival.
  void qc.cancelQueries({ queryKey, exact: true });
  qc.setQueryData<LensRun[]>(queryKey, (list) => {
    if (!list) return [run];
    const i = list.findIndex((r) => r.id === run.id);
    if (i < 0) return [run, ...list];
    const next = [...list];
    next[i] = run;
    return next;
  });
}

/**
 * Whether the editor's status line shows `run`: always while it works; a failure until put away
 * (it says the next step); a finished or stopped run only to someone who watched it, briefly.
 */
export function lineShows(run: LensRun | null | undefined, watched: ReadonlySet<string>, dismissed: ReadonlySet<string>): run is LensRun {
  if (!run || dismissed.has(run.id)) return false;
  if (ACTIVE.has(run.status) || run.status === "failed") return true;
  return watched.has(run.id);
}

/** "Use the build from 2 months ago": a plan that would rather run code but has an older build to fall back on. */
export function staleBuild(plan: LensPlan): string | null {
  // Built output tried before running anything is fresh (no question asked); after dev/build, it's the older fallback.
  const at = plan.rungs.indexOf("built");
  if (!plan.needsConsent || at < 0 || !plan.rungs.slice(0, at).some((r) => r === "dev" || r === "build")) return null;
  // The probe line says "built 8 days ago (older than the code)"; the button names just the age.
  const age = /built ([^·(]+?)\s*(?:[·(]|$)/.exec(plan.summary)?.[1];
  return age ? `Use the build from ${age}` : "Use the existing build";
}

/** A command list as it reads in a sentence: "`a`, then `b`". Returned as parts so the commands can be set in mono. */
export function commandsSentence(commands: readonly string[], fallbackAt?: number | null): { text: string; mono: boolean }[] {
  // Commands from `fallbackAt` on run only if the earlier ones don't get the app running.
  const main = fallbackAt != null && fallbackAt > 0 ? commands.slice(0, fallbackAt) : commands;
  const rest = main === commands ? [] : commands.slice(fallbackAt!);
  const list = (cs: readonly string[]) =>
    cs.flatMap((c, i) => [...(i ? [{ text: i === cs.length - 1 ? ", then " : ", ", mono: false }] : []), { text: c, mono: true }]);
  return rest.length ? [...list(main), { text: " (if that doesn't start: ", mono: false }, ...list(rest), { text: ")", mono: false }] : list(main);
}

/** A status line with `backticked` commands, as parts (the commands set in mono). */
export function lineParts(line: string): { text: string; mono: boolean }[] {
  return line
    .split("`")
    .map((text, i) => ({ text, mono: i % 2 === 1 }))
    .filter((p) => p.text);
}
