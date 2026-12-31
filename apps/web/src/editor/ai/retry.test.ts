import { SyncError, type RunInfo } from "@vangogh/engine";
import { toast } from "@vangogh/ui";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api } from "../../api";
import { runtimeChoice, useApp } from "../../state/app";
import { scene } from "../doc/test-utils";
import { useEditor } from "../store";
import { useComposerDraft } from "./composerImages";
import { decide, resetDecisions } from "../review/decisions";
import { draftKey } from "./chips";
import * as routes from "./route";
import { askAi, retryRequest, retryRun } from "./runs";

let doc = scene({ "1:2": ["rectangle", {}] });
const session = { fileId: "F", aiAccept: vi.fn(), aiReject: vi.fn(), aiRun: vi.fn(async () => ({ runId: "R2", sessionId: "S" })), getActivity: vi.fn() };
vi.mock("../doc/useFileSync", async (orig) => ({ ...await orig<object>(), activeSession: () => session, docSnapshot: () => ({ doc }) }));
vi.mock("@vangogh/ui", async (orig) => ({ ...await orig<object>(), toast: vi.fn() }));

const original: RunInfo = {
  projectId: "P", runId: "R", requestedBy: 1, provider: "codex", sessionId: "S", session: null,
  mode: "apply", model: "old-model", prompt: "Make it blue", scope: ["1:2"], images: ["a".repeat(64)],
  skill: "fix-issues", status: "failed", summary: null, error: "Disconnected", gate: null,
  usage: { inputTokens: 0, outputTokens: 0 }, stepCount: 1, createdAt: "", finishedAt: "",
};

beforeEach(() => {
  doc = scene({ "1:2": ["rectangle", {}] });
  useApp.setState({ sessionProviders: { S: "claude-adapter" }, aiMode: "suggest", providerModels: { codex: "new-model" } });
  useEditor.setState({ projectId: "P", fileId: "F", activeSessionId: "S", reviewRunId: null,
    draftChips: [{ id: "chip", kind: "element", label: "Unsent", nodeId: "1:3" }] });
  useComposerDraft.setState({ images: [{ key: "i", name: "Unsent", url: "", hash: "b".repeat(64), failed: false }] });
});
afterEach(() => {
  useComposerDraft.setState({ images: [], drafts: {} });
  resetDecisions();
  vi.restoreAllMocks();
  vi.clearAllMocks();
});

it.each(["failed", "cancelled"] as const)("retries a %s design request with the original inputs and preserves the unsent composer", async (status) => {
  expect(await retryRun({ ...original, status }, "F")).toBe(true);
  expect(session.aiRun).toHaveBeenCalledExactlyOnceWith({
    provider: "codex", model: "old-model", sessionId: "S", skill: "fix-issues", skillScope: "selection", prompt: "Make it blue",
    images: ["a".repeat(64)], scope: ["1:2"], mode: "apply",
  });
  expect(useEditor.getState()).toMatchObject({ reviewRunId: "R2", draftChips: [{ id: "chip" }] });
  expect(useComposerDraft.getState().images[0]?.hash).toBe("b".repeat(64));
  expect(useApp.getState().sessionProviders.S).toBe("claude-adapter");
});

it("never falls back to another provider after an unavailable-service error", async () => {
  session.aiRun.mockRejectedValueOnce(new SyncError("ai_unavailable", "Codex unavailable"));
  expect(await retryRun(original, "F")).toBe(false);
  expect(session.aiRun).toHaveBeenCalledTimes(1);
  expect(toast).toHaveBeenCalled();
  expect(useEditor.getState().reviewRunId).toBeNull();
});

it("retries acknowledged follow-ups in order", () => {
  const request = retryRequest({ ...original, steering: ["Keep the total", "Use the token"] });
  expect(request?.prompt).toBe("Make it blue\n\nFollow-up\nKeep the total\n\nFollow-up\nUse the token");
});

it("keeps whole-file retries explicit", () => {
  expect(retryRequest({ ...original, scope: [] })).toMatchObject({ skill: "fix-issues", skillScope: "file", scope: [] });
});

it("preserves the original effort and the selected model while retrying", () => {
  expect(retryRequest({ ...original, requestedModel: "codex-default", effort: "high" }))
    .toMatchObject({ provider: "codex", model: "old-model", effort: "high" });
  expect(retryRequest({ ...original, provider: "claude-adapter", requestedModel: "sonnet", effort: "medium" }))
    .toMatchObject({ provider: "claude-adapter", model: "sonnet", effort: "medium" });
});

it("does not replay jobs from a different scope or workflow", async () => {
  for (const patch of [
    { provider: undefined }, { provider: "external" }, { sessionId: null }, { projectId: undefined }, { model: "" },
    { status: "completed" }, { status: "awaitingReview" }, { requestedBy: 0 }, { skill: "research-project" },
  ] as Partial<RunInfo>[]) expect(retryRequest({ ...original, ...patch })).toBeNull();
  expect(await retryRun(original, "wrong-file")).toBe(false);
  expect(await retryRun({ ...original, projectId: "another-project" }, "F")).toBe(false);
  expect(await retryRun({ ...original, sessionId: "another-thread" }, "F")).toBe(false);
  expect(session.aiRun).not.toHaveBeenCalled();
});

