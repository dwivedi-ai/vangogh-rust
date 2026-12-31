import { QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LensPlan } from "../../api/types";

const navigate = vi.fn();
vi.mock("../../navigation", () => ({ useNavigate: () => navigate }));
// A stand-in server behind the app's `api`: the codebases under /home/you/Code.
vi.mock("../../api", async (orig) => {
  const real = await orig<typeof import("../../api")>();
  const { codebaseServer } = await import("./codebaseServer");
  return { ...real, api: { ...real.api, ...codebaseServer() } };
});

const { api, ApiError, ServerUnreachableError } = await import("../../api");
const { queryClient } = await import("../../api/client");
const { keys } = await import("../../api/queries");
const { useApp } = await import("../../state/app");
const { useLensWatch } = await import("../../lib/lens");
const { OpenCodebaseDialog, planEffect } = await import("../OpenCodebaseDialog");
const { GlobalConfirm } = await import("../ConfirmDialog");
const { OpenFolderDialog } = await import("../OpenFolderDialog");

const ui = () =>
  render(
    <QueryClientProvider client={queryClient}>
      <OpenCodebaseDialog />
      <OpenFolderDialog />
      <GlobalConfirm />
    </QueryClientProvider>,
  );
const openAt = async (path?: string) => {
  act(() => useApp.getState().openCodebase(path ? { path } : undefined));
  if (path) await screen.findByText((_, el) => el?.className === "lens-plan__summary");
  else await screen.findByRole("option", { name: "Code" }); // home is listed (it sets the field)
};
const button = (name: string) => screen.getByRole("button", { name });
const navigatedTo = () => navigate.mock.calls.at(-1)?.[0]?.params?.fileId as string | undefined;

beforeEach(() => ui());
afterEach(() => {
  act(() => useApp.getState().closeCodebase());
  act(() => useApp.getState().setOpenFolderOpen(false));
  queryClient.clear();
  useLensWatch.setState({ watched: new Set(), dismissed: new Set() });
  vi.restoreAllMocks();
  navigate.mockClear();
});

