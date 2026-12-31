import type { RunState } from "@vangogh/engine";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderHook, waitFor } from "@testing-library/react";
import { createElement, type PropsWithChildren } from "react";
import { describe, expect, it } from "vitest";
import { keys } from "../../api/queries";
import { useEditor } from "../store";
import { draftKey } from "./chips";
import { useComposerDraft } from "./composerImages";
import type { ActivityItem, SessionInfo } from "../../api";
import { continueCandidates, lastSessionOf, useFileSession } from "./fileSession";

const session = (id: string, over: Partial<SessionInfo> = {}): SessionInfo => ({
  id, projectId: "P", name: id, createdAt: "", updatedAt: "", archived: false, forkOf: null, state: "idle",
  runCount: 1, pending: 0, fileIds: [], lastPrompt: null, context: null, continuedFrom: null, continuedIn: null, ...over,
});
const runItem = (sessionId: string | null) => ({ kind: "run", run: { sessionId } }) as unknown as ActivityItem;
const comment = { kind: "comment" } as unknown as ActivityItem;

describe("session organization (S4.3)", () => {
  it("2A: a file opens on the session of its latest run that still exists", () => {
    const sessions = [session("A"), session("B", { archived: true })];
    expect(lastSessionOf([comment, runItem("B"), runItem(null), runItem("GONE"), runItem("A")], sessions)).toBe("A");
    expect(lastSessionOf([comment], sessions)).toBeNull(); // 1A: never used with AI
  });

  it("3A: this file's waiting sessions, its others, then project recents; at most 3", () => {
    const sessions = [
      session("recent"), // another file, most recent
      session("mine-idle", { fileIds: ["F"] }),
      session("mine-review", { fileIds: ["F"], state: "review", pending: 1 }),
      session("shown", { fileIds: ["F"] }),
      session("old-archived", { fileIds: ["F"], archived: true }),
      session("mine-running", { fileIds: ["F", "G"] }),
    ];
    const live = new Map([["R", { info: { sessionId: "mine-running", status: "running" }, events: [] } as unknown as RunState]]);
    expect(continueCandidates("F", sessions, "shown", live).map((s) => s.id)).toEqual(["mine-review", "mine-running", "mine-idle"]);
    expect(continueCandidates("F", sessions, "shown", new Map(), 5).map((s) => s.id)).toEqual(["mine-review", "mine-idle", "mine-running", "recent"]);
    expect(continueCandidates("NEW", sessions, null, new Map()).map((s) => s.id)).toEqual(["recent", "mine-idle", "mine-review"]);
  });
});

it.each(["text", "image", "layer"] as const)("keeps an unsent %s draft above passive run history", async (kind) => {
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity } } });
  client.setQueryData(keys.sessions("P"), [session("older", { fileIds: ["F"] })]);
  client.setQueryData(["activity", "file", "F"], [runItem("older")]);
  const owner = draftKey("P", "F", null);
  useEditor.setState({ projectId: "P", fileId: "F", activeSessionId: null, sessionSettled: false, sessionByFile: {} });
  if (kind === "text") useComposerDraft.getState().edit(owner, { text: "Unsent" });
  if (kind === "image") useComposerDraft.setState({ images: [{ owner, key: "1", hash: "a".repeat(64), url: "", name: "Image", failed: false }] });
  if (kind === "layer") useEditor.setState({ draftChips: [{ owner, id: "c", kind: "element", label: "Checkout" }] });
  const { unmount } = renderHook(() => useFileSession("F", "P"), {
    wrapper: ({ children }: PropsWithChildren) => createElement(QueryClientProvider, { client }, children),
  });
  try {
    await waitFor(() => expect(useEditor.getState().sessionSettled).toBe(true));
    expect(useEditor.getState().activeSessionId).toBeNull();
  } finally {
    unmount();
    client.clear();
    useComposerDraft.getState().clear();
    useEditor.getState().clearChips();
  }
});
