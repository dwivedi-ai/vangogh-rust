import { previewDraft, type DocMirror, type DraftPreview, type Op, type RunState } from "@vangogh/engine";
import { useCallback, useEffect, useMemo } from "react";
import { pickReviewRun } from "../ai/runs";
import { decidedState, useDecisions, type Decided } from "./decisions";
import type { ActivitySnapshot, DocSnapshot } from "../doc/session";
import { activeSession, useActivity, useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";

/*
 * The AI suggestion shown on the canvas (docs/16 § Review & suggestions): one run's staged ops
 * applied to a copy of the live document, recomputed when either changes, so the ghost stays
 * correct while people keep editing.
 *
 * Decisions inside their commit window (decisions.ts) show at once: the document people see has
 * what they accept applied (useFileSync), and the run under review shows only what is left.
 */

export interface Review {
  run: RunState;
  /** What is left to review of the run's staged ops. */
  ops: readonly Op[];
  /** Null while nothing is left (or nothing staged yet). */
  preview: DraftPreview | null;
}


/** What the waiting decisions on this file leave and accept. */
export function useDecided(): Decided {
  const list = useDecisions((s) => s.list);
  const runs = useActivity(useCallback((s: ActivitySnapshot) => s.runs, []));
  return useMemo(() => decidedState(runs, list), [runs, list]);
}

// Share a single selected preview across consumers. Its mirror can be
// collected as soon as the session closes or a fresh document replaces it.
const previews = new WeakMap<DocMirror, { ops: readonly Op[]; layout?: readonly Op[]; version: number; preview: DraftPreview }>();

/** `ops` over the document people see (the decided one inside a commit window). */
function previewOn(s: DocSnapshot, ops: readonly Op[] | null, layout?: readonly Op[]): DraftPreview | null {
  if (!s.doc) return null;
  if (!ops?.length) {
    previews.delete(s.doc);
    return null;
  }
  // The live mirror updates in place: its version tells a changed document from the same one.
  const cache = previews.get(s.doc);
  if (cache && cache.ops === ops && cache.layout === layout && cache.version === s.version) return cache.preview;
  const preview = previewDraft(s.doc, layout ? [...ops, ...layout] : ops);
  previews.set(s.doc, { ops, layout, version: s.version, preview });
  return preview;
}

/**
 * The document the waiting decisions make, while they accept something (null otherwise): the
 * renderer holds the server's document and draws this one as a preview.
 */
export function useDecidedDoc(): DocMirror | null {
  return useDoc(useCallback((s: DocSnapshot) => (s.doc?.previewOps?.length ? s.doc : null), []));
}

/** The run under review (chosen in the session view, else the newest with staged changes). */
export function useReviewRun(settled: ReadonlySet<string>): RunState | null {
  const chosen = useEditor((s) => s.reviewRunId);
  const run = useActivity(useCallback((s: ActivitySnapshot) => pickReviewRun(s.runs, chosen, settled), [chosen, settled]));
  const id = run?.info.runId;
  const status = run?.info.status;
  const preview = run?.preview;
  useEffect(() => {
    if (id && status === "awaitingReview" && !preview?.error) activeSession()?.loadPreview(id);
  }, [id, status, preview, settled]);
  return run;
}

export function useReview(): Review | null {
  const decided = useDecided();
  const run = useReviewRun(decided.settled);
  const ops = run ? decided.rest(run) : null;
  const layout = run && ops === run.ops ? run.layout : undefined;
  const preview = useDoc(useCallback((s: DocSnapshot) => previewOn(s, ops, layout), [ops, layout]));
  // The same object while nothing about it changed: the outlines over the canvas (thousands, on a
  // big suggestion) are drawn again when it does, not on every move of a drag.
  return useMemo(() => (run && ops ? { run, ops, preview } : null), [run, ops, preview]);
}

/** Runs still working on this file. */
export function useRunningRuns(): RunState[] {
  return useActivity(
    useCallback((s: ActivitySnapshot) => [...s.runs.values()].filter((r) => r.info.status === "running"), []),
    (a, b) => a.length === b.length && a.every((r, i) => r === b[i]),
  );
}

/** Suggestions waiting on this file, newest first, without those a decision has settled. */
export function usePendingRuns(): RunState[] {
  const decided = useDecided();
  const all = useActivity(
    useCallback((s: ActivitySnapshot) => [...s.runs.values()].filter((r) => r.info.status === "awaitingReview" && (r.preview?.count || r.ops.length)).reverse(), []),
    (a, b) => a.length === b.length && a.every((r, i) => r === b[i]),
  );
  return useMemo(() => all.filter((r) => !decided.settled.has(r.info.runId)), [all, decided.settled]);
}
