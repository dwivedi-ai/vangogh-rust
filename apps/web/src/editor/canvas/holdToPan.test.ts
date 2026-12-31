import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { HOLD_TO_PAN_MS, holdToPan } from "./holdToPan";

const START = { x: 100, y: 100 };
const THRESHOLD = 3;

describe("hold to pan (S4.0)", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("is about a quarter of a second", () => {
    expect(HOLD_TO_PAN_MS).toBe(250);
  });

  it("arms after the press stays still for the hold time, then a drag pans", () => {
    const onArm = vi.fn();
    const h = holdToPan(START, THRESHOLD, onArm);
    vi.advanceTimersByTime(HOLD_TO_PAN_MS - 1);
    expect(onArm).not.toHaveBeenCalled();
    vi.advanceTimersByTime(1);
    expect(onArm).toHaveBeenCalledOnce();
    // Any movement after arming pans (no threshold: the content follows the hand).
    expect(h.move({ x: 101, y: 100 })).toBe("pan");
  });

  it("an immediate drag past the threshold is the marquee and never arms", () => {
    const onArm = vi.fn();
    const h = holdToPan(START, THRESHOLD, onArm);
    vi.advanceTimersByTime(50);
    expect(h.move({ x: 102, y: 101 })).toBe("wait");
    expect(h.move({ x: 104, y: 100 })).toBe("drag");
    vi.advanceTimersByTime(HOLD_TO_PAN_MS);
    expect(onArm).not.toHaveBeenCalled();
  });

  it("jitter within the threshold still arms", () => {
    const onArm = vi.fn();
    const h = holdToPan(START, THRESHOLD, onArm);
    expect(h.move({ x: 101, y: 102 })).toBe("wait");
    vi.advanceTimersByTime(HOLD_TO_PAN_MS);
    expect(onArm).toHaveBeenCalledOnce();
  });

  it("a move event at the press point after arming does not start the pan", () => {
    const h = holdToPan(START, THRESHOLD, () => {});
    vi.advanceTimersByTime(HOLD_TO_PAN_MS);
    expect(h.move(START)).toBe("wait");
    expect(h.move({ x: 100, y: 99 })).toBe("pan");
  });

  it("a release before the hold time never arms", () => {
    const onArm = vi.fn();
    const h = holdToPan(START, THRESHOLD, onArm);
    vi.advanceTimersByTime(100);
    h.end();
    vi.advanceTimersByTime(HOLD_TO_PAN_MS);
    expect(onArm).not.toHaveBeenCalled();
    expect(h.move({ x: 120, y: 100 })).toBe("drag"); // the press is over, unarmed
  });

  it("uses the timers it is given", () => {
    let fire: (() => void) | null = null;
    const clear = vi.fn();
    const h = holdToPan(START, THRESHOLD, () => {}, 400, { set: (fn, ms) => ((fire = fn), expect(ms).toBe(400), 7), clear });
    fire!();
    expect(h.move({ x: 120, y: 100 })).toBe("pan");
    expect(clear).toHaveBeenCalledWith(7);
  });
});
