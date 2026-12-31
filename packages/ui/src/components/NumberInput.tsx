import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";
import { IconPolygon, IconUnlink } from "../icons";
import { useCommitField } from "./useCommitField";

export type NumberValue = number | "mixed";

/** A unit a field accepts: `id` is what `onChange` gets, `suffix` what the field shows after the number. */
export interface NumberUnit {
  id: string;
  suffix: string;
}

export interface NumberInputProps {
  value: NumberValue;
  /**
   * Commit a new value: typing + Enter/blur, an arrow key, or the end of a scrub — once per
   * gesture, so a scrub is a single edit (one command, one undo step). Esc cancels typing.
   */
  onChange: (value: number, unit?: string) => void;
  /** Live value while scrubbing the label (null when the scrub ends), e.g. to preview it on the canvas. */
  onPreview?: (value: number | null) => void;
  /** Short text ("X", "W") or an icon. Dragging it scrubs the value. */
  label: ReactNode;
  /** Accessible name, e.g. "Width". */
  ariaLabel: string;
  step?: number;
  min?: number;
  max?: number;
  precision?: number;
  suffix?: string;
  /**
   * The variable the value is bound to (its name): the field shows it as a chip instead of the
   * number (Figma). Clicking it edits the field: a typed number replaces the binding (the app's
   * command unbinds), ⌫ in the empty field detaches it.
   */
  token?: string;
  /** The bound variable's full name, for the chip's tooltip. */
  tokenTitle?: string;
  /** Detach the variable (the hover button on the chip, or ⌫ in the empty field), keeping the value. */
  onDetach?: () => void;
  /**
   * Open the app's variable picker (Figma's "Apply variable"): "=" typed into the field, or the
   * hexagon button that shows on hover.
   */
  onApplyVariable?: () => void;
  disabled?: boolean;
  className?: string;
  /** Shown (as a placeholder) instead of 0, e.g. "Auto" for line height; typing it or clearing the field sets 0. */
  zeroLabel?: string;
  /** Placeholder while the value is "mixed" (default "Mixed"), e.g. "Auto" for a gap set to space between. */
  mixedLabel?: string;
  /**
   * Mixed values (Figma): ↑/↓, a scrub and `+100` / `Mixed+100` change each layer from its own
   * value. Gets the change as a function of a layer's value (rounded and clamped like the field).
   * Without it, those edits start from 0.
   */
  onChangeEach?: (map: (v: number) => number) => void;
  /** Live preview of a scrub on mixed values (null when it ends). */
  onPreviewEach?: (map: ((v: number) => number) | null) => void;
  /**
   * Units the field accepts (Figma's line height / letter spacing: px or %). The number shows with
   * the current unit's suffix ("150%"); typing a unit ("24px", "150%") switches to it, a bare
   * number or arrows/scrub keep the current one. `onChange` gets the unit id.
   */
  units?: readonly NumberUnit[];
  /** The current unit's id (default: the first of `units`). */
  unit?: string;
}

/**
 * The unit typed at the end of `input` (matched against ids and suffixes, case-insensitive), or
 * null when there is none or it isn't one of `units`.
 */
function typedUnit(input: string, units: readonly NumberUnit[]): NumberUnit | null {
  const m = /([a-z%]+)\s*$/i.exec(input.trim());
  if (!m) return null;
  const t = m[1]!.toLowerCase();
  return units.find((u) => u.id.toLowerCase() === t || (u.suffix && u.suffix.trim().toLowerCase() === t)) ?? null;
}

let bigNudge = 10;

/** The app's big nudge (Settings → Keyboard): what ⇧↑/↓ adds in px-step fields (`step` 1). Others use 10 × their step. */
export function setBigNudge(n: number): void {
  if (Number.isFinite(n) && n > 0) bigNudge = n;
}

/** Runs one ↑/↓ press's change; `burst` is the same for every press in one field until it blurs or a value is typed. */
type StepScope = (burst: string, step: () => void) => void;

let stepScope: StepScope = (_burst, step) => step();
let bursts = 0;

/**
 * How the app groups a field's ↑/↓ presses (Figma: consecutive presses in one field are one undo
 * step, until the field blurs or another value is typed). The scope runs each press's `onChange`.
 */
export function setStepScope(scope: StepScope): void {
  stepScope = scope;
}

const clamp = (v: number, min?: number, max?: number) => Math.min(max ?? Infinity, Math.max(min ?? -Infinity, v));

function roundTo(v: number, precision: number): number {
  const f = 10 ** precision;
  return Math.round(v * f) / f;
}

