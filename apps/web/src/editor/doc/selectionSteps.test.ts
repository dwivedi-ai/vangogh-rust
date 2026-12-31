import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

// The session the steps go to: a stub that records `select` calls.
const calls: [string[], string[]][] = [];
const session = { select: vi.fn((before: readonly string[], after: readonly string[]) => (calls.push([[...before], [...after]]), Promise.resolve({}))) };
let active = session;
vi.mock("./useFileSync", async (orig) => ({ ...(await orig<typeof import("./useFileSync")>()), activeSession: () => active }));

const { useEditor } = await import("../store");
const { asSystem, flushSelection, installSelectionSteps } = await import("./selectionSteps");

const tick = () => new Promise((r) => setTimeout(r, 0));

describe("selection changes as undo steps (UF2.24, D21)", () => {
  beforeAll(() => {
    useEditor.setState({ pageId: "0:1", selection: [] });
    installSelectionSteps();
  });
  afterEach(() => {
    calls.length = 0;
    flushSelection();
    calls.length = 0;
  });

  it("a person's change is one step, from the selection before it", async () => {
    useEditor.getState().select(["1:a"]);
    await tick();
    useEditor.getState().select(["1:b"]);
    await tick();
    expect(calls).toEqual([
      [[], ["1:a"]],
      [["1:a"], ["1:b"]],
    ]);
  });

  it("changes while a pointer is down (a marquee growing) are one step, sent on pointer up", async () => {
    useEditor.getState().select([]);
    await tick();
    calls.length = 0;
    window.dispatchEvent(new Event("pointerdown"));
    useEditor.getState().select(["1:a"]);
    useEditor.getState().select(["1:a", "1:b"]);
    await tick();
    expect(calls).toEqual([]);
    window.dispatchEvent(new Event("pointerup"));
    await tick();
    expect(calls).toEqual([[[], ["1:a", "1:b"]]]);
  });

  it("the app's own selections (commands, undo, page switches) are not steps", async () => {
    asSystem(() => useEditor.getState().select(["1:c"]));
    useEditor.setState({ pageId: "0:2", selection: [] });
    await tick();
    expect(calls).toEqual([]);
    useEditor.setState({ pageId: "0:1" });
  });

  it("a pending step goes out before a command (flushSelection), and back-and-forth sends nothing", async () => {
    window.dispatchEvent(new Event("pointerdown"));
    useEditor.getState().select(["1:d"]);
    flushSelection(); // what `run` does first
    expect(calls).toEqual([[[], ["1:d"]]]);
    useEditor.getState().select(["1:e"]);
    useEditor.getState().select(["1:d"]);
    window.dispatchEvent(new Event("pointerup"));
    await tick();
    expect(calls).toHaveLength(1);
  });

  it("does not send a pending marquee to a new session after navigation", async () => {
    asSystem(() => useEditor.getState().select(["1:a"]));
    window.dispatchEvent(new Event("pointerdown"));
    useEditor.getState().select(["1:b"]);
    active = { ...session };
    asSystem(() => useEditor.getState().select([]));
    window.dispatchEvent(new Event("pointerup"));
    await tick();
    expect(calls).toEqual([]);
    useEditor.getState().select(["1:b"]);
    await tick();
    expect(calls).toEqual([[[], ["1:b"]]]);
  });
});
