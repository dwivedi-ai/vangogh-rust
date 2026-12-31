import { describe, expect, it, vi } from "vitest";
import { DocMirror, compareNodeIds } from "./doc";
import type { Document, Node, Op, RunInfo, ServerMessage, Transaction } from "./generated";
import { addedRoots, pickOps, previewDraft } from "./draft";
import { type SocketLike, SESSION_ENDED, SyncClient, SyncError, UNCONFIRMED } from "./sync";

function node(id: string, kind: Node["kind"], parent: string | null, index: string, extra: Partial<Node> = {}): Node {
  return {
    id,
    kind,
    parent,
    index,
    name: id,
    visible: true,
    locked: false,
    transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 },
    size: { w: 10, h: 10 },
    opacity: 1,
    fills: [],
    strokes: [],
    strokeWeight: 0,
    cornerRadius: 0,
    clipsContent: false,
    ...extra,
  };
}

function baseDoc(): Document {
  return {
    format: "vangogh/0",
    nodes: {
      "0:0": node("0:0", "document", null, "V"),
      "0:1": node("0:1", "page", "0:0", "V", { page: { background: { r: 0.1, g: 0.1, b: 0.1, a: 1 } } }),
    },
  };
}

const tx = (ops: Transaction["ops"]): Transaction => ({
  id: "t",
  ops,
  actor: { type: "system" },
  label: "x",
  origin: "local",
  timestamp: 0,
});

describe("DocMirror", () => {
  it("keeps large preview, commit and rollback consistent across moves and subtree deletion", () => {
    const live = new DocMirror(baseDoc());
    const ops: Op[] = Array.from({ length: 2000 }, (_, i) => ({
      op: "create", node: node(`1:${i}`, "frame", "0:1", "M"),
    }));
    ops.push(
      { op: "move", id: "1:7", parent: "1:5", index: "A" },
      { op: "set", id: "1:9", path: "index", value: "A" },
      { op: "delete", id: "1:5" },
    );
    const preview = previewDraft(live, ops);
    expect(preview.doc.children("0:1")).toHaveLength(1998);
    expect(preview.doc.children("0:1")[0]).toBe("1:9");
    expect(preview.doc.get("1:7")).toBeUndefined();
    expect(live.children("0:1")).toEqual([]);
    expect(() => live.apply(tx([...ops, ops[0]!]))).toThrow();
    expect(live.toDocument()).toEqual(baseDoc());
    live.apply(tx(ops));
    expect(live.children("0:1")).toEqual(preview.doc.children("0:1"));
    expect(live.toDocument()).toEqual(preview.doc.toDocument());
  });

  it("orders ids numerically like Rust", () => {
    expect(compareNodeIds("1:9", "1:10")).toBeLessThan(0);
    expect(compareNodeIds("2:0", "10:0")).toBeLessThan(0);
  });

  it("applies create / set / move / delete and keeps identities stable", () => {
    const m = new DocMirror(baseDoc());
    const page = m.get("0:1");
    m.apply(
      tx([
        { op: "create", node: node("1:1", "frame", "0:1", "V", { transform: { a: 1, b: 0, c: 0, d: 1, e: 100, f: 50 } }) },
        { op: "create", node: node("1:2", "rectangle", "0:1", "W") },
        { op: "create", node: node("1:10", "rectangle", "0:1", "W") },
      ]),
    );
    expect(m.children("0:1")).toEqual(["1:1", "1:2", "1:10"]);
    expect(m.isScreen("1:1")).toBe(true);
    expect(m.get("0:1")).toBe(page); // untouched node keeps identity

    const before = m.get("1:2");
    const changes = m.apply(
      tx([
        { op: "set", id: "1:2", path: "size.w", value: 42 },
        { op: "move", id: "1:2", parent: "1:1", index: "V" },
      ]),
    );
    expect(m.get("1:2")).not.toBe(before);
    expect(m.get("1:2")?.size).toEqual({ w: 42, h: 10 });
    expect(m.get("1:2")?.parent).toBe("1:1");
    expect(changes.reparented.sort()).toEqual(["0:1", "1:1"]);
    expect(m.version).toBe(2);

    m.apply(tx([{ op: "delete", id: "1:1" }]));
    expect(m.get("1:2")).toBeUndefined();
    expect(m.children("0:1")).toEqual(["1:10"]);
    expect(Object.keys(m.toDocument().nodes)).toEqual(["0:0", "0:1", "1:10"]);
  });

  it("throws on ops that do not fit, so the client can resync", () => {
    const m = new DocMirror(baseDoc());
    expect(() => m.apply(tx([{ op: "delete", id: "9:9" }]))).toThrow();
  });

  it("applies a transaction all or nothing (H1 W20)", () => {
    const m = new DocMirror(baseDoc());
    m.apply(tx([{ op: "create", node: node("1:1", "rectangle", "0:1", "V") }]));
    const before = { doc: m.toDocument(), kids: m.children("0:1"), rect: m.get("1:1"), version: m.version };
    const failing = tx([
      { op: "set", id: "1:1", path: "size.w", value: 99 },
      { op: "create", node: node("1:2", "frame", "0:1", "W") },
      { op: "move", id: "1:1", parent: "1:2", index: "V" },
      { op: "delete", id: "1:2" },
      { op: "delete", id: "9:9" }, // doesn't fit
    ]);
    expect(() => m.apply(failing)).toThrow();
    // Was: the first four ops stayed applied, at the old version.
    expect(m.toDocument()).toEqual(before.doc);
    expect(m.children("0:1")).toBe(before.kids);
    expect(m.children("1:2")).toEqual([]);
    expect(m.get("1:1")).toBe(before.rect);
    expect(m.version).toBe(before.version);
  });

  it("drops fields set to null, as a fresh welcome would omit them (H1 W20)", () => {
    const m = new DocMirror(baseDoc());
    const shadow = { type: "dropShadow" as const, color: { r: 0, g: 0, b: 0, a: 1 }, x: 0, y: 1, blur: 2, spread: 0, visible: true };
    m.apply(tx([{ op: "create", node: node("1:1", "rectangle", "0:1", "V", { effects: [shadow] }) }]));
    m.apply(tx([{ op: "set", id: "1:1", path: "effects", value: null }]));
    expect("effects" in m.get("1:1")!).toBe(false);
    m.apply(tx([{ op: "set", id: "0:1", path: "page.background", value: null }]));
    expect(m.get("0:1")!.page).toEqual({});
  });
});

