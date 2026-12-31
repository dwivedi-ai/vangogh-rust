import { profile } from "../../adapters";
import { SyncError } from "@vangogh/engine";
import { api, type RuntimeConfig, type SessionInfo } from "../../api";
import { queryClient } from "../../api/client";
import { keys } from "../../api/queries";
import { providerKey, runtimeChoice, useApp } from "../../state/app";
import { useEditor } from "../store";

/** Snapshot routing *before* any async lookup. A session reopened in another browser
 * may have only its portable metadata. Wait for that before resolving a default. */
export async function routeForSend(fileId: string, sessionId = useEditor.getState().activeSessionId, expected?: RuntimeConfig) {
  const app = useApp.getState();
  const { projectId, fileId: openFile } = useEditor.getState();
  if (openFile && openFile !== fileId) throw new Error("This file is no longer active.");
  const key = providerKey(sessionId, fileId);
  const status = await queryClient.ensureQueryData({ queryKey: keys.aiStatus, queryFn: () => api.aiStatus() });
  let history: SessionInfo | undefined;
  if (sessionId && projectId) {
    const sessions = queryClient.getQueryData<SessionInfo[]>(keys.sessions(projectId));
    history = sessions?.find((s) => s.id === sessionId)
      ?? queryClient.getQueryData<{ pages: SessionInfo[] }>(keys.session(projectId, sessionId))?.pages[0];
    if (!history && !app.sessionProviders[key] && (status.runtimes || status.provider && !profile(status.provider)?.scripted)) {
      history = await api.getSession(projectId, sessionId, null);
    }
  }
  const route = runtimeChoice(app, status, key, history);
  if (route.issue) throw new SyncError("ai_unavailable", route.issue);
  const actual = route.request;
  if (expected && (expected.provider !== actual.provider || expected.model !== actual.model || expected.effort !== actual.effort)) {
    throw new SyncError("ai_unavailable", "The agent settings changed. Check the selection before sending again.");
  }
  return route;
}
