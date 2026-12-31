import { TooltipProvider } from "@vangogh/ui";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { useEditor } from "../store";
import { draftKey } from "./chips";
import { useComposerDraft } from "./composerImages";
import { continueInNewSession, HandoffCard, handoffText, sessionMeta } from "./SessionContinuity";
import type { SessionInfo } from "../../api";

const handoff = vi.fn();
vi.mock("../../api", async (orig) => ({ ...(await orig<object>()), api: { sessionHandoff: (...a: unknown[]) => handoff(...a) } }));

afterEach(() => {
  useComposerDraft.getState().clear();
  useEditor.setState({ sessionByFile: {}, projectId: null, fileId: null, activeSessionId: null });
  handoff.mockReset();
});

describe("Continue in new session (S4.3)", () => {
  it("the card reads the AI's summary, then the facts vanGogh recorded", () => {
    expect(handoffText({ summary: "Calm login.", facts: ["Files: Login", "Decided: 1 suggestion accepted"], error: null })).toBe(
      "Calm login.\n\nWhat vanGogh recorded:\n- Files: Login\n- Decided: 1 suggestion accepted",
    );
    expect(handoffText({ summary: null, facts: ["Files: Login"], error: "AI is off" })).toBe("What vanGogh recorded:\n- Files: Login");
  });

  it("opens a draft whose editable card fills in, facts only (with why) when the summary can't be had", async () => {
    useEditor.setState({ projectId: "P", fileId: "F", activeSessionId: "OLD", continueList: true });
    let answer!: (v: unknown) => void;
    handoff.mockReturnValue(new Promise((r) => (answer = r)));
    continueInNewSession({ id: "OLD", name: "Login polish" });
    expect(handoff).toHaveBeenCalledWith("P", "OLD");
    expect(useEditor.getState()).toMatchObject({ activeSessionId: null, continueList: false, sessionOpen: true });
    render(<TooltipProvider><HandoffCard /></TooltipProvider>);
    expect(screen.getByText(/Summarizing “Login polish”…/)).toBeTruthy();
    await act(async () => answer({ summary: null, facts: ["Files: Login"], error: "AI is off, so only the facts vanGogh recorded are here." }));
    const text = screen.getByLabelText("Handoff (edit before sending)") as HTMLTextAreaElement;
    expect(text.value).toBe("What vanGogh recorded:\n- Files: Login");
    expect(screen.getByText("AI is off, so only the facts vanGogh recorded are here.")).toBeTruthy();
    fireEvent.change(text, { target: { value: "Keep it calm." } });
    const draft = () => useComposerDraft.getState().drafts[draftKey("P", "F", null)]?.handoff;
    expect(draft()?.text).toBe("Keep it calm.");
    act(() => useEditor.getState().openSession("OTHER"));
    expect(screen.queryByLabelText(/Handoff \(edit/)).toBeNull();
    act(() => useEditor.getState().setFile("P", "G"));
    expect(screen.queryByLabelText(/Handoff \(edit/)).toBeNull();
    act(() => {
      useEditor.getState().setFile("P", "F");
      continueInNewSession({ id: "OLD", name: "Login polish" });
    });
    expect(handoff).toHaveBeenCalledTimes(1);
    expect((screen.getByLabelText(/Handoff \(edit/) as HTMLTextAreaElement).value).toBe("Keep it calm.");
    fireEvent.click(screen.getByRole("button", { name: "Don't continue: start fresh" }));
    expect(draft()).toBeUndefined();
  });
});

it("keeps a late answer in its originating draft and ignores a dismissed request for the same source", async () => {
  const editor = useEditor.getState();
  editor.setFile("P", "F");
  const from = { id: "old", name: "Original" };
  const owner = draftKey("P", "F", null);
  const answers: ((h: object) => void)[] = [];
  handoff.mockImplementation(() => new Promise(resolve => answers.push(resolve)));
  continueInNewSession(from);
  useComposerDraft.getState().edit(owner, { handoff: undefined });
  continueInNewSession(from);
  editor.setFile("P", "G");
  continueInNewSession(from);
  for (const i of [1, 2, 0]) {
    await act(async () => answers[i]!({ summary: "Answer " + i, facts: [], error: null }));
  }
  const { drafts } = useComposerDraft.getState();
  expect(drafts[owner]?.handoff?.text).toBe("Answer 1");
  expect(drafts[draftKey("P", "G", null)]?.handoff?.text).toBe("Answer 2");
});

describe("session switcher rows (M-01 naming rule: no two rows read the same)", () => {
  const now = Date.parse("2026-12-15T12:00:00Z");
  const sess = (id: string, name: string, over: Partial<SessionInfo> = {}): SessionInfo => ({
    id, projectId: "P", name, createdAt: "2026-12-15T09:00:00Z", updatedAt: "2026-12-15T10:00:00Z", archived: false, forkOf: null,
    state: "idle" as SessionInfo["state"], runCount: 1, pending: 0, fileIds: ["F"], lastPrompt: null, context: null, continuedFrom: null, continuedIn: null, ...over,
  });

  it("a unique name keeps the short where-and-when", () => {
    expect(sessionMeta([sess("a", "Login"), sess("b", "Cards", { fileIds: [] })], "F", now)).toEqual(new Map([["a", "this file · 2h"], ["b", "2h"]]));
  });

  it("namesakes add their run count, then their creation order when still alike", () => {
    const list = [
      sess("a", "Make it blue", { runCount: 5 }),
      sess("b", "make it blue ", { runCount: 2 }),
      sess("c", "Make it blue", { runCount: 2, createdAt: "2026-12-15T08:00:00Z" }),
      sess("d", "Other"),
    ];
    const meta = sessionMeta(list, "F", now);
    expect(meta.get("a")).toBe("this file · 2h · 5 runs");
    expect(meta.get("b")).toBe("this file · 2h · 2 runs · #3");
    expect(meta.get("c")).toBe("this file · 2h · 2 runs · #1");
    expect(meta.get("d")).toBe("this file · 2h");
    expect(new Set(list.map((s) => `${s.name.trim().toLowerCase()} ${meta.get(s.id)}`)).size).toBe(list.length);
  });
});
