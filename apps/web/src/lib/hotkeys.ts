import { useEffect, useRef } from "react";
import { effectiveChord } from "./keymap";

import { isMac } from "./platform";

export { isMac };

/** True when keyboard focus is in a text-entry control (shortcuts without modifiers should yield). */
export function isTyping(target: EventTarget | null): boolean {
  const el = target as HTMLElement | null;
  if (!el) return false;
  if (el.isContentEditable) return true;
  const tag = el.tagName;
  if (tag === "TEXTAREA" || tag === "SELECT") return true;
  if (tag === "INPUT") {
    const type = (el as HTMLInputElement).type;
    return !["checkbox", "radio", "button", "submit", "range", "color"].includes(type);
  }
  return false;
}

/** Controls that take plain keys themselves (Enter, Space, Tab, Delete, arrows): a checkbox, a switch, a button, a row. */
const CONTROL = 'button, a, input, label, [role="treeitem"], [role="option"], [role="menu"], [role="menuitem"], [role="dialog"], [role="slider"], [role="tab"], [role="checkbox"], [role="switch"], [role="radio"]';

/**
 * Editor shortcuts only act on the canvas selection when focus isn't on a control: Tab on a focused
 * checkbox moves focus on (it used to select the next layer, and the panel lost focus).
 */
export function onCanvasContext(e: KeyboardEvent): boolean {
  const t = e.target as HTMLElement | null;
  if (isTyping(t)) return false;
  // Chords (⌘G, ⌥A, ⌃⌥T…) don't conflict with a focused button or row; plain keys (Delete, Enter) do.
  if (e.metaKey || e.ctrlKey || e.altKey) return !t?.closest?.('[role="menu"], [role="dialog"]');
  return !t?.closest?.(CONTROL);
}

/**
 * Match a chord like "Mod+Shift+\\", "Shift+0", "v", "Mod+Enter" against a KeyboardEvent.
 * Mod = ⌘ on macOS, Ctrl elsewhere. Ctrl = ⌃ on macOS (Figma's ⌃⌥T), and the same as Mod elsewhere.
 */
export function matchChord(e: KeyboardEvent, chord: string): boolean {
  const parts = chord.split("+");
  const key = parts.pop()!.toLowerCase();
  const want = new Set(parts.map((p) => p.toLowerCase()));
  const wantMod = want.has("mod") || (!isMac && want.has("ctrl"));
  const wantCtrl = isMac && want.has("ctrl");
  if (wantMod !== (isMac ? e.metaKey : e.ctrlKey)) return false;
  if (isMac && wantCtrl !== e.ctrlKey) return false;
  if (want.has("shift") !== e.shiftKey) return false;
  if (want.has("alt") !== e.altKey) return false;
  if (!wantMod && !wantCtrl && (e.metaKey || e.ctrlKey)) return false;
  const k = e.key.toLowerCase();
  if (k === key) return true;
  // With Alt (Option on macOS) e.key is a composed character: match the physical key instead.
  if (e.altKey && /^[a-z]$/.test(key) && e.code === `Key${key.toUpperCase()}`) return true;
  if ((key === "]" && e.code === "BracketRight") || (key === "[" && e.code === "BracketLeft")) return true;
  // Shifted digits/symbols: compare the physical key too.
  if (e.code === `Digit${key}` || (key === "\\" && e.code === "Backslash") || (key === "=" && e.code === "Equal") || (key === "-" && e.code === "Minus") || (key === "/" && e.code === "Slash") || (key === "'" && e.code === "Quote")) return true;
  return false;
}

/** Return `false` from a handler to leave the event alone (no preventDefault; later chords may match). */
type HotkeyMap = Record<string, (e: KeyboardEvent) => void | boolean>;

const REPEATS = new WeakSet<object>();

/** A handler that also runs on key repeat while the chord is held (zoom keys, like Figma). */
export function repeating<F extends (e: KeyboardEvent) => void | boolean>(fn: F): F {
  REPEATS.add(fn);
  return fn;
}

/** Global hotkeys. Chords without Mod are ignored while typing. */
export function useHotkeys(map: HotkeyMap, enabled = true) {
  const ref = useRef(map);
  ref.current = map;
  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      for (const [defaultChord, fn] of Object.entries(ref.current)) {
        if (e.repeat && !REPEATS.has(fn)) continue;
        // Customized shortcuts (Settings ▸ Keyboard) replace their defaults.
        const chord = effectiveChord(defaultChord);
        const needsMod = /(^|\+)(mod|ctrl)\+/i.test(chord);
        if (!needsMod && isTyping(e.target)) continue;
        // Menus, dialogs and listboxes own their keys (Esc closes them, letters do typeahead).
        if (!needsMod && (e.target as HTMLElement | null)?.closest?.('[role="menu"],[role="dialog"],[role="listbox"],[role="alertdialog"]')) continue;
        if (matchChord(e, chord)) {
          if (fn(e) === false) continue;
          e.preventDefault();
          return;
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [enabled]);
}
