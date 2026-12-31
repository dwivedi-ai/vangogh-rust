import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { rememberedPage, rememberedView, rememberPage, rememberView, resetViewMemory } from "./viewMemory";

describe("viewMemory", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    localStorage.clear();
    resetViewMemory();
  });
  afterEach(() => vi.useRealTimers());

  it("reopens a file on its last page and each page's view, across reloads", () => {
    rememberView("f1", "p1", { cx: 100, cy: 200, zoom: 0.5 });
    rememberView("f1", "p2", { cx: 5, cy: 6, zoom: 2 });
    rememberPage("f1", "p1");
    vi.runAllTimers();
    resetViewMemory(); // a new tab reads what the last one stored
    expect(rememberedPage("f1")).toBe("p1");
    expect(rememberedView("f1", "p1")).toEqual({ cx: 100, cy: 200, zoom: 0.5 });
    expect(rememberedView("f1", "p2")).toEqual({ cx: 5, cy: 6, zoom: 2 });
    expect(rememberedView("f2", "p1")).toBeNull();
  });

  it("ignores views that could not be drawn and storage it cannot read", () => {
    rememberView("f1", "p1", { cx: Number.NaN, cy: 0, zoom: 1 });
    rememberView("f1", "p1", { cx: 0, cy: 0, zoom: 0 });
    expect(rememberedView("f1", "p1")).toBeNull();
    localStorage.setItem("vangogh:views", "not json");
    resetViewMemory();
    expect(rememberedPage("f1")).toBeNull();
  });

  it("keeps only the most recently opened files", () => {
    for (let i = 0; i < 205; i++) {
      vi.setSystemTime(1000 + i);
      rememberView(`f${i}`, "p", { cx: 0, cy: 0, zoom: 1 });
    }
    vi.runAllTimers();
    resetViewMemory();
    expect(rememberedView("f0", "p")).toBeNull();
    expect(rememberedView("f204", "p")).not.toBeNull();
  });
});
