import type { ResearchSession } from "@vangogh/engine";
import { TooltipProvider } from "@vangogh/ui";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api, type AiStatus } from "../../api";
import { keys } from "../../api/queries";
import { useApp } from "../../state/app";
import { useEditor } from "../store";
import { useLibrariesModal } from "../libraries/state";
import { ResearchForm, ResearchPlanCard } from "./ResearchStart";
import { closeResearchForm, useResearchForm } from "./researchDraft";

const record = (questions: string[]): ResearchSession =>
  ({ sessionId: "S1", question: "q", answers: {}, plan: { questions, perspectives: [], budget: {} }, started: false, notes: [], created: "" }) as unknown as ResearchSession;

const runtime: AiStatus = {
  available: true, provider: "codex", defaultModel: "codex-default", modelChoices: { mini: "Mini" },
  message: "", usageWarning: null, paused: false, usage: {},
};
const registry = { ...runtime, runtimes: { codex: runtime, "claude-adapter": { ...runtime, provider: "claude-adapter", modelChoices: { opus: "Opus" } } } };
const completed = { runId: "R1", status: "completed" } as const;

afterEach(() => {
  closeResearchForm();
  useLibrariesModal.getState().hide();
  useApp.setState({ sessionProviders: {}, providerModels: {} });
  useEditor.setState({ activeSessionId: null });
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("research plan card (S4.6c)", () => {
  it("keeps the person's edits when the record is read again, and starts over on a new plan (M2)", async () => {
    vi.useFakeTimers({ toFake: ["Date"] }); // each read lands at a later time, as it would in use
    vi.spyOn(api, "aiStatus").mockResolvedValue(registry);
    let plan = record(["Who reads it?"]);
    vi.spyOn(api, "getResearchSession").mockImplementation(async () => plan);
    vi.spyOn(api, "getAiPolicy").mockImplementation(async () => ({ researchWeb: true }) as never);
    const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
    render(
      <QueryClientProvider client={qc}>
        <TooltipProvider>
          <ResearchPlanCard projectId="P1" fileId="F1" sessionId="S1" run={completed} />
        </TooltipProvider>
      </QueryClientProvider>,
    );
    const question = () => (screen.getByRole("textbox", { name: "Question 1" }) as HTMLTextAreaElement).value;
    const readAgain = async () => {
      vi.setSystemTime(Date.now() + 20_000);
      await act(async () => {
        await qc.refetchQueries({ queryKey: keys.researchSession("P1", "S1") });
        await new Promise((resolve) => setTimeout(resolve, 0)); // flush queued observers
      });
    };
    await screen.findByRole("textbox", { name: "Question 1" });
    fireEvent.change(screen.getByRole("textbox", { name: "Question 1" }), { target: { value: "Who reads it first?" } });
    // A re-read with the same plan (window focus, a run that changed state) keeps the edit.
    await readAgain();
    expect(question()).toBe("Who reads it first?");
    // A new plan replaces the draft.
    plan = record(["What should they do?"]);
    await readAgain();
    await waitFor(() => expect(question()).toBe("What should they do?"));
  });
});

it("pins the chosen runtime to the new research session without removing the original choice", async () => {
  const qc = new QueryClient();
  qc.setQueryData(keys.aiStatus, registry);
  useApp.setState({ sessionProviders: { original: "claude-adapter" }, providerModels: { "claude-adapter": "opus" } });
  useEditor.setState({ activeSessionId: "original" });
  const start = vi.spyOn(api, "startResearch").mockResolvedValue({ runId: "R1", sessionId: "S1" });
  render(<QueryClientProvider client={qc}><TooltipProvider><ResearchForm fileId="F1" /></TooltipProvider></QueryClientProvider>);
  fireEvent.change(screen.getByRole("textbox", { name: /What should it find out/ }), { target: { value: "Who reads it?" } });
  fireEvent.click(screen.getByRole("button", { name: "Plan research" }));
  await waitFor(() => expect(useEditor.getState().activeSessionId).toBe("S1"));
  expect(start).toHaveBeenCalledWith("F1", expect.objectContaining({ question: "Who reads it?", provider: "claude-adapter", model: "opus" }));
  expect(useApp.getState().sessionProviders).toEqual({ original: "claude-adapter", S1: "claude-adapter" });
});

it("starts an edited research plan on the session's current runtime and model", async () => {
  const qc = new QueryClient();
  qc.setQueryData(keys.aiStatus, registry);
  const plan = record(["Who reads it?"]);
  // The server's table: one question, two questions.
  plan.estimates = [{ searches: 9, pageReads: 6, minutes: 7 }, { searches: 14, pageReads: 10, minutes: 11 }];
  vi.spyOn(api, "getResearchSession").mockResolvedValue(plan);
  vi.spyOn(api, "getAiPolicy").mockResolvedValue({ researchWeb: false } as never);
  useApp.setState({ sessionProviders: { S1: "claude-adapter" }, providerModels: { codex: "mini" } });
  const start = vi.spyOn(api, "startResearchPlan").mockResolvedValue({ runId: "R2", sessionId: "S1" });
  render(<QueryClientProvider client={qc}><TooltipProvider><ResearchPlanCard projectId="P1" fileId="F1" sessionId="S1" run={completed} /></TooltipProvider></QueryClientProvider>);
  fireEvent.change(await screen.findByRole("textbox", { name: "Question 1" }), { target: { value: "Who reads it first?" } });
  expect(screen.getByText(/About 9 searches · 6 page reads · 7 min/)).toBeTruthy();
  expect((await screen.findByRole("link", { name: "Project settings" })).getAttribute("href")).toBe("/projects/P1#settings");
  act(() => useApp.getState().setProvider("codex", "S1"));
  fireEvent.click(screen.getByRole("button", { name: "Start research" }));
  await waitFor(() => expect(start).toHaveBeenCalledExactlyOnceWith("F1", "S1", ["Who reads it first?"], { provider: "codex", model: "mini", afterRunId: "R1" }));
});

it.each([
  { status: "failed" }, { status: "cancelled" }, { status: "completed", stoppedEarly: "Budget exhausted" },
] as const)("reviews a stopped research run ($status) without automatically repeating saved work", async (run) => {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  qc.setQueryData(keys.aiStatus, registry);
  const session = { ...record(["Completed?", "Remaining?"]), started: true, notes: ["R-001"],
    estimates: [{ searches: 6, pageReads: 4, minutes: 5 }] };
  vi.spyOn(api, "getResearchSession").mockResolvedValue(session);
  vi.spyOn(api, "getAiPolicy").mockResolvedValue({ researchWeb: false } as never);
  const start = vi.spyOn(api, "startResearchPlan").mockResolvedValue({ runId: "R3", sessionId: "S1" });
  const ui = (run: Parameters<typeof ResearchPlanCard>[0]["run"]) => (
    <QueryClientProvider client={qc}><TooltipProvider>
      <ResearchPlanCard projectId="P1" fileId="F1" sessionId="S1" run={run} />
    </TooltipProvider></QueryClientProvider>
  );
  const { rerender } = render(ui({ runId: "R2", status: "running" }));
  await screen.findByText(/Researching 2 questions/);
  rerender(ui({ runId: "R2", ...run }));
  await screen.findByText(/Research stopped · 1 note saved/);
  fireEvent.click(screen.getByRole("button", { name: "Review plan" }));
  fireEvent.click(screen.getByRole("button", { name: "Remove question 1" }));
  expect(screen.getByText(/About 6 searches/)).toBeTruthy();
  expect(start).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Start research" }));
  await waitFor(() => expect(start).toHaveBeenCalledExactlyOnceWith("F1", "S1", ["Remaining?"], expect.objectContaining({ afterRunId: "R2" })));
  rerender(ui({ runId: "R3", status: "completed" }));
  await screen.findByText(/Research finished · 1 note saved/);
  expect(screen.queryByText(/Researching/)).toBeNull();
  expect(screen.queryByRole("button", { name: "Review plan" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Open notes" }));
  expect(useLibrariesModal.getState()).toMatchObject({ open: true, tab: "research", view: { kind: "list" } });
});

it("lets the designer reopen an empty result without treating a question marker as checked evidence", async () => {
  const qc = new QueryClient();
  qc.setQueryData(keys.aiStatus, registry);
  vi.spyOn(api, "getResearchSession").mockResolvedValue({ ...record(["Totals?"]), started: true });
  vi.spyOn(api, "getAiPolicy").mockResolvedValue({ researchWeb: true } as never);
  const start = vi.spyOn(api, "startResearchPlan");
  const steps = [
    { tool: "begin_question", ok: true, summary: "R1" },
    { tool: "web_fetch", ok: false, summary: "Denied" },
  ];
  render(<QueryClientProvider client={qc}><TooltipProvider>
    <ResearchPlanCard projectId="P1" fileId="F1" sessionId="S1" run={completed} steps={steps} />
  </TooltipProvider></QueryClientProvider>);
  fireEvent.click(await screen.findByText(/Research finished · 0 notes saved/));
  expect(screen.getByText(/Totals\? · Started/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Review plan" }));
  expect((await screen.findByRole("textbox", { name: "Question 1" }) as HTMLTextAreaElement).value).toBe("Totals?");
  expect(start).not.toHaveBeenCalled();
});

it("groups only explicitly identified question activity and keeps remote text inert", async () => {
  const qc = new QueryClient();
  vi.spyOn(api, "getResearchSession").mockResolvedValue({ ...record(["Labels?", "Totals?", "Address?"]), started: true });
  const steps = [
    { tool: "native.webSearch", native: { effect: "web", label: "Web" } as const, ok: true, summary: "Unassigned source" },
    { tool: "begin_question", ok: true, summary: "R2" },
    { tool: "web_fetch", native: { effect: "web", label: "Web" } as const, ok: true, summary: "read https://example.org/total" },
    { tool: "save_note", ok: true, summary: "Saved R-001" },
    { tool: "begin_question", ok: false, summary: "R1" },
    { tool: "save_note", ok: true, summary: "Saved R-002" },
    { tool: "begin_question", ok: true, summary: "R3" },
    { tool: "native.webSearch", native: { effect: "web", label: "Web" } as const, ok: true, summary: "Requested https://example.org/address · result unconfirmed" },
  ];
  render(<QueryClientProvider client={qc}><TooltipProvider>
    <ResearchPlanCard projectId="P1" fileId="F1" sessionId="S1" run={{ runId: "R2", status: "running" }} steps={steps} />
  </TooltipProvider></QueryClientProvider>);
  const rows = (await screen.findAllByRole("listitem")).map((row) => row.textContent);
  expect(screen.queryByRole("button", { name: "Review plan" })).toBeNull();
  expect(rows[0]).toContain("Labels? · Waiting");
  expect(rows[1]).toContain("Totals? · Note saved");
  expect(rows[1]).toContain("https://example.org/total");
  expect(rows[2]).toContain("result unconfirmed");
  expect(screen.queryByText(/Unassigned source/)).toBeNull();
  expect(screen.queryByRole("link")).toBeNull();
});

it("surfaces failed reads and restores a request that stopped before saving a plan", async () => {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const answers = { audience: "Buyers", goal: "Pay", fixed: "Logo" };
  const get = vi.spyOn(api, "getResearchSession").mockRejectedValue(new Error("Check the research folder"));
  const start = vi.spyOn(api, "startResearch");
  render(<QueryClientProvider client={qc}><TooltipProvider>
    <ResearchPlanCard projectId="P1" fileId="F1" sessionId="S1" run={{ runId: "R1", status: "failed" }} />
  </TooltipProvider></QueryClientProvider>);
  expect((await screen.findByRole("alert")).textContent).toContain("Check the research folder");
  get.mockResolvedValue({ ...record([]), plan: null, question: "What next?", answers });
  fireEvent.click(screen.getByRole("button", { name: "Reload plan" }));
  fireEvent.click(await screen.findByRole("button", { name: "Review request" }));
  expect(useResearchForm.getState()).toEqual({ question: "What next?", answers });
  expect(start).not.toHaveBeenCalled();
});
