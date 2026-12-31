import type { VersionInfo } from "@vangogh/engine";
import { renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { queryClient } from "../../api/client";
import { keys } from "../../api/queries";
import type { FileSession } from "../doc/session";
import { useVersionPreview } from "../doc/versionPreview";
import { historyRows } from "./VersionsPanel";
import { findRunVersion } from "../../api/queries";
import { changedSincePrevious, componentOptIn, differsFromCurrent, layersChanged, LIVE_COMPARE_DEBOUNCE_MS, useVersionsSync, versionByline, versionTitle } from "./history";

const you = { name: "Ankit", email: "" };
const v = (id: string, kind: VersionInfo["kind"], extra: Partial<VersionInfo> = {}): VersionInfo => ({
  id, parent: null, time: 1_700_000_000, kind, summary: "Checkpoint", author: you, coAuthors: [], changes: [], tags: [], ...extra,
});
const idle = { type: "checkpoint", reason: "idle" } as const;

describe("version history", () => {
  it("folds runs of unnamed autosaves into groups, a lone one stays a row (Figma)", () => {
    const rows = historyRows([
      v("a", { type: "manual" }, { summary: "Saved version" }),
      v("b", idle),
      v("c", idle),
      v("d", { type: "runApplied", runId: "R", sessionId: "S" }),
      v("e", idle),
      v("f", idle, { tags: [{ id: "t", name: "Kickoff", description: "", version: "f", author: you, time: 0 }] }),
    ]);
    expect(rows.map((r) => (r.type === "version" ? r.version.id : r.versions.map((x) => x.id).join("+")))).toEqual(["a", "b+c", "d", "e", "f"]);
  });

  it("names versions and says who made them", () => {
    const run = v("r", { type: "runAccepted", runId: "R1", sessionId: "S", acceptedBy: you }, { summary: "Made the button blue\nmore" });
    expect(versionTitle(run)).toBe("Made the button blue");
    expect(versionByline(run)).toBe("vanGogh AI · accepted by You");
    expect(versionByline(v("c", { type: "checkpoint", reason: "close" }))).toBe("Autosave · file closed");
    expect(versionTitle(v("n", idle, { tags: [{ id: "t", name: "Kickoff", description: "", version: "n", author: you, time: 0 }] }))).toBe("Kickoff");
    expect(versionByline(v("m", { type: "manual" }, { coAuthors: [{ name: "Mira", email: "m@x" }] }))).toBe("You, Mira");
    expect(layersChanged({ added: 1, removed: 2, changed: 3 })).toBe(6);
  });

  it("says what each count compares against: the row the previous version, the banner the current one", () => {
    const layers = (changed: number) => ({ added: 0, removed: 0, changed });
    expect(changedSincePrevious({ against: "p", files: [], layers: layers(4) })).toBe("4 layers changed since the previous version");
    expect(changedSincePrevious({ against: "p", files: [], layers: layers(1) })).toBe("1 layer changed since the previous version");
    expect(changedSincePrevious({ against: "p", files: [], layers: layers(0) })).toBe("No layers changed since the previous version");
    expect(changedSincePrevious({ against: null, files: [], layers: { added: 3, removed: 0, changed: 0 } })).toBe("The first version: 3 layers");
    expect(differsFromCurrent(1)).toBe("1 layer differs from the current version");
    expect(differsFromCurrent(4)).toBe("4 layers differ from the current version");
    expect(differsFromCurrent(0)).toBe("same as the current version");
  });

  it("finds an AI run's version, reading pages only back to when the run started", async () => {
    const run = (id: string, runId: string, time: number) => v(id, { type: "runApplied", runId, sessionId: "S" }, { time });
    const pages: Record<string, { versions: VersionInfo[]; next: string | null }> = {
      first: { versions: [v("a", idle, { time: 300 }), run("b", "R2", 250)], next: "b" },
      b: { versions: [run("c", "R1", 200), v("d", idle, { time: 90 })], next: "d" },
      d: { versions: [run("e", "R0", 50)], next: null },
    };
    const read: string[] = [];
    const page = async (after: string | null) => (read.push(after ?? "first"), pages[after ?? "first"]!);
    const at = (s: number) => new Date(s * 1000).toISOString();
    expect((await findRunVersion(page, { runId: "R1", createdAt: at(180) }))?.id).toBe("c");
    expect(read).toEqual(["first", "b"]);
    read.length = 0;
    // A run whose version isn't there (purged, or nothing stayed): stops at the run's start.
    expect(await findRunVersion(page, { runId: "R9", createdAt: at(120) })).toBeNull();
    expect(read).toEqual(["first", "b"]);
  });
});

describe("restore this screen", () => {
  it("words each component opt-in by what else it changes", () => {
    const c = { name: "Button", removed: false, otherScreens: 12, otherInstances: 30 };
    expect(componentOptIn(c)).toEqual({ label: "Also restore Button", detail: "used on 12 other screens" });
    expect(componentOptIn({ ...c, otherScreens: 1 }).detail).toBe("used on 1 other screen");
    expect(componentOptIn({ ...c, otherScreens: 0, otherInstances: 2 }).detail).toBe("2 other instances");
    expect(componentOptIn({ ...c, otherScreens: 0, otherInstances: 0 }).detail).toBe("used only here");
    expect(componentOptIn({ ...c, removed: true }).detail).toBe("deleted since");
  });
});

describe("the preview banner's compare (L7)", () => {
  it("is read again once the file changes while a version is previewed", async () => {
    vi.useFakeTimers();
    let emit: (e: { type: string }) => void = () => {};
    const session = { fileId: "F1", onSyncEvent: (l: typeof emit) => ((emit = l), () => {}) } as unknown as FileSession;
    const invalidate = vi.spyOn(queryClient, "invalidateQueries");
    const { unmount } = renderHook(() => useVersionsSync(session));
    const compare = keys.versionCompare("F1", "V1", "live");
    const reads = () => invalidate.mock.calls.filter(([f]) => JSON.stringify(f?.queryKey) === JSON.stringify(compare)).length;
    emit({ type: "applied" }); // not previewing: nothing to compare
    await vi.advanceTimersByTimeAsync(LIVE_COMPARE_DEBOUNCE_MS);
    expect(reads()).toBe(0);
    useVersionPreview.setState({ preview: { version: v("V1", idle), doc: null, returnPage: null } });
    emit({ type: "applied" });
    emit({ type: "applied" }); // a burst reads once
    await vi.advanceTimersByTimeAsync(LIVE_COMPARE_DEBOUNCE_MS);
    expect(reads()).toBe(1);
    unmount(); // leaves the preview
    expect(useVersionPreview.getState().preview).toBeNull();
    invalidate.mockRestore();
    vi.useRealTimers();
  });
});
