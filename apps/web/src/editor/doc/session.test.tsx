import { UNCONFIRMED, type Document, type Node, type ServerMessage, type SocketLike, type Transaction } from "@vangogh/engine";
import { act, render } from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { commitPending, commitPendingOnLeave, decide, resetDecisions } from "../review/decisions";
import { FileSession } from "./session";

class FakeSocket implements SocketLike {
  static all: FakeSocket[] = [];
  readyState = 0;
  sent: Record<string, unknown>[] = [];
  onopen: SocketLike["onopen"] = null;
  onmessage: SocketLike["onmessage"] = null;
  onclose: SocketLike["onclose"] = null;
  onerror: SocketLike["onerror"] = null;
  constructor(readonly url: string) {
    FakeSocket.all.push(this);
  }
  send(data: string) {
    this.sent.push(JSON.parse(data));
  }
  close() {
    this.readyState = 3;
    this.onclose?.({});
  }
  open() {
    this.readyState = 1;
    this.onopen?.({});
  }
  push(m: ServerMessage) {
    this.onmessage?.({ data: JSON.stringify(m) });
  }
}

const node = (id: string, kind: Node["kind"], parent: string | null, extra: Partial<Node> = {}): Node => ({
  id, kind, parent, index: "a", name: id, visible: true, locked: false, transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 },
  size: { w: 10, h: 10 }, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false, ...extra,
});

const DOC: Document = {
  format: "vangogh/0",
  nodes: {
    "0:0": node("0:0", "document", null),
    "0:1": node("0:1", "page", "0:0", { page: { background: { r: 0, g: 0, b: 0, a: 1 } } }),
    "1:1": node("1:1", "rectangle", "0:1"),
    "1:2": node("1:2", "rectangle", "0:1", { index: "b" }),
  },
};

const tx = (ops: Transaction["ops"]): Transaction => ({ id: "t", ops, actor: { type: "system" }, label: "x", origin: { type: "user" }, timestamp: 0 } as unknown as Transaction);

function connect() {
  FakeSocket.all = [];
  const s = new FileSession("F1", { createSocket: (url) => new FakeSocket(url) });
  s.start();
  const sock = FakeSocket.all[0]!;
  sock.open();
  sock.push({ type: "welcome", sessionId: 7, version: 3, document: DOC, canUndo: false, canRedo: false, runs: [], drafts: [] });
  return { s, sock };
}

afterEach(() => vi.useRealTimers());

