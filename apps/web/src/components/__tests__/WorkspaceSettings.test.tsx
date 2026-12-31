import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { api, type WorkspaceSettings as Settings } from "../../api";
import { keys } from "../../api/queries";
import { useApp } from "../../state/app";
import { WorkspaceSettings } from "../WorkspaceSettings";
import { WorkspaceGate } from "../WorkspaceGate";

const current: Settings = {
  rootDisconnected: false, issue: null, readOnly: false, readOnlyProjects: [], readOnlyFiles: [],
  root: "/active", savedRoot: null, override: true, disconnected: [], savedRootMissing: false, restartRequired: false, storageBytes: 1024,
};
const listing = { path: "/active", isProject: false, parent: "/", vangoghFiles: 0, truncated: false, entries: [{ path: "/active/other", name: "other", isProject: false }] };

async function mount(overrides: Partial<Settings> = {}) {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  vi.spyOn(api, "workspaceSettings").mockResolvedValue({ ...current, ...overrides });
  vi.spyOn(api, "listDirs").mockResolvedValue(listing);
  render(<QueryClientProvider client={qc}><WorkspaceSettings /></QueryClientProvider>);
  await screen.findByText(overrides.root === "" ? "No folder selected" : "/active");
  return qc;
}

const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));

afterEach(() => {
  vi.restoreAllMocks();
  useApp.getState().setOpenFolderOpen(false);
});

it("offers folder selection when the saved preference is unreadable", async () => {
  await mount({ root: "", rootDisconnected: true, issue: "Unable to read workspace.json" });
  expect(screen.getByText(/Unable to read workspace.json/)).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Reconnect" })).toBeNull();
  expect(screen.queryByRole("button", { name: "Copy path" })).toBeNull();
  click("Change workspace");
  expect(await screen.findByLabelText("Workspace folder")).toBeTruthy();
});

it("shows the active path and launch override while saving only the next workspace", async () => {
  const qc = await mount();
  const save = vi.spyOn(api, "saveWorkspace").mockResolvedValue({ ...current, savedRoot: "/new", restartRequired: true });
  expect(screen.getByText("1 KiB")).toBeTruthy();
  expect(screen.getByText(/takes priority/)).toBeTruthy();
  click("Change workspace");
  fireEvent.click(await screen.findByRole("option", { name: "other" }));
  expect(screen.getByDisplayValue("/active/other")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("Workspace folder"), { target: { value: "/new" } });
  expect(save).not.toHaveBeenCalled();
  click("Save for next launch");
  await screen.findByText("/new");
  expect(screen.getByText(/restart the server/)).toBeTruthy();
  expect(save).toHaveBeenCalledExactlyOnceWith("/new");
  expect(qc.getQueryData(keys.workspaceSettings)).toMatchObject({ root: "/active", savedRoot: "/new" });
});

it("keeps typed paths and the active folder on a refused switch", async () => {
  await mount();
  vi.spyOn(api, "saveWorkspace").mockRejectedValue(new Error("Stop active runs first"));
  click("Change workspace");
  fireEvent.change(screen.getByLabelText("Workspace folder"), { target: { value: "/next" } });
  click("Save for next launch");
  await screen.findByText("Stop active runs first");
  expect(screen.getByDisplayValue("/next")).toBeTruthy();
  click("Cancel");
  expect(screen.getByText("/active")).toBeTruthy();
});

it("rechecks missing volumes without creating a project in an empty folder", async () => {
  await mount({ disconnected: ["/media/Checkout"], storageBytes: null });
  const open = vi.spyOn(api, "openFolder");
  const reconnect = vi.spyOn(api, "reconnectProject").mockRejectedValue(new Error("Original folder missing"));
  expect(screen.getByText("Unavailable")).toBeTruthy();
  click("Reconnect");
  expect((await screen.findByRole("alert")).textContent).toBe("Original folder missing");
  expect(reconnect).toHaveBeenCalledExactlyOnceWith("/media/Checkout");
  expect(open).not.toHaveBeenCalled();
  reconnect.mockRejectedValue(new Error("Folder is read-only"));
  click("Reconnect");
  await waitFor(() => expect(reconnect).toHaveBeenCalledTimes(2));
  await screen.findByText("Folder is read-only");
  expect(open).not.toHaveBeenCalled();
});

it("routes Reveal and Link to the current workspace", async () => {
  await mount();
  const show = vi.spyOn(api, "reveal").mockResolvedValue(undefined);
  click("Reveal");
  expect(show).toHaveBeenCalledExactlyOnceWith({});
  click("Link project folder");
  expect(useApp.getState().openFolderOpen).toBe(true);
});

it("rechecks a missing saved root without changing preferences or moving the live workspace", async () => {
  await mount({ savedRoot: "/saved", savedRootMissing: true, restartRequired: true });
  const save = vi.spyOn(api, "saveWorkspace");
  expect(screen.getByText(/Reconnect the drive/)).toBeTruthy();
  vi.mocked(api.workspaceSettings).mockResolvedValue({ ...current, savedRoot: "/saved", restartRequired: true });
  click("Reconnect");
  await screen.findByText(/restart the server/);
  expect(save).not.toHaveBeenCalled();
  expect(screen.getByText("/active")).toBeTruthy();
});

const missing: Settings = { ...current, rootDisconnected: true, issue: "Original volume missing", storageBytes: null };

