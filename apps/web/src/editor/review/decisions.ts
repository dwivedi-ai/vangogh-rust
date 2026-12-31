import { pickOps, SyncError, UNCONFIRMED, type Op, type Pick, type RunState } from "@vangogh/engine";
import { toast } from "@vangogh/ui";
import { create } from "zustand";
import { say } from "../messages";

/*
 * The commit window (xo-swim Decision Kit, S4.2): an Accept or Reject on an AI suggestion shows
 * on the canvas at once, but reaches the server only after COMMIT_MS, with Undo in the status line
 * until then. Undo inside the window cancels it cleanly: nothing was sent. After the window the
 * decision is final (an accepted change is then an ordinary undo step, like any other).
 *
 * One decision waits at a time: deciding again or closing the file sends the waiting one first;
 * leaving the page sends it as a beacon (`commitPendingOnLeave`), which outlives the page. While a decision waits or is on its way, the review surfaces read what is
 * left of the suggestion through `decidedOps`, so it never flickers back.
 */

/** How long a decision waits before it lands (xo-swim `COMMIT_MS`). */
export const COMMIT_MS = 3000;

export type DecisionKind = "accept" | "reject";

/** Where a decision goes: the open file's session. */
export interface DecisionSink {
  aiAccept(runId: string, only?: Pick[]): Promise<unknown>;
  aiReject(runId: string, only?: Pick[]): Promise<unknown>;
  /** Reserve a place on this file's socket while the previous choice is unconfirmed. */
  queueDecision?(send: (sink: DecisionSink) => Promise<boolean>): Promise<boolean>;
  /** Send it as the page goes away (a beacon the browser delivers afterwards); false if it can't. */
  beaconDecision?(runId: string, kind: DecisionKind, only?: Pick[]): boolean;
}

export interface Decision {
  id: number;
  runId: string;
  kind: DecisionKind;
  /** The changes decided; null = all that is left of the suggestion. */
  picks: Pick[] | null;
  /** The same linked operations the server will decide with this pick. */
  orderOwner?: (op: Op) => Op | undefined;
  /** What was decided, for the status line: "3 changes", "the fill change". */
  what: string;
  /** pending: inside the window (Undo works); sending: on its way to the server. */
  state: "pending" | "sending";
  /** When it lands (ms since the epoch). */
  deadline: number;
}

export const useDecisions = create<{ list: readonly Decision[] }>()(() => ({ list: [] }));

let seq = 0;
const timers = new Map<number, ReturnType<typeof setTimeout>>();
const sinks = new Map<number, { sink: DecisionSink; done?: Promise<boolean> }>();

const set = (list: readonly Decision[]) => useDecisions.setState({ list });
const pendingNow = () => useDecisions.getState().list.find((d) => d.state === "pending") ?? null;

/** Decide: shown at once, sent after the window. A decision already waiting is sent now. */
export function decide(sink: DecisionSink, d: { runId: string; kind: DecisionKind; picks?: Pick[] | null; what: string; orderOwner?: Decision["orderOwner"] }, windowMs = COMMIT_MS): Decision {
  commitPending();
  const decision: Decision = { id: ++seq, ...d, picks: d.picks ?? null, state: "pending", deadline: Date.now() + windowMs };
  sinks.set(decision.id, { sink });
  set([...useDecisions.getState().list, decision]);
  timers.set(decision.id, setTimeout(() => send(decision.id), windowMs));
  return decision;
}

/** Undo inside the window: forget the waiting decision (nothing was sent). False when none waits. */
export function undoPendingDecision(): boolean {
  const d = pendingNow();
  if (!d) return false;
  clearTimeout(timers.get(d.id));
  timers.delete(d.id);
  sinks.delete(d.id);
  set(useDecisions.getState().list.filter((x) => x.id !== d.id));
  say({ tone: "undone", text: d.kind === "accept" ? "Undone. Nothing was applied; the suggestion is back." : "Undone. The suggestion is back." });
  return true;
}

/** Flush the commit window. Before starting a run, capture this file's
 * outstanding acknowledgements now, before asynchronous provider discovery. */
export function commitPending(sink?: DecisionSink): Promise<void> | undefined {
  const d = pendingNow();
  if (d && (!sink || sinks.get(d.id)?.sink === sink)) send(d.id);
  if (!sink) return;
  const checks = [...sinks.values()].filter((x) => x.sink === sink);
  if (checks.length) return Promise.all(checks.map((x) => x.done)).then((ok) => {
    if (!ok.every(Boolean)) throw new Error("Check Review before sending.");
  });
}

/**
 * The page is going away (`pagehide`): the waiting decision goes as a beacon — the socket is
 * closing, and a message on it can be lost with the page — or, where a beacon can't be sent,
 * over the socket as before.
 */
export function commitPendingOnLeave(): void {
  const d = pendingNow();
  if (d) send(d.id, true);
}

/** Whether the beacon went: one that can't be sent, or whose send throws, never costs the socket fallback. */
function beacon(sink: DecisionSink, d: Decision): boolean {
  try {
    return !!sink.beaconDecision?.(d.runId, d.kind, d.picks ?? undefined);
  } catch {
    return false;
  }
}