describe("FileSession", () => {
  it("reopens a mirror first loaded read-only before accepting edits", () => {
    FakeSocket.all = [];
    const s = new FileSession("F1", { createSocket: (url) => new FakeSocket(url) });
    s.setWriteIssue("Read-only project");
    s.start();
    const socket = FakeSocket.all[0]!;
    socket.open();
    socket.push({ type: "welcome", sessionId: 7, version: 3, document: DOC, canUndo: false, canRedo: false, runs: [], drafts: [] });
    expect(s.getSnapshot().status).toBe("open");
    s.setWriteIssue(null);
    expect(socket.readyState).toBe(3);
    expect(FakeSocket.all).toHaveLength(2);
    expect(s.getSnapshot().status).not.toBe("open");
    s.stop();
  });

  it("retains the open document and cancellation while write access is unavailable", async () => {
    const { s, sock } = connect();
    const before = s.getSnapshot().doc;
    s.setWriteIssue("This file is read-only");
    await expect(s.exec("node.rename")).rejects.toMatchObject({ code: "read_only" });
    await expect(s.aiRun({ prompt: "test", scope: [] })).rejects.toMatchObject({ code: "read_only" });
    await expect(s.aiReject("R1")).rejects.toMatchObject({ code: "read_only" });
    await expect(s.aiAccept("R1")).rejects.toMatchObject({ code: "read_only" });
    expect(s.beaconDecision("R1", "accept")).toBe(false);
    expect(sock.sent).toHaveLength(0);
    const cancel = s.aiCancel("R1");
    expect(sock.sent[0]).toMatchObject({ type: "ai.cancel", runId: "R1" });
    sock.push({ type: "ack", clientSeq: 1, txId: null, select: null });
    await cancel;
    s.setWriteIssue(null);
    expect(s.getSnapshot().doc).toBe(before);
    const rename = s.exec("node.rename", { id: "1:1", name: "Renamed" });
    expect(sock.sent).toHaveLength(2);
    sock.push({ type: "ack", clientSeq: 2, txId: "t", select: null });
    await rename;
    s.stop();
  });

  it("preserves a journal issue until a guarded save is confirmed for this file", async () => {
    const { s, sock } = connect();
    const before = s.getSnapshot().doc;
    const journalIssue = "Keep the design open and save a local copy.";
    sock.push({ type: "disk.conflict", revision: null, journalIssue });
    expect(s.getSnapshot()).toMatchObject({ writeIssue: journalIssue, doc: before });
    s.setWriteIssue("Read-only folder");
    await expect(s.retrySave()).rejects.toMatchObject({ code: "read_only" });
    s.setWriteIssue(null);
    expect(s.getSnapshot().writeIssue).toBe(journalIssue);
    await expect(s.exec("node.rename")).rejects.toMatchObject({ code: "read_only" });
    const failed = s.retrySave();
    expect(sock.sent).toEqual([{ type: "disk.retry", clientSeq: 1 }]);
    sock.push({ type: "reject", clientSeq: 1, error: { code: "journal_changed", message: journalIssue } });
    await expect(failed).rejects.toMatchObject({ code: "journal_changed", message: journalIssue });
    expect(s.getSnapshot().writeIssue).toBe(journalIssue);
    expect(s.getSnapshot().doc).toBe(before);

    sock.push({ type: "welcome", sessionId: 8, version: 3, document: DOC, canUndo: false, canRedo: false, runs: [], drafts: [], journalIssue });
    expect(s.getSnapshot().writeIssue).toBe(journalIssue);
    s.setWriteIssue(null);
    expect(FakeSocket.all).toHaveLength(1);
    const retry = s.retrySave();
    sock.push({ type: "disk.conflict", revision: null });
    sock.push({ type: "ack", clientSeq: 2, txId: null, select: null });
    await retry;
    expect(s.getSnapshot().writeIssue).toBeNull();
    s.stop();
  });

  it("keeps an external revision visible until the server confirms reconciliation", async () => {
    const { s, sock } = connect();
    sock.push({ type: "disk.conflict", revision: "abc" });
    const pending = s.keepBoth("abc");
    expect(sock.sent[0]).toEqual({ type: "disk.keepBoth", clientSeq: 1, revision: "abc" });
    expect(s.getSnapshot().diskConflict).toBe("abc");
    sock.push({ type: "disk.conflict", revision: null });
    sock.push({ type: "ack", clientSeq: 1, txId: null, select: null });
    await pending;
    expect(s.getSnapshot().diskConflict).toBeNull();
    sock.push({ type: "welcome", sessionId: 8, version: 3, document: DOC, canUndo: false, canRedo: false, runs: [], drafts: [], diskConflict: "missing" });
    expect(s.getSnapshot().diskConflict).toBe("missing");
  });

  it("whenIdle waits for this client's commands in flight", async () => {
    const { s, sock } = connect();
    await expect(s.whenIdle()).resolves.toBeUndefined();
    const p = s.exec("node.setOpacity", { ids: ["1:1"], opacity: 0.5 });
    let idle = false;
    void s.whenIdle().then(() => (idle = true));
    await Promise.resolve();
    expect(idle).toBe(false);
    sock.push({ type: "applied", version: 4, session: 7, tx: tx([{ op: "set", id: "1:1", path: "opacity", value: 0.5 }]) });
    sock.push({ type: "ack", clientSeq: 1, txId: "t", select: null, canUndo: true, canRedo: false });
    await p;
    await Promise.resolve();
    expect(idle).toBe(true);
  });

  it("settle() sends the waiting decision and resolves once every request is answered (M6)", async () => {
    const { s, sock } = connect();
    void s.exec("node.setOpacity", { ids: ["1:1"], opacity: 0.5 });
    decide(s, { runId: "R1", kind: "accept", what: "the suggestion" }); // in its commit window
    let settled = false;
    void s.settle().then(() => (settled = true));
    // The edit was sent first (an edit sends a waiting decision before itself; none waited then),
    // then the decision, at once rather than at the end of its window.
    expect(sock.sent.map((m) => m.type)).toEqual(["exec", "ai.accept"]);
    sock.push({ type: "ack", clientSeq: 1, txId: "t", select: null, canUndo: true, canRedo: false });
    await Promise.resolve();
    expect(settled).toBe(false); // the decision isn't answered yet
    sock.push({ type: "ack", clientSeq: 2, txId: "t2", select: null, canUndo: true, canRedo: false });
    await vi.waitFor(() => expect(settled).toBe(true));
    resetDecisions();
  });

  it("stop() lets requests in flight get their answers before it closes the socket", async () => {
    const { s, sock } = connect();
    const p = s.aiAccept("R1"); // e.g. a decision sent as the file closes
    s.stop();
    expect(sock.readyState).toBe(1); // still open: the answer is on its way
    sock.push({ type: "ack", clientSeq: 1, txId: "t", select: null, canUndo: true, canRedo: false });
    await expect(p).resolves.toMatchObject({ txId: "t" });
    await Promise.resolve();
    expect(sock.readyState).toBe(3);
    // A reject (or a stop) sent as the file closes waits for its answer too (M4).
    const rejecting = connect();
    const r = rejecting.s.aiReject("R2");
    rejecting.s.stop();
    expect(rejecting.sock.readyState).toBe(1);
    rejecting.sock.push({ type: "ack", clientSeq: 1, txId: "t", select: null, canUndo: false, canRedo: false });
    await expect(r).resolves.toBeUndefined();
    await Promise.resolve();
    expect(rejecting.sock.readyState).toBe(3);
    // Nothing in flight: it closes at once; no answer: it closes after the grace period.
    const idle = connect();
    idle.s.stop();
    expect(idle.sock.readyState).toBe(3);
    vi.useFakeTimers();
    const stuck = connect();
    void stuck.s.exec("node.setOpacity", { ids: ["1:1"], opacity: 0.5 }).catch(() => {});
    stuck.s.stop();
    vi.advanceTimersByTime(5000);
    expect(stuck.sock.readyState).toBe(3);
  });

  it("connects to the file's sync URL and exposes an immutable snapshot", () => {
    const { s, sock } = connect();
    expect(sock.url).toBe("/api/files/F1/sync");
    const snap = s.getSnapshot();
    expect(snap).toMatchObject({ status: "open", canUndo: false, retries: 0 });
    expect(s.getActivity().pending).toBe(0);
    expect(snap.doc?.get("1:1")).toBeDefined();
    expect(s.getSnapshot()).toBe(snap); // stable until something changes
  });

  it("bumps the version per applied transaction and keeps untouched nodes by reference", () => {
    const { s, sock } = connect();
    const before = s.getSnapshot();
    const untouched = before.doc!.get("1:2");
    sock.push({ type: "applied", version: 4, session: 9, tx: tx([{ op: "set", id: "1:1", path: "opacity", value: 0.5 }]) });
    const after = s.getSnapshot();
    expect(after).not.toBe(before);
    expect(after.version).toBe(before.version + 1);
    expect(after.doc!.get("1:1")!.opacity).toBe(0.5);
    expect(after.doc!.get("1:2")).toBe(untouched);
  });

  it("tracks in-flight commands and history flags", async () => {
    const { s, sock } = connect();
    const p = s.exec("node.setOpacity", { ids: ["1:1"], opacity: 0.2 });
    expect(s.getActivity().pending).toBe(1);
    expect(sock.sent[0]).toMatchObject({ type: "exec", command: "node.setOpacity" });
    sock.push({ type: "applied", version: 4, session: 7, tx: tx([{ op: "set", id: "1:1", path: "opacity", value: 0.2 }]) });
    sock.push({ type: "ack", clientSeq: 1, txId: "T", select: null, canUndo: true, canRedo: false });
    await p;
    expect(s.getActivity().pending).toBe(0);
    expect(s.getSnapshot()).toMatchObject({ canUndo: true });
  });

  it("does not notify when nothing observable changed", () => {
    const { s, sock } = connect();
    const listener = vi.fn();
    s.subscribe(listener);
    sock.push({ type: "pong" });
    sock.push({ type: "ack", clientSeq: 99, txId: "x", select: null, canUndo: false, canRedo: false });
    expect(listener).not.toHaveBeenCalled();
  });

  it("reports reconnecting with a retry count, and restarts on demand", () => {
    vi.useFakeTimers();
    const { s, sock } = connect();
    sock.close();
    expect(s.getSnapshot().status).toBe("reconnecting");
    vi.advanceTimersByTime(500);
    expect(FakeSocket.all).toHaveLength(2);
    expect(s.getSnapshot().retries).toBe(1);
    FakeSocket.all[1]!.close();
    vi.advanceTimersByTime(1000);
    expect(s.getSnapshot().retries).toBe(2);

    s.restart();
    const fresh = FakeSocket.all.at(-1)!;
    expect(fresh.url).toBe(sock.url + "?resume=7");
    expect(FakeSocket.all.at(-2)?.readyState).toBe(3);
    fresh.open();
    fresh.push({ type: "welcome", sessionId: 8, version: 9, document: DOC, canUndo: false, canRedo: false, runs: [], drafts: [] });
    expect(s.getSnapshot()).toMatchObject({ status: "open", retries: 0 });
    s.stop();
  });

  it("Retry keeps edits pending until the welcome, resumes undo and never replays a lost ack", async () => {
    vi.useFakeTimers();
    const { s, sock } = connect();
    const pending = s.exec("node.rename", { id: "1:1", name: "Paid" });
    sock.close();
    s.restart();
    expect(s.getActivity().pending).toBe(1);
    const resumed = FakeSocket.all.at(-1)!;
    expect(resumed.url).toBe(sock.url + "?resume=7");
    resumed.open();
    resumed.push({ type: "welcome", sessionId: 7, version: 4, document: DOC, canUndo: true, canRedo: false, runs: [], drafts: [] });
    await expect(pending).rejects.toMatchObject({ code: UNCONFIRMED });
    await s.whenIdle();
    vi.advanceTimersByTime(20000);
    expect(FakeSocket.all).toHaveLength(2);
    expect(resumed.sent).toEqual([]);
    expect(s.getSnapshot().canUndo).toBe(true);
    // A restarted server can give the tab a fresh editing session.
    resumed.close();
    s.restart();
    const fresh = FakeSocket.all.at(-1)!;
    fresh.open();
    fresh.push({ type: "welcome", sessionId: 15, version: 5, document: DOC, canUndo: false, canRedo: false, runs: [], drafts: [] });
    expect(s.sessionId).toBe(15);
    expect(s.getSnapshot().canUndo).toBe(false);
    fresh.close();
    s.restart();
    expect(FakeSocket.all.at(-1)?.url).toBe(sock.url + "?resume=15");
    s.stop();
  });

  it("an old client's rejection cannot settle commands in a restored file", async () => {
    const { s, sock } = connect();
    const old = s.exec("node.rename");
    sock.push({ type: "closed", reason: "trashed" });
    s.restart();
    const fresh = FakeSocket.all.at(-1)!;
    expect(fresh.url).toBe(sock.url);
    fresh.open();
    fresh.push({ type: "welcome", sessionId: 8, version: 0, document: DOC, canUndo: false, canRedo: false, runs: [], drafts: [] });
    const latest = s.exec("node.rename");
    await expect(old).rejects.toMatchObject({ code: "session_ended" });
    expect(s.getActivity().pending).toBe(1);
    fresh.push({ type: "ack", clientSeq: 1, txId: "t", select: null });
    await latest;
    expect(s.getActivity().pending).toBe(0);
    s.stop();
  });

  it("stop followed by start cannot leak a pending command into the replacement client", async () => {
    const { s, sock } = connect();
    const prior = s.exec("node.rename");
    s.stop();
    s.start();
    const fresh = FakeSocket.all.at(-1)!;
    fresh.open();
    fresh.push({ type: "welcome", sessionId: 8, version: 4, document: DOC, canUndo: false, canRedo: false, runs: [], drafts: [] });
    const latest = s.exec("node.rename");
    sock.push({ type: "ack", clientSeq: 1, txId: "old", select: null });
    await prior;
    expect(s.getActivity().pending).toBe(1);
    fresh.push({ type: "ack", clientSeq: 1, txId: "new", select: null });
    await latest;
    expect(s.getActivity().pending).toBe(0);
    s.stop();
  });

  it("a trashed file ends the session without reconnecting; restart (after Restore) connects again (H1 S5)", () => {
    vi.useFakeTimers();
    const { s, sock } = connect();
    sock.push({ type: "closed", reason: "trashed" });
    sock.close();
    expect(s.getSnapshot()).toMatchObject({ status: "closed", closeReason: "trashed" });
    vi.advanceTimersByTime(60_000);
    expect(FakeSocket.all).toHaveLength(1);

    s.restart();
    expect(s.getSnapshot().closeReason).toBeNull();
    const fresh = FakeSocket.all.at(-1)!;
    fresh.open();
    fresh.push({ type: "welcome", sessionId: 8, version: 9, document: DOC, canUndo: false, canRedo: false, runs: [], drafts: [] });
    expect(s.getSnapshot()).toMatchObject({ status: "open", closeReason: null });
    s.stop();
  });

  it("closed right after welcome (opening a file as it's trashed) is terminal too", () => {
    vi.useFakeTimers();
    FakeSocket.all = [];
    const s = new FileSession("F1", { createSocket: (url) => new FakeSocket(url) });
    s.start();
    const sock = FakeSocket.all[0]!;
    sock.open();
    sock.push({ type: "welcome", sessionId: 7, version: 3, document: DOC, canUndo: false, canRedo: false, runs: [], drafts: [] });
    sock.push({ type: "closed", reason: "trashed" });
    sock.close();
    expect(s.getSnapshot()).toMatchObject({ status: "closed", closeReason: "trashed" });
    vi.advanceTimersByTime(60_000);
    expect(FakeSocket.all).toHaveLength(1);
    s.stop();
  });
});

