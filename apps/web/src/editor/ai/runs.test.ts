import type { RunInfo, RunState } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { modelOptions, selectedModel } from "../../state/app";
import type { AiStatus, SessionInfo } from "../../api/types";
import { pickReviewRun, requestedMode, toolLabel } from "./runs";
import { sessionSummary } from "../../lib/sessions";
import { liveState } from "../../lib/sessions";
import { useEditor } from "../store";

const info = (runId: string, status: RunInfo["status"], sessionId = "S1"): RunInfo => ({
  runId, prompt: "p", skill: null, mode: "suggest", gate: null, scope: [], requestedBy: 1, status, summary: null, error: null, sessionId, session: null, model: "sonnet",
  usage: { inputTokens: 0, outputTokens: 0 }, stepCount: 0, createdAt: "2026-10-08T00:00:00Z", finishedAt: null,
});
const run = (runId: string, status: RunInfo["status"], ops = 0, sessionId = "S1"): RunState => ({
  info: info(runId, status, sessionId),
  events: [],
  ops: Array.from({ length: ops }, () => ({ op: "delete", id: "1:1" }) as const),
});
const runs = (...list: RunState[]) => new Map(list.map((r) => [r.info.runId, r]));

describe("toolLabel", () => {
  it("shows command tools as commands and keeps the rest", () => {
    expect(toolLabel("node_setFill")).toBe("node.setFill");
    expect(toolLabel("text_create")).toBe("text.create");
    expect(toolLabel("get_outline")).toBe("get_outline");
    expect(toolLabel("finish")).toBe("finish");
  });
});

describe("pickReviewRun", () => {
  it("prefers the chosen active run, else the newest active run with changes", () => {
    const m = runs(run("A", "awaitingReview", 2), run("B", "running", 0), run("C", "running", 1), run("D", "applied", 3));
    expect(pickReviewRun(m, null)?.info.runId).toBe("C");
    expect(pickReviewRun(m, "B")?.info.runId).toBe("B"); // chosen, even before it staged anything
    expect(pickReviewRun(m, "D")?.info.runId).toBe("C"); // resolved runs aren't reviewable
    expect(pickReviewRun(runs(run("D", "applied", 3)), null)).toBeNull();
  });

  it("skips runs whose every change is decided in the commit window (S4.2)", () => {
    const m = runs(run("A", "awaitingReview", 2), run("C", "awaitingReview", 1));
    expect(pickReviewRun(m, null, new Set(["C"]))?.info.runId).toBe("A");
    expect(pickReviewRun(m, "C", new Set(["C"]))?.info.runId).toBe("A");
  });
});

const session = (over: Partial<SessionInfo> = {}): SessionInfo => ({
  id: "S1", projectId: "P", name: "Polish", createdAt: "", updatedAt: "", archived: false, forkOf: null, state: "idle",
  runCount: 2, pending: 0, fileIds: [], lastPrompt: null, context: null, continuedFrom: null, continuedIn: null, ...over,
});

describe("session list state", () => {
  it("overlays live runs from this file on the stored state", () => {
    const working = { ...run("R", "running"), events: [{ kind: "tool", name: "x", ok: true, summary: "", changed: [] }] } as RunState;
    const st = liveState(session(), runs(working));
    expect(st).toEqual({ state: "running", pending: 0, steps: 1 });
    expect(sessionSummary(session(), st)).toBe("running · 1 step");
    expect(liveState(session(), runs(run("R", "running", 0, "OTHER"))).state).toBe("idle");
  });

  it("describes each state", () => {
    const meta = (s: Partial<SessionInfo>) => sessionSummary(session(s), liveState(session(s), new Map()));
    expect(meta({ state: "review", pending: 2 })).toBe("2 to review");
    expect(meta({ state: "applied" })).toBe("applied · 2 runs");
    expect(meta({ state: "failed", runCount: 1 })).toBe("failed · 1 run");
    expect(meta({ runCount: 0 })).toBe("no messages yet");
    // Forks: named when the source is known (the editor's list), generic elsewhere (H1 U21).
    expect(meta({ runCount: 0, forkOf: { sessionId: "S0", runId: "R0" } as SessionInfo["forkOf"] })).toBe("fork, no messages yet");
    expect(sessionSummary(session({ runCount: 0, forkOf: { sessionId: "S0", runId: "R0" } as SessionInfo["forkOf"] }), undefined, "Login")).toBe("fork of “Login”");
  });
});

