import type { RunState } from "@vangogh/engine";
import { useQuery } from "@tanstack/react-query";
import { useEffect } from "react";
import { api, type ActivityItem, type SessionInfo } from "../../api";
import { useSessions } from "../../api/queries";
import { liveState } from "../../lib/sessions";
import { useEditor } from "../store";
import { freshDraft } from "./draftRecovery";

/*
 * Session organization (S4.3; HANDOFF § User decisions "Session organization", 1A 2A 3A 4A):
 * 1A a file never used with AI opens on a fresh draft; the first send creates the session.
 * 2A a file used with AI opens on its last session, read from the run history.
 * 3A a "continue a session" list (≤ 3) above the composer: this file's working / waiting
 *    sessions, this file's others, then the project's recent ones, with "All sessions (n)".
 *    It stays until the first send, then collapses to "Switch session ▾" in the header.
 * 4A every AI surface sends to the session the Sessions header names (`activeSessionId`).
 */

/** How many sessions the continue list shows. */
const CONTINUE_LIST_MAX = 3;

const usable = (s: SessionInfo | undefined): s is SessionInfo => !!s && !s.archived;

/** The session of the file's latest run (activity is newest first), if it is still there. */
export function lastSessionOf(activity: readonly ActivityItem[], sessions: readonly SessionInfo[]): string | null {
  for (const item of activity) {
    if (item.kind !== "run") continue;
    const sid = item.run.sessionId;
    if (sid && usable(sessions.find((s) => s.id === sid))) return sid;
  }
  return null;
}

/**
 * The continue list for `fileId`: this file's working / waiting sessions, then its others (most
 * recent first), then the project's recent ones; never the session already shown, never archived.
 */
export function continueCandidates(
  fileId: string,
  sessions: readonly SessionInfo[],
  activeId: string | null,
  live: ReadonlyMap<string, RunState>,
  max = CONTINUE_LIST_MAX,
): SessionInfo[] {
  const pool = sessions.filter((s) => usable(s) && s.id !== activeId);
  const here = pool.filter((s) => s.fileIds.includes(fileId));
  const busy = (s: SessionInfo) => {
    const st = liveState(s, live).state;
    return st === "running" || st === "review";
  };
  const ordered = [...here.filter(busy), ...here.filter((s) => !busy(s)), ...pool.filter((s) => !s.fileIds.includes(fileId))];
  return ordered.slice(0, max);
}

/**
 * Once the file's sessions and run history are known, open the file on its last session (2A)
 * unless the person picked one for this file (a picked session that was archived or deleted
 * since no longer counts). Adopting happens once per open (`sessionSettled`): a session list that
 * changes later never takes the person off a session or a new draft they chose.
 */
export function useFileSession(fileId: string, projectId: string | null) {
  const sessions = useSessions(projectId ?? undefined, true);
  const activity = useQuery({
    queryKey: ["activity", "file", fileId],
    queryFn: () => api.activity({ fileId, limit: 50 }),
    enabled: !!projectId,
    // Only the moment the file opens matters: read once per open (never a cached earlier open's).
    staleTime: Infinity,
    gcTime: 0,
  });
  useEffect(() => {
    if (!sessions.data || !activity.data) return;
    const st = useEditor.getState();
    // A fresh run may have assigned a session before the list refetch completes.
    // Never clear an explicit selection against an older response.
    if (st.fileId !== fileId || st.sessionSettled) return;
    const picked = st.sessionByFile[fileId];
    if (picked && !usable(sessions.data.find((s) => s.id === picked))) {
      const { [fileId]: _gone, ...rest } = st.sessionByFile;
      useEditor.setState({ sessionByFile: rest, ...(st.activeSessionId === picked ? { activeSessionId: null } : {}) });
    }
    st.adoptSession(fileId, freshDraft(projectId, fileId) ? null : lastSessionOf(activity.data, sessions.data));
  }, [fileId, sessions.data, activity.data]);
  return sessions.data;
}
