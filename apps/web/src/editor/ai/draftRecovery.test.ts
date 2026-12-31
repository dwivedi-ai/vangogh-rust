import { afterEach, expect, it, vi } from "vitest";
import { toast } from "@vangogh/ui";
import { useEditor } from "../store";
import { imageAssetUrl } from "../../api/assets";
import { draftKey } from "./chips";
import { useComposerDraft } from "./composerImages";
import { bindDraftRecovery, freshDraft } from "./draftRecovery";

vi.mock("@vangogh/ui", async load => ({ ...await load<typeof import("@vangogh/ui")>(), toast: vi.fn() }));

const hide = () => window.dispatchEvent(new Event("pagehide"));
const owner = draftKey("checkout", "file", "session");
const hash = "a".repeat(64);

afterEach(() => {
  vi.restoreAllMocks();
  vi.clearAllMocks();
  useComposerDraft.getState().clear();
  useEditor.getState().clearChips();
  useEditor.setState({ sessionByFile: {}, fileId: null, projectId: null, activeSessionId: null });
  sessionStorage.clear();
});

it("recovers text, scope, successful local image references and layer chips per workspace and thread", () => {
  bindDraftRecovery("one");
  const editor = useEditor.getState();
  editor.setFile("checkout", "file");
  editor.openSession("session");
  editor.addChip({ label: "Pay", kind: "element", nodeId: "1:9" });
  useComposerDraft.getState().edit(owner, { text: "Unsent", scope: "selection" });
  const second = draftKey("checkout", "file", "other");
  useComposerDraft.getState().edit(second, { text: "Different" });
  useComposerDraft.setState({ images: [
    { name: "preview.png", owner, key: "img1", hash, url: "https://example.invalid/private", failed: false },
    { name: "pending.png", owner, key: "img2", hash: null, url: "blob:private", failed: false },
  ] });
  editor.setFile("other project", "file");
  expect(useEditor.getState().draftChips).toEqual([]);
  hide();
  expect(JSON.stringify(sessionStorage)).not.toMatch(/private|pending.png/);
  expect(JSON.stringify(localStorage)).not.toContain("Unsent");
  vi.stubGlobal("URL", { revokeObjectURL: vi.fn() });
  try {
    bindDraftRecovery("two");
  } finally {
    vi.unstubAllGlobals();
  }
  expect(useComposerDraft.getState()).toMatchObject({ drafts: {}, images: [] });
  expect(useEditor.getState().parkedChips).toEqual([]);
  bindDraftRecovery("one");
  editor.setFile("checkout", "file");
  expect(useComposerDraft.getState().drafts).toEqual({
    [owner]: { text: "Unsent", scope: "selection" },
    [second]: { text: "Different", scope: "attached" },
  });
  expect(useComposerDraft.getState().images).toEqual([
    expect.objectContaining({ name: "preview.png", owner, hash, url: imageAssetUrl("file", null, hash) }),
  ]);
  expect(useEditor.getState().draftChips).toEqual([
    expect.objectContaining({ owner, kind: "element", label: "Pay", nodeId: "1:9" }),
  ]);
  expect(toast).toHaveBeenCalledWith(expect.objectContaining({ title: expect.stringContaining("unfinished") }));
});

it("keeps in-memory work intact when the browser blocks tab storage", () => {
  bindDraftRecovery("blocked");
  useComposerDraft.getState().edit(owner, { text: "Keep me" });
  vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => { throw Error("quota"); });
  const event = new Event("beforeunload", { cancelable: true });
  window.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(true);
  expect(toast).toHaveBeenCalledWith(expect.objectContaining({ title: expect.stringContaining("Copy unsent") }));
  expect(useComposerDraft.getState().drafts[owner]?.text).toBe("Keep me");
});

it("rejects broken snapshots including oversized malformed JSON and never installs an arbitrary image URL", () => {
  for (const [name, raw] of [
    ["broken", "{"],
    ["big", "x".repeat(1024 * 1024 + 1)],
    ["hash", JSON.stringify({ drafts: {}, chips: [], images: [{ name: "bad", owner, hash: "../secret" }] })],
  ] as const) {
    sessionStorage.setItem("vangogh.tabDrafts." + name, raw);
    bindDraftRecovery(name);
    expect(useComposerDraft.getState().images).toEqual([]);
    expect(sessionStorage.getItem("vangogh.tabDrafts." + name)).toBeNull();
  }
  expect(toast).toHaveBeenCalledTimes(3);
});

it("restores a handoff and unsent new draft even after a previous session was auto-adopted", () => {
  const fresh = draftKey("checkout", "file", null);
  const handoff = { from: { id: "older", name: "Checkout" }, text: "Only change the totals", note: null };
  bindDraftRecovery("origin");
  useComposerDraft.getState().edit(fresh, { text: "Next", handoff });
  // The browser can fit multiple valid messages beyond the former aggregate cap.
  useComposerDraft.getState().edit(owner, { text: "a".repeat(1024 * 1024) });
  hide();
  expect(JSON.stringify(localStorage)).not.toContain(handoff.text);
  bindDraftRecovery("another");
  expect(freshDraft("checkout", "file")).toBe(false);
  const editor = useEditor.getState();
  editor.setFile("checkout", "file");
  editor.adoptSession("file", "older");
  expect(useEditor.getState().activeSessionId).toBe("older");
  bindDraftRecovery("origin");
  expect(useEditor.getState().activeSessionId).toBeNull();
  expect(freshDraft("checkout", "file")).toBe(true);
  expect(freshDraft("checkout", "other")).toBe(false);
  const drafts = useComposerDraft.getState().drafts;
  expect(drafts[fresh]).toMatchObject({ text: "Next", handoff });
  expect(drafts[owner]?.text.length).toBe(1024 * 1024);
});

it("restores interrupted handoffs for manual editing without making a request", () => {
  const fresh = draftKey("checkout", "file", null);
  bindDraftRecovery("interrupted");
  useComposerDraft.getState().edit(fresh, { handoff: { from: { id: "old", name: "Earlier" }, text: null, note: null } });
  bindDraftRecovery("away");
  bindDraftRecovery("interrupted");
  expect(useComposerDraft.getState().drafts[fresh]?.handoff).toMatchObject({ text: "", note: expect.stringContaining("interrupted") });
});
