import type { RunInfo, RunState, WorkReceipt } from "@vangogh/engine";
import { TooltipProvider } from "@vangogh/ui";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { SessionRun } from "../../api/types";
import { RunMessages } from "./RunMessages";

vi.mock("../doc/useFileSync", async (orig) => ({
  ...(await orig<object>()),
  useDoc: (select: (s: unknown) => unknown) => select({ doc: null, version: 0 }),
}));
vi.mock("./skills", async (orig) => ({ ...(await orig<object>()), useProjectSkills: () => [] }));
vi.mock("../versions/VersionsPanel", () => ({ RunVersionLink: () => <button type="button" className="msg__version">Version</button> }));
vi.mock("./RememberAnswer", () => ({ RememberAnswer: () => <button type="button">Remember…</button> }));
vi.mock("../../api/queries", async (orig) => ({ ...(await orig<object>()), useFile: (id: string) => ({ data: id === "F2" ? { name: "Checkout" } : undefined }),
  useAiStatus: () => ({ data: { runtimes: { codex: { usage: { fiveHour: 0.18, sevenDay: 0.42 } } } } }) }));

const base = {
  runId: "R1", sessionId: "S", projectId: "P", fileId: "F", prompt: "Make Pay 52 px tall.", scope: [], provider: "codex", model: "gpt-5",
  effort: "high", inputRevision: 7, createdAt: "2026-12-15T10:00:00Z", finishedAt: "2026-12-15T10:00:03Z",
  usage: { inputTokens: 5000, outputTokens: 200 }, steps: [{ tool: "markup_apply", ok: true, summary: "Set height" }],
  text: "I'll check the spacing first.",
} as const;

function ui(over: Partial<RunInfo & SessionRun>, latest = true, live: RunState | null = null) {
  const run = { ...base, ...over } as unknown as SessionRun;
  return render(<TooltipProvider><RunMessages busy={false} projectId="P" run={run} live={live} fileId="F" sessionId="S" onFork={vi.fn()} latest={latest} /></TooltipProvider>);
}

const repair = [
  { tool: "markup_apply", ok: false, summary: "error: Missing path coordinate" },
  { tool: "markup_apply", ok: true, summary: "Drew path" },
];
const checked: WorkReceipt = { state: "checked", execution: "finished", remaining: [], resolved: [], base: 7 };

it("counts a working run's steps and time in the finished run's line, with the fullest allowance", () => {
  vi.useFakeTimers({ now: Date.parse(base.createdAt) + 192_000 });
  try {
    ui({ status: "running", stepCount: 12, finishedAt: null });
    expect(screen.getByRole("timer").textContent).toBe("12 steps · 3m 12s · 7-day 42% used");
    act(() => vi.advanceTimersByTime(1000));
    expect(screen.getByRole("timer").textContent).toContain("3m 13s");
  } finally {
    vi.useRealTimers();
  }
});

it("leaves out what is not known yet: no steps, no reported allowance", () => {
  ui({ status: "running", stepCount: 0, provider: undefined, createdAt: new Date().toISOString(), finishedAt: null });
  expect(screen.getByRole("timer").textContent).toMatch(/^\ds$/);
});

