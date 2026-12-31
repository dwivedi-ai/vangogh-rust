/*
 * Hold to pan (S4.0): in Move (and Scale), a press on empty canvas that stays still for
 * HOLD_TO_PAN_MS arms the hand (grab cursor); dragging then pans. Moving past the drag threshold
 * before that is Figma's marquee, and a release is a click either way. Space-drag, middle-drag
 * and the Hand tool don't go through here.
 */

import type { Point } from "../doc/geometry";

/** How long a press on empty canvas stays still before dragging pans instead of drawing a marquee. */
export const HOLD_TO_PAN_MS = 250;

/** What a pointer move during the press means. */
type HoldStep =
  /** Still within the drag threshold, not armed: keep waiting. */
  | "wait"
  /** Moved past the threshold before the hand armed: the ordinary drag (the marquee). */
  | "drag"
  /** Moved after the hand armed: pan. */
  | "pan";

export interface HoldToPan {
  /** The pointer moved to `p` (client pixels). After "drag" or "pan" the press is over. */
  move(p: Point): HoldStep;
  /** The press ended (release, cancel or another gesture took over): no arming after this. */
  end(): void;
}

interface HoldTimers {
  set(fn: () => void, ms: number): unknown;
  clear(handle: unknown): void;
}

const browserTimers: HoldTimers = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (h) => clearTimeout(h as ReturnType<typeof setTimeout>),
};

/** Start watching a press at `start`; `onArm` runs once if it stays still for `delay` ms. */
export function holdToPan(start: Point, threshold: number, onArm: () => void, delay = HOLD_TO_PAN_MS, timers: HoldTimers = browserTimers): HoldToPan {
  let armed = false;
  let over = false;
  const timer = timers.set(() => {
    if (over) return;
    armed = true;
    onArm();
  }, delay);
  const end = () => {
    if (over) return;
    over = true;
    timers.clear(timer);
  };
  return {
    move(p) {
      if (over) return armed ? "pan" : "drag";
      if (armed) {
        if (p.x === start.x && p.y === start.y) return "wait";
        end();
        return "pan";
      }
      if (Math.hypot(p.x - start.x, p.y - start.y) < threshold) return "wait";
      end();
      return "drag";
    },
    end,
  };
}
