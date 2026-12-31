import type { VersionInfo } from "@vangogh/engine";
import { afterEach, describe, expect, it, vi } from "vitest";
import { api } from "../../api";
import { runImport } from "../designSystem/ImportTokensDialog";
import { useVersionPreview } from "../doc/versionPreview";
import { useEditor } from "../store";
import { restoreScreen, restoreVersion } from "./history";
import { revertRun } from "../ai/runs";
import { dismissStatus, useStatusLine } from "../messages";

/*
 * REST document changes (version restore, screen restore, token import) are outside the socket's
 * order: what the person did before them — a waiting AI decision, edits in flight — lands first
 * (FileSession.settle), so the server applies them in the order the person acted (5.X M6).
 */

const log: string[] = [];
const session = {
  fileId: "F1",
  sessionId: 7,
  whenIdle: vi.fn(async () => {}),
  undo: vi.fn(async () => ({})),
  aiRevert: vi.fn(async () => ({})),
  settle: vi.fn(async () => {
    log.push("settle");
    await Promise.resolve();
    log.push("settled");
  }),
  noteHistory: vi.fn(),
};
let active = session;
vi.mock("../doc/useFileSync", async (orig) => ({ ...(await orig<object>()), activeSession: () => active }));

const version = { id: "V1", tags: [], summary: "Saved", kind: { type: "manual" } } as unknown as VersionInfo;
const restored = { txId: "t", canUndo: true, canRedo: false } as never;

afterEach(() => {
  active = session;
  dismissStatus();
  log.length = 0;
  vi.restoreAllMocks();
  useVersionPreview.setState({ preview: null });
});

describe("REST changes land after what the person did before (M6)", () => {
  it("restoring a version or a screen settles the session first", async () => {
    vi.spyOn(api, "restoreVersion").mockImplementation(async () => (log.push("restore"), restored));
    vi.spyOn(api, "restoreScreen").mockImplementation(async () => (log.push("restore screen"), restored));
    expect(await restoreVersion("F1", version)).toBe(true);
    expect(await restoreScreen("F1", version, "1:1", "Login", [])).toBe(true);
    expect(log).toEqual(["settle", "settled", "restore", "settle", "settled", "restore screen"]);
  });

  it("importing variables settles first, and waits while an earlier version is on screen", async () => {
    useEditor.setState({ fileId: "F1" });
    const imported = vi.spyOn(api, "importTokens").mockImplementation(async () => (log.push("import"), { label: "Imported 1 variable", collections: [], warnings: [], canUndo: true, canRedo: false }) as never);
    const plan = { kind: "one", file: { name: "t.json", text: "{}" } } as never;
    useVersionPreview.setState({ preview: { version, doc: null, returnPage: null } });
    expect(await runImport(plan)).toBe(false);
    expect(imported).not.toHaveBeenCalled();
    useVersionPreview.setState({ preview: null });
    expect(await runImport(plan)).toBe(true);
    expect(log).toEqual(["settle", "settled", "import"]);
  });

  it.each(["version", "screen", "run"])("keeps the %s Undo action tied to its editing session", async kind => {
    vi.spyOn(api, "restoreVersion").mockResolvedValue(restored);
    vi.spyOn(api, "restoreScreen").mockResolvedValue(restored);
    if (kind === "screen") await restoreScreen("F1", version, "1:1", "Login", []);
    else if (kind === "version") await restoreVersion("F1", version);
    else await revertRun("R1");
    const action = useStatusLine.getState().message?.action;
    expect(action).toBeDefined();
    active = { ...session, undo: vi.fn(async () => ({})) };
    action!.run();
    await new Promise(resolve => setTimeout(resolve, 0));
    expect(active.undo).not.toHaveBeenCalled();
  });

  it("cancels a restore if the editing session changes before the REST request", async () => {
    const send = vi.spyOn(api, "restoreVersion").mockResolvedValue(restored);
    const pending = restoreVersion("F1", version);
    active = { ...session, sessionId: 10 };
    await pending;
    expect(send).not.toHaveBeenCalled();
  });

  it("does not replace a new editor's selection or preview on a late restore response", async () => {
    vi.spyOn(api, "restoreScreen").mockImplementation(async () => {
      active = { ...session, fileId: "F2" };
      useEditor.setState({ selection: ["2:2"] });
      useVersionPreview.setState({ preview: { version, doc: null, returnPage: null } });
      return restored;
    });
    await restoreScreen("F1", version, "1:1", "Login", []);
    expect(useEditor.getState().selection).toEqual(["2:2"]);
    expect(useVersionPreview.getState().preview?.version).toBe(version);
    expect(useStatusLine.getState().message).toBeNull();
  });
});