function send(id: number, leaving = false): void {
  clearTimeout(timers.get(id));
  timers.delete(id);
  const list = useDecisions.getState().list;
  const d = list.find((x) => x.id === id);
  const request = sinks.get(id);
  if (!d || d.state !== "pending" || !request) return;
  const sending: Decision = { ...d, state: "sending" };
  set(list.map((x) => x.id === id ? sending : x));
  // "All" is relative to the remaining proposal. A beacon or a second
  // socket request must never overtake an earlier decision on this run.
  const prior = list.findLast((x) => x.runId === d.runId && x.id < id);
  request.done = deliver(sending, request.sink, leaving, prior && sinks.get(prior.id)?.done);
}

async function deliver(d: Decision, sink: DecisionSink, leaving: boolean, prior?: Promise<boolean>): Promise<boolean> {
  const submit = (to: DecisionSink) => {
    if (leaving && beacon(sink, d)) return;
    const only = d.picks ?? undefined;
    return d.kind === "accept" ? to.aiAccept(d.runId, only) : to.aiReject(d.runId, only);
  };
  try {
    if (prior) {
      const follow = async (to: DecisionSink) => {
        if (!(await prior)) return false;
        await submit(to);
        return true;
      };
      if (!(await (sink.queueDecision ? sink.queueDecision(follow) : follow(sink)))) return false;
    } else {
      const sent = submit(sink);
      if (sent) await sent;
    }
  } catch (err) {
    // Later choices were made against a remainder the server didn't confirm.
    const list = useDecisions.getState().list;
    if (!list.includes(d)) return false;
    for (const x of list) {
      if (x.runId !== d.runId) continue;
      clearTimeout(timers.get(x.id));
      timers.delete(x.id);
      sinks.delete(x.id);
    }
    set(list.filter((x) => x.runId !== d.runId));
    const why = err instanceof Error ? err.message : String(err);
    if (err instanceof SyncError && (err.code === UNCONFIRMED || err.code === "timeout" || err.code === "closed")) {
      toast({ tone: "warning", title: "Decision unconfirmed", description: "Check the design and review list before trying again.", duration: 0 });
    } else if (err instanceof SyncError && err.code === "conflict") {
      toast({ tone: "warning", title: "Newer edits protected", description: why + " Check Review before trying again.", duration: 0 });
    } else {
      toast({ tone: "danger", title: `Couldn't ${d.kind} ${d.what}.`, description: why, duration: 0 });
    }
    return false;
  }
  const list = useDecisions.getState().list;
  if (!list.includes(d)) return false;
  sinks.delete(d.id);
  set(list.filter((x) => x !== d));
  return true;
}

/**
 * What is left of a run's staged ops after its waiting and in-flight decisions, and the ops those
 * decisions accept (the canvas shows them as if applied).
 */
export function decidedOps(runId: string, ops: readonly Op[], list: readonly Decision[]): { rest: readonly Op[]; accepted: readonly Op[] } {
  let rest: readonly Op[] = ops;
  let accepted: Op[] = [];
  for (const d of list) {
    if (d.runId !== runId) continue;
    if (!d.picks) {
      if (d.kind === "accept") for (const op of rest) accepted.push(op);
      rest = [];
      break;
    }
    const [taken, left] = pickOps(rest, d.picks, d.orderOwner);
    if (d.kind === "accept") accepted = [...accepted, ...taken];
    rest = left;
  }
  return { rest, accepted };
}

/** What the waiting decisions on a file leave and accept. */
export interface Decided {
  /** Runs with nothing left to review once their decisions land. */
  settled: ReadonlySet<string>;
  /** Ops the waiting decisions accept, across runs (shown as applied). */
  accepted: readonly Op[];
  /** What is left of a run to review. */
  rest: (run: RunState) => readonly Op[];
}

export const NO_DECISIONS: Decided = { settled: new Set(), accepted: [], rest: (run) => run.ops };

export function decidedState(runs: ReadonlyMap<string, RunState>, list: readonly Decision[]): Decided {
  if (!list.length) return NO_DECISIONS;
  const settled = new Set<string>();
  const accepted: Op[] = [];
  const rests = new Map<string, readonly Op[]>();
  for (const runId of new Set(list.map((d) => d.runId))) {
    const run = runs.get(runId);
    if (!run) continue;
    const r = decidedOps(runId, run.ops, list);
    rests.set(runId, r.rest);
    for (const op of r.accepted) accepted.push(op);
    // The optimistic full acceptance should draw like the selected After view.
    // A partial decision has a different layout, which the server re-derives.
    if (run.layout && r.accepted.length === run.ops.length) for (const op of run.layout) accepted.push(op);
    if (r.rest.length === 0) settled.add(runId);
  }
  // Nothing accepted is the one shared empty list, so readers that cache on it keep their cache.
  return { settled, accepted: accepted.length ? accepted : NO_DECISIONS.accepted, rest: (run) => rests.get(run.info.runId) ?? run.ops };
}

/** Runs with a decision waiting or on its way. */
export function decidedRuns(list: readonly Decision[]): ReadonlySet<string> {
  return new Set(list.map((d) => d.runId));
}

/** The latest decision on a run, while one waits or is on its way. */
export function useLatestDecision(runId: string): Decision | null {
  return useDecisions((s) => s.list.findLast((d) => d.runId === runId) ?? null);
}

if (typeof window !== "undefined") window.addEventListener("pagehide", commitPendingOnLeave);

/** Test hook: forget everything without sending. */
export function resetDecisions(): void {
  for (const t of timers.values()) clearTimeout(t);
  timers.clear();
  sinks.clear();
  set([]);
}
