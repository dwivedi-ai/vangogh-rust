import type { Op, RunState } from "@vangogh/engine";
import { TooltipProvider } from "@vangogh/ui";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "../../api";
import { queryClient } from "../../api/client";
import { keys } from "../../api/queries";
import { COMMIT_MS, decidedOps, resetDecisions, undoPendingDecision, useDecisions } from "./decisions";
import type { ActivitySnapshot, DocSnapshot } from "../doc/session";
import { scene } from "../doc/test-utils";
import { useEditor } from "../store";
import { acceptRun } from "../ai/runs";
import { ReviewPanel } from "./ReviewPanel";
import { HOLD_MS, READ_MS } from "../../components/HoldButton";

const session = { fileId: "", getActivity: () => ({ runs }), loadPreview: vi.fn(), aiAccept: vi.fn(async () => ({})), aiReject: vi.fn(async () => undefined) };
const doc = scene({
  "1:1": ["rectangle", { name: "Old icon" }],
  "1:2": ["rectangle", { name: "Old label" }],
  "1:3": ["rectangle", { name: "Keep" }],
  "1:4": ["frame", { name: "Panel", children: {
    "1:5": ["rectangle", { name: "Badge" }],
    "1:6": ["rectangle", { name: "Label" }],
  } }],
});
let runs: Map<string, RunState>;
let version = 0;
vi.mock("../../api/queries", async (orig) => ({ ...(await orig<object>()), useSessions: () => ({ data: [] }) }));
vi.mock("../doc/useFileSync", async (orig) => ({
  ...(await orig<object>()),
  activeSession: () => session,
  docSnapshot: () => ({ doc }),
  useDoc: (select: (s: DocSnapshot) => unknown) => select({ doc, version } as DocSnapshot),
  useActivity: (select: (s: ActivitySnapshot) => unknown) => select({ runs, pending: 0 }),
}));

function ui(mixed = false, extra: Op[] = [], base = {}) {
  const ops: Op[] = [{ op: "delete", id: "1:1" }, { op: "delete", id: "1:2" }];
  ops.push(...extra);
  if (mixed) ops.push({ op: "set", id: "1:3", path: "opacity", value: 0.5 });
  const run = { info: { runId: "R1", status: "awaitingReview", gate: "Deletes 2 layers", summary: "Clean up" }, ops, events: [], base } as unknown as RunState;
  runs = new Map([["R1", run]]);
  return render(<TooltipProvider><ReviewPanel /></TooltipProvider>);
}

/** Open a change in the list (R-02: one change is open at a time; the first opens by itself). */
const open = (name: string) => fireEvent.click(screen.getByText(name, { selector: ".rv-layer__name" }).closest("button")!);
/** A gated suggestion's bulk answer is a hold: arm (read first), then hold for HOLD_MS. */
async function hold(name: RegExp | string) {
  await act(() => vi.advanceTimersByTimeAsync(READ_MS));
  const button = screen.getByRole("button", { name });
  fireEvent.keyDown(button, { key: " " });
  await act(() => vi.advanceTimersByTimeAsync(HOLD_MS));
  fireEvent.keyUp(button, { key: " " });
}
/** Choose a suggestion in the header picker. */
async function pick(name: RegExp) {
  fireEvent.keyDown(screen.getByRole("button", { name: /^Suggestion \d+ of \d+/ }), { key: "Enter" });
  fireEvent.click(screen.getByRole("menuitemradio", { name }));
}

beforeEach(() => {
  vi.useFakeTimers();
  useEditor.setState({ projectId: null, reviewRunId: null, reviewView: "after" });
});
afterEach(() => {
  session.fileId = "";
  version = 0;
  queryClient.clear();
  resetDecisions();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.clearAllMocks();
});

