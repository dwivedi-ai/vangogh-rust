import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { UsageMeter, usageRows, usageWarningText } from "./UsageMeter";

describe("usageRows (P2.2.4)", () => {
  it("puts the five-hour and seven-day windows first and names the rest", () => {
    const rows = usageRows({ sevenDayOpus: 0.5, sevenDay: 0.18, fiveHour: 0.423, extraUsage: 0.1 });
    expect(rows.map((r) => r.label)).toEqual(["5-hour", "7-day", "Extra Usage", "7-day Opus"]);
    expect(rows[0]).toMatchObject({ key: "fiveHour", percent: 42, tone: "normal" });
  });

  it("clamps, warns from 75% and alarms from 90%; nothing when unknown", () => {
    const rows = usageRows({ fiveHour: 1.4, sevenDay: 0.8, sevenDaySonnet: -0.2, bogus: Number.NaN });
    expect(rows.map((r) => [r.percent, r.tone])).toEqual([[100, "danger"], [80, "warning"], [0, "normal"]]);
    expect(usageRows({})).toEqual([]);
    expect(usageRows(undefined)).toEqual([]);
  });
});

describe("usageWarningText (P2.2.4b)", () => {
  it("names the limit the runtime says is approaching, with only the numbers it reported", () => {
    const at = "2026-10-15T23:00:00Z";
    const text = usageWarningText({ limit: "sevenDay", utilization: 0.27, resetsAt: at }, "en-US")!;
    const when = new Date(at).toLocaleString("en-US", { weekday: "short", month: "short", day: "numeric", hour: "numeric", minute: "2-digit" });
    expect(text).toBe(`Agent reports you're approaching your 7-day limit (27% used) · resets ${when}`);
    expect(usageWarningText({ limit: "fiveHour", utilization: null, resetsAt: null })).toBe("Agent reports you're approaching your 5-hour limit");
    expect(usageWarningText({ limit: "sevenDayOpus", utilization: null, resetsAt: null })).toContain("your 7-day Opus limit");
    expect(usageWarningText({ limit: "overage", utilization: null, resetsAt: null })).toContain("your overage limit");
    // Nothing when the CLI named no limit.
    expect(usageWarningText(null)).toBeNull();
    expect(usageWarningText({ limit: "", utilization: 0.9, resetsAt: null })).toBeNull();
  });
});

describe("UsageMeter", () => {
  it("shows a meter per window, and nothing while usage is unknown", () => {
    const { container, rerender } = render(<UsageMeter usage={{ fiveHour: 0.42, sevenDay: 0.91 }} />);
    const meters = screen.getAllByRole("meter");
    expect(meters.map((m) => [m.getAttribute("aria-label"), m.getAttribute("aria-valuenow")])).toEqual([["5-hour usage", "42"], ["7-day usage", "91"]]);
    expect(meters[1]!.dataset.tone).toBe("danger");
    expect(container.textContent).toContain("91%");
    rerender(<UsageMeter usage={{}} />);
    expect(container.innerHTML).toBe("");
  });

  it("distinguishes connected from known usage without claiming future data", () => {
    const { container, rerender } = render(<UsageMeter usage={{}} connected />);
    const group = screen.getByRole("group", { name: "Agent usage" });
    expect(group.textContent).toContain("No usage limits reported by this agent.");
    expect(screen.queryAllByRole("meter")).toHaveLength(0);
    rerender(<UsageMeter usage={undefined} connected />);
    expect(screen.getByRole("group", { name: "Agent usage" })).toBeTruthy();
    // Numbers replace the line.
    rerender(<UsageMeter usage={{ fiveHour: 0.03, sevenDay: 0.27 }} connected />);
    expect(screen.getAllByRole("meter")).toHaveLength(2);
    expect(container.textContent).not.toContain("No usage limits reported");
  });
});
