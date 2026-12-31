import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { VersionInfo } from "@vangogh/engine";
import { afterEach, expect, it, vi } from "vitest";
import { api } from "../api";
import { GlobalConfirm } from "../components/ConfirmDialog";
import { navigate } from "../navigation";
import { revertRun } from "./ai/runs";
import { useFocusScreen, useRevertParam, useSessionLink, useVersionParam } from "./deepLinks";
import type { FileSession } from "./doc/session";
import { activeSession } from "./doc/useFileSync";
import { useEditor } from "./store";
import { previewVersion } from "./versions/history";

vi.mock("./ai/runs", () => ({ revertRun: vi.fn(async () => true) }));
vi.mock("./versions/history", () => ({ previewVersion: vi.fn(async () => {}) }));
vi.mock("./canvas/viewport", () => ({ fitSelection: vi.fn(), canvasSize: { width: 600 }, pendingFocus: { id: null } }));
vi.mock("./doc/selectionSteps", () => ({ asSystem: (run: () => void) => run() }));
vi.mock("./doc/useFileSync", () => ({
  activeSession: vi.fn(),
  docSnapshot: () => ({ status: "open", doc: { get: () => ({}), pageOf: () => null } }),
}));

const session = { fileId: "A", subscribe: () => () => {} } as unknown as FileSession;
const destination = { to: "/files/$fileId", params: { fileId: "A" } } as const;
function Actions({ version, revert, node }: { version?: string; revert?: string; node?: string }) {
  useVersionParam(session, version);
  useRevertParam(session, revert);
  useFocusScreen(session, node);
  return null;
}

afterEach(() => {
  vi.clearAllMocks();
  vi.restoreAllMocks();
  history.replaceState(null, "", "/");
  useEditor.setState({ selection: [], versionsPanel: false });
});

it("keeps an explicit session choice on Back and lets a new draft override the last session", async () => {
  function File({ id }: { id?: string }) {
    useSessionLink("P", "A", id);
    return null;
  }
  navigate({ ...destination, search: { session: "original", node: "1:2" }, hash: "preview" });
  const entry = history.state.pageKey;
  const file = render(<File id="original" />);
  act(() => useEditor.getState().openSession("chosen / +"));
  expect(history.state.pageKey).toBe(entry);
  expect(Object.fromEntries(new URLSearchParams(location.search))).toEqual({ session: "chosen / +", node: "1:2" });
  expect(location.hash).toBe("#preview");
  file.unmount();
  navigate({ to: "/settings/$section", params: { section: "ai" } });
  useEditor.getState().setActiveSession(null);
  act(() => history.back());
  await waitFor(() => expect(history.state.pageKey).toBe(entry));
  const back = render(<File id={new URLSearchParams(location.search).get("session")!} />);
  expect(useEditor.getState().activeSessionId).toBe("chosen / +");
  act(() => useEditor.getState().setActiveSession(null));
  expect(new URLSearchParams(location.search).get("session")).toBe("");
  back.rerender(<File id="" />);
  useEditor.getState().adoptSession("A", "original");
  expect(useEditor.getState().activeSessionId).toBeNull();
  navigate({ to: "/files/$fileId", params: { fileId: "B" } });
  useEditor.getState().openSession("late-A");
  expect(location.search).toBe("");
});

it("ignores a version lookup completed after leaving its file", async () => {
  vi.mocked(activeSession).mockReturnValue(session);
  navigate({ ...destination, search: { version: "1" } });
  let finish!: (version: VersionInfo) => void;
  vi.spyOn(api, "getVersion").mockImplementation(() => new Promise((resolve) => { finish = resolve; }));
  const { unmount } = render(<Actions version="1" />);
  expect(api.getVersion).toHaveBeenCalledWith("A", "1");
  unmount();
  navigate({ to: "/files/$fileId", params: { fileId: "B" }, search: { version: "2" } });
  await act(async () => finish({ id: "1" } as VersionInfo));
  expect(previewVersion).not.toHaveBeenCalled();
  expect(useEditor.getState().versionsPanel).toBe(false);
  expect(location.search).toBe("?version=2");
});

it("dismisses the previous file's undo prompt on navigation and handles repeat visits", async () => {
  vi.mocked(activeSession).mockReturnValue(session);
  navigate({ ...destination, search: { revert: "r", session: "s" } });
  const { rerender } = render(<><GlobalConfirm /><Actions revert="r" /></>);
  await screen.findByRole("dialog");
  rerender(<><GlobalConfirm /><Actions /></>);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(revertRun).not.toHaveBeenCalled();
  rerender(<><GlobalConfirm /><Actions revert="r" /></>);
  fireEvent.click(await screen.findByRole("button", { name: "Undo run" }));
  await waitFor(() => expect(revertRun).toHaveBeenCalledExactlyOnceWith("r"));
  expect(location.search).toBe("?session=s");
});

it("refocuses the same element after leaving and returning to a link", () => {
  vi.mocked(activeSession).mockReturnValue(session);
  const { rerender } = render(<Actions node="1:2" />);
  expect(useEditor.getState().selection).toEqual(["1:2"]);
  rerender(<Actions />);
  useEditor.setState({ selection: [] });
  rerender(<Actions node="1:2" />);
  expect(useEditor.getState().selection).toEqual(["1:2"]);
});
