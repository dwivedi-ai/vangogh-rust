import { QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { TooltipProvider } from "@vangogh/ui";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { api, type SessionInfo } from "../../api";
import { queryClient } from "../../api/client";
import { keys } from "../../api/queries";
import { useApp } from "../../state/app";
import { scene } from "../doc/test-utils";
import { useEditor } from "../store";
import { draftKey } from "./chips";
import { Composer } from "./Composer";
import { useComposerDraft } from "./composerImages";

const doc = scene({ "1:1": ["frame", {}], "1:2": ["frame", {}] });
const session = { fileId: "F", aiRun: vi.fn(async () => ({ runId: "R", sessionId: "S" })) };
vi.mock("../doc/useFileSync", async load => ({
  ...await load<object>(), activeSession: () => session,
  useDoc: (select: (s: unknown) => unknown) => select({ doc }), docSnapshot: () => ({ doc }),
}));

const owner = draftKey("P", "F", null);
const image = { key: "1", owner, name: "sample.png", hash: null, url: "", failed: false };
const tidy = { name: "tidy", mode: "apply", scope: "selection", valid: true, load: "manual" };
const message = () => screen.getByLabelText("Message");
const enter = () => fireEvent.keyDown(message(), { key: "Enter" });

beforeEach(() => {
  useEditor.setState({ projectId: "P", fileId: "F", activeSessionId: null, selection: ["1:1"] });
  useApp.setState({ aiMode: null, defaultProvider: "codex", sessionProviders: {}, sessionModels: {} });
  queryClient.setQueryData(keys.aiStatus, { available: true, provider: "codex" });
  queryClient.setQueryData(keys.skills("P"), [tidy]);
  queryClient.setQueryData(["ai-policy", "P"], { allowApply: true });
  vi.spyOn(api, "continueSession").mockRejectedValue(new Error("unexpected handoff"));
  useComposerDraft.getState().edit(owner, { text: "/tidy Checkout" });
  useComposerDraft.setState({ images: [image] });
});

afterEach(() => {
  vi.restoreAllMocks();
  vi.clearAllMocks();
  queryClient.clear();
  useComposerDraft.getState().clear();
});

function open() {
  render(<QueryClientProvider client={queryClient}><TooltipProvider>
    <Composer projectId="P" fileId="F" sessionId={null} placeholder="" busyRun={null} />
  </TooltipProvider></QueryClientProvider>);
}

function submit() {
  open();
  enter();
  expect(session.aiRun).not.toHaveBeenCalled();
}

const finish = () => act(async () => {
  useComposerDraft.setState({ images: [{ ...image, hash: "a".repeat(64) }] });
});

it.each([null, "apply"] as const)("sends exactly the displayed %s mode and fallback scope after upload", async aiMode => {
  useApp.setState({ aiMode });
  submit();
  await finish();
  await waitFor(() => expect(session.aiRun).toHaveBeenCalledTimes(1));
  expect(session.aiRun).toHaveBeenCalledWith(expect.objectContaining({
    skill: "tidy", skillScope: "selection", mode: aiMode ?? "suggest", prompt: "Checkout",
    scope: ["1:1"], images: ["a".repeat(64)],
  }));
});

it.each(["mode", "selection", "skill", "handoff"])("cancels a deferred request after changing the %s", async change => {
  submit();
  await act(async () => {
    if (change === "mode") useApp.getState().setAiMode("apply");
    if (change === "selection") useEditor.getState().select(["1:2"]);
    if (change === "skill") queryClient.setQueryData(keys.skills("P"), [{ ...tidy, scope: "file" }]);
    if (change === "handoff") useComposerDraft.getState().edit(owner, {
      handoff: { from: { id: "old", name: "Earlier" }, text: "Different basis", note: null },
    });
  });
  if (change === "skill") await screen.findByText("Can change the whole file");
  await finish();
  expect(session.aiRun).not.toHaveBeenCalled();
  expect(api.continueSession).not.toHaveBeenCalled();
  expect(useComposerDraft.getState().drafts[owner]?.text).toBe("/tidy Checkout");
  expect(useComposerDraft.getState().images[0]?.hash).toBe("a".repeat(64));
});


it("retains an instant submission if the advertised route is already stale", async () => {
  useComposerDraft.setState({ images: [] });
  open();
  // Query data can change before the observer refreshes the visible picker.
  await act(async () => {
    queryClient.setQueryData(keys.aiStatus, { available: true, provider: "claude-adapter" });
    enter();
  });
  expect(session.aiRun).not.toHaveBeenCalled();
  expect(useComposerDraft.getState().drafts[owner]?.text).toBe("/tidy Checkout");
});

it("keeps the approved handoff on its created session when a first send fails", async () => {
  const handoff = { from: { id: "old", name: "Original" }, text: "Keep the total", note: null };
  useComposerDraft.getState().edit(owner, { handoff });
  vi.mocked(api.continueSession).mockResolvedValue({ id: "S" } as SessionInfo);
  session.aiRun.mockRejectedValueOnce(new Error("Runtime unavailable"));
  submit();
  await finish();
  expect(api.continueSession).toHaveBeenCalledExactlyOnceWith("P", "old", handoff.text);
  expect(useEditor.getState().activeSessionId).toBe("S");
  const next = draftKey("P", "F", "S");
  const { drafts, images } = useComposerDraft.getState();
  expect(drafts[owner]).toBeUndefined();
  expect(drafts[next]?.text).toBe("/tidy Checkout");
  expect(drafts[next]?.handoff).toBeUndefined();
  expect(images[0]?.owner).toBe(next);
});

it("never sends a different handoff when the card changes during session creation", async () => {
  const handoff = { from: { id: "old", name: "Original" }, text: "Keep the total", note: null };
  useComposerDraft.getState().edit(owner, { handoff });
  let finishHandoff!: (value: SessionInfo) => void;
  vi.mocked(api.continueSession).mockImplementationOnce(() => new Promise(resolve => { finishHandoff = resolve; }));
  submit();
  await finish();
  expect(api.continueSession).toHaveBeenCalledTimes(1);
  await act(async () => {
    useComposerDraft.getState().edit(owner, { handoff: { ...handoff, text: "New background" } });
    finishHandoff({ id: "S" } as SessionInfo);
  });
  expect(session.aiRun).not.toHaveBeenCalled();
  expect(useEditor.getState().activeSessionId).toBeNull();
  expect(useComposerDraft.getState().drafts[owner]?.handoff?.text).toBe("New background");
});

it("dismisses the skill menu without sending or clearing a partial command", () => {
  open();
  fireEvent.change(message(), { target: { value: "/tid" } });
  expect(screen.getByRole("listbox", { name: "Skills" })).toBeTruthy();
  fireEvent.keyDown(message(), { key: "Escape" });
  expect(screen.queryByRole("listbox", { name: "Skills" })).toBeNull();
  expect(useComposerDraft.getState().drafts[owner]?.text).toBe("/tid");
  expect(session.aiRun).not.toHaveBeenCalled();
});

it("keeps the inspector open if the user leaves chat while the first request starts", async () => {
  useEditor.setState({ rightTab: "ai", sessionOpen: true });
  let acknowledge!: (value: { sessionId: string; runId: string }) => void;
  session.aiRun.mockImplementationOnce(() => new Promise(resolve => { acknowledge = resolve; }));
  submit();
  await finish();
  expect(session.aiRun).toHaveBeenCalledTimes(1);
  await act(async () => {
    useEditor.getState().setRightTab("design");
    acknowledge({ sessionId: "S", runId: "R" });
  });
  expect(useEditor.getState()).toMatchObject({ activeSessionId: "S", rightTab: "design" });
});

it("sends Apply once from the composer without changing the saved default, then returns to it", async () => {
  useComposerDraft.setState({ images: [] });
  useComposerDraft.getState().edit(owner, { text: "Make it blue" });
  open();
  fireEvent.keyDown(screen.getByRole("button", { name: "Mode: Suggest" }), { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitemradio", { name: /Apply once/ }));
  expect(useApp.getState().aiMode).toBeNull();
  await screen.findByRole("button", { name: "Mode: Apply once" });
  enter();
  await waitFor(() => expect(session.aiRun).toHaveBeenCalledWith(expect.objectContaining({ mode: "apply", prompt: "Make it blue" })));
  await screen.findByRole("button", { name: "Mode: Suggest" });
  expect(useApp.getState().aiMode).toBeNull();
});

it("names the effective scope and widens to the whole file when the last layer is removed", async () => {
  useComposerDraft.setState({ images: [] });
  useComposerDraft.getState().edit(owner, { text: "Make it blue" });
  act(() => useEditor.getState().addChip({ kind: "element", label: "Pay button", nodeId: "1:1" }));
  open();
  expect(screen.getByRole("button", { name: "What the AI may change on the canvas: Pay button" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Remove Pay button" }));
  await screen.findByRole("button", { name: "What the AI may change on the canvas: Whole file" });
});
