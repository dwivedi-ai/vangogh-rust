import { SyncError, UNCONFIRMED } from "@vangogh/engine";
import { usePreview } from "./preview";
import { beforeEach, describe, expect, it, vi } from "vitest";

const toast = vi.fn();
const exec = vi.fn();
const session = { exec };
vi.mock("@vangogh/ui", async (orig) => ({ ...(await orig<typeof import("@vangogh/ui")>()), toast: (...a: unknown[]) => toast(...a) }));
vi.mock("./useFileSync", async (orig) => ({ ...(await orig<typeof import("./useFileSync")>()), activeSession: () => session }));

const { opacityForDigit, OPACITY_CHAIN_MS, run, serial } = await import("./actions");

describe("run", () => {
  beforeEach(() => {
    toast.mockReset();
    exec.mockReset();
  });

  it("keeps a newer slider preview when the preceding key's acknowledgement arrives before keyup", async () => {
    const preview = usePreview.getState();
    const clear = ["1:1", "1:2"];
    const command = { command: "node.setPaints", args: {} };
    const opacity = (a: number) => ({ fills: [{ type: "solid" as const, opacity: 1, visible: true, color: { r: 0, g: 0, b: 0, a } }] });
    preview.set({ "1:1": opacity(0.9), "1:2": opacity(0.9) });
    exec.mockResolvedValue({ txId: "saved" });
    const first = run(command, { clear });
    preview.set({ "1:1": opacity(0.8) });
    await first;
    expect(usePreview.getState().explicit).toEqual({ "1:1": opacity(0.8) });
    await run(command, { clear });
    expect(usePreview.getState().explicit).toEqual({});
  });

  it("doesn't report `no_op` (the document already is what was asked) as an error (H1 W11)", async () => {
    exec.mockRejectedValueOnce(new SyncError("no_op", "the network didn't change"));
    expect(await run({ command: "vector.setNetwork", args: {} })).toBeNull();
    expect(toast).not.toHaveBeenCalled();
    // A real failure still says so.
    exec.mockRejectedValueOnce(new SyncError("invalid_args", "bad"));
    await run({ command: "node.rename", args: {} });
    expect(toast).toHaveBeenCalledWith(expect.objectContaining({ tone: "danger", title: "Couldn't rename" }));
  });

  it("doesn't report a change the reconnect left unconfirmed: the resynced canvas shows it (H1 W10)", async () => {
    exec.mockRejectedValueOnce(new SyncError(UNCONFIRMED, "the connection dropped"));
    expect(await run({ command: "node.translate", args: {} })).toBeNull();
    expect(toast).not.toHaveBeenCalled();
  });
});

describe("a field's ↑/↓ presses are one undo step (UF2.35, Figma)", async () => {
  const { NumberInput } = await import("@vangogh/ui");
  const { fireEvent, render, screen, cleanup } = await import("@testing-library/react");
  const { createElement, useState } = await import("react");
  // A field bound like the panels' (its value follows what it sent).
  const Field = ({ label }: { label: string }) => {
    const [value, setValue] = useState(100);
    return createElement(NumberInput, {
      ariaLabel: label,
      label,
      value,
      onChange: (v: number) => {
        setValue(v);
        void run({ command: "node.setGeometry", args: { v } });
      },
    });
  };
  const { beginUndoGroup, endUndoGroup } = await import("./actions");
  const groups = () => exec.mock.calls.map((c) => (c[2] as { undoGroup?: string }).undoGroup);

  it("presses in one field share a group until it blurs or a value is typed; other commands don't join", async () => {
    exec.mockReset();
    exec.mockResolvedValue({ txId: "t" });
    render(createElement("div", null, createElement(Field, { label: "W" }), createElement(Field, { label: "H" })));
    const w = screen.getByLabelText("W");
    const h = screen.getByLabelText("H");
    fireEvent.focus(w);
    for (let i = 0; i < 3; i++) fireEvent.keyDown(w, { key: "ArrowUp" });
    await run({ command: "node.rename", args: {} }); // not a press: its own step
    fireEvent.keyDown(w, { key: "ArrowDown", shiftKey: true });
    fireEvent.change(w, { target: { value: "120" } });
    fireEvent.keyDown(w, { key: "Enter" }); // typed: its own step, and the next press starts a new run
    fireEvent.keyDown(w, { key: "ArrowUp" });
    fireEvent.blur(w);
    fireEvent.focus(h);
    fireEvent.keyDown(h, { key: "ArrowUp" });
    fireEvent.blur(h);
    fireEvent.focus(w);
    fireEvent.keyDown(w, { key: "ArrowUp" });
    const g = groups();
    expect(g).toHaveLength(9);
    const [a, , , rename, b, typed, c, d, e] = g;
    expect(a).toMatch(/^field:/);
    expect(g.slice(0, 3)).toEqual([a, a, a]);
    expect(rename).toBeUndefined();
    expect(b).toBe(a); // the server ends the group at the rename step: this press starts a new one
    expect(typed).toBeUndefined();
    expect(new Set([a, c, d, e]).size).toBe(4);
    cleanup();
  });

  it("a gesture's open group (a new text) takes the presses", async () => {
    exec.mockReset();
    exec.mockResolvedValue({ txId: "t" });
    render(createElement(NumberInput, { ariaLabel: "Size", label: "S", value: 16, onChange: (v: number) => void run({ command: "text.setStyle", args: { v } }) }));
    const group = beginUndoGroup("text");
    fireEvent.keyDown(screen.getByLabelText("Size"), { key: "ArrowUp" });
    endUndoGroup(group);
    expect(groups()).toEqual([group]);
    cleanup();
  });
});

