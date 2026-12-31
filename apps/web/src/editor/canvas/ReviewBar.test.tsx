import type { RunState } from "@vangogh/engine";
import { TooltipProvider } from "@vangogh/ui";
import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ActivitySnapshot, DocSnapshot } from "../doc/session";
import { scene } from "../doc/test-utils";
import { useEditor } from "../store";
import { ReviewBar } from "./ReviewBar";

const canvas = { doc: scene({ "1:1": ["rectangle", {}] }), version: 1 } as DocSnapshot;
let runs = new Map<string, RunState>();
vi.mock("../doc/useFileSync", async (orig) => ({
  ...(await orig<object>()), activeSession: () => ({ getActivity: () => ({ runs }), loadPreview: vi.fn() }), docSnapshot: () => canvas,
  useDoc: (select: (s: DocSnapshot) => unknown) => select(canvas),
  useActivity: (select: (s: ActivitySnapshot) => unknown) => select({ runs, pending: 0 }),
}));

vi.mock("../../api/queries", async (orig) => ({ ...(await orig<object>()), useAiStatus: () => ({}) }));

const run = (id: string, gate: string | null = null): RunState => ({
  info: { runId: id, status: "awaitingReview", gate, summary: `Suggestion ${id}`, sessionId: "S", prompt: "p" },
  ops: [{ op: "delete", id: "1:1" }], events: [], base: {},
}) as unknown as RunState;

function ui(r: RunState) {
  return render(<TooltipProvider><ReviewBar review={{ run: r, ops: r.ops, preview: { count: 3, failed: 0 } as never }} /></TooltipProvider>);
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"] });
  vi.setSystemTime(new Date("2026-01-15T12:00:00Z"));
});
afterEach(() => vi.useRealTimers());
afterEach(() => useEditor.setState({ reviewPanel: false, reviewRunId: null }));

describe("ReviewBar (R-01)", () => {
  it("reads summary, count, comparison, Discuss, then a raised Reject key and primary Accept (C-01 777:1)", () => {
    runs = new Map([["R1", run("R1")]]);
    ui(runs.get("R1")!);
    const bar = screen.getByRole("region", { name: "AI suggestion" });
    expect(bar.textContent).toContain("Suggestion R1");
    expect(screen.getByRole("radiogroup", { name: "Show the canvas" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Discuss" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Reject" }).dataset.variant).toBe("secondary");
    expect(screen.getByRole("button", { name: "Accept" }).dataset.variant).toBe("primary");
    fireEvent.click(screen.getByRole("button", { name: /3 changes waiting/ }));
    expect(useEditor.getState()).toMatchObject({ reviewPanel: true, reviewRunId: "R1" });
  });

  it("puts Review in Accept's place for a gated suggestion and keeps its count passive", () => {
    runs = new Map([["R1", run("R1", "Deletes 1 layer")]]);
    ui(runs.get("R1")!);
    expect(screen.queryByRole("button", { name: /accept/i })).toBeNull();
    expect(screen.getByRole("button", { name: "Review" }).dataset.variant).toBe("primary");
    expect(screen.queryByRole("button", { name: /changes/ })).toBeNull();
    expect(screen.getByText("3 changes · Deletes 1 layer")).toBeTruthy();
  });

  it("shows a working run's steps and time first, beside Stop, so a long activity never hides them", () => {
    const working = run("R1");
    ui({ ...working, events: [{ kind: "text", text: "Aligning the cards" }],
      info: { ...working.info, status: "running", stepCount: 4, createdAt: new Date(Date.now() - 65_000).toISOString() } } as unknown as RunState);
    expect(screen.getByText(/Aligning the cards/).textContent).toMatch(/^4 steps · 1m \ds · Aligning the cards/);
    expect(screen.getByRole("button", { name: "Stop" })).toBeTruthy();
  });

  it("names an outside agent as it names itself", () => {
    const working = run("R1");
    ui({ ...working, info: { ...working.info, status: "running", provider: "external", model: "external:claude-code", createdAt: new Date().toISOString() } } as unknown as RunState);
    expect(screen.getByText("claude-code is working")).toBeTruthy();
  });

  it("offers the suggestion picker for several, and steps aside while the Review panel is open", () => {
    runs = new Map([["R1", run("R1")], ["R2", run("R2")]]);
    const view = ui(runs.get("R2")!);
    expect(screen.getByRole("button", { name: /^Suggestion 2 of 2/ })).toBeTruthy();
    useEditor.setState({ reviewPanel: true });
    view.rerender(<TooltipProvider><ReviewBar review={{ run: runs.get("R2")!, ops: [], preview: { count: 3, failed: 0 } as never }} /></TooltipProvider>);
    expect(screen.queryByRole("region", { name: "AI suggestion" })).toBeNull();
  });
});
