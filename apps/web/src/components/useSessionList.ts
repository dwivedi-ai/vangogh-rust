import { useMemo, useState } from "react";
import { useSessions } from "../api/queries";
import { filterSessions } from "../lib/sessions";

/** Keep project-wide search and links available while bounding mounted rows. */
export function useSessionList(projectId?: string) {
  const sessions = useSessions(projectId);
  const [q, setQ] = useState("");
  const [archived, setArchived] = useState(false);
  const [count, setCount] = useState(50);
  const all = sessions.data ?? [];
  const matches = useMemo(() => filterSessions(all, q, archived), [all, q, archived]);
  return {
    sessions, all, q, archived, list: matches.slice(0, count),
    archivedCount: all.filter((s) => s.archived).length,
    search: (text: string) => { setQ(text); setCount(50); },
    toggle: () => { setArchived(!archived); setCount(50); },
    more: matches.length > count ? () => setCount(count + 50) : undefined,
  };
}