describe("editor store: sessions", () => {
  it("remembers the session picked per file; a file opens on it, with the continue list (S4.3)", () => {
    useEditor.setState({ projectId: null, fileId: null, activeSessionId: null, sessionByFile: {} });
    const s = useEditor.getState();
    s.setFile("P1", "F1");
    expect(useEditor.getState()).toMatchObject({ activeSessionId: null, sessionOpen: true, continueList: true }); // 1A: a draft
    s.openSession("S1");
    expect(useEditor.getState()).toMatchObject({ activeSessionId: "S1", sessionOpen: true, rightTab: "ai", continueList: false });
    s.addChip({ kind: "element", label: "Button", nodeId: "1:2" });
    s.setReviewRun("R9");
    s.setFile("P1", "F2");
    expect(useEditor.getState()).toMatchObject({ activeSessionId: null, continueList: true, reviewRunId: null });
    expect(useEditor.getState().draftChips).toHaveLength(1); // attachments stay within the project
    s.setFile("P2", "F3");
    expect(useEditor.getState().draftChips).toEqual([]);
    s.setFile("P1", "F1");
    expect(useEditor.getState()).toMatchObject({ activeSessionId: "S1" });
    s.setActiveSession(null);
    expect(useEditor.getState().sessionByFile.F1).toBeUndefined();
  });

  it("a file adopts its last session unless the person picked one (2A)", () => {
    useEditor.setState({ projectId: null, fileId: null, activeSessionId: null, sessionByFile: {} });
    const s = useEditor.getState();
    s.setFile("P1", "F1");
    s.adoptSession("F1", "S3");
    expect(useEditor.getState().activeSessionId).toBe("S3");
    expect(useEditor.getState().sessionByFile.F1).toBeUndefined(); // adopted, not picked
    s.adoptSession("F2", "S4"); // another file's answer arriving late changes nothing
    expect(useEditor.getState().activeSessionId).toBe("S3");
    s.openSession("S5");
    s.adoptSession("F1", "S3");
    expect(useEditor.getState().activeSessionId).toBe("S5");
  });

  it("a file adopts once per open: a new draft the person started stays (M1)", () => {
    useEditor.setState({ projectId: null, fileId: null, activeSessionId: null, sessionByFile: {} });
    const s = useEditor.getState();
    s.setFile("P1", "F1");
    s.adoptSession("F1", "S3");
    // "New session" / "Continue in new session": a fresh draft.
    s.setActiveSession(null);
    // The project's session list changes (a run elsewhere): the effect adopts again.
    s.adoptSession("F1", "S3");
    expect(useEditor.getState().activeSessionId).toBeNull();
    // Even before the history arrived: the person's choice comes first.
    s.setFile("P1", "F2");
    s.setActiveSession(null);
    s.adoptSession("F2", "S4");
    expect(useEditor.getState().activeSessionId).toBeNull();
    // Opening the file again adopts again.
    s.setFile("P1", "F3");
    s.setFile("P1", "F2");
    s.adoptSession("F2", "S4");
    expect(useEditor.getState().activeSessionId).toBe("S4");
  });

  it("a run started before the editor knows its project keeps its session open (e2e:safety flake)", () => {
    useEditor.setState({ projectId: null, fileId: null, activeSessionId: null, sessionOpen: false, sessionByFile: {} });
    const s = useEditor.getState();
    s.openSession("S7"); // the run's session, while GET /api/files/:id is still on its way
    s.setReviewRun("R7");
    s.setFile("P7", "F7");
    expect(useEditor.getState()).toMatchObject({ projectId: "P7", fileId: "F7", activeSessionId: "S7", sessionOpen: true, reviewRunId: "R7" });
    expect(useEditor.getState().sessionByFile.F7).toBe("S7");
    // Opening another file later still starts clean.
    s.setFile("P8", "F8");
    expect(useEditor.getState()).toMatchObject({ activeSessionId: null, reviewRunId: null });
  });

  it("dedupes chips and clears them", () => {
    const s = useEditor.getState();
    s.clearChips();
    s.addChip({ kind: "element", label: "Button", nodeId: "1:2" });
    s.addChip({ kind: "element", label: "Button", nodeId: "1:2" });
    expect(useEditor.getState().draftChips).toHaveLength(1);
    s.clearChips();
    expect(useEditor.getState().draftChips).toHaveLength(0);
  });
});

describe("requestedMode (H1 S15)", () => {
  it("browser submissions pin the displayed Suggest even for Apply-default skills", () => {
    expect(requestedMode(null, true)).toBe("suggest");
    expect(requestedMode(null, false)).toBe("suggest");
    expect(requestedMode("suggest", true)).toBe("suggest");
    expect(requestedMode("apply", undefined)).toBe("apply");
    expect(requestedMode("apply", false)).toBe("suggest"); // the project's policy forbids Apply
  });
});


describe("model selection", () => {
  const status: AiStatus = { available: true, provider: "claude-adapter", defaultModel: "studio", modelChoices: { studio: "Studio" },
    message: "", usageWarning: null, paused: false, usage: {} };

  it("shows configured models in the picker and drops a stale override on send", () => {
    expect(modelOptions(status).map((o) => o.value)).toEqual(["default", "studio"]);
    expect(selectedModel("studio", status)).toBe("studio");
    expect(selectedModel("studio", { ...status, provider: "codex" })).toBe("studio");
    expect(selectedModel("opus", status)).toBe("default");
    expect(selectedModel("studio", { ...status, provider: "new-runtime" })).toBe("studio");
    expect(selectedModel("studio", { ...status, provider: "new-runtime", modelChoices: {} })).toBe("default");
  });
});
