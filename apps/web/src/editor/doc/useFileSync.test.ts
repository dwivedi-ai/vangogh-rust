import { DocMirror, type Document, type RunState } from "@vangogh/engine";
import { afterEach, describe, expect, it, vi } from "vitest";
import { decide, resetDecisions, useDecisions, type Decision } from "../review/decisions";
import { EMPTY_SNAPSHOT, FileSession, type DocSnapshot } from "./session";
import { docSnapshot, seenSnapshot } from "./useFileSync";
import { refuseWhilePreviewing, useVersionPreview } from "./versionPreview";
import { useStatusLine } from "../messages";

const base = { visible: true, locked: false, transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }, size: { w: 10, h: 10 }, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false };
const document = {
  format: "vangogh/0",
  nodes: {
    "0:1": { ...base, id: "0:1", kind: "document", parent: null, index: "V", name: "Doc" },
    "0:2": { ...base, id: "0:2", kind: "page", parent: "0:1", index: "V", name: "Page", page: { background: { r: 1, g: 1, b: 1, a: 1 } } },
    "1:1": { ...base, id: "1:1", kind: "rectangle", parent: "0:2", index: "V", name: "Button" },
  },
} as unknown as Document;

const run = { info: { runId: "R1", status: "awaitingReview" }, ops: [{ op: "set", id: "1:1", path: "cornerRadius", value: 12 }], events: [], base: {} } as unknown as RunState;
const runs = new Map([["R1", run]]);
const accept: Decision = { id: 1, runId: "R1", kind: "accept", picks: null, what: "1 change", state: "pending", deadline: 0 };
const reject: Decision = { ...accept, id: 2, kind: "reject" };

describe("the document people see (S4.2 commit window)", () => {
  it("has a waiting accept applied on every surface, and loses it again on Undo", () => {
    const live: DocSnapshot = { ...EMPTY_SNAPSHOT, status: "open", doc: new DocMirror(document), version: 5 };
    expect(seenSnapshot(live, runs, [])).toBe(live); // nothing waits: the server's own snapshot

    const decided = seenSnapshot(live, runs, [accept]);
    expect(decided.doc?.get("1:1")?.cornerRadius).toBe(12);
    expect(live.doc?.get("1:1")?.cornerRadius).toBe(0); // the server's document is untouched
    expect(decided.doc?.previewOps).toHaveLength(1); // the renderer draws it as a preview
    expect(decided.version).toBeGreaterThan(live.version);
    expect(seenSnapshot(live, new Map(runs), [accept])).toBe(decided); // same ops: same snapshot

    const undone = seenSnapshot(live, runs, []);
    expect(undone.doc).toBe(live.doc);
    expect(undone.version).toBeGreaterThan(decided.version); // version only grows with what is seen

    // A reject accepts nothing: the document is the server's, the same snapshot on every read
    // (React's getSnapshot must be cached; L1).
    const rejecting = seenSnapshot(live, runs, [reject]);
    expect(rejecting.doc).toBe(live.doc);
    expect(seenSnapshot(live, runs, [reject])).toBe(rejecting);
  });
});

describe("an edit inside the commit window", () => {
  afterEach(() => resetDecisions());

  it("sends the waiting decision first, so the edit lands on the document people see", async () => {
    const order: string[] = [];
    const sink = { aiAccept: vi.fn(async () => void order.push("accept")), aiReject: vi.fn(async () => undefined) };
    decide(sink, { runId: "R1", kind: "accept", what: "1 change" });
    const session = new FileSession("F"); // (never connected, so it refuses the edit itself)
    await session.exec("node.rename", { id: "1:1", name: "B" }).catch(() => order.push("edit"));
    expect(order).toEqual(["accept", "edit"]);
    expect(useDecisions.getState().list).toEqual([]);
  });
});

describe("a version previewed from the history (S4.4c)", () => {
  afterEach(() => useVersionPreview.setState({ preview: null }));

  it("is the document people see, read-only, until they go back", () => {
    const before = docSnapshot();
    const doc = new DocMirror(document);
    useVersionPreview.setState({ preview: { version: { id: "v1" } as never, doc, returnPage: null } });
    const shown = docSnapshot();
    expect(shown.doc).toBe(doc);
    expect([shown.canUndo, shown.canRedo]).toEqual([false, false]);
    expect(shown.version).toBeGreaterThan(before.version);
    expect(refuseWhilePreviewing()).toBe(true);
    expect(useStatusLine.getState().message?.text).toMatch(/^This is an earlier version/);
    useVersionPreview.setState({ preview: null });
    const back = docSnapshot();
    expect(back.doc).toBe(before.doc);
    expect(back.version).toBeGreaterThan(shown.version);
    expect(refuseWhilePreviewing()).toBe(false);
  });
});
