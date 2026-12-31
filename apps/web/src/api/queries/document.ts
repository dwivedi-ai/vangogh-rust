import { useInfiniteQuery, useMutation, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { api } from "../index";
import { type CodeTarget, type LintConfig, type LintRules } from "../types";
import type { VersionInfo, VersionPage } from "@vangogh/engine";
import { keys } from "./cache";

/* ---------- Libraries (P5 5.W5) ---------- */

/*
 * Libraries never poll: every `["libraries"]` query re-reads when the server says a library this
 * file uses (or this file) published (`library.published` on the file's socket), after a publish or
 * an update from here, on reconnect, and — this file's preview — once edits to its own
 * components, styles or variables pause (`useLibraryWatcher`).
 */

/**
 * The workspace's published libraries. `fresh`: re-read whenever the view is shown — a list of
 * the workspace's libraries (any file may have published since; only libraries this file uses
 * are pushed to it).
 */
export const useLibraries = (enabled = true, fresh = false) =>
  useQuery({ queryKey: keys.libraries, queryFn: () => api.listLibraries(), enabled, staleTime: 30_000, refetchOnMount: fresh ? "always" : true });

/** What publishing this file's library would change (`live`: re-read whenever it is shown). */
export const useLibraryPreview = (fileId: string | null | undefined, live = false) =>
  useQuery({ queryKey: keys.libraryPreview(fileId ?? ""), queryFn: () => api.libraryPreview(fileId!), enabled: !!fileId, staleTime: live ? 0 : Infinity });

/** The file's library updates. */
export const useLibraryUpdates = (fileId: string | null | undefined) =>
  useQuery({ queryKey: keys.libraryUpdates(fileId ?? ""), queryFn: () => api.libraryUpdates(fileId!), enabled: !!fileId, staleTime: Infinity });

/* ---------- Activity ---------- */

const ACTIVITY_PAGE = 100;

export const useActivity = (filter: { projectId?: string; fileId?: string; kind?: "run" | "comment" } = {}) =>
  useInfiniteQuery({
    queryKey: ["activity", filter.projectId ?? "", filter.fileId ?? "", filter.kind ?? ""],
    initialPageParam: 0,
    queryFn: ({ pageParam }) => api.activity({ ...filter, limit: ACTIVITY_PAGE + 1, offset: pageParam }),
    getNextPageParam: (page, _, offset) => page.length > ACTIVITY_PAGE ? offset + ACTIVITY_PAGE : undefined,
    select: ({ pages }) => {
      // A new run can move the boundary between page requests.
      const seen = new Set<string>();
      return pages.flatMap((page) => page.slice(0, ACTIVITY_PAGE)).filter((item) => {
        const key = [item.projectId, item.fileId, item.kind, item.id].join("/");
        if (seen.has(key)) return false;
        seen.add(key);
        return true;
      });
    },
  });

/** A layer's history (refetched after edits by `refetchHistoryAfterEdits`). */
export const useLayerHistory = (fileId: string, node: string | null, deep: boolean) =>
  useQuery({
    queryKey: keys.layerHistory(fileId, node, deep),
    queryFn: () => api.layerHistory(fileId, node!, deep),
    enabled: !!node,
    placeholderData: (prev) => (prev?.node === node ? prev : undefined),
  });

/** Fetch layer histories once per burst of edits, including streamed AI transactions. */
export function refetchHistoryAfterEdits(qc: QueryClient, session: SyncEvents, fileId: string, ms = 400): () => void {
  return refetchAfterEdits(qc, session, keys.layerHistories(fileId), ms);
}

type SyncEvents = { onSyncEvent(listener: (e: { type: string }) => void): () => void };

/** Refetch the queries under `queryKey` once a burst of edits to the file settles (see above). */
export function refetchAfterEdits(qc: QueryClient, session: SyncEvents, queryKey: readonly unknown[], ms = 400): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const off = session.onSyncEvent((e) => {
    if (e.type !== "applied" && e.type !== "document") return;
    clearTimeout(timer);
    timer = setTimeout(() => void qc.invalidateQueries({ queryKey }), ms);
  });
  return () => {
    off();
    clearTimeout(timer);
  };
}

