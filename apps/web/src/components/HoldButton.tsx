import { forwardRef, useLayoutEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";

/*
 * Hold to confirm (xo-swim Decision Kit, S4.2): used for accepting individual deletion changes.
 * - It arms only after the change has been on screen for READ_MS (read before arming).
 * - Press and hold (pointer, Space or Enter) for HOLD_MS; release early, blur or a cancelled
 *   pointer and nothing happens. A plain click does nothing but say how it works.
 * - A key already held when the button got focus (auto-repeat) never starts a hold.
 * - Reduced motion: the fill steps in quarters instead of growing; the timing is the same.
 */

export const HOLD_MS = 1200;
export const READ_MS = 300;
/** Released sooner than this, a press was a tap: say how it works rather than "released early". */
const TAP_MS = 250;

interface HoldButtonProps {
  /** "Hold to accept" */
  children?: ReactNode;
  /** The accessible name (and the tooltip of an icon-only button). */
  label: string;
  icon?: ReactNode;
  size?: "sm" | "md";
  /** Only the icon (review rows). */
  iconOnly?: boolean;
  disabled?: boolean;
  /** Return false if the decision could not be queued and can be retried. */
  onConfirm: () => boolean | void;
  /**
   * Nothing happened, say why (the status line): released before the end, a tap or click, or
   * pressed before it armed.
   */
  onEarlyRelease?: (kind: "early" | "click" | "reading") => void;
  holdMs?: number;
  readMs?: number;
}

const reducedMotion = () => typeof window !== "undefined" && !!window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;

/** The fill shown for hold progress `p` (0–1): slow at first, tense near the end (xo-swim `p^1.7`). */
export function holdFill(p: number, reduced: boolean): number {
  const c = Math.min(1, Math.max(0, p));
  return reduced ? Math.floor(c * 4) / 4 : c ** 1.7;
}

export const HoldButton = forwardRef<HTMLButtonElement, HoldButtonProps>(function HoldButton(
  { children, label, icon, size = "sm", iconOnly, disabled, onConfirm, onEarlyRelease, holdMs = HOLD_MS, readMs = READ_MS },
  ref,
) {
  const [armed, setArmed] = useState(readMs <= 0);
  const [phase, setPhase] = useState<"idle" | "holding" | "done">("idle");
  const fill = useRef<HTMLSpanElement>(null);
  const hold = useRef<{ start: number; timer: ReturnType<typeof setTimeout>; animation?: Animation } | null>(null);
  const pressed = useRef(false);

  useLayoutEffect(() => {
    setPhase("idle");
    setArmed(readMs <= 0);
    if (readMs <= 0 || disabled) return;
    const t = setTimeout(() => setArmed(true), readMs);
    return () => clearTimeout(t);
  }, [label, disabled, readMs]);
  useLayoutEffect(() => () => stop(), [label, disabled, readMs]);

  function stop() {
    const h = hold.current;
    if (!h) return;
    clearTimeout(h.timer);
    h.animation?.cancel();
    hold.current = null;
  }

  function begin() {
    if (!armed || disabled || phase === "done" || hold.current) return;
    const reduced = reducedMotion();
    const start = performance.now();
    // Keep progress on the compositor while the editor processes incoming changes.
    const animation = fill.current?.animate?.(
      Array.from({ length: 33 }, (_, i) => ({ transform: `scaleX(${holdFill(i / 32, reduced)})` })),
      { duration: holdMs, easing: reduced ? "steps(4, end)" : "linear", fill: "forwards" },
    );
    const timer = setTimeout(() => {
      stop();
      setPhase(onConfirm() === false ? "idle" : "done");
    }, holdMs);
    hold.current = { start, timer, animation };
    setPhase("holding");
  }

  function release(cancelled: boolean) {
    const h = hold.current;
    if (!h) return;
    stop();
    setPhase("idle");
    if (!cancelled) onEarlyRelease?.(performance.now() - h.start < TAP_MS ? "click" : "early");
  }

  /** A press starts a hold, or says why it can't. */
  function press() {
    pressed.current = true;
    if (!armed && !disabled) onEarlyRelease?.("reading");
    else begin();
  }

  const onKeyDown = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key !== " " && e.key !== "Enter") return;
    e.preventDefault(); // no click from the key: the hold is the only way
    if (!e.repeat) press();
  };
  const onKeyUp = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key !== " " && e.key !== "Enter") return;
    e.preventDefault(); // (no click follows a prevented key)
    pressed.current = false;
    release(false);
  };
  const onPointerDown = (e: PointerEvent<HTMLButtonElement>) => {
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture?.(e.pointerId);
    press();
  };

  const state = phase === "done" ? "done" : phase === "holding" ? "holding" : armed ? "armed" : "reading";
  return (
    <button
      ref={ref}
      type="button"
      className="hold-btn bui-btn"
      data-variant="secondary"
      data-size={size}
      data-icon-only={iconOnly || undefined}
      data-state={state}
      aria-label={iconOnly ? label : undefined}
      title={iconOnly ? `${label} (press and hold)` : "Press and hold"}
      disabled={disabled}
      onKeyDown={onKeyDown}
      onKeyUp={onKeyUp}
      onBlur={() => release(true)}
      onPointerDown={onPointerDown}
      onPointerUp={() => release(false)}
      onPointerCancel={() => release(true)}
      onClick={() => {
        // The click after a press was handled by the press; a click without one (assistive
        // tech's default action) can't hold: say how it works.
        if (pressed.current) pressed.current = false;
        else onEarlyRelease?.("click");
      }}
      style={{ ["--hold-fill" as string]: phase === "done" ? 1 : 0 }}
    >
      <span ref={fill} className="hold-btn__fill" aria-hidden="true" />
      {icon}
      {iconOnly ? null : <span className="hold-btn__label">{phase === "holding" ? "Keep holding…" : children}</span>}
    </button>
  );
});
