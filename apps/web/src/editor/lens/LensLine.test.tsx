import { TooltipProvider } from "@vangogh/ui";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { LensRun } from "../../api/types";

const calls = { cancel: vi.fn(), url: vi.fn() };
vi.mock("../../api", async (orig) => {
  const real = await orig<typeof import("../../api")>();
  return {
    ...real,
    api: {
      ...real.api,
      lensRuns: async () => [],
      cancelLensRun: async (id: string) => (calls.cancel(id), { ...base, id, status: "cancelled", line: "Stopped. 4 screens kept." }),
      lensRunUrl: async (id: string, url: string) => (calls.url(id, url), { ...base, id, status: "capturing", line: "Finding its screens" }),
    },
  };
});

const { queryClient } = await import("../../api/client");
const { keys } = await import("../../api/queries");
const { StatusLine } = await import("../canvas/StatusLine");
const { SETTLE_MS, useLensWatch, watchRun } = await import("../../lib/lens");
const { say, useStatusLine } = await import("../messages");

const base: LensRun = {
  id: "R1",
  projectId: "P",
  fileId: "F",
  source: { path: "/home/you/Code/shop" },
  status: "capturing",
  line: "12 of 30 screens · the rest are capturing",
  details: ["$ npm run dev", "  ➜  Local:   http://localhost:7461/"],
  rung: "dev",
  screens: { done: 12, total: 30 },
  routes: [
    { path: "/", state: "captured" },
    { path: "/admin", state: "notReached" },
  ],
  startedAt: "",
  finishedAt: null,
};
const show = (patch: Partial<LensRun>) => {
  queryClient.setQueryData(keys.lensRuns("F"), [{ ...base, ...patch }]);
  return render(
    <TooltipProvider>
      <StatusLine fileId="F" />
    </TooltipProvider>,
  );
};
const line = () => document.querySelector(".lens-line .status-line") as HTMLElement | null;

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  queryClient.clear();
  useLensWatch.setState({ watched: new Set(), dismissed: new Set() });
  useStatusLine.setState({ message: null });
  vi.useRealTimers();
  vi.clearAllMocks();
});

describe("the Lens status line", () => {
  it("capturing: the server's line, a still ring with the count, Details and Cancel", async () => {
    show({});
    expect(line()!.textContent).toContain("12 of 30 screens · the rest are capturing");
    expect(screen.getByRole("img", { name: "12 of 30 screens" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Details" }));
    const details = screen.getByRole("region", { name: "Details" });
    expect(details.textContent).toContain("$ npm run dev");
    expect(details.textContent).toContain("/admin not reached");
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    await act(() => vi.runAllTimersAsync());
    expect(calls.cancel).toHaveBeenCalledWith("R1");
    expect(line()!.textContent).toContain("Stopped. 4 screens kept.");
  });

  it("starting: the command in mono, exactly as it runs", () => {
    show({ status: "starting", line: "Starting the dev server: `npm run dev`", screens: { done: 0, total: null } });
    expect(line()!.querySelector("code")!.textContent).toBe("npm run dev");
    expect(screen.getByRole("img", { name: "Screens not known yet" })).toBeTruthy();
  });

  it("before the routes are known: the server's line and counts without a total (never \"of null\")", () => {
    show({ line: "1 screen · finding the other routes", screens: { done: 1, total: null }, routes: [{ path: "/", state: "captured" }] });
    expect(line()!.textContent).toContain("1 screen · finding the other routes");
    expect(screen.getByRole("img", { name: "Screens not known yet" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Details" }));
    const details = screen.getByRole("region", { name: "Details" });
    expect(details.textContent).toContain("1 screen/");
    expect(document.body.textContent).not.toMatch(/null|undefined/);
  });

  it("needsUrl: asks for the address in place, checks it, and sends it", async () => {
    show({ status: "needsUrl", line: "It needs a Postgres database that isn't running. Paste the address where it runs, or start its database." });
    const input = screen.getByLabelText("Address where it runs");
    fireEvent.change(input, { target: { value: "localhost:3000" } });
    fireEvent.click(screen.getByRole("button", { name: "Capture" }));
    expect(screen.getByRole("alert").textContent).toMatch(/http:\/\//);
    fireEvent.change(input, { target: { value: "http://localhost:3000" } });
    fireEvent.submit(input.closest("form")!);
    await act(() => vi.runAllTimersAsync());
    expect(calls.url).toHaveBeenCalledWith("R1", "http://localhost:3000");
    expect(line()!.textContent).toContain("Finding its screens");
  });

  it("needsUrl keeps the line over AI events; other states give way to them", () => {
    show({ status: "needsUrl", line: "Couldn't run it here." });
    act(() => void say({ tone: "info", text: "AI event" }));
    expect(screen.queryByText("AI event")).toBeNull();
    queryClient.setQueryData(keys.lensRuns("F"), [{ ...base }]);
    act(() => void say({ tone: "info", text: "AI event" }));
    expect(screen.getByText("AI event")).toBeTruthy();
    act(() => vi.advanceTimersByTime(3000));
    expect(line()).not.toBeNull();
  });

  it("failed: says what failed and the next step, until put away", () => {
    show({ status: "failed", line: "The dev server and the build both stopped: `DATABASE_URL` isn't set. Set it in the project's .env, then capture again." });
    expect(line()!.dataset.tone).toBe("failed");
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
    act(() => vi.advanceTimersByTime(SETTLE_MS * 3));
    expect(line()).not.toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(line()).toBeNull();
  });

  it("done: shows the result to whoever watched, then steps back; after a reload it isn't news", () => {
    watchRun("R1");
    const view = show({ status: "done", line: "30 screens", screens: { done: 30, total: 30 } });
    expect(line()!.textContent).toContain("30 screens");
    act(() => vi.advanceTimersByTime(SETTLE_MS));
    expect(line()).toBeNull();
    view.unmount();
    useLensWatch.setState({ watched: new Set(), dismissed: new Set() });
    show({ status: "done", line: "30 screens" });
    expect(line()).toBeNull();
  });

  it("whoever has the file open while it works is watching it", () => {
    show({});
    expect(useLensWatch.getState().watched.has("R1")).toBe(true);
  });
});
