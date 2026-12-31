import { skipToken, useQuery } from "@tanstack/react-query";
import type { RunState } from "@vangogh/engine";
import { useEffect, useState } from "react";
import { api, type ReviewConflicts } from "../../api";
import { queryClient } from "../../api/client";
import { activeSession, useDoc } from "../doc/useFileSync";

// Rejections can replace the staged input without advancing the document.
// Identify the immutable ops array without hashing or keeping large edits alive.
const generations = new WeakMap<RunState["ops"], number>();
let next = 1;
function key(file: string, run: RunState, version: number) {
  if (!generations.has(run.ops)) generations.set(run.ops, next++);
  return ["review-conflicts", file, run.info.runId, generations.get(run.ops), version] as const;
}

/** The live document's server version, not the editor's local preview number. */
export function checkedRevision(file: string, run: RunState, version: number): ReviewConflicts | null | undefined {
  if (!file) return undefined;
  const report = queryClient.getQueryData<ReviewConflicts>(key(file, run, version));
  return report?.pending && report.version === version ? report : null;
}

/** Shared across the selected suggestion's canvas, thread and detailed Review. */
export function useReviewConflicts(run: RunState | null) {
  const file = activeSession()?.fileId;
  const watching = file && run?.info.status === "awaitingReview" && !run.preview;
  const version = useDoc((s) => watching ? s.doc?.version : undefined);
  const [settled, setSettled] = useState(version);
  useEffect(() => {
    if (version === settled) return;
    if (version === undefined || settled === undefined) return setSettled(version);
    const timer = setTimeout(() => setSettled(version), 120);
    return () => clearTimeout(timer);
  }, [version, settled]);

  // Coalesce a series of manual edits. Inactive proposals have no query at all.
  const target = watching && version != null && version === settled ? { file, run, version } : null;
  const result = useQuery({
    queryKey: target ? key(target.file, target.run, target.version) : ["review-conflicts"],
    queryFn: target ? () => api.reviewConflicts(target.file, target.run.info.runId) : skipToken,
    retry: false, staleTime: Infinity, gcTime: 15_000,
  }, queryClient);
  const issue = !target ? undefined :
    result.error ? result.error.message :
    result.data && (!result.data.pending || result.data.version !== version) ? "Waiting for the latest suggestion and design." : undefined;
  return {
    selected: !!run,
    report: !target || issue ? undefined : result.data,
    checking: !!watching && (!target || result.isPending || result.isFetching),
    issue,
    retry: result.refetch,
  };
}