/** A layer as code (Inspect ▸ Code); keeps showing the last code of the same layer while it refetches. */
export const useFileCode = (fileId: string, node: string | null, target: CodeTarget) =>
  useQuery({
    queryKey: keys.fileCode(fileId, node, target),
    queryFn: () => api.fileCode(fileId, node!, target),
    enabled: !!fileId && !!node,
    placeholderData: (prev, prevQuery) => (prevQuery?.queryKey[2] === node ? prev : undefined),
    retry: false,
  });

/** Design check findings for `scope` (layer or page ids; empty = the whole file). */
export const useFileLint = (fileId: string, scope: readonly string[], enabled = true) =>
  useQuery({
    queryKey: keys.fileLint(fileId, scope),
    queryFn: () => api.fileLint(fileId, [...scope]),
    enabled: enabled && !!fileId,
    placeholderData: (prev) => prev,
    retry: false,
  });

export const useLintRules = (projectId: string | null) =>
  useQuery({ queryKey: keys.lintRules(projectId ?? ""), queryFn: () => api.lintRules(projectId!), enabled: !!projectId, retry: false });

/** Save the project's lint rules; the design check reruns with them. */
export function useSaveLintRules(projectId: string, fileId: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (config: LintConfig) => api.saveLintRules(projectId, config),
    onSuccess: (data: LintRules) => {
      qc.setQueryData(keys.lintRules(projectId), data);
      void qc.invalidateQueries({ queryKey: keys.fileLints(fileId) });
    },
  });
}

/** A file's version history, newest first, a page at a time ("Show older"). */
export const useFileVersions = (fileId: string) =>
  useInfiniteQuery({
    queryKey: [...keys.versions(fileId), "list"],
    queryFn: ({ pageParam }) => api.fileVersions(fileId, pageParam),
    initialPageParam: null as string | null,
    getNextPageParam: (last) => last.next,
  });

/** Whether a version holds AI run `runId`'s changes (accepted, or applied by itself). */
export const isRunVersion = (v: VersionInfo, runId: string) => (v.kind.type === "runAccepted" || v.kind.type === "runApplied") && v.kind.runId === runId;

/**
 * The version an AI run's changes were saved in, or null (none: it changed nothing that stayed,
 * or the version was purged). Versions come newest first, so pages are read until one ends
 * before the run started.
 */
export async function findRunVersion(page: (after: string | null) => Promise<VersionPage>, run: { runId: string; createdAt: string }): Promise<VersionInfo | null> {
  const since = Math.floor(Date.parse(run.createdAt) / 1000);
  for (let after: string | null = null; ; ) {
    const p = await page(after);
    const hit = p.versions.find((v) => isRunVersion(v, run.runId));
    if (hit) return hit;
    const last = p.versions.at(-1);
    if (!p.next || !last || last.time < since) return null;
    after = p.next;
  }
}

/** [`findRunVersion`] in a file; off while `run` is null. */
export const useRunVersion = (fileId: string, run: { runId: string; createdAt: string } | null) =>
  useQuery({
    queryKey: [...keys.versions(fileId), "run", run?.runId ?? ""],
    enabled: !!run,
    queryFn: () => findRunVersion((after) => api.fileVersions(fileId, after), run!),
  });

export const useNamedVersions = (fileId: string) => useQuery({ queryKey: [...keys.versions(fileId), "named"], queryFn: () => api.fileNamedVersions(fileId) });

/** What a version changed (vs. its parent, or `"live"`); off while `versionId` is null. */
export const useScreenRestorePlan = (fileId: string, versionId: string | null, screen: string | null) =>
  useQuery({
    queryKey: [...keys.versions(fileId), "screen", versionId, screen],
    queryFn: () => api.screenRestorePlan(fileId, versionId!, screen!),
    enabled: !!versionId && !!screen,
    // What restoring changes follows the live file: asked again each time it opens.
    staleTime: 0,
    gcTime: 0,
  });

export const useVersionCompare = (fileId: string, versionId: string | null, against?: "live") =>
  useQuery({
    queryKey: keys.versionCompare(fileId, versionId, against ?? "parent"),
    queryFn: () => api.versionCompare(fileId, versionId!, against),
    enabled: !!versionId,
  });