describe("Open a codebase", () => {
  it("reads the folder as you choose it, says what opening does, and opens straight into the file", async () => {
    await openAt("/home/you/Code/kit");
    expect(screen.getByText("HTML folder · 10 pages")).toBeTruthy();
    expect(screen.getByText("Runs nothing. Serves the files and captures every screen.")).toBeTruthy();
    fireEvent.click(button("Open"));
    await waitFor(() => expect(navigatedTo()).toBeTruthy());
    const runs = queryClient.getQueryData<{ id: string; status: string }[]>(keys.lensRuns(navigatedTo()!))!;
    expect(runs[0]!.status).toBe("probing"); // the line shows at once, before the socket says anything
    expect(useLensWatch.getState().watched.has(runs[0]!.id)).toBe(true);
    expect(useApp.getState().codebase.open).toBe(false);
  });

  it("running code asks once, with the exact commands in mono and the folder they run in; no answer is pre-selected", async () => {
    await openAt("/home/you/Code/shop");
    fireEvent.click(button("Open"));
    const q = await screen.findByText(/Run it\?/);
    expect([...q.querySelectorAll("code")].map((c) => c.textContent)).toEqual(["npm install", "npm run dev"]);
    expect(q.textContent).toBe("Opening it runs its code: npm install, then npm run dev. Run it?");
    expect(screen.getByText("/home/you/Code/shop").tagName).toBe("CODE");
    // The scripts its commands run by themselves are part of the question, in mono.
    const also = screen.getByText(/Its scripts also run/);
    expect(also.textContent).toBe("Its scripts also run: postinstall: husky install.");
    expect(also.querySelector("code")?.textContent).toBe("postinstall: husky install");
    const run = button("Run");
    const url = button("Use a URL instead");
    expect(run.dataset.variant).toBe("secondary");
    expect(url.dataset.variant).toBe("secondary");
    expect(document.activeElement).not.toBe(run);
    expect(screen.queryByRole("button", { name: /Use the build/ })).toBeNull(); // no older build here
    const open = vi.spyOn(api, "lensOpen");
    fireEvent.click(run);
    await waitFor(() => expect(navigatedTo()).toBeTruthy());
    // The yes names the plan it answers.
    const { consentKey } = await api.lensProbe({ path: "/home/you/Code/shop" });
    expect(consentKey).toBeTruthy();
    expect(open).toHaveBeenCalledWith({ path: "/home/you/Code/shop", consent: true, consentKey });
  });

  it("offers the older build as the honest alternative; Use a URL instead switches to the address", async () => {
    await openAt("/home/you/Code/site");
    fireEvent.click(button("Open"));
    await screen.findByText(/Run it\?/);
    expect(button("Use the build from 2 months ago")).toBeTruthy();
    fireEvent.click(button("Use a URL instead"));
    expect(screen.getByRole("tab", { name: "URL" }).getAttribute("aria-selected")).toBe("true");
    expect((button("Open") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.submit(screen.getByLabelText("Address").closest("form")!);
    expect(screen.getByRole("alert").textContent).toBe("Enter the address where it runs.");
    fireEvent.change(screen.getByLabelText("Address"), { target: { value: "localhost:3000" } });
    fireEvent.submit(screen.getByLabelText("Address").closest("form")!);
    expect(screen.getByRole("alert").textContent).toBe("Enter an address starting with http:// or https://.");
    fireEvent.change(screen.getByLabelText("Address"), { target: { value: "http://localhost:3000" } });
    fireEvent.submit(screen.getByLabelText("Address").closest("form")!);
    await waitFor(() => expect(navigatedTo()).toBeTruthy());
  });

  it("the older build answers no to running code", async () => {
    await openAt("/home/you/Code/site");
    fireEvent.click(button("Open"));
    await screen.findByText(/Run it\?/);
    const open = vi.spyOn(api, "lensOpen");
    fireEvent.click(button("Use the build from 2 months ago"));
    await waitFor(() => expect(navigatedTo()).toBeTruthy());
    expect(open).toHaveBeenCalledWith({ path: "/home/you/Code/site", consent: false });
  });

  it("opened before: Open shows the earlier file; Capture again makes a new one", async () => {
    await openAt("/home/you/Code/kit");
    fireEvent.click(button("Open"));
    await waitFor(() => expect(navigatedTo()).toBeTruthy());
    const first = navigatedTo();
    await openAt("/home/you/Code/kit");
    expect(screen.getByText(/You opened this before/)).toBeTruthy();
    fireEvent.click(button("Open"));
    await waitFor(() => expect(navigate).toHaveBeenCalledTimes(2));
    expect(navigatedTo()).toBe(first);
    await openAt("/home/you/Code/kit");
    fireEvent.click(button("Capture again"));
    await waitFor(() => expect(navigate).toHaveBeenCalledTimes(3));
    expect(navigatedTo()).not.toBe(first);
  });

  it("409 consent_required (the commands changed since the probe) asks about the new ones", async () => {
    await openAt("/home/you/Code/kit");
    // The plan rides on the error object, as the server sends it; `<port>` stands for the run's free port.
    const plan: LensPlan = { source: { path: "/home/you/Code/kit" }, name: "kit", summary: "Now a Vite app", rungs: ["dev"], commands: ["npm ci", "npm run dev -- --port <port>"], needsConsent: true, consentKey: "new", alsoRuns: [] };
    vi.spyOn(api, "lensOpen").mockRejectedValueOnce(new ApiError(409, "consent_required", "Opening it runs its code: …", { plan }));
    fireEvent.click(button("Open"));
    const q = await screen.findByText(/Run it\?/);
    expect(q.textContent).toBe("Opening it runs its code: npm ci, then npm run dev -- --port <port>. Run it?");
    expect([...q.querySelectorAll("code")].map((c) => c.textContent)).toEqual(["npm ci", "npm run dev -- --port <port>"]);
    // Run answers the new plan.
    const open = vi.spyOn(api, "lensOpen").mockRejectedValueOnce(new ApiError(500, "x", "stop here"));
    fireEvent.click(button("Run"));
    await waitFor(() => expect(open).toHaveBeenCalledWith({ path: "/home/you/Code/kit", consent: true, consentKey: "new" }));
  });

  it("reads a folder only once it is chosen, not while browsing or typing", async () => {
    const probe = vi.spyOn(api, "lensProbe");
    await openAt(); // home is listed
    fireEvent.click(screen.getByRole("option", { name: "Code" }));
    await screen.findByRole("option", { name: "shop" });
    const path = screen.getByLabelText("Project path");
    vi.useFakeTimers();
    fireEvent.change(path, { target: { value: "/home/you/Code/sh" } });
    fireEvent.change(path, { target: { value: "/home/you/Code/shop" } });
    await act(async () => { await vi.advanceTimersByTimeAsync(400); });
    vi.useRealTimers();
    expect(probe).not.toHaveBeenCalled();
    // Enter on the path: it goes there and reads it.
    fireEvent.submit(path.closest("form")!);
    expect(await screen.findByText("Vite + React app · npm · not built yet")).toBeTruthy();
    expect(probe).toHaveBeenCalledTimes(1);
    expect(probe).toHaveBeenCalledWith({ path: "/home/you/Code/shop" });
  });

  it("says why it won't run something (Yarn 2+ would write a lockfile into the codebase)", () => {
    const note = "Its packages aren't installed, and Yarn can't install them without writing a `yarn.lock` into the codebase";
    const base: LensPlan = { source: { path: "/c/b" }, name: "b", summary: "Vite app · yarn", rungs: ["ask"], commands: [], needsConsent: false, consentKey: "", alsoRuns: [], note };
    expect(planEffect(base)).toBe(`${note}. It will ask for the address where it runs.`);
    expect(planEffect({ ...base, rungs: ["built", "ask"] })).toBe(`${note}. Opening it shows its existing build.`);
  });

  it("every way it can't open says why, in place", async () => {
    await openAt();
    const path = screen.getByLabelText("Project path");
    fireEvent.change(path, { target: { value: "" } });
    expect((button("Open") as HTMLButtonElement).disabled).toBe(true);
    fireEvent.submit(path.closest("form")!);
    expect(screen.getByRole("alert").textContent).toBe("Choose a folder.");
    fireEvent.change(path, { target: { value: "Code/shop" } });
    fireEvent.submit(path.closest("form")!);
    expect(screen.getByRole("alert").textContent).toBe("Enter the folder's full path, starting with /.");
    fireEvent.change(path, { target: { value: "/home/you/Code/nope" } });
    fireEvent.submit(path.closest("form")!);
    expect(await screen.findByText("No folder at /home/you/Code/nope")).toBeTruthy();
    expect((button("Open") as HTMLButtonElement).disabled).toBe(true);
    vi.spyOn(api, "lensProbe").mockRejectedValue(new ServerUnreachableError());
    fireEvent.change(path, { target: { value: "/home/you/Code/kit" } });
    fireEvent.submit(path.closest("form")!);
    expect(await screen.findByText("The local server isn't running.")).toBeTruthy();
  });
});

describe("Open folder on a codebase", () => {
  it("says it's a codebase and offers Open as codebase instead of an error", async () => {
    act(() => useApp.getState().setOpenFolderOpen(true));
    const path = await screen.findByLabelText("Folder");
    await screen.findByRole("option", { name: "Code" }); // home is listed (it would set the field)
    fireEvent.change(path, { target: { value: "/home/you/Code/kit" } });
    fireEvent.submit(path.closest("form")!); // browse there
    await screen.findByText("No folders inside");
    fireEvent.click(button("Open folder"));
    expect(await screen.findByText("This looks like a web project. Open it as code to capture its screens into a new file; the folder isn’t changed.")).toBeTruthy();
    fireEvent.click(button("Open as codebase"));
    expect(useApp.getState().openFolderOpen).toBe(false);
    expect(useApp.getState().codebase).toEqual({ open: true, source: { path: "/home/you/Code/kit" } });
    expect(await screen.findByText("HTML folder · 10 pages")).toBeTruthy();
  });

  it("or uses it as a vanGogh folder when the person chooses that", async () => {
    act(() => useApp.getState().setOpenFolderOpen(true));
    const path = await screen.findByLabelText("Folder");
    await screen.findByRole("option", { name: "Code" });
    fireEvent.change(path, { target: { value: "/home/you/Code/site" } });
    fireEvent.submit(path.closest("form")!);
    await screen.findByText("No folders inside");
    fireEvent.click(button("Open folder"));
    expect(await screen.findByText("This looks like a web project. Open it as code to capture its screens into a new file; the folder isn’t changed.")).toBeTruthy();
    const open = vi.spyOn(api, "openFolder");
    fireEvent.click(button("Use as vanGogh folder"));
    await waitFor(() => expect(navigate).toHaveBeenCalled());
    expect(open).toHaveBeenCalledWith("/home/you/Code/site", { asFolder: true });
    expect(useApp.getState().openFolderOpen).toBe(false);
  });

  it("requires confirmation to make a moved project's folder authoritative", async () => {
    const moved = new ApiError(409, "moved_project", "Replace /media/Old with /media/New?", { relink: "token" });
    const open = vi.spyOn(api, "openFolder").mockRejectedValueOnce(moved).mockRejectedValueOnce(moved);
    act(() => useApp.getState().setOpenFolderOpen(true));
    const path = await screen.findByLabelText("Folder");
    await screen.findByRole("option", { name: "Code" });
    fireEvent.change(path, { target: { value: "/media/New" } });
    fireEvent.click(button("Open folder"));
    await screen.findByText("Replace /media/Old with /media/New?");
    fireEvent.click(button("Cancel"));
    expect(open).toHaveBeenCalledTimes(1);
    expect(navigate).not.toHaveBeenCalled();
    fireEvent.click(button("Open folder"));
    fireEvent.click(await screen.findByRole("button", { name: "Use moved folder" }));
    await waitFor(() => expect(navigate).toHaveBeenCalledTimes(1));
    expect(open).toHaveBeenLastCalledWith("/media/New", { asFolder: false, relink: "token" });
  });
});