describe("work receipts", () => {
  it("folds every step away except a refused change nothing made", () => {
    const steps = [...repair,
      { tool: "get_node", ok: false, summary: "node not found; pass an existing id like \"3:17\"" },
      { tool: "node_resize", ok: false, summary: "error: Pay is locked" },
      { tool: "finish", ok: false, summary: "finish refused: Check contrast on Pay" },
      { tool: "finish", ok: true, summary: "Submitted" },
    ];
    const { container } = ui({ status: "awaitingReview", steps, stepCount: steps.length, work: { ...checked, refused: [{ step: 3 }] } });
    const toggle = screen.getByRole("button", { name: /^6 steps/ });
    const reveal = vi.fn();
    toggle.closest<HTMLElement>(".steps")!.scrollIntoView = reveal;
    const folded = () => {
      expect(screen.getByText("1 change refused and not made")).toBeTruthy();
      expect(screen.getByText("Pay is locked")).toBeTruthy();
      expect(container.querySelectorAll(".step")).toHaveLength(1);
    };
    folded();
    fireEvent.click(toggle);
    expect(reveal).toHaveBeenCalledWith({ block: "nearest" });
    expect(container.querySelectorAll(".step")).toHaveLength(steps.length);
    expect(container.querySelectorAll(".step[data-state='error']")).toHaveLength(4);
    expect(screen.getAllByText("Pay is locked")).toHaveLength(1);
    expect(screen.getByText("Missing path coordinate").closest(".step")?.getAttribute("title")).toContain("error: Missing path coordinate");
    expect(screen.getByText("Submit for review")).toBeTruthy();
    fireEvent.click(toggle);
    folded();
    expect(reveal).toHaveBeenCalledTimes(1);
  });

  it("shows what was left on purpose, with the reason, whether or not it is applied", () => {
    for (const status of ["awaitingReview", "applied"] as const) {
      const view = ui({ status, work: { ...checked, kept: [{ layers: ["2:1"], why: "The original is this pale" }] } });
      // Applied, the layers follow as links. The sentence names them only where nothing follows.
      const listed = status === "applied";
      expect(screen.getByText(`Left on purpose · The original is this pale${listed ? "" : " · 2:1"}`)).toBeTruthy();
      expect(screen.queryAllByRole("button", { name: "2:1" })).toHaveLength(listed ? 1 : 0);
      expect(screen.queryByText(/not been verified|needs attention/)).toBeNull();
      view.unmount();
    }
    ui({ status: "awaitingReview", work: { ...checked, refused: [{ step: 9, flagged: true }] } });
    expect(screen.getByText("A problem vanGogh found was not shown to be fixed")).toBeTruthy();
    expect(screen.queryByText(/not made/)).toBeNull();
  });

  it("does not claim automatic application was submitted for review", () => {
    const steps = [...repair, { tool: "finish", ok: true, summary: "Done" }];
    ui({ status: "applied", mode: "apply", steps, work: checked, stepCount: steps.length });
    fireEvent.click(screen.getByRole("button", { name: /^3 steps/ }));
    expect(screen.getByText("Finish")).toBeTruthy();
    expect(screen.queryByText("Submit for review")).toBeNull();
  });

  it("keeps independent results for two groups with identical wording", () => {
    const common = { expected: "Align rows", check: { align: "left" as const } };
    const work: WorkReceipt = { ...checked, state: "partial", commitments: [
      { ...common, id: "a", targets: ["2:1", "2:2"], result: { state: "passed", subjects: 2 } },
      { ...common, id: "b", targets: ["2:3", "2:4"], result: { state: "unverified", reason: "Hidden." } },
    ] };
    ui({ status: "awaitingReview", work });
    expect(screen.getByText("Still open · Align rows").parentElement?.textContent).toContain("Hidden.");
    // The passed group folds into one receipt line; its details open on request.
    expect(screen.queryByText("Align rows")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Checked: 2 layers, left-aligned, all visible" }));
    expect(screen.getByText("Align rows").parentElement?.textContent).toContain("layout passed");
  });

  it("shows only the measured claims as passed and keeps failed checks open after acceptance", () => {
    const work: WorkReceipt = { ...checked, state: "partial", commitments: [
      { id: "tone", expected: "Feels calm", targets: ["2:1"], result: { state: "unverified", reason: "Only linked." } },
      { id: "count", expected: "Three rows", targets: ["2:1"], check: { count: 3, children: true }, result: { state: "passed", subjects: 3 } },
      { id: "gap", expected: "8 px gaps", targets: ["2:1"], check: { gapY: 8, children: true }, result: {
        state: "failed", subjects: 3, failures: 1, examples: [{ property: "gapY", against: "2:3", target: "2:4", actual: 24, expected: 8 }],
      } },
    ] };
    for (const status of ["awaitingReview", "applied"] as const) {
      const view = ui({ status, work });
      expect(screen.getByText("Still open · 8 px gaps")).toBeTruthy();
      expect(screen.getByText("2:3 → 2:4 · vertical gap 24 px, expected 8 px")).toBeTruthy();
      expect(screen.queryByText("Submitted layout passed · 3 layers")).toBeNull();
      fireEvent.click(screen.getByRole("button", { name: "Checked: 3 layers, all visible" }));
      expect(screen.getByText("Submitted layout passed · 3 layers")).toBeTruthy();
      expect(screen.getByText("Unverified · Only linked.")).toBeTruthy();
      expect(screen.queryByText("An update still needs attention.")).toBeNull();
      view.unmount();
    }
    ui({ status: "reverted", work });
    expect(screen.queryByText(/Submitted layout/)).toBeNull();
  });

  it("folds a checked run into one receipt line and asks a person only what to look at", () => {
    const rows = { id: "rows", expected: "Three rows, 8 px apart", targets: ["2:1"],
      check: { children: true, count: 3, align: "left" as const, gapY: 8 } };
    ui({ status: "applied", work: { ...checked, commitments: [{ ...rows, result: { state: "passed", subjects: 3 } }] } });
    const line = screen.getByRole("button", { name: "Checked: 3 layers, 8 px gaps, left-aligned, all visible" });
    expect(line.getAttribute("aria-expanded")).toBe("false");
    expect(screen.queryByText("Three rows, 8 px apart")).toBeNull();
    fireEvent.click(line);
    expect(screen.getByText("Three rows, 8 px apart")).toBeTruthy();
    cleanup();
    const unseen = { ...rows, result: { state: "unseen" as const, layer: "2:1", cause: "image" as const } };
    ui({ status: "awaitingReview", work: { ...checked, state: "unverified", commitments: [unseen] } });
    expect(screen.getByText("Look at 2:1: an image there did not load, so vanGogh could not check that it shows.")).toBeTruthy();
    expect(screen.queryByText(/Still open/)).toBeNull();
    expect(screen.queryByText("The final result has not been verified.")).toBeNull();
    expect(screen.queryByRole("button", { name: /^Checked/ })).toBeNull();
  });

  it("keeps remaining work visible, and a repaired command folded away", () => {
    const steps = [...repair, { tool: "finish", ok: true, summary: "Submitted" }];
    ui({ status: "awaitingReview", steps, stepCount: steps.length,
      work: { ...checked, state: "partial", remaining: ["Draw the legend"],
        commitments: [{ id: "legend", expected: "Draw the legend", targets: [] }] } });
    expect(screen.getByText("Still open · Draw the legend")).toBeTruthy();
    expect(screen.getByRole("button", { name: /^3 steps/ })).toBeTruthy();
    expect(screen.queryByText("Missing path coordinate")).toBeNull();
  });

  it("keeps the saved steps but uses the live decision after a rebase", () => {
    const saved = { ...base, status: "awaitingReview", work: checked, steps: repair, stepCount: 2 } as unknown as SessionRun;
    ui(saved, true, { info: { ...saved, status: "applied", work: { ...checked, state: "unverified" } }, events: [], ops: [] });
    expect(screen.getByText("The final result has not been verified.")).toBeTruthy();
    expect(screen.getByRole("button", { name: /^2 steps/ })).toBeTruthy();
  });
});

describe("RunMessages (A-08 reading order)", () => {
  it("separates kept changes from open work and only continues the latest result", () => {
    const kept: Partial<RunInfo & SessionRun> = {
      status: "applied", requestedBy: 2, mode: "apply", summary: "Drew the first row.",
      work: { state: "partial", execution: "finished", remaining: ["Add paging"], resolved: [], base: 7,
        commitments: [{ id: "row", expected: "Session row", targets: ["1:2"] }] },
    };
    const view = ui(kept);
    expect(screen.getByText(/Still open · Add paging/)).toBeTruthy();
    expect(screen.getByText("Session row")).toBeTruthy();
    expect(screen.getByRole("button", { name: "1:2" }).hasAttribute("disabled")).toBe(true);
    expect(screen.getByRole("button", { name: "Continue" })).toBeTruthy();
    expect(screen.getByText(/in Suggest mode/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Undo run" })).toBeTruthy();
    view.unmount();
    ui(kept, false);
    expect(screen.queryByRole("button", { name: "Continue" })).toBeNull();
  });

  it("leads with the result, then Applied with Undo, then one quiet details disclosure", () => {
    const { container } = ui({ status: "applied", summary: "Pay is now 52 px tall." });
    const ai = container.querySelector(".msg--ai")!;
    const order = [...ai.children].map((el) => el.className.split(" ")[0]);
    expect(order.indexOf("msg__text")).toBeLessThan(order.indexOf("run-outcome"));
    expect(screen.getByText("Pay is now 52 px tall.")).toBeTruthy();
    expect(screen.getByRole("status").textContent).toContain("Applied to canvas");
    expect(screen.getByRole("button", { name: "Undo run" })).toBeTruthy();
    // Provenance, narration and secondary actions wait behind the disclosure.
    expect(container.querySelector(".run-provenance")).toBeNull();
    expect(screen.queryByRole("button", { name: "Fork from here" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /^1 step · 3s · 5\.2k tokens/ }));
    expect(container.querySelector(".run-provenance")!.textContent).toContain("Codex · gpt-5 · high reasoning · Revision 7");
    expect(screen.getByText("I'll check the spacing first.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Remember…" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Version" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Fork from here" })).toBeTruthy();
  });

  it("leads a failure with Run failed and its error, and never folds a failed step", () => {
    ui({ status: "failed", error: "The connection closed.", steps: [{ tool: "markup_apply", ok: false, summary: "Timed out" }] as never });
    expect(screen.getByText("Run failed")).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toBe("The connection closed.");
    expect(screen.getByText("Timed out")).toBeTruthy();
  });

  it("uses one reading size for both sides and keeps operations out of monospace (A-09b)", () => {
    const { container } = ui({ status: "applied", summary: "Pay is now 52 px tall.", steps: [{ tool: "get_outline", ok: true, summary: "read 7 layers" }, { tool: "node_setFill", ok: true, summary: "ok" }] as never });
    expect(container.querySelector(".msg--user p")?.className).toBe("");
    expect(container.querySelector(".u-mono")).toBeNull();
    expect(container.querySelector(".msg__scope")?.textContent).toBe("Whole file");
    const toggle = screen.getByRole("button", { name: /^2 steps/ });
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    fireEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect([...container.querySelectorAll(".step__tool")].map((el) => el.textContent)).toEqual(["Read the layers", "Set fill"]);
    // Operations first, then provenance.
    const body = container.querySelector(".steps__body")!;
    expect(body.firstElementChild?.className).toBe("steps__list");
  });

  it("shows a failed step once: in view while details are closed, in the list once open, no failed count", () => {
    const { container } = ui({ status: "applied", summary: "Done.", steps: [{ tool: "node_resize", ok: false, summary: "error: Pay is locked" }] as never });
    const toggle = screen.getByRole("button", { name: /^1 step/ });
    expect(toggle.textContent).not.toMatch(/failed/);
    expect(container.querySelectorAll(".step[data-state='error']").length).toBe(1);
    expect(screen.getByText("Resize layer failed")).toBeTruthy();
    expect(screen.getByText("Pay is locked")).toBeTruthy();
    fireEvent.click(toggle);
    expect(container.querySelectorAll(".step[data-state='error']").length).toBe(1);
  });

  it("names the agent at attention points only", () => {
    const { container, unmount } = ui({ status: "completed", text: "Pay is 44 px." }, false);
    expect(container.querySelector(".msg__agent")).toBeNull();
    unmount();
    expect(ui({ status: "completed", text: "Pay is 44 px." }).container.querySelector(".msg__agent")?.textContent).toBe("Codex");
  });

  it("says where a review waits: the named file, or a truthful local status (no badge)", () => {
    const { container, unmount } = ui({ status: "awaitingReview", fileId: "F2", summary: "Pay would be 52 px." } as never, false);
    expect(screen.getByRole("status").textContent).toBe("Awaiting review in Checkout");
    expect(container.querySelector(".bui-badge")).toBeNull();
    // A review is an attention point: the agent is named even on an earlier run.
    expect(container.querySelector(".msg__agent")).toBeTruthy();
    unmount();
    ui({ status: "awaitingReview", fileId: "F3", summary: "Pay would be 52 px." } as never);
    expect(screen.getByRole("status").textContent).toBe("Awaiting review in another file");
  });

  it("says a local review without live data waits on this canvas, not in another file", () => {
    ui({ status: "awaitingReview", fileId: "F", summary: "Pay would be 52 px." } as never);
    expect(screen.getByRole("status").textContent).toBe("Awaiting review on this canvas");
  });
});
