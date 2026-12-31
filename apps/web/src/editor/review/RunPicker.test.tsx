import type { Op, RunState } from "@vangogh/engine";
import { TooltipProvider } from "@vangogh/ui";
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { scene } from "../doc/test-utils";
import { pickerRows, proposalName, RunPicker, stagedChanges } from "./RunPicker";

const doc = scene({ "1:1": ["rectangle", { name: "Pay" }] });
vi.mock("../doc/useFileSync", async (orig) => ({
  ...(await orig<object>()),
  activeSession: () => null,
  useDoc: (select: (s: unknown) => unknown) => select({ doc, version: 0 }),
}));

const at = (minute: number) => new Date(2026, 11, 15, 14, minute).toISOString();
function run(id: string, prompt: string, summary: string | null, ops: Op[] = [{ op: "set", id: "1:1", path: "opacity", value: 0.5 }], minute = 0): RunState {
  return { info: { runId: id, status: "awaitingReview", prompt, summary, scope: [], createdAt: at(minute), finishedAt: at(minute + 1) }, ops, events: [] } as unknown as RunState;
}
const time = (minute: number) => new Date(at(minute)).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });

describe("RunPicker (M-01)", () => {
  it("tells identical summaries apart by their requests, then by their number", () => {
    const rows = pickerRows([
      run("1", "Make the pay button trustworthy", "Added a note", undefined, 2),
      run("2", "Make the pay button red #D92D20", "Added a note", undefined, 7),
      run("3", "Make the pay button red #D92D20", "Added a note", undefined, 12),
      run("4", "Tighten the card", "Tightened the card spacing", undefined, 20),
    ]);
    expect(rows.map((r) => r.name)).toEqual(["Make the pay button trustworthy", "Make the pay button red #D92D20", "Make the pay button red #D92D20", "Tightened the card spacing"]);
    expect(rows[0]!.meta).toBe(`1 change · ${time(3)}`);
    expect(rows[1]!.meta).toBe(`Suggestion 2 · 1 change · ${time(8)}`);
    expect(rows[2]!.meta).toBe(`Suggestion 3 · 1 change · ${time(13)}`);
  });

  it("names directions first and omits a count it doesn't know yet", () => {
    const a = run("A", "Direction A\nTry a calmer card", "Calmer card");
    expect(proposalName(a)).toBe("Direction A");
    const draft = { ...run("B", "Direction B\nTry a bolder card", null, []), preview: { count: 9 } } as RunState;
    const rows = pickerRows([a, draft]);
    expect(rows.map((r) => r.name)).toEqual(["Direction A · Calmer card", "Direction B"]);
    expect(rows[1]!.meta).toBe(time(1));
  });

  it("counts changes the way the review does: new trees, changed and removed layers", () => {
    const ops: Op[] = [
      { op: "create", node: { id: "9:1", parent: "1:1" } as never },
      { op: "create", node: { id: "9:2", parent: "9:1" } as never },
      { op: "set", id: "9:2", path: "opacity", value: 1 },
      { op: "set", id: "1:1", path: "opacity", value: 1 },
      { op: "set", id: "1:1", path: "rotation", value: 1 },
      { op: "delete", id: "1:5" },
    ];
    expect(stagedChanges(run("x", "x", null, ops))).toBe(3);
    expect(stagedChanges(run("y", "y", null, []))).toBeNull();
  });

  it("shows the compact count with the whole name, a reserved preview slot and a search from twelve", () => {
    const many = Array.from({ length: 12 }, (_, i) => run(`R${i}`, `Request ${i}`, `Summary ${i}`)).reverse();
    render(<TooltipProvider><RunPicker runs={many} selected="R2" /></TooltipProvider>);
    const trigger = screen.getByRole("button", { name: "Suggestion 3 of 12" });
    expect(trigger.textContent).toBe("3 of 12");
    fireEvent.keyDown(trigger, { key: "Enter" });
    expect(screen.getAllByRole("menuitemradio")).toHaveLength(12);
    expect(document.querySelectorAll(".rv-picker__menu .rv-thumb")).toHaveLength(12);
    expect(screen.getByRole("searchbox", { name: "Find a suggestion" })).toBeTruthy();
    fireEvent.change(screen.getByRole("searchbox", { name: "Find a suggestion" }), { target: { value: "summary 1" } });
    expect(screen.getAllByRole("menuitemradio").map((r) => r.getAttribute("aria-label")?.split(",")[0])).toEqual(["Summary 1", "Summary 10", "Summary 11"]);
    expect(screen.getByRole("menuitemradio", { name: /^Summary 1,/ }).getAttribute("aria-checked")).toBe("false");
  });
});
