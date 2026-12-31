import { MutationCache, QueryCache, QueryClient } from "@tanstack/react-query";
import { keys, queryDefaults } from "./queries/cache";
import type { WorkspaceSettings } from "./types";

/** A removable drive or its permissions can change between reads. On a
 * refused operation, refresh the shared access state without polling disk. */
export function checkWorkspaceError(error: unknown) {
  if (!(error instanceof Error) || !("code" in error)) return;
  if (error.code !== "read_only" && error.code !== "project_disconnected" && error.code !== "workspace_disconnected") return;
  if (queryClient.getQueryData<WorkspaceSettings>(keys.workspaceAccess)?.rootDisconnected) return;
  void queryClient.invalidateQueries({ queryKey: keys.workspaceAccess }, { cancelRefetch: false });
}

/** The app's one query client (also used outside React, e.g. to refresh sessions after AI events). */
export const queryClient = new QueryClient({
  // The browser's internet status says nothing about the loopback server.
  // Local actions must execute now or fail visibly, never queue for later.
  defaultOptions: { queries: { ...queryDefaults, networkMode: "always" }, mutations: { networkMode: "always" } },
  mutationCache: new MutationCache({ onError: checkWorkspaceError }),
  queryCache: new QueryCache({ onError: (error, query) => {
    if (query.queryKey[0] !== keys.workspaceAccess[0]) checkWorkspaceError(error);
  } }),
});
