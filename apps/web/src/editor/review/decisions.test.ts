import { SyncError, UNCONFIRMED, type Op } from "@vangogh/engine";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { COMMIT_MS, commitPending, commitPendingOnLeave, decide, decidedOps, decidedState, resetDecisions, undoPendingDecision, useDecisions, type DecisionSink } from "./decisions";
import { useStatusLine } from "../messages";
import { undo } from "../doc/actions";

vi.mock("@vangogh/ui", async (original) => ({ ...await original<typeof import("@vangogh/ui")>(), toast: vi.fn() }));
import { toast } from "@vangogh/ui";

function heldResponse() {
  let resolve!: () => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<void>((ok, fail) => { resolve = ok; reject = fail; });
  return { promise, resolve, reject };
}

function sink(fail?: Error) {
  const calls: string[] = [];
  const s: DecisionSink = {
    aiAccept: vi.fn(async (runId: string, only?: unknown) => {
      calls.push(`accept ${runId}${only ? " some" : ""}`);
      if (fail) throw fail;
    }),
    aiReject: vi.fn(async (runId: string, only?: unknown) => {
      calls.push(`reject ${runId}${only ? " some" : ""}`);
      if (fail) throw fail;
    }),
  };
  return { s, calls };
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  resetDecisions();
  useStatusLine.setState({ message: null });
  vi.useRealTimers();
});

describe("the commit window (S4.2)", () => {
  it("shows a decision at once and sends it only after the window", async () => {
    const { s, calls } = sink();
    decide(s, { runId: "R1", kind: "accept", what: "3 changes" });
    expect(useDecisions.getState().list).toMatchObject([{ runId: "R1", kind: "accept", state: "pending", picks: null }]);
    await vi.advanceTimersByTimeAsync(COMMIT_MS - 1);
    expect(calls).toEqual([]);
    await vi.advanceTimersByTimeAsync(1);
    expect(calls).toEqual(["accept R1"]);
    expect(useDecisions.getState().list).toEqual([]); // dropped once the server answered
  });

  it("Undo inside the window cancels cleanly: nothing is sent", async () => {
    const { s, calls } = sink();
    decide(s, { runId: "R1", kind: "reject", what: "the suggestion" });
    expect(undoPendingDecision()).toBe(true);
    expect(useStatusLine.getState().message).toMatchObject({ tone: "undone", text: "Undone. The suggestion is back." });
    await vi.advanceTimersByTimeAsync(COMMIT_MS * 2);
    expect(calls).toEqual([]);
    expect(useDecisions.getState().list).toEqual([]);
    expect(undoPendingDecision()).toBe(false); // nothing waits any more
  });

  it("⌘Z inside the window takes the decision back, not the last edit", async () => {
    const { s, calls } = sink();
    decide(s, { runId: "R1", kind: "accept", what: "1 change" });
    await undo();
    expect(useDecisions.getState().list).toEqual([]);
    expect(useStatusLine.getState().message?.text).toBe("Undone. Nothing was applied; the suggestion is back.");
    await vi.advanceTimersByTimeAsync(COMMIT_MS);
    expect(calls).toEqual([]);
  });

  it("one decision waits at a time: deciding again sends the waiting one first", async () => {
    const { s, calls } = sink();
    decide(s, { runId: "R1", kind: "reject", picks: [{ id: "1:1" }], what: "the fill change" });
    decide(s, { runId: "R1", kind: "accept", what: "2 changes" });
    expect(calls).toEqual(["reject R1 some"]);
    await vi.advanceTimersByTimeAsync(0);
    expect(useDecisions.getState().list.map((d) => d.state)).toEqual(["pending"]);
    commitPending(); // closing the file
    expect(calls).toEqual(["reject R1 some", "accept R1"]);
  });

  it("orders a pagehide beacon behind the earlier decision on that suggestion", async () => {
    const { s, calls } = sink();
    const first = heldResponse();
    s.aiReject = () => first.promise;
    const beacon = vi.fn(() => true);
    s.beaconDecision = beacon;
    decide(s, { runId: "R1", kind: "reject", picks: [{ id: "1:1" }], what: "one layer" });
    decide(s, { runId: "R1", kind: "accept", what: "the rest" });
    commitPendingOnLeave();
    expect(beacon).not.toHaveBeenCalled();
    first.resolve();
    await vi.advanceTimersByTimeAsync(0);
    expect(beacon).toHaveBeenCalledExactlyOnceWith("R1", "accept", undefined);
    expect(calls).toEqual([]);
    expect(useDecisions.getState().list).toEqual([]);
  });

  it("never accepts rejected work if a prior decision fails, including when the timer has fired", async () => {
    const { s, calls } = sink();
    const first = heldResponse();
    s.aiReject = () => first.promise;
    decide(s, { runId: "R1", kind: "reject", picks: [{ id: "1:1" }], what: "one layer" });
    decide(s, { runId: "R1", kind: "accept", what: "the rest" });
    await vi.advanceTimersByTimeAsync(COMMIT_MS);
    decide(s, { runId: "R2", kind: "accept", what: "other proposal" });
    first.reject(new Error("rejected by server"));
    await vi.advanceTimersByTimeAsync(COMMIT_MS);
    expect(calls).toEqual(["accept R2"]);
    expect(useDecisions.getState().list).toEqual([]);
  });

  it("leaving the page sends the waiting decision as a beacon (the socket is closing), once", async () => {
    const { s, calls } = sink();
    const beacons: unknown[][] = [];
    s.beaconDecision = (runId, kind, only) => (beacons.push([runId, kind, only]), true);
    decide(s, { runId: "R1", kind: "accept", picks: [{ id: "1:1" }], what: "the fill change" });
    commitPendingOnLeave();
    expect(beacons).toEqual([["R1", "accept", [{ id: "1:1" }]]]);
    expect(useDecisions.getState().list).toEqual([]);
    await vi.advanceTimersByTimeAsync(COMMIT_MS * 2);
    expect(calls).toEqual([]); // not also over the socket
  });

  it("without a beacon, leaving sends it over the socket", () => {
    const { s, calls } = sink();
    s.beaconDecision = () => false;
    decide(s, { runId: "R1", kind: "reject", what: "the suggestion" });
    commitPendingOnLeave();
    expect(calls).toEqual(["reject R1"]);
  });

  // Review-4 #3: a beacon whose send throws still leaves by the socket.
  it("a beacon that throws falls back to the socket", () => {
    const { s, calls } = sink();
    s.beaconDecision = () => {
      throw new TypeError("sendBeacon refused");
    };
    decide(s, { runId: "R1", kind: "accept", what: "2 changes" });
    commitPendingOnLeave();
    expect(calls).toEqual(["accept R1"]);
  });

  it("does not report a lost acknowledgement as a refused decision", async () => {
    const { s } = sink(new SyncError(UNCONFIRMED, "connection dropped"));
    decide(s, { runId: "R1", kind: "accept", what: "3 changes" });
    await vi.advanceTimersByTimeAsync(COMMIT_MS);
    expect(useDecisions.getState().list).toEqual([]);
    expect(toast).toHaveBeenLastCalledWith(expect.objectContaining({ tone: "warning", title: "Decision unconfirmed", duration: 0 }));
  });

  it("restores the pending review and explains a conflict that arrives during the window", async () => {
    const { s } = sink(new SyncError("conflict", "Opacity changed."));
    decide(s, { runId: "R1", kind: "accept", what: "the opacity change" });
    await vi.advanceTimersByTimeAsync(COMMIT_MS);
    expect(useDecisions.getState().list).toEqual([]);
    expect(toast).toHaveBeenLastCalledWith(expect.objectContaining({
      tone: "warning", title: "Newer edits protected", description: expect.stringContaining("Opacity changed."), duration: 0,
    }));
  });

  it("a refused decision says why", async () => {
    const { s } = sink(new Error("already applied"));
    decide(s, { runId: "R1", kind: "accept", what: "3 changes" });
    await vi.advanceTimersByTimeAsync(COMMIT_MS);
    expect(useDecisions.getState().list).toEqual([]);
    expect(toast).toHaveBeenCalledWith({ tone: "danger", title: "Couldn't accept 3 changes.", description: "already applied", duration: 0 });
  });
});

