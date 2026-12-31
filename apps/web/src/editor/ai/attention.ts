import { create } from "zustand";
import { plural } from "../../lib/text";
import type { PresentedRequest } from "./requestView";

/** Agent requests that wait for the person, by run. Filled by the mounted `NativeRequests`
 * (the only poller), so the top bar never polls on its own. */
interface AttentionState {
  waiting: Record<string, readonly PresentedRequest[]>;
  /** The request whose dialog should open next (`runId/requestId`). */
  focus: string | null;
  /** The request currently answered in its dialog: the chat card steps back so one form is live. */
  opened: string | null;
  report: (runId: string, requests: readonly PresentedRequest[]) => void;
  focusOn: (key: string | null) => void;
  setOpened: (key: string | null) => void;
}

export const requestKey = (runId: string, requestId: string) => `${runId}/${requestId}`;

export const useAttention = create<AttentionState>()((set) => ({
  waiting: {},
  focus: null,
  opened: null,
  report: (runId, requests) => set((s) => {
    const had = s.waiting[runId];
    if (!requests.length && !had) return s;
    const waiting = { ...s.waiting };
    if (requests.length) waiting[runId] = requests;
    else delete waiting[runId];
    return { waiting };
  }),
  focusOn: (focus) => set({ focus }),
  setOpened: (opened) => set({ opened }),
}));

/** Permissions lead. A callback without a presenter has no known intent. */
export function attentionSummary(requests: readonly PresentedRequest[]) {
  if (!requests.length) return null;
  const count = requests.length > 1 ? ` · ${requests.length}` : "";
  if (requests.some((r) => r.view.attention === "permission")) return { question: false, label: "Needs permission" + count };
  if (requests.some((r) => r.view.attention === "review")) return { question: false, label: "Needs review" + count };
  return { question: true, label: plural(requests.length, "question") };
}

/** The oldest waiting request first: runs in start order, requests in arrival order. */
export function firstWaiting(waiting: AttentionState["waiting"]): string | null {
  for (const [runId, list] of Object.entries(waiting)) if (list[0]) return requestKey(runId, list[0].id);
  return null;
}