function formatNumber(v: number, precision: number): string {
  return String(roundTo(v, precision));
}

/**
 * Parse user input relative to the current value. Supports plain numbers, simple math
 * ("100/3", "(8+4)*2") and relative edits ("+10", "-4", "*2", "/2").
 * Returns null when the input isn't a valid expression.
 */
export function parseNumberInput(input: string, current: number | null): number | null {
  const s = input.trim().replace(/,/g, ".").replace(/[a-z%]+$/i, "").trim();
  if (!s) return null;
  const relative = /^[*/]/.test(s) || (/^[+]/.test(s) && current !== null);
  const expr = relative && current !== null ? `${current}${s}` : s;
  if (!/^[\d\s.+\-*/()]+$/.test(expr)) return null;
  const value = evaluate(expr);
  return value === null || !Number.isFinite(value) ? null : value;
}

/**
 * A relative edit typed into a field showing Mixed (Figma's `Mixed+100`): `+100`, `*2`, `/2`, or
 * any operator after "Mixed" (`Mixed-4`, `mixed*1.5`). The result maps each layer's own value; null
 * when the input isn't relative (a plain number, which sets every layer to it).
 */
export function mixedEdit(input: string): ((v: number) => number) | null {
  let s = input.trim().replace(/,/g, ".").replace(/[a-z%]+$/i, "").trim();
  const prefixed = /^mixed/i.test(s);
  if (prefixed) s = s.replace(/^mixed/i, "").trim();
  if (!(prefixed ? /^[+\-*/]/ : /^[+*/]/).test(s) || !/^[\d\s.+\-*/()]+$/.test(s)) return null;
  if (evaluate(`0${s}`) === null) return null;
  return (v) => evaluate(`(${v})${s}`) ?? v;
}

/** Tiny recursive-descent evaluator for + - * / and parentheses. No eval(). */
function evaluate(src: string): number | null {
  const tokens = src.match(/\d*\.?\d+|[+\-*/()]/g);
  if (!tokens) return null;
  let i = 0;
  const peek = () => tokens[i];
  const next = () => tokens[i++];
  const factor = (): number | null => {
    const t = next();
    if (t === undefined) return null;
    if (t === "-") { const v = factor(); return v === null ? null : -v; }
    if (t === "+") return factor();
    if (t === "(") { const v = expr(); if (next() !== ")") return null; return v; }
    const n = Number(t);
    return Number.isNaN(n) ? null : n;
  };
  const term = (): number | null => {
    let v = factor();
    while (v !== null && (peek() === "*" || peek() === "/")) {
      const op = next(); const r = factor();
      if (r === null) return null;
      v = op === "*" ? v * r : v / r;
    }
    return v;
  };
  const expr = (): number | null => {
    let v = term();
    while (v !== null && (peek() === "+" || peek() === "-")) {
      const op = next(); const r = term();
      if (r === null) return null;
      v = op === "+" ? v + r : v - r;
    }
    return v;
  };
  const result = expr();
  return i === tokens.length ? result : null;
}

/**
 * Scrub speed by vertical travel since the press (Figma): up speeds it up, down slows it, through
 * 2×, 1×, ½ and ¼, in bands of `SCRUB_BAND` px.
 */
export const SCRUB_BAND = 48;
export function scrubSpeed(dy: number): number {
  if (dy <= -SCRUB_BAND) return 2;
  if (dy < SCRUB_BAND) return 1;
  return dy < 2 * SCRUB_BAND ? 0.5 : 0.25;
}

