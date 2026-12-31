import { renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { queryClient } from "../../api/client";
import { keys } from "../../api/queries";
import type { LensRun } from "../../api/types";
import { useFontSync } from "../canvas/fonts";

vi.mock("../canvas/viewport", () => ({ fitPageFirstView: () => {} }));

const { useLensSync } = await import("./sync");

type Listener = (e: unknown) => void;
function fakeSession() {
  const listeners = new Set<Listener>();
  return {
    fileId: "F",
    onSyncEvent: (l: Listener) => (listeners.add(l), () => listeners.delete(l)),
    getSnapshot: () => ({ doc: null }),
    emit: (e: unknown) => listeners.forEach((l) => l(e)),
    listeners,
  };
}

const run = (done: number, status: LensRun["status"] = "capturing"): LensRun => ({
  id: "R",
  projectId: "P",
  fileId: "F",
  source: { path: "/x" },
  status,
  line: "",
  details: [],
  rung: "dev",
  screens: { done, total: 6 },
  routes: [],
  startedAt: "",
  finishedAt: null,
});

describe("Lens and font sync", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    queryClient.clear();
    vi.useRealTimers();
  });

  it("refreshes on a new font revision, independent of screen counts and run completion", async () => {
    const s = fakeSession();
    queryClient.setQueryData(keys.fonts, { families: [], revision: "a" });
    queryClient.setQueryData(keys.googleFonts, { families: [] });
    const { unmount } = renderHook(() => {
      useLensSync(s as never);
      useFontSync(s as never);
    });
    s.emit({ type: "lens", run: run(1) });
    s.emit({ type: "lens", run: run(2) });
    s.emit({ type: "lens", run: run(3) });
    s.emit({ type: "lens", run: run(3) });
    s.emit({ type: "fonts", revision: "a" });
    await vi.advanceTimersByTimeAsync(2000);
    expect(queryClient.getQueryData(keys.lensRuns("F"))).toEqual([run(3)]);
    expect(queryClient.getQueryState(keys.fonts)?.isInvalidated).toBe(false);
    s.emit({ type: "fonts", revision: "b" });
    await vi.advanceTimersByTimeAsync(0);
    expect(queryClient.getQueryState(keys.fonts)?.isInvalidated).toBe(true);
    expect(queryClient.getQueryState(keys.googleFonts)?.isInvalidated).toBe(true);
    queryClient.setQueryData(keys.fonts, { families: [], revision: "b" });
    s.emit({ type: "lens", run: run(6, "done") });
    s.emit({ type: "lens", run: { ...run(9), fileId: "G" } });
    unmount();
    s.emit({ type: "fonts", revision: "c" });
    await vi.advanceTimersByTimeAsync(2000);
    expect(queryClient.getQueryData(keys.lensRuns("F"))).toEqual([run(6, "done")]);
    expect(queryClient.getQueryData(keys.lensRuns("G"))).toBeUndefined();
    expect(queryClient.getQueryState(keys.fonts)?.isInvalidated).toBe(false);
    expect(s.listeners.size).toBe(0);
  });

  it("revalidates after a disconnect that may have missed font changes", async () => {
    const s = fakeSession();
    const { unmount } = renderHook(() => useFontSync(s as never));
    queryClient.setQueryData(keys.fonts, { families: [], revision: "a" });
    s.emit({ type: "document" });
    await vi.advanceTimersByTimeAsync(0);
    expect(queryClient.getQueryState(keys.fonts)?.isInvalidated).toBe(false);
    s.emit({ type: "document" });
    await vi.advanceTimersByTimeAsync(0);
    expect(queryClient.getQueryState(keys.fonts)?.isInvalidated).toBe(true);
    unmount();
  });
});
