import { describe, expect, it } from "vitest";
import { fuzzyScore } from "../components/CommandPalette";
import { relativeTime } from "./time";
import { plural } from "./text";
import { stoppedAppliedNote, stoppedLabel, stoppedNote } from "./sessions";

describe("relativeTime", () => {
  const now = Date.parse("2026-10-08T12:00:00Z");
  it("formats recent times compactly", () => {
    expect(relativeTime("2026-10-08T11:59:40Z", now)).toBe("just now");
    expect(relativeTime("2026-10-08T11:55:00Z", now)).toBe("5m ago");
    expect(relativeTime("2026-10-08T10:00:00Z", now)).toBe("2h ago");
    expect(relativeTime("2026-10-05T12:00:00Z", now)).toBe("3d ago");
    expect(relativeTime(null, now)).toBe("Never");
  });
});

describe("fuzzyScore", () => {
  it("ranks prefix over substring over subsequence, and rejects misses", () => {
    const prefix = fuzzyScore("check", "Checkout");
    const sub = fuzzyScore("out", "Checkout");
    const seq = fuzzyScore("ckt", "Checkout");
    expect(prefix).toBeGreaterThan(sub);
    expect(sub).toBeGreaterThan(seq);
    expect(seq).toBeGreaterThan(0);
    expect(fuzzyScore("xyz", "Checkout")).toBe(0);
  });
});

describe("plural", () => {
  it("pluralizes counts", () => {
    expect(plural(1, "screen")).toBe("1 screen");
    expect(plural(0, "screen")).toBe("0 screens");
    expect(plural(3, "screen")).toBe("3 screens");
    expect(plural(2, "child", "children")).toBe("2 children");
  });
});


describe("runs that stopped early", () => {
  // The server's reasons (vangogh-ai Spent/Budgets, vangogh-server external runs), verbatim.
  const reasons: [string, string, string][] = [
    ["reached the limit of 60 tool calls", "Stopped at its call limit", "It reached the limit of 60 tool calls before finishing, so"],
    ["reached the limit of 2000 changes", "Stopped at its change limit", "It reached the limit of 2000 changes before finishing, so"],
    ["reached the limit of 24 model turns", "Stopped at its turn limit", "It reached the limit of 24 model turns before finishing, so"],
    ["ran for its time limit of 30 minutes", "Stopped at its time limit", "It ran for its time limit of 30 minutes before finishing, so"],
    ["its agent sent nothing for 5 minutes", "Its agent went quiet", "Its agent sent nothing for 5 minutes, so"],
    ["external agent disconnected", "Stopped early", "The external agent disconnected before finishing, so"],
    ["stopped by user", "Stopped early", "The run was stopped before it finished, so"],
    ["something new.", "Stopped early", "It something new before finishing, so"],
  ];
  it.each(reasons)("%s", (why, label, note) => {
    expect(stoppedLabel(why)).toBe(label);
    expect(stoppedNote(why).startsWith(note)).toBe(true);
    expect(stoppedNote(why)).toContain("waits for your review, even in Apply mode");
    expect(stoppedAppliedNote(why)).toContain(note.replace(/, so$/, "."));
  });
});

describe("formatDuration (H1 U21: one duration, carried correctly)", () => {
  it("rounds to whole seconds and carries into minutes", async () => {
    const { formatDuration, durationBetween } = await import("./time");
    expect(formatDuration(119_600)).toBe("2m 0s");
    expect(formatDuration(65_000)).toBe("1m 5s");
    expect(formatDuration(300)).toBe("1s");
    expect(formatDuration(3_599_600)).toBe("1h 0m");
    expect(formatDuration(2 * 3_600_000 + 5 * 60_000 + 9_000)).toBe("2h 5m");
    expect(formatDuration(-1)).toBeNull();
    expect(durationBetween("2026-10-09T00:00:00Z", "2026-10-09T00:00:42Z")).toBe("42s");
    expect(durationBetween("2026-10-09T00:00:00Z", null)).toBeNull();
  });
});