class FakeSocket implements SocketLike {
  static all: FakeSocket[] = [];
  readyState = 0;
  sent: unknown[] = [];
  onopen: SocketLike["onopen"] = null;
  onmessage: SocketLike["onmessage"] = null;
  onclose: SocketLike["onclose"] = null;
  onerror: SocketLike["onerror"] = null;
  constructor() {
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

describe("SyncClient", () => {
  it("connects, executes, applies, acks, rejects and resyncs on gaps", async () => {
    vi.useFakeTimers();
    FakeSocket.all = [];
    const c = new SyncClient({ url: "ws://x/api/files/f/sync", createSocket: () => new FakeSocket() });
    const events: string[] = [];
    c.subscribe((e) => events.push(e.type === "status" ? `status:${e.status}` : e.type));
    await expect(c.exec("frame.create")).rejects.toMatchObject({ code: "disconnected" });

    const s = FakeSocket.all[0]!;
    s.open();
    s.push({ type: "welcome", sessionId: 3, version: 0, document: baseDoc(), canUndo: false, canRedo: false, runs: [], drafts: [] });
    expect(c.status).toBe("open");

    const p = c.exec("shape.createRectangle", { w: 5 });
    expect(s.sent[0]).toEqual({ type: "exec", clientSeq: 1, command: "shape.createRectangle", args: { w: 5 } });
    s.push({ type: "applied", version: 1, session: 3, tx: { ...tx([{ op: "create", node: node("3:1", "rectangle", "0:1", "V") }]), id: "T1" } });
    s.push({ type: "ack", clientSeq: 1, txId: "T1", select: ["3:1"], canUndo: true, canRedo: false });
    await expect(p).resolves.toEqual({ txId: "T1", select: ["3:1"] });
    expect(c.doc?.get("3:1")).toBeDefined();
    expect(c.canUndo).toBe(true);

    // A merge key goes to the server; a merged ack says so.
    const m = c.exec("node.translate", { ids: ["3:1"], dx: 1, dy: 0 }, { mergeKey: "nudge" });
    expect(s.sent[1]).toEqual({ type: "exec", clientSeq: 2, command: "node.translate", args: { ids: ["3:1"], dx: 1, dy: 0 }, mergeKey: "nudge" });
    s.push({ type: "applied", version: 2, session: 3, tx: { ...tx([]), id: "T2" } });
    s.push({ type: "ack", clientSeq: 2, txId: "T2", select: null, canUndo: true, canRedo: false, merged: true });
    await expect(m).resolves.toEqual({ txId: "T2", select: null, merged: true });

    const bad = c.undo();
    s.push({ type: "reject", clientSeq: 3, error: { code: "conflict", message: "nope" } });
    await expect(bad).rejects.toBeInstanceOf(SyncError);

    // An undo group goes to the server; discarding it is its own message.
    const g = c.exec("text.create", { characters: "" }, { undoGroup: "text:1" });
    expect(s.sent[3]).toEqual({ type: "exec", clientSeq: 4, command: "text.create", args: { characters: "" }, undoGroup: "text:1" });
    s.push({ type: "applied", version: 3, session: 3, tx: { ...tx([]), id: "T3" } });
    s.push({ type: "ack", clientSeq: 4, txId: "T3", select: null, canUndo: true, canRedo: false });
    await expect(g).resolves.toEqual({ txId: "T3", select: null });
    // The selection travels with a step; undo/redo acks give one back.
    const sx = c.exec("node.translate", { ids: ["3:1"], dx: 1, dy: 0 }, { selection: ["3:1"] });
    expect(s.sent[4]).toMatchObject({ type: "exec", clientSeq: 5, selection: ["3:1"] });
    s.push({ type: "reject", clientSeq: 5, error: { code: "conflict", message: "x" } });
    await expect(sx).rejects.toBeInstanceOf(SyncError);
    const u = c.undo(["9:9"]);
    expect(s.sent[5]).toEqual({ type: "undo", clientSeq: 6, selection: ["9:9"] });
    s.push({ type: "reject", clientSeq: 6, error: { code: "nothing_to_undo", message: "x" } });
    await expect(u).rejects.toBeInstanceOf(SyncError);
    const r = c.redo();
    s.push({ type: "applied", version: 4, session: 3, tx: { ...tx([]), id: "T5" } });
    s.push({ type: "ack", clientSeq: 7, txId: "T5", select: null, canUndo: true, canRedo: false, restoreSelection: ["3:1"] });
    await expect(r).resolves.toEqual({ txId: "T5", select: null, restoreSelection: ["3:1"] });
    const d = c.discardGroup("text:1");
    expect(s.sent[7]).toEqual({ type: "discardGroup", clientSeq: 8, group: "text:1" });
    s.push({ type: "applied", version: 5, session: 3, tx: { ...tx([]), id: "T4" } });
    s.push({ type: "ack", clientSeq: 8, txId: "T4", select: null, canUndo: false, canRedo: false });
    await expect(d).resolves.toEqual({ txId: "T4", select: null });
    expect(c.canUndo).toBe(false);

    // Version gap → socket closed → reconnect after backoff with a fresh welcome.
    s.push({ type: "applied", version: 9, session: 9, tx: tx([]) });
    expect(c.status).toBe("reconnecting");
    vi.advanceTimersByTime(500);
    const s2 = FakeSocket.all[1]!;
    s2.open();
    s2.push({ type: "welcome", sessionId: 4, version: 9, document: baseDoc(), canUndo: false, canRedo: false, runs: [], drafts: [] });
    expect(c.status).toBe("open");
    expect(c.doc?.get("3:1")).toBeUndefined();
    expect(events).toContain("status:reconnecting");

    c.close();
    expect(c.status).toBe("closed");
    vi.useRealTimers();
  });

  it("a reconnect asks for its session back, and takes the history the server reports (H1 W10)", () => {
    vi.useFakeTimers();
    FakeSocket.all = [];
    const urls: string[] = [];
    const c = new SyncClient({ url: "ws://x/api/files/f/sync", createSocket: (u) => (urls.push(u), new FakeSocket()) });
    FakeSocket.all[0]!.open();
    FakeSocket.all[0]!.push({ type: "welcome", sessionId: 3, version: 0, document: baseDoc(), canUndo: false, canRedo: false, runs: [], drafts: [] });
    FakeSocket.all[0]!.close();
    vi.advanceTimersByTime(500);
    expect(urls).toEqual(["ws://x/api/files/f/sync", "ws://x/api/files/f/sync?resume=3"]);
    FakeSocket.all[1]!.open();
    FakeSocket.all[1]!.push({ type: "welcome", sessionId: 3, version: 0, document: baseDoc(), canUndo: true, canRedo: false, runs: [], drafts: [] });
    expect([c.sessionId, c.canUndo]).toEqual([3, true]);
    c.close();
    vi.useRealTimers();
  });

  it("manual Retry retires a pending handshake and ignores late replies and close events", () => {
    vi.useFakeTimers();
    FakeSocket.all = [];
    const c = new SyncClient({ url: "ws://x/sync", createSocket: () => new FakeSocket() });
    const old = FakeSocket.all[0]!;
    old.open();
    c.retry();
    expect(old.readyState).toBe(3);
    const welcome: ServerMessage = { type: "welcome", sessionId: 4, version: 0, document: baseDoc(), canUndo: false, canRedo: false, runs: [], drafts: [] };
    const fresh = FakeSocket.all[1]!;
    fresh.open();
    fresh.push(welcome);
    old.push({ ...welcome, sessionId: 5 });
    old.close();
    c.retry(); // Already connected, no extra socket.
    expect(c.sessionId).toBe(4);
    c.close();
    c.retry(); // A stopped client cannot reconnect.
    vi.advanceTimersByTime(10000);
    expect(FakeSocket.all).toHaveLength(2);
    vi.useRealTimers();
  });

  it("a request in flight across a reconnect settles as unconfirmed after the welcome, not as a failure (H1 W10)", async () => {
    vi.useFakeTimers();
    FakeSocket.all = [];
    const c = new SyncClient({ url: "ws://x/api/files/f/sync", createSocket: () => new FakeSocket() });
    const s = FakeSocket.all[0]!;
    s.open();
    s.push({ type: "welcome", sessionId: 3, version: 0, document: baseDoc(), canUndo: false, canRedo: false, runs: [], drafts: [] });
    const move = c.exec("node.translate", { ids: ["0:1"], dx: 1, dy: 0 });
    let settled: unknown = null;
    move.catch((e: SyncError) => (settled = e.code));
    // A lagged broadcast: the client resyncs while the server has (or hasn't) committed the move.
    s.push({ type: "applied", version: 5, session: 9, tx: tx([]) });
    expect(c.status).toBe("reconnecting");
    await Promise.resolve();
    expect(settled).toBeNull(); // was: rejected at once as "disconnected" ("Couldn't move")
    vi.advanceTimersByTime(500);
    const s2 = FakeSocket.all[1]!;
    s2.open();
    s2.push({ type: "welcome", sessionId: 4, version: 5, document: baseDoc(), canUndo: false, canRedo: false, runs: [], drafts: [] });
    await expect(move).rejects.toMatchObject({ code: UNCONFIRMED });
    c.close();
    vi.useRealTimers();
  });
});

describe("SyncClient selection steps (UF2.24)", () => {
  it("sends a selection change as a step and takes the ack without an applied", async () => {
    FakeSocket.all = [];
    const c = new SyncClient({ url: "ws://x/api/files/f/sync", createSocket: () => new FakeSocket() });
    const s = FakeSocket.all[0]!;
    s.open();
    s.push({ type: "welcome", sessionId: 3, version: 0, document: baseDoc(), canUndo: false, canRedo: false, runs: [], drafts: [] });
    const sel = c.select(["0:1"], ["3:1", "3:2"]);
    expect(s.sent[0]).toEqual({ type: "select", clientSeq: 1, before: ["0:1"], selection: ["3:1", "3:2"] });
    s.push({ type: "ack", clientSeq: 1, txId: null, select: null, canUndo: true, canRedo: false });
    await expect(sel).resolves.toEqual({ txId: "", select: null });
    expect(c.canUndo).toBe(true);
    // Undoing it changes no layer: the ack comes alone, with the selection to restore.
    const u = c.undo(["3:1", "3:2"]);
    s.push({ type: "ack", clientSeq: 2, txId: null, select: null, canUndo: false, canRedo: true, restoreSelection: ["0:1"] });
    await expect(u).resolves.toEqual({ txId: "", select: null, restoreSelection: ["0:1"] });
    expect([c.canUndo, c.canRedo, c.doc?.version]).toEqual([false, true, 0]);
    c.close();
  });
});

describe("SyncClient closed by the server (H1 S5)", () => {
  it("a trashed file ends the session for good: no reconnect, requests in flight fail", async () => {
    vi.useFakeTimers();
    FakeSocket.all = [];
    const c = new SyncClient({ url: "ws://x/api/files/f/sync", createSocket: () => new FakeSocket() });
    const s = FakeSocket.all[0]!;
    s.open();
    s.push({ type: "welcome", sessionId: 3, version: 0, document: baseDoc(), canUndo: false, canRedo: false, runs: [], drafts: [] });
    const inFlight = c.exec("node.rename", { id: "0:1", name: "X" });
    s.push({ type: "closed", reason: "trashed" });
    s.close(); // the server closes the socket right after
    await expect(inFlight).rejects.toMatchObject({ code: SESSION_ENDED });
    expect(c.status).toBe("closed");
    expect(c.closeReason).toBe("trashed");
    vi.advanceTimersByTime(60_000);
    expect(FakeSocket.all).toHaveLength(1);
    await expect(c.exec("frame.create")).rejects.toMatchObject({ code: "disconnected" });
    vi.useRealTimers();
  });
});

describe("SyncClient history", () => {
  it("an AI run applied for this session (Apply mode) makes Undo available", () => {
    FakeSocket.all = [];
    const c = new SyncClient({ url: "ws://x/api/files/f/sync", createSocket: () => new FakeSocket() });
    const s = FakeSocket.all[0]!;
    s.open();
    s.push({ type: "welcome", sessionId: 3, version: 0, document: baseDoc(), canUndo: false, canRedo: false, runs: [], drafts: [] });
    // Another session's AI run: not ours to undo.
    s.push({ type: "applied", version: 1, session: 7, tx: { ...tx([{ op: "create", node: node("7:1", "rectangle", "0:1", "V") }]), actor: { type: "agent", runId: "R0" } } });
    expect(c.canUndo).toBe(false);
    s.push({ type: "applied", version: 2, session: 3, tx: { ...tx([{ op: "create", node: node("3:1", "rectangle", "0:1", "W") }]), actor: { type: "agent", runId: "R1" } } });
    expect(c.canUndo).toBe(true);
    expect(c.canRedo).toBe(false);
    c.close();
  });
});

describe("SyncClient runs", () => {
  it("keeps a draft's base values when the run's status changes", () => {
    FakeSocket.all = [];
    const c = new SyncClient({ url: "ws://x/api/files/f/sync", createSocket: () => new FakeSocket() });
    const s = FakeSocket.all[0]!;
    s.open();
    s.push({ type: "welcome", sessionId: 3, version: 0, document: baseDoc(), canUndo: false, canRedo: false, runs: [], drafts: [] });
    const info = { runId: "R", prompt: "p", skill: null, mode: "suggest" as const, gate: null, scope: [], requestedBy: 3, status: "running" as const, summary: null, error: null, sessionId: null, session: null, model: "m", usage: { inputTokens: 0, outputTokens: 0 }, stepCount: 0, createdAt: "", finishedAt: null };
    s.push({ type: "ai.run", run: info });
    s.push({ type: "ai.draft", runId: "R", ops: [{ op: "set", id: "0:1", path: "name", value: "X" }], base: { "0:1": { name: "Page 1" } } });
    s.push({ type: "ai.run", run: { ...info, status: "awaitingReview" } });
    expect(c.runs.get("R")?.base).toEqual({ "0:1": { name: "Page 1" } });
    expect(c.runs.get("R")?.info.status).toBe("awaitingReview");
    c.close();
  });

  it("merges ai.draft deltas; a message without `from` replaces the draft (H1 S12)", () => {
    FakeSocket.all = [];
    const c = new SyncClient({ url: "ws://x/api/files/f/sync", createSocket: () => new FakeSocket() });
    const s = FakeSocket.all[0]!;
    s.open();
    const set = (v: string) => ({ op: "set" as const, id: "0:1", path: "name", value: v });
    const info = { runId: "R", prompt: "p", skill: null, mode: "suggest" as const, gate: null, scope: [], requestedBy: 3, status: "running" as const, summary: null, error: null, sessionId: null, session: null, model: "m", usage: { inputTokens: 0, outputTokens: 0 }, stepCount: 0, createdAt: "", finishedAt: null };
    // Joined mid-run: the welcome has the two ops staged so far.
    s.push({ type: "welcome", sessionId: 3, version: 0, document: baseDoc(), canUndo: false, canRedo: false, runs: [info], drafts: [{ runId: "R", ops: [set("a"), set("b")], base: {} }] });
    s.push({ type: "ai.draft", runId: "R", from: 1, ops: [set("b"), set("c")] }); // overlaps what it has
    s.push({ type: "ai.draft", runId: "R", from: 3, ops: [set("d")] });
    expect(c.runs.get("R")?.ops.map((o) => (o as { value: string }).value)).toEqual(["a", "b", "c", "d"]);
    s.push({ type: "ai.draft", runId: "R", from: 4, ops: [], base: { "0:1": { name: "Page 1" } } });
    expect(c.runs.get("R")?.ops).toHaveLength(4);
    expect(c.runs.get("R")?.base).toEqual({ "0:1": { name: "Page 1" } });
    s.push({ type: "ai.draft", runId: "R", ops: [set("x")] }); // rebased: the whole draft again
    expect(c.runs.get("R")?.ops).toEqual([set("x")]);
    c.close();
  });
});

describe("DocMirror.screens", () => {
  it("is remembered until the document changes (UI selectors call it every render)", () => {
    const m = new DocMirror(baseDoc());
    m.apply(tx([{ op: "create", node: node("1:1", "frame", "0:1", "V") }]));
    const first = m.screens("0:1");
    expect(first).toEqual(["1:1"]);
    expect(m.screens("0:1")).toBe(first);
    m.apply(tx([{ op: "create", node: node("1:2", "frame", "0:1", "W") }]));
    expect(m.screens("0:1")).toEqual(["1:1", "1:2"]);
  });
});

describe("DocMirror.componentIds", () => {
  it("follows creates, deletes, kind changes, clones and failed transactions", () => {
    const m = new DocMirror({ ...baseDoc(), nodes: { ...baseDoc().nodes, "1:1": node("1:1", "component", "0:1", "V") } });
    expect(m.componentIds()).toEqual(["1:1"]);
    m.apply(tx([{ op: "create", node: node("1:2", "componentSet", "0:1", "W") }, { op: "create", node: node("1:3", "component", "1:2", "V") }]));
    expect(m.componentIds().sort()).toEqual(["1:1", "1:2", "1:3"]);
    m.apply(tx([{ op: "delete", id: "1:2" }, { op: "set", id: "1:1", path: "kind", value: "frame" }]));
    expect(m.componentIds()).toEqual([]);
    // A transaction that fails part-way leaves the index as it was.
    expect(() => m.apply(tx([{ op: "create", node: node("2:1", "component", "0:1", "X") }, { op: "delete", id: "9:9" }]))).toThrow();
    expect(m.componentIds()).toEqual([]);
    const c = m.clone();
    c.applyLenient([{ op: "create", node: node("2:2", "component", "0:1", "Y") }]);
    expect(c.componentIds()).toEqual(["2:2"]);
    expect(m.componentIds()).toEqual([]);
  });
});

describe("DocMirror.clone / applyLenient", () => {
  it("invalidates text reads for changed ranges and deleted subtrees, preserving rollback and preview isolation", () => {
    const doc = new DocMirror(baseDoc());
    doc.apply(tx([
      { op: "create", node: node("1:1", "frame", "0:1", "V") },
      { op: "create", node: node("1:2", "text", "1:1", "V") },
      { op: "set", id: "1:2", path: "text", value: { fontFamily: "Example", characters: "abcd" } },
    ]));
    const first = doc.textRevision;
    expect(first).toBe(doc.revision);
    doc.apply(tx([{ op: "set", id: "1:2", path: "size.w", value: 40 }]));
    expect(doc.textRevision).toBe(first);
    const ranges: Op = { op: "set", id: "1:2", path: "text.runs", value: [{ start: 1, end: 2, style: { fontFamily: "Other" } }] };
    expect(() => doc.apply(tx([ranges, { op: "delete", id: "9:9" }]))).toThrow();
    expect(doc.textRevision).toBe(first);
    const preview = doc.clone();
    expect(preview.textRevision).toBe(first);
    preview.applyLenient([ranges]);
    expect(preview.textRevision).toBe(preview.revision);
    expect(doc.textRevision).toBe(first);
    doc.apply(tx([{ op: "delete", id: "1:1" }]));
    expect(doc.textRevision).toBe(doc.revision);
    expect(doc.textRevision).not.toBe(first);
  });

  it("copies without sharing changes and skips ops that no longer fit", () => {
    const m = new DocMirror(baseDoc());
    m.apply(tx([{ op: "create", node: node("1:1", "frame", "0:1", "V") }]));
    const c = m.clone();
    const { changes, failed } = c.applyLenient([
      { op: "create", node: node("2:1", "rectangle", "1:1", "V") },
      { op: "set", id: "9:9", path: "name", value: "gone" }, // target deleted meanwhile
      { op: "create", node: node("2:1", "rectangle", "1:1", "W") }, // duplicate id
      { op: "move", id: "1:1", parent: "2:1", index: "V" }, // would make a cycle
      { op: "set", id: "1:1", path: "name", value: "Renamed" },
    ]);
    expect(failed).toBe(3);
    expect(changes.created).toEqual(["2:1"]);
    // What makes the copy differ, for the Skia engine to build the same preview.
    expect(c.previewOps?.map((o) => o.op)).toEqual(["create", "set"]);
    expect(m.previewOps).toBeNull();
    // A clone of the clone differs from the server's document by both clones' ops.
    const cc = c.clone();
    cc.applyLenient([{ op: "set", id: "2:1", path: "name", value: "Box" }]);
    expect(cc.previewOps?.map((o) => o.op)).toEqual(["create", "set", "set"]);
    expect(c.previewOps).toHaveLength(2);
    // On its own it is the second clone's ops over the first: a drag over a suggestion.
    expect(cc.madeFrom?.source).toBe(c);
    expect(cc.madeFrom?.ops.map((o) => o.op)).toEqual(["set"]);
    expect(c.madeFrom?.source).toBe(m);
    expect(m.madeFrom).toBeNull();
    expect(c.get("1:1")?.name).toBe("Renamed");
    expect(c.children("1:1")).toEqual(["2:1"]);
    // The original is untouched.
    expect(m.get("1:1")?.name).toBe("1:1");
    expect(m.get("2:1")).toBeUndefined();
    expect(m.children("1:1")).toEqual([]);
  });

  it("shares unchanged nodes and child lists during a 100k-layer drag preview", () => {
    const doc = baseDoc();
    for (let i = 0; i < 100_000; i++) doc.nodes[`1:${i}`] = node(`1:${i}`, "rectangle", "0:1", `a${i}`);
    const m = new DocMirror(doc);
    const drag = m.clone();
    drag.applyLenient([{ op: "set", id: "1:7", path: "transform", value: { a: 1, b: 0, c: 0, d: 1, e: 5, f: 5 } }]);
    expect(drag.children("0:1")).toBe(m.children("0:1"));
    expect(drag.get("1:7")?.transform.e).toBe(5);
    expect(m.get("1:7")?.transform.e).toBe(0);
    expect(drag.get("1:99999")).toBe(m.get("1:99999"));
    const c = m.clone();
    c.applyLenient([
      { op: "delete", id: "1:5" },
      { op: "set", id: "1:7", path: "name", value: "moved" },
    ]);
    expect(c.get("1:8")).toBe(m.get("1:8")); // untouched nodes are shared
    expect(c.get("1:5")).toBeUndefined();
    expect(m.get("1:5")).toBeDefined();
    expect(c.get("1:7")?.name).toBe("moved");
    expect(m.get("1:7")?.name).toBe("1:7");
    const size = Object.keys(doc.nodes).length;
    expect(Object.keys(c.toDocument().nodes)).toHaveLength(size - 1);
    expect(c.subtree("0:1")).toHaveLength(size - 2);
  }, 60_000);
});

describe("previewDraft", () => {
  it("classifies added, changed and removed layers", () => {
    const m = new DocMirror(baseDoc());
    m.apply(
      tx([
        { op: "create", node: node("1:1", "frame", "0:1", "V") },
        { op: "create", node: node("1:2", "rectangle", "1:1", "V") },
        { op: "create", node: node("1:3", "group", "1:1", "W") },
        { op: "create", node: node("1:4", "ellipse", "1:3", "V") },
      ]),
    );
    const p = previewDraft(m, [
      { op: "create", node: node("5:1", "frame", "1:1", "X") },
      { op: "create", node: node("5:2", "text", "5:1", "V") },
      { op: "set", id: "5:2", path: "name", value: "Title" }, // change inside new content stays "added"
      { op: "set", id: "1:2", path: "opacity", value: 0.5 },
      { op: "delete", id: "1:3" },
    ]);
    expect([...p.added].sort()).toEqual(["5:1", "5:2"]);
    expect(addedRoots(p)).toEqual(["5:1"]);
    expect([...p.changed]).toEqual(["1:2"]);
    expect([...p.removed]).toEqual(["1:3"]); // the subtree root only
    expect(p.count).toBe(3);
    expect(p.failed).toBe(0);
    expect(p.doc.get("1:2")?.opacity).toBe(0.5);
    expect(m.get("1:2")?.opacity).toBe(1);
  });
});

describe("pickOps", () => {
  // The same cases as vangogh-doc's `picks_layers_properties_and_their_dependencies`.
  const ops = [
    { op: "set", id: "1:1", path: "opacity", value: 0.5 },
    { op: "set", id: "1:1", path: "name", value: "Hero" },
    { op: "create", node: node("9:1", "frame", "0:1", "V") },
    { op: "create", node: node("9:2", "rectangle", "9:1", "V") },
    { op: "set", id: "9:2", path: "opacity", value: 0.2 },
  ] as const satisfies readonly Op[];
  const targets = (list: Op[]) => list.map((o) => (o.op === "create" ? o.node.id : o.id));

  it("picks one property, a created layer with its created parents, or a created layer whole", () => {
    const [a, b] = pickOps(ops, [{ id: "1:1", paths: ["opacity"] }]);
    expect([a.length, b.length]).toEqual([1, 4]);
    expect(targets(pickOps(ops, [{ id: "9:2" }])[0])).toEqual(["9:1", "9:2", "9:2"]);
    expect(pickOps(ops, [{ id: "9:1" }])[0]).toHaveLength(3);
  });

  it("a path also picks its sub-paths, and keeps the order", () => {
    const sized = [
      { op: "set", id: "1:1", path: "size.w", value: 4 },
      { op: "set", id: "1:1", path: "sizing", value: "fixed" },
      { op: "move", id: "1:1", parent: "0:1", index: "Z" },
    ] as const satisfies readonly Op[];
    const [a, b] = pickOps(sized, [{ id: "1:1", paths: ["size"] }]);
    expect(a.map((o) => o.op)).toEqual(["set", "move"]); // a move comes with any picked property
    expect(b).toEqual([sized[1]]);
  });
});

const run = (over: Partial<RunInfo> = {}): RunInfo => ({
  runId: "R1",
  prompt: "Make it pop",
  skill: null,
  mode: "suggest",
  gate: null,
  scope: ["3:1"],
  requestedBy: 3,
  status: "running",
  summary: null,
  error: null,
  sessionId: "S1",
  session: null,
  model: "sonnet",
  usage: { inputTokens: 0, outputTokens: 0 },
  stepCount: 0,
  createdAt: "2026-10-08T00:00:00Z",
  finishedAt: null,
  ...over,
});

describe("On-demand proposals", () => {
  const waiting = (runId: string) => run({ runId, status: "awaitingReview" });
  const draft = (runId: string, value = "First") => ({
    runId, ops: [{ op: "set" as const, id: "0:1", path: "name", value }], base: { "0:1": { name: "Page 1" } },
  });
  const welcome = {
    type: "welcome", sessionId: 2, document: baseDoc(), version: 0, canUndo: false, canRedo: false,
    runs: [waiting("A"), waiting("B")],
    drafts: ["A", "B"].map(runId => ({ runId, ops: [], base: {}, preview: { count: 1, nodeId: "0:1" } })),
  } satisfies ServerMessage;

  function open() {
    const socket = new FakeSocket();
    const client = new SyncClient({ url: "ws://x/sync", createSocket: () => socket });
    socket.open();
    socket.push(welcome);
    return { client, socket };
  }

  it("bounds completed run events without dropping active work, an old decision or its notification", () => {
    const { client, socket } = open();
    socket.push({ type: "ai.run", run: run({ runId: "active" }) });
    for (let i = 0; i < 100; i++) {
      const runId = String(i);
      socket.push({ type: "ai.run", run: run({ runId }) });
      socket.push({ type: "ai.event", runId, event: { kind: "text", text: "kept in history" } });
      socket.push({ type: "ai.run", run: run({ runId, status: "completed" }) });
    }
    expect(client.runs.size).toBe(35);
    expect(client.runs.has("0")).toBe(false);
    expect(client.runs.get("99")?.events).toHaveLength(1);
    expect(client.runs.get("active")?.info.status).toBe("running");
    expect(client.runs.get("A")?.preview?.count).toBe(1);
    socket.push({ type: "ai.run", run: run({ runId: "A", status: "applied" }) });
    expect(client.runs.get("A")?.info.status).toBe("applied");
    expect(client.runs.get("B")?.preview?.count).toBe(1);
    expect(client.runs.size).toBe(34);
    client.close();
  });

  it("deduplicates requests and releases unselected data when a decision finishes", async () => {
    const { client, socket } = open();
    const retain = new Set<string>();
    client.loadPreview("A", retain);
    client.loadPreview("A", retain);
    expect(socket.sent).toEqual([{ type: "ai.preview", runId: "A", clientSeq: 1 }]);
    socket.push({ type: "ai.preview", clientSeq: 1, draft: draft("A") });
    await Promise.resolve();
    expect(client.runs.get("A")).toMatchObject({ ops: draft("A").ops, base: draft("A").base });
    client.loadPreview("B", new Set(["A"]));
    expect(client.runs.get("A")?.ops).toHaveLength(1);
    socket.push({ type: "ai.preview", clientSeq: 2, draft: draft("B") });
    await Promise.resolve();
    client.loadPreview("B", retain);
    expect(client.runs.get("A")).toMatchObject({ ops: [], preview: { nodeId: "0:1", count: 1 } });
    expect(client.runs.get("A")?.base).toBeUndefined();
    expect(client.runs.get("B")?.ops).toHaveLength(1);
    socket.push({ type: "ai.run", run: run({ runId: "C" }) });
    socket.push({ type: "ai.draft", ...draft("C") });
    expect(client.runs.get("C")?.ops).toHaveLength(1);
    socket.push({ type: "ai.run", run: waiting("C") });
    expect(client.runs.get("C")?.ops).toHaveLength(0);
    expect(client.runs.get("C")?.preview?.nodeId).toBe("0:1");
    client.close();
  });

  it("ignores a reply after selection, replacement, rejection or a new welcome", async () => {
    const { client, socket } = open();
    const retain = new Set<string>();
    client.loadPreview("A", retain);
    client.loadPreview("B", retain);
    socket.push({ type: "ai.preview", clientSeq: 1, draft: draft("A") });
    socket.push({ type: "ai.preview", clientSeq: 2, draft: draft("B") });
    socket.push({ type: "ai.draft", ...draft("B", "Updated") });
    await Promise.resolve();
    expect(client.runs.get("A")?.ops).toEqual([]);
    expect(client.runs.get("B")?.ops).toEqual(draft("B", "Updated").ops);
    await Promise.resolve();
    await Promise.resolve();
    client.loadPreview("A", retain);
    socket.push({ type: "ai.run", run: run({ runId: "A", status: "rejected" }) });
    socket.push({ type: "ai.preview", clientSeq: 3, draft: draft("A") });
    await Promise.resolve();
    expect(client.runs.get("A")?.ops).toEqual([]);
    client.loadPreview("B", retain);
    socket.push({ type: "ai.preview", clientSeq: 4, draft: draft("B") });
    socket.push(welcome);
    await Promise.resolve();
    expect(client.runs.get("B")?.ops).toEqual([]);
    expect(socket.sent).toHaveLength(4);
    client.close();
  });

  it("refreshes only selected text previews and ignores stale layout replies", async () => {
    const { client, socket } = open();
    const text = { ...draft("A"), ops: [{ op: "set" as const, id: "0:1", path: "text", value: { fontFamily: "Example" } }] };
    const layout = [{ op: "set" as const, id: "0:1", path: "size", value: { w: 120, h: 24 } }];
    client.loadPreview("A", new Set());
    socket.push({ type: "ai.preview", clientSeq: 1, draft: text });
    await Promise.resolve();
    socket.push({ type: "fonts.changed", revision: "first" });
    socket.push({ type: "fonts.changed", revision: "first" });
    expect(socket.sent).toHaveLength(2);
    expect(client.runs.get("A")?.ops).toEqual(text.ops);
    socket.push({ type: "fonts.changed", revision: "second" });
    socket.push({ type: "ai.preview", clientSeq: 2, draft: draft("A", "obsolete") });
    await Promise.resolve();
    expect(client.runs.get("A")?.ops).toEqual(text.ops);
    socket.push({ type: "ai.preview", clientSeq: 3, draft: { ...text, layout } });
    await Promise.resolve();
    expect(client.runs.get("A")).toMatchObject({ ops: text.ops, base: text.base, layout });
    socket.push({ type: "ai.draft", ...draft("A", "Independent edit") });
    expect(client.runs.get("A")?.layout).toBeUndefined();
    socket.push({ type: "fonts.changed", revision: "third" });
    expect(socket.sent).toHaveLength(3);
    expect(client.runs.get("B")?.ops).toEqual([]);
    client.close();
  });

  it("refreshes layout once when a live edit crosses the request, without chasing continuous edits", async () => {
    const { client, socket } = open();
    const proposed = {
      ...draft("A"),
      ops: [{ op: "set" as const, id: "0:1", path: "text", value: { fontFamily: "Example" } }],
      layout: [{ op: "set" as const, id: "0:1", path: "size", value: { w: 120, h: 24 } }],
    };
    client.loadPreview("A", new Set());
    socket.push({ type: "applied", version: 1, session: 3, tx: tx([]) });
    socket.push({ type: "ai.preview", clientSeq: 1, draft: proposed });
    await Promise.resolve();
    expect(socket.sent).toHaveLength(2);
    expect(client.runs.get("A")?.layout).toBeUndefined();
    socket.push({ type: "ai.preview", clientSeq: 2, draft: proposed });
    await Promise.resolve();
    expect(client.runs.get("A")?.layout).toEqual(proposed.layout);
    socket.push({ type: "fonts.changed", revision: "new" });
    for (const version of [2, 3]) {
      socket.push({ type: "applied", version, session: 3, tx: tx([]) });
      socket.push({ type: "ai.preview", clientSeq: version + 1, draft: proposed });
      await Promise.resolve();
    }
    expect(socket.sent).toHaveLength(4);
    expect(client.runs.get("A")?.ops).toEqual(proposed.ops);
    expect(client.runs.get("A")?.layout).toBeUndefined();
    client.close();
  });

  it("keeps a failed preview selectable and retries only on request", async () => {
    const { client, socket } = open();
    client.loadPreview("A", new Set());
    socket.push({ type: "reject", clientSeq: 1, error: { code: "stale", message: "Try again" } });
    await vi.waitFor(() => expect(client.runs.get("A")?.preview?.error).toBe("Try again"));
    expect(socket.sent).toHaveLength(1);
    client.loadPreview("A", new Set());
    socket.push({ type: "ai.preview", clientSeq: 2, draft: draft("A") });
    await Promise.resolve();
    expect(client.runs.get("A")?.preview).toBeUndefined();
    expect(client.runs.get("A")?.ops).toEqual(draft("A").ops);
    client.close();
  });
});

describe("SyncClient AI", () => {
  it("starts runs, tracks progress and drafts, and resolves accept/reject/cancel", async () => {
    FakeSocket.all = [];
    const c = new SyncClient({ url: "ws://x/api/files/f/sync", createSocket: () => new FakeSocket() });
    const s = FakeSocket.all[0]!;
    s.open();
    s.push({
      type: "welcome",
      sessionId: 3,
      version: 0,
      document: baseDoc(),
      canUndo: false,
      canRedo: false,
      runs: [run({ runId: "R0", status: "awaitingReview" })],
      drafts: [{ runId: "R0", ops: [{ op: "delete", id: "0:1" }], base: {} }],
    });
    expect([...c.runs.keys()]).toEqual(["R0"]);
    expect(c.runs.get("R0")?.ops).toHaveLength(1);

    const aiEvents: (string | null)[] = [];
    c.subscribe((e) => e.type === "ai" && aiEvents.push(e.runId));

    const started = c.aiRun({ prompt: "Make it pop", scope: ["3:1"], sessionId: "S1", provider: "codex", model: "studio", effort: "high", images: ["ab".repeat(32)] });
    expect(s.sent[0]).toEqual({ type: "ai.run", clientSeq: 1, prompt: "Make it pop", scope: ["3:1"], sessionId: "S1", provider: "codex", model: "studio", effort: "high", images: ["ab".repeat(32)] });
    s.push({ type: "ai.run", run: run() });
    s.push({ type: "ai.started", clientSeq: 1, runId: "R1", sessionId: "S1" });
    await expect(started).resolves.toEqual({ runId: "R1", sessionId: "S1" });

    const before = c.runs;
    s.push({ type: "ai.event", runId: "R1", event: { kind: "text", text: "Let me " } });
    s.push({ type: "ai.event", runId: "R1", event: { kind: "text", text: "look." } });
    s.push({ type: "ai.event", runId: "R1", event: { kind: "tool", name: "get_outline", ok: true, summary: "ok", changed: [] } });
    s.push({ type: "ai.draft", runId: "R1", ops: [{ op: "set", id: "0:1", path: "name", value: "P" }] });
    expect(c.runs).not.toBe(before); // replaced, so React can compare by reference
    const r1 = c.runs.get("R1")!;
    expect(r1.events).toEqual([
      { kind: "text", text: "Let me look." },
      { kind: "tool", name: "get_outline", ok: true, summary: "ok", changed: [] },
    ]);
    expect(r1.info.stepCount).toBe(1);
    expect(r1.ops).toHaveLength(1);
    expect(aiEvents).toEqual(["R1", "R1", "R1", "R1", "R1"]);

    const update = { type: "ai.event", runId: "R1", event: { kind: "steered", index: 0, text: "Keep the total" } } as const;
    s.push(update);
    s.push(update); // Delayed acknowledgement after reconnect.
    expect(c.runs.get("R1")?.info.steering).toEqual(["Keep the total"]);

    s.push({ type: "ai.run", run: run({ status: "awaitingReview", summary: "Done", steering: ["Keep the total"] }) });
    expect(c.runs.get("R1")?.info.status).toBe("awaitingReview");
    expect(c.runs.get("R1")?.events).toHaveLength(2); // progress survives status changes

    // Accept → applied + ack (with history); reject/cancel acks carry no history.
    const accepted = c.aiAccept("R1");
    expect(s.sent[1]).toEqual({ type: "ai.accept", clientSeq: 2, runId: "R1" });
    s.push({ type: "ack", clientSeq: 2, txId: "T9", select: null, canUndo: true, canRedo: false });
    await expect(accepted).resolves.toEqual({ txId: "T9", select: null });
    expect(c.canUndo).toBe(true);

    const rejected = c.aiReject("R0");
    s.push({ type: "ack", clientSeq: 3, txId: null, select: null });
    await expect(rejected).resolves.toBeUndefined();
    expect(c.canUndo).toBe(true); // unchanged by a history-less ack

    const cancelled = c.aiCancel("R1");
    s.push({ type: "reject", clientSeq: 4, error: { code: "invalid_state", message: "already applied" } });
    await expect(cancelled).rejects.toMatchObject({ code: "invalid_state" });

    // Comment changes are forwarded as events.
    const seen: string[] = [];
    c.subscribe((e) => e.type === "comments" && seen.push(e.threadId));
    s.push({ type: "comments.changed", threadId: "T1" });
    expect(seen).toEqual(["T1"]);
    // So are version history changes.
    let versions = 0;
    c.subscribe((e) => e.type === "versions" && versions++);
    s.push({ type: "versions.changed", fileId: "F1" });
    expect(versions).toBe(1);
    // A face can change bytes without changing a layer or its dimensions.
    const fontRevisions: string[] = [];
    c.subscribe((e) => e.type === "fonts" && fontRevisions.push(e.revision));
    s.push({ type: "fonts.changed", revision: "catalog-2" });
    expect(fontRevisions).toEqual(["catalog-2"]);
    // And library publishes.
    const published: unknown[] = [];
    c.subscribe((e) => e.type === "library" && published.push(e));
    s.push({ type: "library.published", file: "L1", version: 3 });
    expect(published).toEqual([{ type: "library", file: "L1", version: 3 }]);
    // And Lens progress (docs/api § Lens), with its run as sent.
    const lens: unknown[] = [];
    c.subscribe((e) => e.type === "lens" && lens.push(e.run));
    s.push({ type: "lens.progress", run: { id: "L1", status: "capturing" } } as never);
    expect(lens).toEqual([{ id: "L1", status: "capturing" }]);

    // Events for unknown runs are ignored.
    s.push({ type: "ai.event", runId: "nope", event: { kind: "thinking" } });
    expect(c.runs.has("nope")).toBe(false);
    c.close();
  });
});
