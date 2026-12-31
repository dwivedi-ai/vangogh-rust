import { scene } from "../doc/test-utils";
import type { RunState } from "@vangogh/engine";
import { TooltipProvider } from "@vangogh/ui";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { RunActions } from "./AiControls";
import { resetDecisions, useDecisions } from "../review/decisions";
import { StatusLine } from "../canvas/StatusLine";
import { useEditor } from "../store";
import { useStatusLine } from "../messages";

const session = { getActivity: () => ({ runs: new Map([["R1", run()]]) }), aiAccept: vi.fn(async () => ({})), aiReject: vi.fn(async () => undefined) };
vi.mock("../doc/useFileSync", async (orig) => ({ ...(await orig<object>()), activeSession: () => session, docSnapshot: () => ({ doc: scene({}) }) }));

const run = (gate: string | null = null): RunState =>
  ({ info: { runId: "R1", status: "awaitingReview", gate }, ops: [{ op: "delete", id: "1:1" }], events: [], base: {} }) as unknown as RunState;

const ui = (gate: string | null = null) =>
  render(
    <TooltipProvider>
      <RunActions run={run(gate)} changes={3} />
      <StatusLine />
    </TooltipProvider>,
  );

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  resetDecisions();
  useStatusLine.setState({ message: null });
  vi.useRealTimers();
  vi.clearAllMocks();
});

describe("RunActions (Decision Kit)", () => {
  it("never turns a focused Review button into Reject or Accept as a preview loads", () => {
    const pending: RunState = { ...run(), ops: [], preview: { count: 1 } };
    const view = render(<RunActions run={pending} />);
    const review = screen.getByRole("button", { name: "Review" });
    expect(screen.getByRole("button", { name: "Reject" }).hasAttribute("disabled")).toBe(true);
    review.focus();
    view.rerender(<RunActions run={run("Deletes a layer")} />);
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Review" }));
    view.rerender(<RunActions run={run()} />);
    expect(review.isConnected).toBe(false);
    expect(screen.getByRole("button", { name: "Accept" })).not.toBe(document.activeElement);
    expect(useDecisions.getState().list).toEqual([]);
  });

  it("Accept is the primary answer, Reject a filled secondary key, and neither has the focus", () => {
    ui();
    const accept = screen.getByRole("button", { name: "Accept" });
    const reject = screen.getByRole("button", { name: "Reject" });
    expect(accept.dataset.variant).toBe("primary");
    expect(reject.dataset.variant).toBe("secondary");
    expect(document.activeElement).not.toBe(accept);
  });

  it("Accept shows at once with Undo in the status line, and lands after the window", async () => {
    ui();
    fireEvent.click(screen.getByRole("button", { name: "Accept" }));
    expect(screen.getByText("Accepted 3 changes")).toBeTruthy(); // the status line
    expect(session.aiAccept).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Undo" }));
    expect(useDecisions.getState().list).toEqual([]);
    expect(screen.getByText("Undone. Nothing was applied; the suggestion is back.")).toBeTruthy();
    await act(() => vi.advanceTimersByTimeAsync(5000));
    expect(session.aiAccept).not.toHaveBeenCalled();
    expect(screen.getByRole("button", { name: "Accept" })).toBeTruthy(); // the suggestion is back
  });

  it("a destructive suggestion opens the Review panel before accepting", () => {
    useEditor.setState({ reviewPanel: false, reviewRunId: null });
    ui("Deletes 12 layers");
    expect(screen.queryByRole("button", { name: "Accept" })).toBeNull();
    expect(screen.queryByRole("button", { name: /hold/i })).toBeNull();
    const review = screen.getByRole("button", { name: "Review" });
    // Review takes Accept's slot and weight; Reject stays quiet.
    expect(review.dataset.variant).toBe("primary");
    expect(screen.getByRole("button", { name: "Reject" }).dataset.variant).toBe("secondary");
    fireEvent.click(review);
    expect(useDecisions.getState().list).toEqual([]); // nothing decided
    expect(useEditor.getState()).toMatchObject({ reviewPanel: true, reviewRunId: "R1" });
  });
});