describe("smart duplicate (Figma, UF2.3)", async () => {
  const { smartDuplicateOffset } = await import("./actions");
  const { scene } = await import("./test-utils");
  const d = scene({ o: ["rectangle", { x: 0, y: 0, w: 10, h: 10 }], c: ["rectangle", { x: 40, y: 15, w: 10, h: 10 }], other: ["rectangle", { x: 0, y: 99, w: 10, h: 10 }] });

  it("repeats the offset between the latest copies and their originals", () => {
    expect(smartDuplicateOffset(d, ["c"], { originals: ["o"], copies: ["c"] })).toEqual({ dx: 40, dy: 15 });
  });

  it("leaves an automatic placement to the server until the user moves the copies", () => {
    const last = { originals: ["o"], copies: ["c"], placed: { x: 40, y: 15 } };
    expect(smartDuplicateOffset(d, ["c"], last)).toBeNull();
    expect(smartDuplicateOffset(d, ["c"], { ...last, placed: { x: 40, y: 0 } })).toEqual({ dx: 40, dy: 15 });
  });

  // A 10×10 box centred on (cx, cy), turned `deg` counter-clockwise (Figma's convention).
  const turnedAt = (cx: number, cy: number, deg: number) => {
    const r = (deg * Math.PI) / 180;
    const [a, b, c, dd] = [Math.cos(r), -Math.sin(r), Math.sin(r), Math.cos(r)];
    return { a, b, c, d: dd, e: cx - (a * 5 + c * 5), f: cy - (b * 5 + dd * 5) };
  };
  it("repeats a rotation step too, offset by centers (UF2.3b)", () => {
    const r = scene({ o: ["rectangle", { x: 0, y: 0, w: 10, h: 10 }], c: ["rectangle", { w: 10, h: 10, transform: turnedAt(45, 5, 15) }] });
    const step = smartDuplicateOffset(r, ["c"], { originals: ["o"], copies: ["c"] })!;
    expect(step.dx).toBe(40);
    expect(step.dy).toBe(0);
    expect(step.degrees).toBeCloseTo(15);
    // Turned in place only: still a step.
    const turned = scene({ o: ["rectangle", { x: 0, y: 0, w: 10, h: 10 }], c: ["rectangle", { w: 10, h: 10, transform: turnedAt(5, 5, -30) }] });
    expect(smartDuplicateOffset(turned, ["c"], { originals: ["o"], copies: ["c"] })).toEqual({ dx: 0, dy: 0, degrees: -30 });
  });

  it("only for the latest copies, and not when they sit on their originals", () => {
    expect(smartDuplicateOffset(d, ["other"], { originals: ["o"], copies: ["c"] })).toBeNull();
    expect(smartDuplicateOffset(d, ["c"], null)).toBeNull();
    expect(smartDuplicateOffset(d, ["o"], { originals: ["o"], copies: ["o"] })).toBeNull();
    expect(smartDuplicateOffset(d, ["c"], { originals: ["gone"], copies: ["c"] })).toBeNull();
  });
});

describe("opacity keys (Figma: 1–9 = 10–90%, 0 = 100%, 00 = 0%, two quick digits = that %)", () => {
  it("maps single and chained digits", () => {
    expect(opacityForDigit(5, 1000, null)).toBe(0.5);
    expect(opacityForDigit(0, 1000, null)).toBe(1);
    expect(opacityForDigit(0, 1100, { digit: 0, at: 1000 })).toBe(0);
    expect(opacityForDigit(5, 1100, { digit: 4, at: 1000 })).toBe(0.45);
    expect(opacityForDigit(5, 1000 + OPACITY_CHAIN_MS, { digit: 4, at: 1000 })).toBe(0.5); // too slow: a new press
  });
});

describe("serial (⌘D ⌘D race: the second must see the first one's selection)", () => {
  it("starts each action after the previous one has fully finished, select included", async () => {
    let selection = "A";
    const seen: string[] = [];
    // Like duplicateSelection: read the selection, await the server, then select the result
    // a few microtasks later (the continuation that used to run after the next ⌘D read).
    const dup = serial(async () => {
      const from = selection;
      seen.push(from);
      await new Promise((r) => setTimeout(r, 5));
      await Promise.resolve();
      selection = `${from}'`;
    });
    await Promise.all([dup(), dup(), dup()]);
    expect(seen).toEqual(["A", "A'", "A''"]);
  });

  it("keeps going after a failed action", async () => {
    const order: number[] = [];
    const ok = serial(async (n: number) => void order.push(n));
    const bad = serial(async () => {
      throw new Error("boom");
    });
    await Promise.allSettled([ok(1), bad(), ok(2)]);
    expect(order).toEqual([1, 2]);
  });
});

describe("select inverse / all matching (UF2.23)", async () => {
  const { inverseSelection, matchingLayers } = await import("./actions");
  const { scene, PAGE } = await import("./test-utils");
  const red = [{ type: "solid" as const, color: { r: 1, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }];
  const d = scene({
    f: ["frame", { w: 500, h: 500, children: { a: ["rectangle", { fills: red }], b: ["rectangle", { fills: red }], c: ["ellipse", { fills: red }], l: ["rectangle", { fills: red, locked: true }] } }],
    g: ["rectangle", { x: 600, fills: red }],
    h: ["rectangle", { x: 700 }],
  });
  it("inverse: the selection's unselected siblings (unlocked, visible)", () => {
    expect(inverseSelection(d, PAGE, ["a"])).toEqual(["b", "c"]);
    expect(inverseSelection(d, PAGE, [])).toEqual(["f", "g", "h"]);
  });
  it("matching: same kind and paints anywhere on the page", () => {
    expect(matchingLayers(d, PAGE, ["a"])).toEqual(["a", "b", "g"]);
    expect(matchingLayers(d, PAGE, ["c"])).toEqual(["c"]);
  });
});
