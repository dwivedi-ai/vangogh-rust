import { useInfiniteQuery, useMutation, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { toast } from "@vangogh/ui";
import { api } from "../index";
import { type AiPolicy, type RuntimeConfig, type SessionInfo } from "../types";
import { keys, errorMessage, reread } from "./cache";

/** AI provider health. Re-checked every minute and on focus (the server re-probes the adapter). */
export const useAiStatus = () => useQuery({
  queryKey: keys.aiStatus,
  queryFn: () => api.aiStatus(),
  refetchInterval: ({ state: { data } }) => data?.checking || Object.values(data?.runtimes ?? {}).some((s) => s.checking) ? 1000 : 60_000,
  staleTime: 10_000,
});

/** Manual retries bypass the server's diagnostics cache for this agent. */
export function useRecheckAgent(id?: string | null) {
  const client = useQueryClient();
  return () => {
    void client.fetchQuery({
      queryKey: keys.aiStatus, queryFn: () => api.aiStatus(id || undefined), staleTime: 0, retry: false,
    }).catch(() => { /* The shared status observer displays the error. */ });
  };
}

/** Mounted only for active runs. Never cache the user's answers or retry a reply automatically. */
export const useNativeRequests = (fileId: string, runId: string) =>
  useQuery({
    queryKey: ["nativeRequests", fileId, runId],
    queryFn: () => api.nativeRequests(fileId, runId),
    staleTime: 0,
    gcTime: 0,
    refetchInterval: 1000,
  });

export const useSessions = (projectId: string | undefined, watchQueue = false) =>
  useQuery({
    queryKey: keys.sessions(projectId ?? ""), queryFn: () => api.listSessions(projectId!), enabled: !!projectId,
    // A queue can progress on another file while this editor stays open.
    // Recheck only summaries, never the full transcript on a timer.
    refetchInterval: (q) => {
      if (!watchQueue) return false;
      const sessions = q.state.data;
      if (sessions?.some((s) => s.queuedDirection && !s.queuedDirection.issue)) return 2000;
      return sessions?.some((s) => s.queuedDirection) ? 15_000 : false;
    },
  });

export const useSession = (projectId: string | undefined, id: string | null) =>
  useInfiniteQuery({
    queryKey: keys.session(projectId ?? "", id ?? ""),
    enabled: !!projectId && !!id,
    initialPageParam: null as string | null,
    queryFn: ({ pageParam }) => api.getSession(projectId!, id!, pageParam),
    getNextPageParam: (page) => page.older,
    // The latest page owns the settings, context and live direction.
    select: ({ pages }) => ({ ...pages[0]!, runs: [...pages].reverse().flatMap((p) => p.runs) }),
    gcTime: 0,
  });

/** Re-read a project's sessions (after runs start, finish or get reviewed). */
function invalidateSessions(qc: QueryClient, projectId: string) {
  void qc.invalidateQueries({ queryKey: keys.sessions(projectId) });
}

export function useUpdateSession() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ projectId, id, patch }: { projectId: string; id: string; patch: { name?: string; archived?: boolean } }) => api.updateSession(projectId, id, patch),
    onMutate: async ({ projectId, id, patch }) => {
      await qc.cancelQueries({ queryKey: keys.sessions(projectId) });
      const prevList = qc.getQueryData<SessionInfo[]>(keys.sessions(projectId));
      qc.setQueryData<SessionInfo[]>(keys.sessions(projectId), (l) => l?.map((s) => (s.id === id ? { ...s, ...patch } : s)));
      return { prevList };
    },
    onError: (err, { projectId, patch }, ctx) => {
      qc.setQueryData(keys.sessions(projectId), ctx?.prevList);
      toast({ tone: "danger", title: patch.name !== undefined ? "Couldn't rename the session" : "Couldn't update the session", description: errorMessage(err) });
    },
    onSettled: (_d, _e, { projectId }) => invalidateSessions(qc, projectId),
  });
}

/** Every session in the workspace (All sessions, Home's review queue). */
export const useAllSessions = () => useQuery({ queryKey: keys.allSessions, queryFn: () => api.allSessions(), refetchInterval: 15_000 });
export const useFilesStatus = () => useQuery({ queryKey: keys.filesStatus, queryFn: () => api.filesStatus(), refetchInterval: 15_000 });

/** A file's comment threads (an empty `fileId` reads nothing). */
export const useComments = (fileId: string) => useQuery({ queryKey: keys.comments(fileId), queryFn: () => api.listComments(fileId), staleTime: 30_000, enabled: !!fileId });

export function invalidateComments(qc: QueryClient, fileId: string) {
  void reread(qc, { queryKey: keys.comments(fileId) });
}

export function useForkSession() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ projectId, id, runId }: { projectId: string; id: string; runId: string }) => api.forkSession(projectId, id, runId),
    onSuccess: (s) => qc.setQueryData<SessionInfo[]>(keys.sessions(s.projectId), (l) => [s, ...(l ?? []).filter((x) => x.id !== s.id)]),
    onError: (err) => toast({ tone: "danger", title: "Couldn't fork the session", description: errorMessage(err) }),
    onSettled: (_d, _e, { projectId }) => invalidateSessions(qc, projectId),
  });
}

/* ---------- Skills ---------- */