it("holds a cold launch until the active workspace reconnects, without opening another folder", async () => {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const settings = vi.spyOn(api, "workspaceSettings").mockResolvedValue(missing);
  vi.spyOn(api, "aiStatus").mockResolvedValue({
    available: false, provider: null, message: "Disabled", paused: false, defaultModel: "",
    usage: {}, usageWarning: null,
  });
  const reconnect = vi.spyOn(api, "reconnectWorkspace").mockRejectedValueOnce(new Error("Different volume")).mockResolvedValue(current);
  const open = vi.spyOn(api, "openFolder");
  render(<QueryClientProvider client={qc}><WorkspaceGate>Active editor</WorkspaceGate></QueryClientProvider>);
  await screen.findByText("Original volume missing");
  expect(settings.mock.calls[0]).toEqual([false]);
  expect(screen.queryByText("Active editor")).toBeNull();
  // The recovery screen (Q-04) offers no way to link another folder while the workspace is away.
  expect(screen.queryByRole("button", { name: "Link project folder" })).toBeNull();
  click("Reconnect");
  await screen.findByText("Different volume");
  expect(screen.queryByText("Active editor")).toBeNull();
  settings.mockResolvedValue(current);
  click("Reconnect");
  await screen.findByText("Active editor");
  expect(reconnect).toHaveBeenCalledTimes(2);
  expect(open).not.toHaveBeenCalled();
  expect(qc.getQueryData(keys.workspaceAccess)).toEqual(current);
});

it("keeps the mounted page and pending text on a warm disconnect and reconnect", async () => {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  const settings = vi.spyOn(api, "workspaceSettings").mockResolvedValue(current);
  vi.spyOn(api, "reconnectWorkspace").mockResolvedValue(current);
  render(<QueryClientProvider client={qc}><WorkspaceGate><input aria-label="Draft" /></WorkspaceGate></QueryClientProvider>);
  const input = await screen.findByLabelText("Draft");
  fireEvent.change(input, { target: { value: "Keep this text" } });
  settings.mockResolvedValue(missing);
  await act(() => qc.invalidateQueries({ queryKey: keys.workspaceAccess }));
  await screen.findByText(/Workspace unavailable/);
  expect(screen.getByDisplayValue("Keep this text")).toBe(input);
  settings.mockResolvedValue(current);
  click("Reconnect");
  await waitFor(() => expect(screen.queryByText(/Workspace unavailable/)).toBeNull());
  expect(screen.getByDisplayValue("Keep this text")).toBe(input);
  for (const call of settings.mock.calls) expect(call).toEqual([false]);
});

it("separates root creation rights from project and file permissions", async () => {
  await mount({ readOnly: true, readOnlyProjects: ["/active/Readonly"], readOnlyFiles: ["f1", "f2"] });
  expect(screen.getByText(/Workspace is read-only/)).toBeTruthy();
  expect(screen.getByText("/active/Readonly")).toBeTruthy();
  expect(screen.getByText("2")).toBeTruthy();
  expect((screen.getByRole("button", { name: "Link project folder" }) as HTMLButtonElement).disabled).toBe(true);
  expect((screen.getByRole("button", { name: "Restore project backup" }) as HTMLButtonElement).disabled).toBe(true);
  expect((screen.getByRole("button", { name: "Change workspace" }) as HTMLButtonElement).disabled).toBe(false);
});

it("restores a backup through the copy endpoint and keeps the chosen path after an ID collision", async () => {
  const qc = await mount();
  const restore = vi.spyOn(api, "restoreBackup").mockRejectedValueOnce(new Error("Project ID already present")).mockResolvedValue({
    id: "P1", name: "Checkout", description: "", path: "/active/Checkout", fileCount: 1,
    linked: false, createdAt: "2026-12-01", updatedAt: "2026-12-12",
  });
  const open = vi.spyOn(api, "openFolder");
  qc.setQueryData(keys.projects, []);
  click("Restore project backup");
  const input = screen.getByLabelText("Backup folder");
  fireEvent.change(input, { target: { value: "/backups/old" } });
  expect(restore).not.toHaveBeenCalled();
  click("Restore project");
  await screen.findByText("Project ID already present");
  expect(screen.getByDisplayValue("/backups/old")).toBe(input);
  fireEvent.change(input, { target: { value: "/backups/new" } });
  click("Restore project");
  await waitFor(() => expect(screen.queryByLabelText("Backup folder")).toBeNull());
  expect(restore.mock.calls).toEqual([["/backups/old"], ["/backups/new"]]);
  expect(open).not.toHaveBeenCalled();
  expect(qc.getQueryState(keys.projects)?.isInvalidated).toBe(true);
});

it("reports storage categories and requires explicit confirmation before clearing generated files", async () => {
  const storage = { designs: 512, assets: 128, history: 316, cache: 64, other: 4 };
  await mount({ storage });
  const clear = vi.spyOn(api, "clearWorkspaceCache").mockResolvedValue({ ...current, storage: { ...storage, cache: 0 }, storageBytes: 960 });
  expect(screen.getByText("128 bytes")).toBeTruthy();
  click("Clear cache");
  click("Cancel");
  expect(clear).not.toHaveBeenCalled();
  click("Clear cache");
  click("Clear generated files");
  await screen.findByText("960 bytes");
  expect(screen.getByText("0 bytes")).toBeTruthy();
  expect(clear).toHaveBeenCalledTimes(1);
});