describe("ReviewPanel batch acceptance", () => {
  it("keeps both halves of a gated replacement in one decision", async () => {
    const replacement: Op = { op: "create", node: { ...doc.get("1:1")!, name: "Updated icon" } };
    ui(false, [replacement]);
    expect(screen.getByRole("img", { name: "Replaced" })).toBeTruthy();
    await hold("Hold to replace");
    const ops = runs.get("R1")!.ops;
    expect(decidedOps("R1", ops, useDecisions.getState().list)).toEqual({ accepted: [ops[0], replacement], rest: [ops[1]] });
  });

  it("holds a replacement even when selected from a new descendant", async () => {
    const replacement: Op = { op: "create", node: doc.get("1:4")! };
    const child: Op = { op: "create", node: { ...doc.get("1:5")!, id: "8:5", name: "New label" } };
    ui(false, [{ op: "delete", id: "1:4" }, replacement, child]);
    open("New label");
    expect(screen.queryByRole("button", { name: "Accept all changes to New label" })).toBeNull();
    await hold("Hold to replace");
    const ops = runs.get("R1")!.ops;
    expect(decidedOps("R1", ops, useDecisions.getState().list)).toEqual({ accepted: ops.slice(2), rest: ops.slice(0, 2) });
  });

  it("keeps the destructive decision separate after transferring content into a component", async () => {
    session.fileId = "F";
    const main = { ...doc.get("1:4")!, id: "3:1", kind: "component" as const, name: "Tag" };
    const ops: Op[] = [
      { op: "create", node: main },
      { op: "move", id: "1:5", parent: main.id, index: "V" },
      { op: "move", id: "1:6", parent: main.id, index: "W" },
      { op: "delete", id: "1:4" },
    ];
    const run = { info: { runId: "R1", status: "awaitingReview", gate: "Deletes a layer" }, ops, events: [], base: {} } as unknown as RunState;
    runs = new Map([["R1", run]]);
    vi.spyOn(api, "reviewConflicts").mockResolvedValue({
      pending: true, recovered: false, acceptedSome: false, version: doc.version, stale: {}, blocked: {},
      orderLinks: [[1, 0], [2, 0]], requiredComponents: [[3, main.id]],
    });
    render(<TooltipProvider><ReviewPanel /></TooltipProvider>);
    await act(() => vi.advanceTimersByTimeAsync(10));
    open("Panel");
    expect(screen.queryByRole("button", { name: "Hold to delete" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Review component" }));
    fireEvent.click(screen.getByRole("button", { name: "Accept all changes to Tag" }));
    expect(decidedOps("R1", ops, useDecisions.getState().list)).toEqual({ accepted: ops.slice(0, 3), rest: ops.slice(3) });
    expect(screen.getByRole("button", { name: "Hold to delete" }).dataset.state).toBe("reading");
    await hold("Hold to delete");
    await act(() => vi.advanceTimersByTimeAsync(COMMIT_MS));
    expect(session.aiAccept).toHaveBeenCalledWith("R1", [{ id: "1:4" }]);
  });

  it.each([true, false])("respects a new component's creation group (same group = %s)", async (together) => {
    session.fileId = "F";
    const group = { ...doc.get("1:4")!, id: "3:1", name: "Checkout" };
    const main = { ...group, parent: together ? group.id : group.parent, kind: "component" as const, id: "3:2", name: "Tag" };
    const copy = { ...group, parent: group.id, kind: "instance" as const, id: "3:3", name: "Balance" };
    const ops: Op[] = [
      { op: "create", node: group },
      { op: "create", node: main },
      { op: "set", id: main.id, path: "size.w", value: 110 },
      { op: "create", node: copy },
    ];
    const run = { info: { runId: "R1", status: "awaitingReview" }, ops, events: [], base: {} } as unknown as RunState;
    runs = new Map([["R1", run]]);
    vi.spyOn(api, "reviewConflicts").mockResolvedValue({
      pending: true, recovered: false, acceptedSome: false, version: doc.version, stale: {}, blocked: {},
      inputIndices: [0, 1, 3], requiredComponents: [[2, main.id]],
    });
    render(<TooltipProvider><ReviewPanel /></TooltipProvider>);
    await act(() => vi.advanceTimersByTimeAsync(10));
    const accept = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name: "Accept all changes to " + name });
    expect(!!screen.queryByRole("button", { name: "Accept all changes to Checkout" })).toBe(together);
    open("Balance");
    expect(!!screen.queryByRole("button", { name: "Accept all changes to Balance" })).toBe(together);
    if (!together) {
      expect(screen.getByText(/new component.*Tag/)).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Review component" }));
      await act(() => vi.advanceTimersByTimeAsync(20));
      expect(document.activeElement?.textContent).toContain("Tag");
      fireEvent.click(screen.getByRole("button", { name: "Reject all changes to Tag" }));
      act(() => { expect(acceptRun("R1")).toBe(false); });
      expect(useDecisions.getState().list).toHaveLength(1);
      act(() => { undoPendingDecision(); });
      if (!screen.queryByRole("button", { name: "Accept all changes to Tag" })) open("Tag");
      fireEvent.click(accept("Tag"));
      if (!screen.queryByRole("button", { name: "Accept all changes to Balance" })) open("Balance");
    }
    fireEvent.click(accept("Balance"));
    expect(decidedOps("R1", ops, useDecisions.getState().list).rest).toEqual([]);
  });

  it("decides the order with auto layout while a child rename stays independent", async () => {
    session.fileId = "F";
    const ops: Op[] = [
      { op: "set", id: "1:3", path: "size.w", value: 80 }, // derived by an earlier batch
      { op: "set", id: "1:4", path: "autoLayout", value: { mode: "vertical", gap: -10, reverseZ: true } },
      { op: "set", id: "1:4", path: "layout", value: { sizingH: "hug" } },
      { op: "move", id: "1:6", parent: "1:4", index: "V" },
      { op: "move", id: "1:5", parent: "1:4", index: "W" },
      { op: "set", id: "1:5", path: "name", value: "Status" },
    ];
    const run = { info: { runId: "R1", status: "awaitingReview" }, ops, events: [], base: {} } as unknown as RunState;
    runs = new Map([["R1", run]]);
    vi.spyOn(api, "reviewConflicts").mockResolvedValue({
      pending: true, recovered: false, acceptedSome: false, version: doc.version, stale: {}, blocked: {},
      inputIndices: [1, 2, 3, 4, 5], orderLinks: [[1, 0], [2, 0], [3, 0]],
    });
    render(<TooltipProvider><ReviewPanel /></TooltipProvider>);
    await act(() => vi.advanceTimersByTimeAsync(10));
    const preview = () => decidedOps("R1", ops, useDecisions.getState().list);
    expect(screen.queryByText("Label", { selector: ".rv-layer__name" })).toBeNull();
    expect(screen.getByText(/order of 2 layers/)).toBeTruthy();
    open("Status");
    fireEvent.click(screen.getByRole("button", { name: "Accept name" }));
    expect(preview().accepted).toEqual(ops.slice(5));
    act(() => { undoPendingDecision(); });
    if (!screen.queryByRole("button", { name: "Accept auto layout" })) open("Panel");
    fireEvent.click(screen.getByRole("button", { name: "Accept auto layout" }));
    expect(preview().accepted).toEqual(ops.slice(1, 5));
    // An earlier decision can replace the draft during this one's Undo window.
    const refreshed = structuredClone(ops.slice(1, 5));
    expect(decidedOps("R1", refreshed, useDecisions.getState().list)).toEqual({ accepted: refreshed, rest: [] });
    act(() => { undoPendingDecision(); });
    if (!screen.queryByRole("button", { name: "Reject auto layout" })) open("Panel");
    fireEvent.click(screen.getByRole("button", { name: "Reject auto layout" }));
    expect(preview().rest).toEqual([ops[0], ops[5]]);
    await act(() => vi.advanceTimersByTimeAsync(COMMIT_MS));
    expect(session.aiReject).toHaveBeenCalledWith("R1", [{ id: "1:4", paths: ["autoLayout"] }]);
  });

  it("accepts a frame rename without the stale order in the same row", async () => {
    session.fileId = "F";
    const ops: Op[] = [
      { op: "set", id: "1:4", path: "autoLayout", value: { mode: "vertical", gap: 6 } },
      { op: "move", id: "1:5", parent: "1:4", index: "W" },
      { op: "set", id: "1:4", path: "name", value: "Billing" },
    ];
    const run = { info: { runId: "R1", status: "awaitingReview" }, ops, events: [], base: {} } as unknown as RunState;
    runs = new Map([["R1", run]]);
    vi.spyOn(api, "reviewConflicts").mockResolvedValue({
      pending: true, recovered: false, acceptedSome: false, version: doc.version,
      stale: { "1:4": ["autoLayout"] }, blocked: {}, orderLinks: [[1, 0]],
    });
    render(<TooltipProvider><ReviewPanel /></TooltipProvider>);
    await act(() => vi.advanceTimersByTimeAsync(10));
    fireEvent.click(screen.getByRole("button", { name: "Accept non-conflicting changes to Billing" }));
    const { accepted, rest } = decidedOps("R1", ops, useDecisions.getState().list);
    expect(accepted).toEqual(ops.slice(2));
    expect(rest).toEqual(ops.slice(0, 2));
    await act(() => vi.advanceTimersByTimeAsync(COMMIT_MS));
    expect(session.aiAccept).toHaveBeenCalledWith("R1", [{ id: "1:4", paths: ["name"] }]);
  });

  it("keeps focus without deciding a conflict while the current revision is being verified", async () => {
    session.fileId = "F";
    vi.spyOn(api, "reviewConflicts").mockResolvedValue({
      pending: true, recovered: false, acceptedSome: false, version: doc.version, stale: { "1:3": ["opacity"] }, blocked: {},
    });
    ui(true, [], { "1:3": { opacity: 0.8 } });
    open("Keep");
    const keep = screen.getByRole("button", { name: "Keep mine · Reject opacity" });
    expect(keep.getAttribute("aria-disabled")).toBe("true");
    keep.focus();
    fireEvent.click(keep);
    expect(useDecisions.getState().list).toEqual([]);
    await act(() => vi.advanceTimersByTimeAsync(10));
    expect(document.activeElement).toBe(keep);
    expect(keep.hasAttribute("aria-disabled")).toBe(false);
    fireEvent.click(keep);
    expect(useDecisions.getState().list).toMatchObject([{ kind: "reject", picks: [{ id: "1:3", paths: ["opacity"] }] }]);
  });

  it("reserves each preview slot, coalesces edits, drops stale answers and keeps the glyph on failure", async () => {
    session.fileId = "F";
    runs = new Map(["A", "B"].map((letter) => [letter, {
      info: { runId: letter, status: "awaitingReview", scope: letter === "B" ? ["1:7"] : [], prompt: `Direction ${letter}\nTry this` },
      preview: { count: 5, nodeId: "1:2" }, ops: [], events: [],
    } as unknown as RunState]));
    // Decoding is under the test's control: each source resolves (or fails) when told to.
    const pending = new Map<string, { ok: () => void; fail: () => void }>();
    const decode = vi.fn(function (this: HTMLImageElement) {
      return new Promise<void>((ok, fail) => pending.set(new URL(this.src).pathname + new URL(this.src).search, { ok, fail: () => fail(new Error("decode")) }));
    });
    const proto = HTMLImageElement.prototype;
    const saved = (["decode", "naturalWidth"] as const).map((k) => [k, Object.getOwnPropertyDescriptor(proto, k)] as const);
    Object.defineProperty(HTMLImageElement.prototype, "decode", { configurable: true, value: decode });
    Object.defineProperty(HTMLImageElement.prototype, "naturalWidth", { configurable: true, get: () => 48 });
    const settle = async (src: string, ok = true) => { await act(async () => { const p = pending.get(src)!; if (ok) p.ok(); else p.fail(); }); };
    try {
      const panel = () => <TooltipProvider><ReviewPanel /></TooltipProvider>;
      const view = render(panel());
      // R-02: thumbnails tell alternatives apart inside the suggestion picker.
      fireEvent.keyDown(screen.getByRole("button", { name: /^Suggestion \d of 2/ }), { key: "Enter" });
      expect(screen.getAllByRole("menuitemradio")).toHaveLength(2);
      // M-01 §7: the 48 x 32 slot and its glyph are there from the first paint, before any image.
      const slots = () => [...document.querySelectorAll(".rv-picker__menu .rv-thumb")];
      expect(slots()).toHaveLength(2);
      expect(slots().every((slot) => slot.querySelector(".rv-thumb__glyph svg"))).toBe(true);
      const thumbnail = () => screen.queryByAltText("Direction A, suggested design");
      expect(thumbnail()).toBeNull();
      // The first preview is asked for at once and shown only once decoded.
      await act(() => vi.advanceTimersByTimeAsync(0));
      const a0 = "/api/files/F/thumbnail?proposal=A&v=0-5-1%3A2";
      expect([...pending.keys()]).toEqual([a0, "/api/files/F/thumbnail?proposal=B&v=0-5-1%3A2&node=1%3A7"]);
      expect(thumbnail()).toBeNull();
      await settle(a0);
      expect(thumbnail()!.getAttribute("src")).toBe(a0);
      expect(slots()[0]!.getAttribute("data-state")).toBe("ready");
      // Edits while it waits coalesce: one request, 250 ms after the last. The old image stays meanwhile.
      for (const live of [1, 2, 3]) {
        version = live;
        view.rerender(panel());
        await act(() => vi.advanceTimersByTimeAsync(100));
        expect(thumbnail()!.getAttribute("src")).toBe(a0);
      }
      await act(() => vi.advanceTimersByTimeAsync(150));
      const a3 = "/api/files/F/thumbnail?proposal=A&v=3-5-1%3A2";
      expect(pending.has(a3)).toBe(true);
      expect(pending.has("/api/files/F/thumbnail?proposal=A&v=1-5-1%3A2")).toBe(false);
      // A failed preview leaves the glyph in the same slot, never an empty or missing box.
      await settle(a3, false);
      expect(thumbnail()).toBeNull();
      expect(slots()[0]!.querySelector(".rv-thumb__glyph svg")).toBeTruthy();
      // A late answer for a stamp that is no longer current is ignored.
      version = 4;
      view.rerender(panel());
      await act(() => vi.advanceTimersByTimeAsync(250));
      version = 5;
      view.rerender(panel());
      await settle("/api/files/F/thumbnail?proposal=A&v=4-5-1%3A2");
      expect(thumbnail()).toBeNull();
      // A font can change outlines while the document version and layer sizes stay fixed.
      queryClient.setQueryData(keys.fonts, { revision: "fonts#2", families: [] });
      await act(() => vi.advanceTimersByTimeAsync(1));
      await act(() => vi.advanceTimersByTimeAsync(250));
      const fresh = "/api/files/F/thumbnail?proposal=A&v=5-5-1%3A2-fonts%232";
      expect(pending.has(fresh)).toBe(true);
      await settle(fresh);
      expect(thumbnail()!.getAttribute("src")).toBe(fresh);
      expect(session.loadPreview).toHaveBeenCalledExactlyOnceWith("B");
    } finally {
      for (const [k, d] of saved) {
        if (d) Object.defineProperty(proto, k, d);
        else delete (proto as unknown as Record<string, unknown>)[k];
      }
    }
  });

  it("checks the selected revision once, including restored structural changes in batch decisions", async () => {
    session.fileId = "F";
    const check = vi.spyOn(api, "reviewConflicts").mockResolvedValue({
      pending: true, recovered: true, acceptedSome: true, version: doc.version,
      stale: { "1:3": ["opacity"] }, blocked: { "1:1": "A referenced style changed." },
    });
    const view = ui(true);
    // Gated: the bulk answer is a hold, unavailable until the revision is checked.
    expect((screen.getByRole("button", { name: "Hold to accept all 3" }) as HTMLButtonElement).disabled).toBe(true);
    open("Keep");
    expect(screen.getByRole("button", { name: "Reject opacity" }).hasAttribute("disabled")).toBe(true);
    open("Old icon");
    await act(() => vi.advanceTimersByTimeAsync(10));
    expect(screen.getByText(/Recovered suggestion · Partially accepted/)).toBeTruthy();
    expect(screen.getByText("A referenced style changed.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Hold to accept deleting Old icon/ })).toBeNull();
    view.rerender(<TooltipProvider><ReviewPanel /></TooltipProvider>);
    expect(check).toHaveBeenCalledExactlyOnceWith("F", "R1");
    // "Accept other 1": only the untouched deletion can be taken.
    await hold("Hold to accept other 1");
    expect(useDecisions.getState().list).toMatchObject([{ kind: "accept", picks: [{ id: "1:2" }] }]);
    expect(screen.getByRole("button", { name: /Keep mine · Reject changes to Old icon/ })).toBeTruthy();
  });

  it("a failed or mismatched revision waits for a current check and never applies blindly", async () => {
    session.fileId = "F";
    const current = { pending: true, recovered: false, acceptedSome: false, version: doc.version, stale: {}, blocked: {} };
    const check = vi.spyOn(api, "reviewConflicts").mockRejectedValueOnce(new Error("Workspace unavailable."))
      .mockResolvedValueOnce({ ...current, version: doc.version + 1 }).mockResolvedValueOnce(current);
    ui();
    await act(() => vi.advanceTimersByTimeAsync(10));
    expect(screen.getByRole("alert").textContent).toContain("Workspace unavailable.");
    expect(screen.getByRole("button", { name: "Hold to accept all 2" }).hasAttribute("disabled")).toBe(true);
    fireEvent.click(screen.getByText("Check again"));
    await act(() => vi.advanceTimersByTimeAsync(10));
    expect(screen.getByRole("alert").textContent).toContain("Waiting for the latest");
    act(() => { expect(acceptRun("R1")).toBe(false); });
    expect(useDecisions.getState().list).toEqual([]);
    fireEvent.click(screen.getByText("Check again"));
    await act(() => vi.advanceTimersByTimeAsync(10));
    expect(check).toHaveBeenCalledTimes(3);
    await hold("Hold to accept all 2");
    expect(useDecisions.getState().list).toMatchObject([{ runId: "R1", kind: "accept", picks: null }]);
  });

  it("loads only the selected proposal, with explicit retry and no decision before loading", async () => {
    const candidate = (runId: string, error?: string) => ({
      info: { runId, status: "awaitingReview", prompt: runId }, ops: [], preview: { nodeId: "1:1", count: 1, error },
    } as unknown as RunState);
    runs = new Map([["R1", candidate("R1", "Could not load the proposal")], ["R2", candidate("R2")]]);
    render(<TooltipProvider><ReviewPanel /></TooltipProvider>);
    expect(session.loadPreview).toHaveBeenCalledExactlyOnceWith("R2");
    expect(screen.getByText("Loading preview…")).toBeTruthy();
    await pick(/^R1/);
    expect(screen.getByRole("alert").textContent).toBe("Could not load the proposal");
    expect(session.loadPreview).toHaveBeenCalledTimes(1);
    expect(screen.queryByText("Accept all")).toBeNull();
    fireEvent.click(screen.getByText("Retry preview"));
    expect(session.loadPreview).toHaveBeenLastCalledWith("R1");
  });

  it("compares ordinary suggestions without mounting every proposal's changes or losing an earlier selection", async () => {
    runs = new Map(Array.from({ length: 20 }, (_, i) => {
      const runId = "R" + (i + 1);
      return [runId, {
        info: { runId, status: "awaitingReview", prompt: "Alternative " + (i + 1), provider: "codex", model: "test" },
        ops: [{ op: "set", id: i === 0 ? "1:1" : "1:2", path: "opacity", value: 0.5 }], events: [], base: {},
      } as unknown as RunState];
    }));
    useEditor.setState({ reviewRunId: "R1" });
    render(<TooltipProvider><ReviewPanel /></TooltipProvider>);
    // One suggestion at a time; the header says which.
    expect(screen.getByRole("button", { name: /^Suggestion 1 of 20/ })).toBeTruthy();
    expect(screen.getByText("Old icon")).toBeTruthy();
    expect(screen.queryByText("Old label")).toBeNull();
    // C-01 777:120: a single change's own answers are the whole decision; no bulk footer repeats them.
    expect(screen.queryByText("Accept all")).toBeNull();
    await pick(/^Alternative 3(?!\d)/);
    expect(screen.queryByText("Old icon")).toBeNull();
    expect(screen.getByText("Old label")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Accept opacity" }));
    expect(useDecisions.getState().list).toMatchObject([{ runId: "R3", kind: "accept" }]);
    expect(screen.getByRole("button", { name: /^Suggestion \d+ of 19/ })).toBeTruthy();
    expect(useEditor.getState().reviewView).toBe("before");
    await pick(/^Alternative 1(?!\d)/);
    expect(useEditor.getState().reviewView).toBe("after");
  });

  it.each([false, true])("accepts all deletions in one request, including other changes when present (mixed=%s)", async (mixed) => {
    ui(mixed);
    await hold(/^Hold to accept all/);
    expect(screen.getByText("Nothing to review")).toBeTruthy();
    expect(useDecisions.getState().list).toMatchObject([{ runId: "R1", kind: "accept", picks: null }]);
    expect(session.aiAccept).not.toHaveBeenCalled();
    await act(() => vi.advanceTimersByTimeAsync(COMMIT_MS));
    expect(session.aiAccept).toHaveBeenCalledExactlyOnceWith("R1", undefined);
  });

  it("keeps newer edits staged on bulk accept and only rejects them on Keep mine", async () => {
    ui(true, [{ op: "set", id: "1:3", path: "cornerRadius", value: 8 }], { "1:3": { opacity: 0.8 } });
    open("Keep");
    expect(screen.queryByRole("button", { name: "Accept opacity" })).toBeNull();
    await hold("Hold to accept other 3");
    expect(useDecisions.getState().list).toMatchObject([{ kind: "accept", picks: [
      { id: "1:1" }, { id: "1:2" }, { id: "1:3", paths: ["cornerRadius"] },
    ] }]);
    // One change left: its own Keep mine is the decision; the bulk footer (several changes only) is gone.
    expect(screen.queryByRole("button", { name: /^Hold to accept/ })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /Keep mine/ }));
    expect(useDecisions.getState().list.at(-1)).toMatchObject({ kind: "reject", picks: [{ id: "1:3", paths: ["opacity"] }] });
    expect(screen.getByText("Nothing to review")).toBeTruthy();
  });

  it("offers no bulk acceptance when every change conflicts (C-02 899:1)", () => {
    const ops: Op[] = [{ op: "set", id: "1:1", path: "opacity", value: 0.5 }, { op: "set", id: "1:2", path: "opacity", value: 0.5 }];
    const run = { info: { runId: "R1", status: "awaitingReview", summary: "Fade" }, ops, events: [], base: { "1:1": { opacity: 0.8 }, "1:2": { opacity: 0.8 } } } as unknown as RunState;
    runs = new Map([["R1", run]]);
    render(<TooltipProvider><ReviewPanel /></TooltipProvider>);
    expect(screen.getByText("Both layers have newer edits.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Reject all" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Accept (all|other)/ })).toBeNull();
    expect(screen.getAllByRole("button", { name: /Keep mine/ }).length).toBeGreaterThan(0);
  });

  it("checks the newest base even if a property button predates the conflict", () => {
    const base = { "1:3": { opacity: 1 } };
    ui(true, [], base);
    open("Keep");
    const accept = screen.getByRole("button", { name: "Accept opacity" });
    base["1:3"].opacity = 0.8;
    fireEvent.click(accept);
    expect(useDecisions.getState().list).toEqual([]);
    expect(useEditor.getState()).toMatchObject({ reviewPanel: true, reviewRunId: "R1", reviewView: "before" });
  });

  it("guards direct whole-run activation while earlier decisions are still pending", async () => {
    ui(true, [], { "1:3": { opacity: 0.8 } });
    await hold("Hold to accept other 2");
    act(() => { expect(acceptRun("R1")).toBe(false); });
    expect(session.aiAccept).not.toHaveBeenCalled();
    expect(useDecisions.getState().list).toHaveLength(1);
  });

  it("accepts only untouched properties on one layer", () => {
    ui(true, [{ op: "set", id: "1:3", path: "cornerRadius", value: 8 }], { "1:3": { opacity: 0.8 } });
    open("Keep");
    fireEvent.click(screen.getByRole("button", { name: "Accept non-conflicting changes to Keep" }));
    expect(useDecisions.getState().list).toMatchObject([{ kind: "accept", picks: [{ id: "1:3", paths: ["cornerRadius"] }] }]);
    expect(screen.getByText("Old label")).toBeTruthy();
    expect(screen.getByText("Keep mine")).toBeTruthy();
  });

  it("limits the initial layer list while Accept all covers the whole run", async () => {
    ui(false, Array.from({ length: 80 }, (_, i) => ({ op: "delete", id: `2:${i + 1}` })));
    expect(screen.queryByText("2:39")).toBeNull();
    fireEvent.click(screen.getByText("Show more layers (40 of 82)"));
    expect(screen.getByText("2:39")).toBeTruthy();
    await hold("Hold to accept all 82");
    expect(useDecisions.getState().list).toMatchObject([{ runId: "R1", picks: null }]);
  });

  it("Undo restores the whole suggestion without sending any deletions", async () => {
    ui(true);
    await hold("Hold to accept all 3");
    act(() => { expect(undoPendingDecision()).toBe(true); });
    expect(screen.getByRole("button", { name: "Hold to accept all 3" })).toBeTruthy();
    expect(screen.getByText("Old icon")).toBeTruthy();
    expect(screen.getByText("Old label")).toBeTruthy();
    await act(() => vi.advanceTimersByTimeAsync(COMMIT_MS));
    expect(session.aiAccept).not.toHaveBeenCalled();
    expect(useDecisions.getState().list).toEqual([]);
  });
});

describe("ReviewPanel one suggestion at a time (R-02)", () => {
  function two() {
    const run = (id: string, value: number) => ({ info: { runId: id, status: "awaitingReview", summary: `Fade ${id}` },
      ops: [{ op: "set", id: "1:3", path: "opacity", value }], events: [], base: { "1:3": { opacity: 1 } } }) as unknown as RunState;
    runs = new Map([["R1", run("R1", 0.5)], ["R2", run("R2", 0.25)]]);
    useEditor.setState({ reviewRunId: "R1" });
    return render(<TooltipProvider><ReviewPanel /></TooltipProvider>);
  }

  it("opens the first change with its values and decides just that property", () => {
    two();
    expect(screen.getByRole("heading", { name: "Review" })).toBeTruthy();
    expect(screen.getByRole("button", { name: /^Suggestion 1 of 2/ })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "Fade R1" })).toBeTruthy();
    expect(screen.queryByText("Fade R2")).toBeNull();
    expect(screen.getByText("Keep", { selector: ".rv-layer__name" }).closest("button")!.getAttribute("aria-expanded")).toBe("true");
    const accept = screen.getByRole("button", { name: "Accept opacity" });
    expect(accept.dataset.variant).toBe("primary");
    fireEvent.click(accept);
    expect(useDecisions.getState().list.at(-1)).toMatchObject({ runId: "R1", kind: "accept", picks: [{ id: "1:3", paths: ["opacity"] }] });
  });

  it("keeps the bulk answers named Accept all and Reject all, scoped to the shown suggestion", () => {
    const run = (id: string) => ({ info: { runId: id, status: "awaitingReview", summary: `Fade ${id}` },
      ops: [{ op: "set", id: "1:3", path: "opacity", value: 0.5 }, { op: "set", id: "1:2", path: "opacity", value: 0.5 }], events: [],
      base: { "1:3": { opacity: 1 }, "1:2": { opacity: 1 } } }) as unknown as RunState;
    runs = new Map([["R1", run("R1")], ["R2", run("R2")]]);
    useEditor.setState({ reviewRunId: "R1" });
    render(<TooltipProvider><ReviewPanel /></TooltipProvider>);
    const all = screen.getAllByRole("button", { name: "Accept all" });
    expect(all).toHaveLength(1);
    // C-01 777:120: the open change owns the primary answer; both bulk answers are raised secondary keys.
    expect(all[0]!.dataset.variant).toBe("secondary");
    expect(screen.getByRole("button", { name: "Reject all" }).dataset.variant).toBe("secondary");
    fireEvent.click(screen.getByRole("button", { name: "Reject all" }));
    expect(useDecisions.getState().list.at(-1)).toMatchObject({ runId: "R1", kind: "reject" });
  });

  it("picks a property inside a layer to decide only it", () => {
    runs = new Map([["R1", { info: { runId: "R1", status: "awaitingReview", summary: "Tune Keep" },
      ops: [{ op: "set", id: "1:3", path: "opacity", value: 0.5 }, { op: "set", id: "1:3", path: "cornerRadius", value: 8 }], events: [], base: {} } as unknown as RunState]]);
    render(<TooltipProvider><ReviewPanel /></TooltipProvider>);
    expect(screen.getByRole("button", { name: "Accept all changes to Keep" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Opacity/ }));
    fireEvent.click(screen.getByRole("button", { name: "Reject opacity" }));
    expect(useDecisions.getState().list.at(-1)).toMatchObject({ kind: "reject", picks: [{ id: "1:3", paths: ["opacity"] }] });
  });
});
