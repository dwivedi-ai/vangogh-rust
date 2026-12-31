import type { SessionRun } from "@vangogh/engine";
import { describe, expect, it, vi } from "vitest";
import type { ActiveSession, AiStatus } from "../../api";
import { defaultModelLabel, providerName } from "../../state/app";
import { scene } from "../doc/test-utils";
import { attentionSummary, firstWaiting, requestKey } from "./attention";
import { presentRequest } from "./requestView";
import { modeLabel, useModeOverride } from "./CanvasMode";
import { composerStatus } from "./ComposerStatus";
import { searchLayers } from "./mentions";
import { pauseImpact } from "./PauseAi";
import { providerStatus, runtimeTitle } from "./RuntimeTrigger";
import { scopeLabel } from "./ScopeMenu";
import { switchShare } from "./switchShare";

vi.mock("../../navigation", () => ({ navigate: vi.fn(), Link: () => null }));

const run = (over: Partial<SessionRun>): SessionRun => ({
  fileId: "F", text: "", steps: [], runId: "R", prompt: "p", scope: [], status: "applied", summary: null, provider: "codex",
  ...over,
} as SessionRun);

describe("per-request mode (D-02)", () => {
  it("keeps the saved default and each surface's one-request choice apart", () => {
    const { pick, reset } = useModeOverride.getState();
    pick("A", "apply", "suggest");
    expect(useModeOverride.getState().modes).toEqual({ A: "apply" });
    pick("B", "suggest", "suggest"); // the default is not an override
    expect(useModeOverride.getState().modes).toEqual({ A: "apply" });
    reset("A");
    expect(useModeOverride.getState().modes).toEqual({});
    expect(modeLabel("apply", "suggest")).toBe("Apply once");
    expect(modeLabel("apply", "apply")).toBe("Apply");
    expect(modeLabel("suggest", "apply")).toBe("Suggest once");
  });
});

describe("pause impact (D-04)", () => {
  it("names every running session in the workspace and counts unlisted local runs", () => {
    const active = [
      { id: "S1", name: "Payment", projectName: "Shop", state: "running", lastProvider: "codex" },
      { id: "S2", name: "Idle", projectName: "Shop", state: "review" },
    ] as ActiveSession[];
    expect(pauseImpact(active, [{ sessionId: "S1" }, { sessionId: "S9" }, { sessionId: null }])).toEqual({
      sessions: [{ id: "S1", name: "Payment", project: "Shop", provider: "codex" }],
      unlisted: 2,
    });
    expect(pauseImpact(undefined, [])).toEqual({ sessions: [], unlisted: 0 });
  });
});

describe("attention (D-06)", () => {
  it("leads with permission, counts questions, opens the oldest request", () => {
    const question = presentRequest({ id: "a", method: "item/tool/requestUserInput", params: {} }, "codex");
    const form = presentRequest({ id: "b", method: "mcpServer/elicitation/request", params: { mode: "form" } }, "claude-adapter");
    const grant = presentRequest({ id: "c", method: "claude/canUseTool", params: {} }, "claude-adapter");
    const unknown = presentRequest({ id: "d", method: "item/tool/requestUserInput", params: {} }, "studio-local");
    expect(attentionSummary([])).toBeNull();
    expect(attentionSummary([question])).toEqual({ question: true, label: "1 question" });
    expect(attentionSummary([question, form])).toEqual({ question: true, label: "2 questions" });
    expect(attentionSummary([grant])).toEqual({ question: false, label: "Needs permission" });
    expect(attentionSummary([grant, question])).toEqual({ question: false, label: "Needs permission · 2" });
    expect(attentionSummary([question, unknown])).toEqual({ question: false, label: "Needs review · 2" });
    expect(attentionSummary([unknown, grant])).toEqual({ question: false, label: "Needs permission · 2" });
    expect(firstWaiting({ R1: [], R2: [question, form] })).toBe(requestKey("R2", "a"));
    expect(firstWaiting({})).toBeNull();
  });
});

describe("offline demo identity (D-41)", () => {
  it("never names a model for scripted replies", () => {
    expect(providerName("demo")).toBe("Offline demo");
    expect(defaultModelLabel({ provider: "demo", defaultModel: "sonnet" } as AiStatus)).toBe("Scripted replies");
  });
});

