import { scene } from "../doc/test-utils";
import type { RunState } from "@vangogh/engine";
import { TooltipProvider } from "@vangogh/ui";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetDecisions, undoPendingDecision } from "./decisions";
import { useStatusLine } from "../messages";
import type { ActivitySnapshot, DocSnapshot } from "../doc/session";
import { useEditor } from "../store";
import { ReviewCard } from "./ReviewCard";

const canvas = { doc: scene({ "1:1": ["rectangle", {}] }), version: 1 } as DocSnapshot;
const session = {
  getActivity: () => ({ runs: new Map([["R1", run()]]), pending: 0 }),
  loadPreview: vi.fn(), aiAccept: vi.fn(async () => ({})), aiReject: vi.fn(async () => undefined),
};
vi.mock("../doc/useFileSync", async (orig) => ({
  ...(await orig<object>()), activeSession: () => session, docSnapshot: () => canvas,
  useDoc: (select: (s: DocSnapshot) => unknown) => select(canvas),
  useActivity: (select: (s: ActivitySnapshot) => unknown) => select(session.getActivity()),
}));

const run = (gate: string | null = null): RunState =>
  ({ info: { runId: "R1", status: "awaitingReview", gate, summary: "Made the button blue." }, ops: [{ op: "delete", id: "1:1" }], events: [], base: {} }) as unknown as RunState;

const ui = (gate: string | null = null) =>
  render(
    <TooltipProvider>
      <ReviewCard run={run(gate)} />
    </TooltipProvider>,
  );

beforeEach(() => {
  vi.useFakeTimers();
  useEditor.setState({ reviewRunId: "R1", reviewView: "after" });
});
afterEach(() => {
  resetDecisions();
  useStatusLine.setState({ message: null });
  vi.useRealTimers();
  vi.clearAllMocks();
});

describe("ReviewCard (Decision Kit)", () => {
  it("shows the On canvas indicator only while the alternative is visible", () => {
    useEditor.setState({ reviewView: "before" });
    ui();
    expect(screen.queryByText(/^Previewing/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Show on canvas" }));
    // A-09b: count and location are one outcome; the link gives way to it.
    expect(screen.getByText(/^Previewing .+ on canvas$/)).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Show on canvas" })).toBeNull();
    expect(useEditor.getState().reviewView).toBe("after");
  });

  it("puts Reject and Review (a destructive suggestion) in one row of two equal columns", () => {
    const { container } = ui("Deletes the screen “Login”");
    const answers = container.querySelector(".run-card__answers")!;
    expect([...answers.children].map((c) => c.textContent)).toEqual(["Reject", "Review changes"]);
    // A-09b: clean labels in chat (no glyphs); Reject a filled secondary key, the forward answer primary.
    expect(answers.querySelectorAll("svg").length).toBe(0);
    expect([...answers.children].map((c) => c.getAttribute("data-variant"))).toEqual(["secondary", "primary"]);
  });

  it("shows the decision everywhere at once while it waits, and the answers again on Undo", () => {
    const { container } = ui();
    fireEvent.click(screen.getByRole("button", { name: "Accept" }));
    // A-09b: one receipt in the answers' row (same row, so nothing moves), no badge; the
    // review glyph stops being amber (nothing is pending).
    expect(container.querySelector(".run-card__icon")?.hasAttribute("data-decided")).toBe(true);
    expect(container.querySelector(".bui-badge")).toBeNull();
    expect(screen.getByRole("status").textContent).toBe("Accepted. Applies in a moment");
    expect(screen.queryByRole("button", { name: "Accept" })).toBeNull();
    expect(container.querySelector(".run-card")?.getAttribute("data-status")).toBe("decided");
    act(() => void undoPendingDecision());
    expect(container.querySelector(".run-card__icon")?.hasAttribute("data-decided")).toBe(false);
    expect(screen.queryByText(/^Accepted/)).toBeNull();
    expect(screen.getByRole("button", { name: "Accept" })).toBeTruthy();
    expect(container.querySelector(".run-card")?.getAttribute("data-status")).toBe("review");
  });

  it("a reject reads as one too", () => {
    ui();
    fireEvent.click(screen.getByRole("button", { name: "Reject" }));
    expect(screen.getByRole("status").textContent).toBe("Rejected. Discarded in a moment");
  });
});