describe("useDoc", () => {
  it("opens one socket after StrictMode replay and none for a discarded mount", async () => {
    FakeSocket.all = [];
    vi.stubGlobal("WebSocket", FakeSocket);
    const { useFileSync } = await import("./useFileSync");
    const { beginUndoGroup, undoGroupOpen } = await import("./undoGroups");
    function Host() {
      useFileSync("F2");
      return null;
    }
    const live = render(<StrictMode><Host /></StrictMode>);
    await act(async () => {});
    expect(FakeSocket.all).toHaveLength(1);
    beginUndoGroup("replace");
    live.unmount();
    expect(undoGroupOpen()).toBe(false);
    expect(FakeSocket.all[0]?.readyState).toBe(3);
    const discarded = render(<Host />);
    discarded.unmount();
    await act(async () => {});
    expect(FakeSocket.all).toHaveLength(1);
    vi.unstubAllGlobals();
  });

  it("re-renders a component only when its selected value changes", async () => {
    FakeSocket.all = [];
    vi.stubGlobal("WebSocket", FakeSocket);
    const { useDoc, useFileSync, activeSession } = await import("./useFileSync");
    const renders = { a: 0, b: 0 };
    function Name({ id }: { id: string }) {
      renders[id === "1:1" ? "a" : "b"] += 1;
      return <span>{useDoc((s) => s.doc?.get(id)?.name)}</span>;
    }
    function Host() {
      useFileSync("F2");
      return (
        <>
          <Name id="1:1" />
          <Name id="1:2" />
        </>
      );
    }
    const view = render(<Host />);
    await act(async () => {});
    expect(FakeSocket.all).toHaveLength(1);
    const sock = FakeSocket.all.at(-1)!;
    expect(sock.url).toMatch(/^ws:\/\/.+\/api\/files\/F2\/sync$/);
    act(() => {
      sock.open();
      sock.push({ type: "welcome", sessionId: 1, version: 0, document: DOC, canUndo: false, canRedo: false, runs: [], drafts: [] });
    });
    expect(view.container.textContent).toBe("1:11:2");
    const before = { ...renders };

    act(() => sock.push({ type: "applied", version: 1, session: 2, tx: tx([{ op: "set", id: "1:1", path: "name", value: "Renamed" }]) }));
    expect(view.container.textContent).toBe("Renamed1:2");
    expect(renders.a).toBe(before.a + 1);
    expect(renders.b).toBe(before.b); // its node didn't change

    act(() => sock.push({ type: "ack", clientSeq: 5, txId: "x", select: null, canUndo: true, canRedo: false }));
    expect(renders).toEqual({ a: before.a + 1, b: before.b }); // history flags aren't selected here

    view.unmount();
    expect(activeSession()).toBeNull();
    expect(sock.readyState).toBe(3);
    vi.unstubAllGlobals();
  });
});

