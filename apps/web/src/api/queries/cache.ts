import { type QueryClient, type QueryKey } from "@tanstack/react-query";
import { ApiError, ServerUnreachableError, type CodeTarget } from "../types";

export const keys = {
  health: ["health"] as const,
  workspace: ["workspace"] as const,
  workspaceAccess: ["workspace-access"] as const,
  workspaceSettings: ["workspace-settings"] as const,
  guidance: (projectId: string) => ["guidance", projectId] as const,
  workingNote: (projectId: string, thread: string) => ["working-note", projectId, thread] as const,
  assets: (id: string) => ["assets", id] as const,
  projects: ["projects"] as const,
  project: (id: string) => ["project", id] as const,
  allFiles: ["files", "all"] as const,
  recent: ["files", "recent"] as const,
  starred: ["files", "starred"] as const,
  file: (id: string) => ["file", id] as const,
  aiStatus: ["ai", "status"] as const,
  comments: (fileId: string) => ["comments", fileId] as const,
  codeRun: (fileId: string, runId: string) => ["codeRun", fileId, runId] as const,
  codebase: (fileId: string) => ["codebase", fileId] as const,
  activeSessions: ["sessions", "active"] as const,
  allSessions: ["sessions", "all"] as const,
  filesStatus: ["files", "status"] as const,
  sessions: (projectId: string) => ["sessions", projectId] as const,
  session: (projectId: string, id: string) => ["sessions", projectId, id] as const,
  researchSession: (projectId: string, id: string) => ["research-session", projectId, id] as const,
  trash: ["trash"] as const,
  profile: ["profile"] as const,
  fonts: ["fonts"] as const,
  googleFonts: ["fonts", "google"] as const,
  skills: (projectId: string) => ["skills", projectId] as const,
  skill: (projectId: string, name: string) => ["skills", projectId, name] as const,
  researchNotes: (projectId: string) => ["research", projectId] as const,
  researchNote: (projectId: string, id: string) => ["research", projectId, id] as const,
  layerHistories: (fileId: string) => ["layerHistory", fileId] as const,
  layerHistory: (fileId: string, node: string | null, deep: boolean) => ["layerHistory", fileId, node, deep] as const,
  fileCodes: (fileId: string) => ["code", fileId] as const,
  fileCode: (fileId: string, node: string | null, target: CodeTarget) => ["code", fileId, node, target] as const,
  fileLints: (fileId: string) => ["lint", fileId] as const,
  fileLint: (fileId: string, scope: readonly string[]) => ["lint", fileId, scope.join(",")] as const,
  lintRules: (projectId: string) => ["lintRules", projectId] as const,
  libraries: ["libraries"] as const,
  libraryPreview: (fileId: string) => ["libraries", "preview", fileId] as const,
  libraryUpdates: (fileId: string) => ["libraries", "updates", fileId] as const,
  /** Everything about a file's version history (invalidated on the sync socket's `versions`). */
  versions: (fileId: string) => ["versions", fileId] as const,
  /** A file's Lens runs, newest first (also written by the sync socket's `lens.progress`). */
  lensRuns: (fileId: string) => ["lens", "runs", fileId] as const,
  versionCompare: (fileId: string, versionId: string | null, against: "parent" | "live") => ["versions", fileId, "compare", versionId, against] as const,
};

export function errorMessage(err: unknown): string {
  if (err instanceof ServerUnreachableError) return "The local server isn't running.";
  if (err instanceof ApiError) return err.message;
  if (err instanceof Error) return err.message;
  return "Something went wrong.";
}

const retryUnlessClientError = (count: number, err: unknown) => {
  if (err instanceof ApiError && err.status >= 400 && err.status < 500) return false;
  if (err instanceof ServerUnreachableError) return false;
  return count < 2;
};

export const queryDefaults = { retry: retryUnlessClientError, staleTime: 15_000, refetchOnWindowFocus: true };

/**
 * Re-read queries because the server announced a change to what they read (a run's new state,
 * a comment, a version). A read already in flight may have started before the change, and
 * react-query hands a refetch that in-flight read when the query has no data yet (it only
 * replaces reads of queries that have data): cancel it first, so the read starts after the
 * announcement.
 */
export async function reread(qc: QueryClient, filters: { queryKey: QueryKey; exact?: boolean }): Promise<void> {
  await qc.cancelQueries(filters);
  await qc.invalidateQueries(filters);
}