describe("mention groups (D-44)", () => {
  it("groups results by what the document says each node is", () => {
    const doc = scene({
      s: ["frame", { name: "Pay screen", screen: { device: "phone" }, children: {
        c: ["component", { name: "Pay button" }],
        r: ["rectangle", { name: "Pay label" }],
      } }],
    });
    expect(searchLayers(doc, "pay", null).map((m) => [m.group, m.name])).toEqual([
      ["Screens", "Pay screen"], ["Components", "Pay button"], ["Layers", "Pay label"],
    ]);
  });
});

describe("switch sharing (D-03)", () => {
  it("counts at most five recent outcomes, and none from another project", () => {
    const runs = Array.from({ length: 7 }, (_, i) => run({ runId: `R${i}`, summary: `Did ${i}` }));
    const share = switchShare(runs, "claude-adapter", "P")!;
    expect(share).toEqual({ from: "codex", to: "claude-adapter", outcomes: 5 });
    expect(switchShare([run({ projectId: "Q" }), run({})], "claude-adapter", "P")!.outcomes).toBe(1);
  });

  it("is empty for the same agent, a new session or the demo", () => {
    expect(switchShare([run({})], "codex", "P")).toBeNull();
    expect(switchShare([], "claude-adapter", "P")).toBeNull();
    expect(switchShare([run({})], "demo", "P")).toBeNull();
    // A running last run is not part of the history the switch sees.
    expect(switchShare([run({ provider: "claude-adapter" }), run({ status: "running" })], "claude-adapter", "P")).toBeNull();
  });
});

describe("composer controls", () => {
  it("names the effective scope", () => {
    expect(scopeLabel("attached", [], 0)).toBe("Whole file");
    expect(scopeLabel("attached", [], 0, true)).toBe("Whole project");
    expect(scopeLabel("attached", [{ label: "Pay button" }], 0)).toBe("Pay button");
    expect(scopeLabel("attached", [{ label: "A" }, { label: "B" }], 0)).toBe("2 layers");
    expect(scopeLabel("selection", [], 3)).toBe("Selection (3)");
    expect(scopeLabel("selection", [], 1, false, "Sign in button")).toBe("Sign in button");
    expect(scopeLabel("selection", [], 2, false, "Sign in button")).toBe("Selection (2)");
    expect(scopeLabel("page", [], 0)).toBe("This page");
  });

  it("keeps paid routes in the runtime title and reports each provider's own status", () => {
    const codex = { provider: "codex", available: true, auth: "chatgpt", plan: "personal" } as AiStatus;
    const base = { provider: "codex", runtime: codex, model: "default", effort: undefined, efforts: ["low"] };
    expect(runtimeTitle(base)).toBe("Codex · Default · Auto");
    expect(runtimeTitle({ ...base, runtime: { ...codex, plan: "metered", extraUsageEnabled: true } as AiStatus, effort: "high" }))
      .toBe("Codex · Metered · Default · High · Credits on");
    expect(providerStatus(codex)).toMatchObject({ text: "Ready", tone: "ready" });
    expect(providerStatus({ ...codex, auth: "signed_out", available: false } as AiStatus)).toMatchObject({ action: "sign-in" });
    expect(providerStatus({ ...codex, plan: "metered" } as AiStatus).text).toBe("Metered");
  });

  it("puts one blocking reason and its fix in the status row", () => {
    const none = { remember: false, writeIssue: null, routeIssue: null, provider: "codex", runtime: undefined, alternatives: false, missingChips: 0, invalidScope: false, incompatible: false, memoryError: null };
    expect(composerStatus(none)).toBeNull();
    expect(composerStatus({ ...none, routeIssue: "x", runtime: { auth: "signed_out" } as AiStatus }))
      .toEqual({ text: "x", tone: "attention", action: { label: "Sign in", kind: "sign-in" }, secondary: { label: "Check again", kind: "recheck" } });
    expect(composerStatus({ ...none, routeIssue: "Limit reached", alternatives: true })?.action?.kind).toBe("switch");
    expect(composerStatus({ ...none, missingChips: 1, invalidScope: true })).toMatchObject({ text: "Missing layer", action: { kind: "remove-missing" } });
    expect(composerStatus({ ...none, remember: true })?.tone).toBe("info");
    expect(composerStatus({ ...none, remember: "personal" })?.text).toMatch(/browser profile/);
  });
});