it("requires explicit replacement of a deleted scope and stages it with the same source request", async () => {
  doc = scene({ "1:3": ["rectangle", {}] });
  useEditor.setState({ selection: ["1:3"] });
  const failed = { ...original, skill: null, scope: ["1:2", "1:3"] };
  expect(await retryRun(failed, "F")).toBe(false);
  expect(await retryRun(failed, "F", [])).toBe(false);
  expect(await retryRun(failed, "F", ["1:2"])).toBe(false);
  expect(await retryRun(original, "F", ["1:3"])).toBe(false); // unknown skill scope
  expect(session.aiRun).not.toHaveBeenCalled();
  expect(await retryRun(failed, "F", ["1:3"])).toBe(true);
  expect(session.aiRun).toHaveBeenCalledExactlyOnceWith({
    provider: "codex", model: "old-model", sessionId: "S", prompt: "Make it blue",
    images: ["a".repeat(64)], scope: ["1:3"], mode: "suggest",
  });
  expect(failed).toMatchObject({ scope: ["1:2", "1:3"], mode: "apply" });
  expect(useEditor.getState().draftChips[0]?.id).toBe("chip");
  expect(useComposerDraft.getState().images[0]?.name).toBe("Unsent");
});

it("retargets a missing scope only from a loaded, pending suggestion in the original session", async () => {
  doc = scene({ "1:3": ["rectangle", {}] });
  useEditor.setState({ selection: ["1:3"] });
  const info = { ...original, status: "awaitingReview", skill: null } as const;
  expect(await retryRun(info, "F")).toBe(false);
  for (const run of [{ info, ops: [], preview: { count: 1 } }, { info: { status: "applied" } }]) {
    session.getActivity.mockReturnValueOnce({ runs: new Map([["R", run]]) });
    expect(await retryRun(info, "F", ["1:3"])).toBe(false);
  }
  expect(session.aiRun).not.toHaveBeenCalled();
  const suggestion = { info, ops: [{ op: "set", id: "1:2", path: "name", value: "After" }] };
  session.getActivity.mockReturnValueOnce({ runs: new Map([["R", suggestion]]) });
  expect(await retryRun(info, "F", ["1:3"])).toBe(true);
  expect(session.aiRun).toHaveBeenCalledExactlyOnceWith({
    provider: "codex", model: "old-model", sessionId: "S", prompt: "Make it blue",
    images: ["a".repeat(64)], scope: ["1:3"], mode: "suggest",
  });
  expect(suggestion.info.scope).toEqual(["1:2"]);
});

it("preserves the approved handoff when a review fails during runtime discovery", async () => {
  let release!: () => void;
  const wait = new Promise<void>(resolve => { release = resolve; });
  const choice = runtimeChoice(useApp.getState());
  const route = vi.spyOn(routes, "routeForSend").mockImplementationOnce(async () => {
    await wait;
    return choice;
  });
  const create = vi.spyOn(api, "continueSession").mockRejectedValueOnce(new Error("unexpected continuation"));
  useEditor.setState({ activeSessionId: null });
  const owner = draftKey("P", "F", null);
  const text = "Use the revised details";
  const handoff = { from: { id: "S", name: "Old" }, text: "Retain this", note: null };
  useComposerDraft.getState().edit(owner, { text, handoff });
  const onSent = vi.fn();
  session.aiReject.mockResolvedValueOnce(undefined);
  session.aiAccept.mockRejectedValueOnce(new SyncError("conflict", "stale"));
  decide(session, { runId: "R", kind: "reject", picks: [{ id: "1:1" }], what: "a layer" });
  decide(session, { runId: "R", kind: "accept", what: "the rest" });
  const pending = askAi({ prompt: text, scope: ["1:2"], expected: choice.request, onSent });
  expect(route).toHaveBeenCalledExactlyOnceWith("F", null, choice.request);
  await vi.waitFor(() => expect(toast).toHaveBeenCalled());
  release();
  expect(await pending).toBeNull();
  expect(create).not.toHaveBeenCalled();
  expect(session.aiRun).not.toHaveBeenCalled();
  expect(onSent).not.toHaveBeenCalled();
  expect(useComposerDraft.getState().drafts[owner]).toMatchObject({ text, handoff });
  expect(useComposerDraft.getState().images[0]?.name).toBe("Unsent");
});

it("denies retry when the file's outstanding review is unconfirmed", async () => {
  session.aiAccept.mockRejectedValueOnce(new SyncError("timeout", "No acknowledgement"));
  decide(session, { runId: "R", kind: "accept", what: "the rest" });
  expect(await retryRun(original, "F")).toBe(false);
  expect(session.aiRun).not.toHaveBeenCalled();
  expect(useEditor.getState().reviewRunId).toBeNull();
});

it("continues kept edits in Suggest without replaying the old prompt or widening scope", () => {
  const kept: RunInfo = { ...original, status: "applied", work: {
    execution: "interrupted", state: "partial", remaining: ["Add paging"], resolved: [], base: 2,
  } };
  const request = retryRequest(kept);
  expect(request).toMatchObject({ mode: "suggest", scope: original.scope, sessionId: "S", provider: original.provider });
  expect(request?.prompt).toContain("preserve completed edits");
  expect(request?.prompt).not.toContain(original.prompt);
  expect(retryRequest(kept, true)).toBeNull();
  expect(retryRequest({ ...kept, requestedBy: 0 })).toBeNull();
  expect(retryRequest({ ...kept, status: "reverted" })).toBeNull();
});