export function NumberInput({
  value, onChange, onPreview, label, ariaLabel, step = 1, min, max, precision = 2, suffix, token, tokenTitle, onDetach, onApplyVariable, disabled, className, zeroLabel, mixedLabel, onChangeEach, onPreviewEach, units, unit,
}: NumberInputProps) {
  const bound = token !== undefined;
  const current = value === "mixed" ? null : value;
  /** Edits relative to each layer's own value (a Mixed field with per-layer support). */
  const each = current === null && onChangeEach ? onChangeEach : null;
  const fit = (v: number) => roundTo(clamp(v, min, max), precision);
  const curUnit = units ? (units.find((u) => u.id === unit) ?? units[0]) : undefined;
  const show = (v: number, u = curUnit) => formatNumber(v, precision) + (u?.suffix ?? "");
  /** Commit `v` (with its unit only when the field has units). */
  const emit = (v: number, u = curUnit) => (u ? onChange(v, u.id) : onChange(v));
  const display = bound || value === "mixed" || (zeroLabel && value === 0) ? "" : show(value);
  const [draft, setDraft] = useState(display);
  const [editing, setEditing] = useState(false);
  const [scrubbing, setScrubbing] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);
  /** `x`: horizontal travel weighted by the speed at each step; `y`: vertical travel (down +). */
  const scrub = useRef<{ el: HTMLElement; px: number; py: number; x: number; y: number; startValue: number; moved: boolean; last: number } | null>(null);
  const [altHover, setAltHover] = useState(false);

  useEffect(() => {
    if (!editing) setDraft(display);
  }, [display, editing]);

  /** The current run of ↑/↓ presses (see `setStepScope`); a typed value or a blur ends it. */
  const burst = useRef<string | null>(null);

  const commit = (raw: string) => {
    burst.current = null;
    // A bound field left empty keeps its variable.
    if (bound && raw.trim() === "") return;
    const rel = each ? mixedEdit(raw) : null;
    if (each && rel) {
      setDraft(display);
      each((v) => fit(rel(v)));
      return;
    }
    const zero = zeroLabel !== undefined && (raw.trim() === "" || raw.trim().toLowerCase() === zeroLabel.toLowerCase());
    // A typed unit that isn't the current one: the number is in the new unit (no relative edits).
    const typed = units && !zero ? typedUnit(raw, units) : null;
    const switched = typed && typed.id !== curUnit?.id ? typed : null;
    const parsed = zero ? 0 : parseNumberInput(raw, switched ? null : current);
    if (parsed === null) {
      setDraft(display);
      return;
    }
    const next = roundTo(clamp(parsed, min, max), precision);
    if (switched) {
      setDraft(show(next, switched));
      emit(next, switched);
      return;
    }
    setDraft(zero && zeroLabel ? "" : show(next));
    if (next !== current) emit(next);
  };

  const bigStep = step === 1 ? bigNudge : step * 10;
  const nudge = (dir: 1 | -1, big: boolean) => {
    burst.current ??= `${++bursts}`;
    stepScope(burst.current, () => {
      if (each) {
        const d = dir * (big ? bigStep : step);
        each((v) => fit(v + d));
        return;
      }
      const base = current ?? 0;
      const next = roundTo(clamp(base + dir * (big ? bigStep : step), min, max), precision);
      setDraft(show(next));
      emit(next);
    });
  };

  const field = useCommitField({ commit: () => commit(draft), cancel: () => setDraft(display) });
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    const whole = e.currentTarget.selectionStart === 0 && e.currentTarget.selectionEnd === e.currentTarget.value.length;
    if (e.key === "=" && onApplyVariable && whole) {
      // "=" opens the variable picker (Figma), in place of typing.
      e.preventDefault();
      setDraft(display);
      onApplyVariable();
    } else if (bound && e.key === "Backspace" && draft === "") {
      e.preventDefault();
      onDetach?.();
      e.currentTarget.blur();
    } else if (e.key === "Enter") {
      // Enter commits and keeps the field focused (select-all, ready for the next value).
      commit(draft);
      inputRef.current?.select();
    } else if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      e.preventDefault();
      nudge(e.key === "ArrowUp" ? 1 : -1, e.shiftKey);
    } else field.onKeyDown(e);
  };

  const onScrubPointerDown = (e: PointerEvent<HTMLElement>) => {
    if (disabled || e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    scrub.current = { el: e.currentTarget, px: e.clientX, py: e.clientY, x: 0, y: 0, startValue: current ?? 0, moved: false, last: current ?? 0 };
  };
  const onScrubPointerMove = (e: PointerEvent<HTMLElement>) => {
    const s = scrub.current;
    if (!s) return;
    // Under pointer lock the pointer doesn't move: read the motion (so a scrub runs past the screen
    // edge). Motion counts in whole pixels before the lock too, as the browser counts it after.
    const locked = typeof document !== "undefined" && document.pointerLockElement === s.el;
    const [mx, my] = locked ? [e.movementX, e.movementY] : [Math.floor(e.clientX) - Math.floor(s.px), Math.floor(e.clientY) - Math.floor(s.py)];
    [s.px, s.py] = [e.clientX, e.clientY];
    s.y += my;
    s.x += mx * scrubSpeed(s.y);
    if (!s.moved && Math.abs(s.x) < 2) return;
    if (!s.moved) {
      s.moved = true;
      setScrubbing(true);
      // Hides the pointer and frees the scrub from the screen edges; harmless where it's refused.
      // The lock arrives asynchronously: if the scrub ended first (a quick flick, a busy machine),
      // let it go at once, or the pointer stays hidden and the next Esc only releases the lock.
      const el = s.el;
      const releaseIfDone = () => {
        if (document.pointerLockElement === el && scrub.current?.el !== el) document.exitPointerLock();
      };
      document.addEventListener("pointerlockchange", releaseIfDone, { once: true });
      void Promise.resolve((el.requestPointerLock as (() => Promise<void> | void) | undefined)?.call(el)).then(releaseIfDone, () => {});
    }
    const dx = Math.round(s.x);
    const factor = e.shiftKey ? 10 : e.altKey && s.el.tagName !== "INPUT" ? 0.1 : 1;
    if (each) {
      // Mixed: the scrub is an offset applied to each layer's own value.
      const d = roundTo(dx * step * factor, precision);
      if (d === s.last) return;
      s.last = d;
      onPreviewEach?.((v) => fit(v + d));
      return;
    }
    const next = roundTo(clamp(s.startValue + dx * step * factor, min, max), precision);
    if (next === s.last) return;
    s.last = next;
    setDraft(show(next));
    onPreview?.(next);
  };
  const onScrubPointerUp = () => {
    const s = scrub.current;
    scrub.current = null;
    setScrubbing(false);
    if (typeof document !== "undefined" && s && document.pointerLockElement === s.el) document.exitPointerLock();
    if (s && !s.moved) {
      inputRef.current?.focus();
      inputRef.current?.select();
    }
    if (s?.moved && each) {
      onPreviewEach?.(null);
      const d = s.last;
      if (d !== 0) each((v) => fit(v + d));
      return;
    }
    if (s?.moved) {
      onPreview?.(null);
      if (s.last !== s.startValue) emit(s.last);
      else setDraft(display);
    }
  };

  return (
    <div className={["bui-num", className].filter(Boolean).join(" ")} data-scrubbing={scrubbing || undefined} data-bound={bound || undefined} data-bindable={(!bound && !!onApplyVariable) || undefined} aria-disabled={disabled || undefined}>
      <span
        className="bui-num__label"
        aria-hidden="true"
        onPointerDown={onScrubPointerDown}
        onPointerMove={onScrubPointerMove}
        onPointerUp={onScrubPointerUp}
        onPointerCancel={onScrubPointerUp}
        data-testid="num-label"
      >
        {label}
      </span>
      {bound && !editing ? (
        <button
          type="button"
          className="bui-num__token"
          title={tokenTitle ?? token}
          disabled={disabled}
          onClick={() => {
            setEditing(true);
            requestAnimationFrame(() => inputRef.current?.focus());
          }}
          aria-label={`${ariaLabel}: ${token}`}
        >
          <span className="bui-num__chip u-truncate">{token}</span>
        </button>
      ) : (
        <input
          ref={inputRef}
          aria-label={ariaLabel}
          inputMode="decimal"
          disabled={disabled}
          value={draft}
          placeholder={bound ? token : value === "mixed" ? (mixedLabel ?? "Mixed") : zeroLabel && value === 0 ? zeroLabel : undefined}
          onChange={(e) => setDraft(e.target.value)}
          onFocus={(e) => {
            setEditing(true);
            e.currentTarget.select();
          }}
          onBlur={() => {
            field.onBlur();
            burst.current = null;
            setEditing(false);
          }}
          onKeyDown={onKeyDown}
          // ⌥/Alt + drag on the field scrubs too (Figma); the scrub cursor shows while ⌥ is held.
          data-alt-scrub={(altHover && !editing) || undefined}
          onPointerMove={(e) => {
            if (scrub.current) onScrubPointerMove(e);
            else if (e.altKey !== altHover) setAltHover(e.altKey);
          }}
          onPointerLeave={() => setAltHover(false)}
          onPointerDown={(e) => {
            if (e.altKey && !editing) onScrubPointerDown(e);
          }}
          onPointerUp={() => scrub.current && onScrubPointerUp()}
          onPointerCancel={() => scrub.current && onScrubPointerUp()}
        />
      )}
      {suffix && !bound ? <span className="bui-num__suffix">{suffix}</span> : null}
      {bound && onDetach && !editing ? (
        <button type="button" className="bui-num__side" aria-label={`Detach variable from ${ariaLabel.toLowerCase()}`} title="Detach variable" onClick={onDetach}>
          <IconUnlink />
        </button>
      ) : !bound && onApplyVariable && !disabled ? (
        <button type="button" className="bui-num__side" aria-label={`Apply variable to ${ariaLabel.toLowerCase()}`} title="Apply variable" onClick={onApplyVariable}>
          <IconPolygon />
        </button>
      ) : null}
    </div>
  );
}
