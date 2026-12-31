import type { ContextUse } from "@vangogh/engine";
import { TooltipProvider } from "@vangogh/ui";
import { fireEvent, render as rtlRender, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { compactTokens, ContextBadge, ContextMeter, ContextSuggestion, contextView, resetContextSuggestions } from "./ContextMeter";

const ctx = (tokens: number, window = 200_000, over: Partial<ContextUse> = {}): ContextUse => ({ tokens, window, windowSource: "provider", model: "claude-sonnet-5", ...over });
/** Text with the non-breaking spaces the meter puts before "%" made plain. */
const plain = (s: string | null | undefined) => (s ?? "").replace(/ /g, " ");

const render = (ui: ReactNode) => rtlRender(ui, { wrapper: TooltipProvider });

afterEach(() => resetContextSuggestions());

describe("contextView (P2.2.4b)", () => {
  it("shows used and left as of the last reply", () => {
    const v = contextView(ctx(84_123))!;
    expect(v).toMatchObject({ percent: 42, left: 58, used: "84k", window: "200k", full: false });
    expect(plain(v.detail)).toBe("84,123 of 200,000 tokens · 42 % used, 58 % left");
    expect(v.note).toBe("As of the last reply. Long conversations get compacted automatically, so this can go down.");
  });

  it("says when the window size is vanGogh's assumption", () => {
    expect(contextView(ctx(1_000, 200_000, { windowSource: "table", model: "claude-x" }))!.note).toContain("vanGogh's default for claude-x");
  });

  it("is full from 85 % on, never above 100 %, and unknown without a window", () => {
    expect(contextView(ctx(169_999))!.full).toBe(false);
    expect(contextView(ctx(170_000))!).toMatchObject({ percent: 85, full: true });
    expect(contextView(ctx(260_000))!).toMatchObject({ percent: 100, left: 0, full: true });
    expect(contextView(null)).toBeNull();
    expect(contextView(ctx(10, 0))).toBeNull();
  });

  it("writes token counts compactly", () => {
    expect([950, 84_123, 200_000, 1_000_000, 1_250_000].map(compactTokens)).toEqual(["950", "84k", "200k", "1M", "1.3M"]);
  });
});

describe("ContextMeter", () => {
  it("is a meter with the numbers, and nothing while unknown", () => {
    const { container, rerender } = render(<ContextMeter context={ctx(420_000, 1_000_000)} />);
    const meter = screen.getByRole("meter", { name: "Context window" });
    expect(meter.getAttribute("aria-valuenow")).toBe("42");
    expect(meter.getAttribute("aria-valuetext")).toBe("42% used, 58% left");
    expect(meter.dataset.full).toBeUndefined();
    // Compact in the header: the share; the tooltip carries "420k / 1M" and the exact counts.
    expect(plain(meter.textContent)).toBe("42 %");
    // Lower after a compaction: it follows the latest number either way.
    rerender(<ContextMeter context={ctx(30_000, 1_000_000)} />);
    expect(screen.getByRole("meter").getAttribute("aria-valuenow")).toBe("3");
    rerender(<ContextMeter context={ctx(900_000, 1_000_000)} />);
    expect(screen.getByRole("meter").dataset.full).toBe("true");
    rerender(<ContextMeter context={null} />);
    expect(screen.queryByRole("meter")).toBeNull();
    expect(container.querySelector(".ctx-strip")).toBeNull();
  });

  it("shows only measured usage and provides keyboard access to the details", async () => {
    const { container, rerender } = render(<ContextMeter context={null} />);
    expect(container.firstChild).toBeNull();
    rerender(<ContextMeter context={ctx(10, 0)} />);
    expect(container.firstChild).toBeNull();
    rerender(<ContextMeter context={ctx(84_000)} />);
    fireEvent.focus(screen.getByRole("meter"));
    expect((await screen.findAllByText(/84,000 of 200,000 tokens/)).length).toBeGreaterThan(0);
    expect((await screen.findAllByText(/84k \/ 200k/)).length).toBeGreaterThan(0);
    expect(screen.getByRole("meter").getAttribute("aria-valuenow")).toBe("42");
    expect(container.querySelectorAll(".ctx-meter")).toHaveLength(1);
  });
});

describe("ContextSuggestion", () => {
  it("suggests continuing in a new session from 85 %, and can be dismissed for that session", () => {
    const onNew = vi.fn();
    const { container, rerender } = render(<ContextSuggestion sessionId="S1" context={ctx(100_000)} onContinue={onNew} />);
    expect(container.innerHTML).toBe("");
    rerender(<ContextSuggestion sessionId="S1" context={ctx(174_000)} onContinue={onNew} />);
    expect(plain(screen.getByRole("status").textContent)).toContain("This conversation's context is 87 % full. Continue in a new session to keep answers sharp.");
    fireEvent.click(screen.getByRole("button", { name: "Continue in new session" }));
    expect(onNew).toHaveBeenCalledOnce();
    fireEvent.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("status")).toBeNull();
    // Dismissed for this session only.
    rerender(<ContextSuggestion sessionId="S1" context={ctx(180_000)} onContinue={onNew} />);
    expect(screen.queryByRole("status")).toBeNull();
    rerender(<ContextSuggestion sessionId="S2" context={ctx(180_000)} onContinue={onNew} />);
    expect(screen.getByRole("status")).toBeTruthy();
    // A session that doesn't exist yet has nothing to suggest.
    rerender(<ContextSuggestion sessionId={null} context={ctx(180_000)} onContinue={onNew} />);
    expect(screen.queryByRole("status")).toBeNull();
  });
});

describe("ContextBadge", () => {
  it("shows the share in the session list only once it is high", () => {
    const { container, rerender } = render(<ContextBadge context={ctx(120_000)} />);
    expect(container.innerHTML).toBe("");
    rerender(<ContextBadge context={ctx(176_000)} />);
    expect(plain(container.textContent)).toBe("88 % context");
  });
});