const runInfo = (over: Record<string, unknown> = {}) => ({
  runId: "R1", prompt: "Make it pop", scope: ["1:1"], requestedBy: 7, status: "running", summary: null, error: null,
  sessionId: "S1", session: null, model: "sonnet", usage: { inputTokens: 0, outputTokens: 0 }, stepCount: 0,
  createdAt: "2026-10-08T00:00:00Z", finishedAt: null, ...over,
}) as never;

describe("FileSession AI", () => {
  it("exposes runs as activity state (not the document snapshot) and forwards AI requests", async () => {
    const { s, sock } = connect();
    expect(s.getActivity().runs.size).toBe(0);
    const request = { prompt: "Make it pop", nextDirection: "Make it subtle", scope: ["1:1"], sessionId: "S1", model: "opus", effort: "high" };
    const started = s.aiRun({ ...request, mode: "suggest" });
    expect(sock.sent[0]).toEqual({ type: "ai.run", clientSeq: 1, ...request, mode: "suggest" });
    const before = s.getActivity();
    const doc = s.getSnapshot();
    sock.push({ type: "ai.run", run: runInfo() });
    sock.push({ type: "ai.started", clientSeq: 1, runId: "R1", sessionId: "S1" });
    await expect(started).resolves.toEqual({ runId: "R1", sessionId: "S1" });
    const after = s.getActivity();
    expect(after).not.toBe(before);
    expect(after.runs.get("R1")?.info.status).toBe("running");
    // Streamed text and run changes don't touch the document store (H1 W13: every document
    // selector used to run per text delta).
    let docNotified = 0;
    const off = s.subscribe(() => (docNotified += 1));
    sock.push({ type: "ai.event", runId: "R1", event: { kind: "text", text: "Working" } });
    expect(s.getSnapshot()).toBe(doc);
    expect(docNotified).toBe(0);
    off();

    sock.push({ type: "ai.draft", runId: "R1", ops: [{ op: "set", id: "1:1", path: "opacity", value: 0.5 }] });
    expect(s.getActivity().runs.get("R1")?.ops).toHaveLength(1);
    // The draft is a suggestion: the document itself is untouched.
    expect(s.getSnapshot().doc!.get("1:1")!.opacity).toBe(1);

    // Accept counts as an in-flight change (the "Saving…" indicator).
    const accepted = s.aiAccept("R1");
    expect(s.getActivity().pending).toBe(1);
    sock.push({ type: "ack", clientSeq: 2, txId: "T", select: null, canUndo: true, canRedo: false });
    await accepted;
    expect(s.getActivity().pending).toBe(0);
    expect(s.getSnapshot()).toMatchObject({ canUndo: true });
  });
});

