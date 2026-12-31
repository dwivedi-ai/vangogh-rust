import { create } from "zustand";

/*
 * The status line (xo-swim's "herald", S4.2): one calm line over the canvas where AI events
 * speak, one at a time, instead of a stream of toasts. A waiting decision (decisions.ts) has the
 * line to itself; a newer message replaces an older one. Errors that need a person's action stay
 * toasts.
 */

/** done ✓ · undone ↶ · failed ■ · info ●: each state has its own shape as well as its hue. */
export type StatusTone = "done" | "undone" | "failed" | "info";

interface StatusMessage {
  id: number;
  tone: StatusTone;
  text: string;
  /** Behind the line, in its tooltip (an error's exact message). */
  detail?: string;
  action?: { label: string; run: () => void };
}

export const useStatusLine = create<{ message: StatusMessage | null }>()(() => ({ message: null }));

let seq = 0;
let timer: ReturnType<typeof setTimeout> | undefined;

/** Show `text` in the status line for `ttl` ms (default 3 s), replacing what it said. */
export function say(m: Omit<StatusMessage, "id"> & { ttl?: number }): number {
  const { ttl = 3000, ...rest } = m;
  const message: StatusMessage = { ...rest, id: ++seq };
  clearTimeout(timer);
  useStatusLine.setState({ message });
  timer = setTimeout(() => dismissStatus(message.id), ttl);
  return message.id;
}

/** Clear the line if it still shows message `id` (any message without an id). */
export function dismissStatus(id?: number): void {
  const cur = useStatusLine.getState().message;
  if (cur && (id === undefined || cur.id === id)) useStatusLine.setState({ message: null });
}
