import { MutationObserver, onlineManager, QueryClient, QueryObserver } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";
import { keys, refetchHistoryAfterEdits, refreshFonts, reread } from "./queries";
import { queryClient } from "./client";
import { ApiError, type FontCatalog } from "./types";

afterEach(() => vi.useRealTimers());

it.each(["old", "current"])("reuses a pending font read only if its revision matches (reply %s)", async (revision) => {
  const qc = new QueryClient();
  const reads: ((data: FontCatalog) => void)[] = [];
  const queryFn = () => new Promise<FontCatalog>((resolve) => reads.push(resolve));
  const observer = new QueryObserver(qc, { queryKey: keys.fonts, queryFn });
  const off = observer.subscribe(() => {});
  const done = refreshFonts(qc, "current");
  reads[0]!({ revision, families: [] });
  if (revision === "old") {
    await vi.waitFor(() => expect(reads).toHaveLength(2));
    reads[1]!({ revision: "current", families: [] });
  }
  await done;
  await vi.waitFor(() => expect(qc.getQueryData<FontCatalog>(keys.fonts)?.revision).toBe("current"));
  expect(reads).toHaveLength(revision === "old" ? 2 : 1);
  off();
  qc.clear();
});

it("deduplicates our own font announcement without losing a concurrent change", async () => {
  const qc = new QueryClient();
  const rescan = new MutationObserver(qc, {
    mutationKey: keys.fonts,
    mutationFn: async (revision: string) => ({ revision, families: [] }),
    onSuccess: (data) => { qc.setQueryData(keys.fonts, data); },
  });
  const own = rescan.mutate("a");
  refreshFonts(qc, "a");
  await own;
  expect(qc.getQueryState(keys.fonts)?.isInvalidated).toBe(false);
  const pending = rescan.mutate("b");
  refreshFonts(qc, "b");
  refreshFonts(qc, "c");
  expect(qc.getQueryState(keys.fonts)?.isInvalidated).toBe(false);
  await pending;
  await vi.waitFor(() => expect(qc.getQueryState(keys.fonts)?.isInvalidated).toBe(true));
  qc.clear();
});

it("keeps loopback reads and writes available offline and refreshes access after a refusal", async () => {
  const previous = onlineManager.isOnline();
  try {
    onlineManager.setOnline(false);
    await expect(queryClient.fetchQuery({ queryKey: keys.workspaceAccess, queryFn: async () => "opened" })).resolves.toBe("opened");
    const save = new MutationObserver(queryClient, { mutationFn: async () => { throw new ApiError(403, "read_only", "Folder locked"); } });
    await expect(save.mutate()).rejects.toMatchObject({ code: "read_only" });
    expect(queryClient.getQueryState(keys.workspaceAccess)?.isInvalidated).toBe(true);
    expect(queryClient.isMutating()).toBe(0);
  } finally {
    onlineManager.setOnline(previous);
    queryClient.clear();
  }
});

describe("layer history refresh (H1 U11)", () => {
  it("one stable key per layer, refetched once per burst of edits", () => {
    vi.useFakeTimers();
    const qc = new QueryClient();
    const invalidate = vi.spyOn(qc, "invalidateQueries").mockResolvedValue();
    let emit: (e: { type: string }) => void = () => {};
    const off = refetchHistoryAfterEdits(qc, { onSyncEvent: (l) => ((emit = l), () => {}) }, "F1", 400);
    // A streaming AI run: 50 transactions. Was a new query key (and request and cache entry) per version.
    for (let i = 0; i < 50; i++) {
      emit({ type: "applied" });
      vi.advanceTimersByTime(50);
    }
    emit({ type: "ai" });
    expect(invalidate).not.toHaveBeenCalled();
    vi.advanceTimersByTime(400);
    expect(invalidate).toHaveBeenCalledTimes(1);
    expect(invalidate).toHaveBeenCalledWith({ queryKey: ["layerHistory", "F1"] });
    expect(keys.layerHistory("F1", "1:2", false).slice(0, 2)).toEqual(keys.layerHistories("F1"));
    emit({ type: "applied" });
    off();
    vi.advanceTimersByTime(1000);
    expect(invalidate).toHaveBeenCalledTimes(1);
  });
});

describe("re-reading on an announcement", () => {
  // The research plan card (S4.6c) once stayed empty: its first read was still in flight when the
  // plan run ended, and the refetch on that announcement got the in-flight (pre-plan) read back.
  const setup = () => {
    const qc = new QueryClient();
    const reads: { resolve: (v: string) => void }[] = [];
    const queryFn = () => new Promise<string>((resolve) => reads.push({ resolve }));
    const observer = new QueryObserver(qc, { queryKey: ["record"], queryFn });
    const off = observer.subscribe(() => {});
    return { qc, reads, off };
  };

  it("a plain refetch of a query with no data yet reuses the read already in flight (react-query)", async () => {
    const { qc, reads, off } = setup();
    expect(reads).toHaveLength(1); // started before the change
    const done = qc.invalidateQueries({ queryKey: ["record"] }); // the announcement
    reads[0]!.resolve("before");
    await done;
    expect(reads).toHaveLength(1);
    expect(qc.getQueryData(["record"])).toBe("before");
    off();
  });

  it("reread starts a read after the announcement", async () => {
    const { qc, reads, off } = setup();
    const done = reread(qc, { queryKey: ["record"] });
    await vi.waitFor(() => expect(reads).toHaveLength(2));
    reads[0]!.resolve("before"); // ignored: cancelled
    reads[1]!.resolve("after");
    await done;
    expect(qc.getQueryData(["record"])).toBe("after");
    off();
  });
});