describe("dependent review decisions", () => {
  afterEach(resetDecisions);

  function pendingPair() {
    vi.useFakeTimers();
    const { s, sock } = connect();
    decide(s, { runId: "R1", kind: "reject", picks: [{ id: "1:1" }], what: "one layer" });
    decide(s, { runId: "R1", kind: "accept", what: "the rest" });
    const ack = async (clientSeq: number) => {
      sock.push({ type: "ack", clientSeq, txId: null, select: null });
      await vi.advanceTimersByTimeAsync(0);
    };
    return { s, sock, ack, messages: () => sock.sent.map((m) => m.type) };
  }

  it("drains the remainder on the original socket after leaving the file", async () => {
    const { s, sock, ack, messages } = pendingPair();
    const idle = s.settle();
    s.stop();
    expect(messages()).toEqual(["ai.reject"]);
    await ack(1);
    expect(messages()).toEqual(["ai.reject", "ai.accept"]);
    expect(sock.readyState).toBe(1);
    await ack(2);
    await idle;
    expect(sock.readyState).toBe(3);
  });

  it("holds a manual edit and REST barrier behind the remainder", async () => {
    const { s, ack, messages } = pendingPair();
    const edit = s.exec("node.rename", { id: "1:2", name: "Mine" });
    const ready = vi.fn();
    void s.settle().then(ready);
    expect(messages()).toEqual(["ai.reject"]);
    await ack(1);
    expect(messages()).toEqual(["ai.reject", "ai.accept"]);
    expect(ready).not.toHaveBeenCalled();
    await ack(2);
    expect(messages()).toEqual(["ai.reject", "ai.accept", "exec"]);
    expect(ready).not.toHaveBeenCalled();
    await ack(3);
    await edit;
    expect(ready).toHaveBeenCalledOnce();
    s.stop();
  });

  it("starts on the decided document without holding an urgent cancellation", async () => {
    const { s, sock, ack, messages } = pendingPair();
    commitPending();
    const started = s.aiRun({ prompt: "Review this checkout" });
    const stop = s.aiCancel("older");
    expect(messages()).toEqual(["ai.reject", "ai.cancel"]);
    await ack(2);
    await stop;
    await ack(1);
    expect(messages()).toEqual(["ai.reject", "ai.cancel", "ai.accept"]);
    await ack(3);
    expect(messages()).toEqual(["ai.reject", "ai.cancel", "ai.accept", "ai.run"]);
    sock.push({ type: "ai.started", clientSeq: 4, runId: "R2", sessionId: "S1" });
    await expect(started).resolves.toEqual({ runId: "R2", sessionId: "S1" });
    s.stop();
  });

  it.each([1, 2])("does not start after dependent decision %i fails", async (clientSeq) => {
    const { s, sock, messages, ack } = pendingPair();
    commitPending();
    const outcome = s.aiRun({ prompt: "Review this checkout" }).catch((e: Error) => e);
    if (clientSeq === 2) await ack(1);
    sock.push({ type: "reject", clientSeq, error: { code: "conflict", message: "stale" } });
    await vi.advanceTimersByTimeAsync(0);
    expect(messages()).not.toContain("ai.run");
    expect(await outcome).toMatchObject({ message: expect.stringMatching(/review/i) });
    expect(s.getActivity().pending).toBe(0);
    s.stop();
  });

  it("drains pagehide choices in order or cancels the entire chain on failure", async () => {
    vi.useFakeTimers();
    for (const stale of [false, true]) {
      const { s, sock } = connect();
      const beacon = vi.spyOn(s, "beaconDecision");
      for (const id of ["1:1", "1:2"]) {
        decide(s, { runId: "R1", kind: "reject", picks: [{ id }], what: "one layer" });
      }
      decide(s, { runId: "R1", kind: "accept", what: "the rest" });
      commitPendingOnLeave();
      s.stop();
      expect(s.getActivity().pending).toBe(3);
      expect(beacon).not.toHaveBeenCalled();
      if (stale) {
        sock.push({ type: "reject", clientSeq: 1, error: { code: "conflict", message: "stale" } });
        await vi.advanceTimersByTimeAsync(0);
        expect(sock.sent.map(m => m.type)).toEqual(["ai.reject"]);
        expect(beacon).not.toHaveBeenCalled();
      } else {
        for (const clientSeq of [1, 2, 3]) {
          expect(sock.sent).toHaveLength(clientSeq);
          sock.push({ type: "ack", clientSeq, txId: null, select: null });
          await vi.advanceTimersByTimeAsync(0);
        }
        expect(sock.sent.map(m => m.type)).toEqual(["ai.reject", "ai.reject", "ai.accept"]);
      }
      expect(s.getActivity().pending).toBe(0);
      expect(sock.readyState).toBe(3);
    }
  });

  it("does not accept the rejected choice when the first decision fails", async () => {
    const { s, sock, messages } = pendingPair();
    const idle = s.settle();
    sock.push({ type: "reject", clientSeq: 1, error: { code: "conflict", message: "stale" } });
    await vi.advanceTimersByTimeAsync(0);
    expect(messages()).toEqual(["ai.reject"]);
    expect(s.getActivity().pending).toBe(0);
    await idle;
    s.stop();
  });
});