describe("decidedOps", () => {
  const ops: Op[] = [
    { op: "set", id: "1:1", path: "opacity", value: 0.5 },
    { op: "set", id: "1:1", path: "cornerRadius", value: 8 },
    { op: "delete", id: "1:2" },
  ];
  const d = (over: object) => ({ id: 1, runId: "R1", kind: "accept" as const, picks: null, what: "", state: "pending" as const, deadline: 0, ...over });

  it("leaves what isn't decided and draws what is accepted", () => {
    const partial = decidedOps("R1", ops, [d({ kind: "accept", picks: [{ id: "1:1", paths: ["opacity"] }] }), d({ id: 2, kind: "reject", picks: [{ id: "1:2" }] })]);
    expect(partial.accepted).toEqual([ops[0]]);
    expect(partial.rest).toEqual([ops[1]]);
    expect(decidedOps("R1", ops, [d({ kind: "reject" })])).toEqual({ rest: [], accepted: [] });
    expect(decidedOps("R1", ops, [d({ runId: "R2" })]).rest).toBe(ops);
  });

  it("a run with nothing left is settled: it leaves the review surfaces", () => {
    const run = { info: { runId: "R1" }, ops } as never;
    const st = decidedState(new Map([["R1", run]]), [d({ kind: "accept" })]);
    expect([...st.settled]).toEqual(["R1"]);
    expect(st.accepted).toEqual(ops);
    expect(st.rest(run)).toEqual([]);
  });

  it("shows refreshed geometry on full acceptance without putting it in a partial pick", () => {
    const layout: Op[] = [{ op: "set", id: "1:1", path: "size", value: { w: 120, h: 24 } }];
    const run = { info: { runId: "R1" }, ops, layout } as never;
    const runs = new Map([["R1", run]]);
    expect(decidedState(runs, [d({})]).accepted).toEqual([...ops, ...layout]);
    const partial = decidedState(runs, [d({ picks: [{ id: "1:1" }] })]);
    expect(partial.accepted).toEqual(ops.slice(0, 2));
    expect(partial.rest(run)).toEqual(ops.slice(2));
  });
});