export const useSkills = (projectId: string | null | undefined) =>
  useQuery({ queryKey: keys.skills(projectId ?? ""), queryFn: () => api.listSkills(projectId!), enabled: !!projectId, staleTime: 10_000 });

export const useSkill = (projectId: string | null | undefined, name: string | null) =>
  useQuery({ queryKey: keys.skill(projectId ?? "", name ?? ""), queryFn: () => api.getSkill(projectId!, name!), enabled: !!projectId && !!name });

export function useSaveSkill(projectId: string | null | undefined) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ name, content }: { name: string; content: string }) => api.saveSkill(projectId!, name, content),
    onSuccess: (d) => {
      qc.setQueryData(keys.skill(projectId ?? "", d.name), d);
      void qc.invalidateQueries({ queryKey: keys.skills(projectId ?? ""), exact: true });
    },
  });
}

export function useDeleteSkill(projectId: string | null | undefined) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (name: string) => api.deleteSkill(projectId!, name),
    onSuccess: (_d, name) => toast({ tone: "success", title: `Deleted /${name}` }),
    onError: (err, name) => toast({ tone: "danger", title: `Couldn't delete /${name}`, description: errorMessage(err) }),
    onSettled: () => void qc.invalidateQueries({ queryKey: ["skills", projectId ?? ""] }),
  });
}

/* ---------- Research notes (Libraries ▸ Research) ---------- */

export const useResearchNotes = (projectId: string | null | undefined) =>
  useQuery({ queryKey: keys.researchNotes(projectId ?? ""), queryFn: () => api.listResearchNotes(projectId!), enabled: !!projectId, staleTime: 10_000 });

export const useResearchNote = (projectId: string | null | undefined, id: string | null) =>
  useQuery({ queryKey: keys.researchNote(projectId ?? "", id ?? ""), queryFn: () => api.getResearchNote(projectId!, id!), enabled: !!projectId && !!id });

/* ---------- Research sessions (Sessions ▸ New ▸ Research) ---------- */

/**
 * A research session's record (`enabled` only for research sessions: others are 404). The plan
 * arrives in the record, not on the file's socket: re-read it ([`reread`]) when the session's
 * runs change state.
 */
export const useResearchSession = (projectId: string | null | undefined, sessionId: string | null, enabled: boolean) =>
  useQuery({
    queryKey: keys.researchSession(projectId ?? "", sessionId ?? ""),
    queryFn: () => api.getResearchSession(projectId!, sessionId!),
    enabled: enabled && !!projectId && !!sessionId,
  });

/** Research the plan as edited; the session's record follows (it says it started). */
export function useStartResearchPlan(projectId: string | null | undefined) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ fileId, sessionId, questions, afterRunId, agent }: {
      fileId: string; sessionId: string; questions: string[]; afterRunId: string; agent?: RuntimeConfig;
    }) => api.startResearchPlan(fileId, sessionId, questions, { ...agent, afterRunId }),
    onSettled: (_d, _e, v) => void qc.invalidateQueries({ queryKey: keys.researchSession(projectId ?? "", v.sessionId) }),
  });
}

/* ---------- AI safety ---------- */

export function usePauseAi() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (paused: boolean) => api.pauseAi(paused),
    onSuccess: (st) => {
      qc.setQueryData(keys.aiStatus, st);
      toast(
        st.paused
          ? { tone: "warning", title: "AI paused", description: "Running AI work was stopped. Nothing new starts until you resume." }
          : { tone: "success", title: "AI resumed" },
      );
    },
    onError: (err) => toast({ tone: "danger", title: "Couldn't change AI pause", description: errorMessage(err) }),
  });
}

export const useAiPolicy = (projectId: string | null | undefined) =>
  useQuery({ queryKey: ["ai-policy", projectId ?? ""], queryFn: () => api.getAiPolicy(projectId!), enabled: !!projectId });

/**
 * Change some of a project's AI policy. Each change shows at once (optimistic) and is sent as the
 * whole policy built from the latest one, one request at a time: two quick changes both stick
 * (each used to send the policy from before the other, so the second undid the first).
 */
export function useSetAiPolicy(projectId: string) {
  const qc = useQueryClient();
  const key = ["ai-policy", projectId];
  return useMutation({
    mutationKey: key,
    scope: { id: `ai-policy:${projectId}` },
    mutationFn: (patch: Partial<AiPolicy>) => api.setAiPolicy(projectId, { ...qc.getQueryData<AiPolicy>(key)!, ...patch }),
    onMutate: async (patch) => {
      await qc.cancelQueries({ queryKey: key });
      qc.setQueryData<AiPolicy>(key, (p) => (p ? { ...p, ...patch } : p));
    },
    onSuccess: (p) => {
      // The last change in flight has the final word (earlier answers would undo later changes).
      if (qc.isMutating({ mutationKey: key }) === 1) qc.setQueryData(key, p);
      toast({ tone: "success", title: "AI policy saved" });
    },
    onError: (err) => {
      void qc.invalidateQueries({ queryKey: key });
      toast({ tone: "danger", title: "Couldn't save the AI policy", description: errorMessage(err) });
    },
  });
}

export const useRunRecord = (fileId: string, runId: string, enabled: boolean) =>
  useQuery({ queryKey: ["run", fileId, runId], queryFn: () => api.getRun(fileId, runId), enabled, staleTime: 60_000 });
