import { setShortcutRemap } from "@vangogh/ui";
import { create } from "zustand";
import { persist } from "zustand/middleware";
import { SHORTCUTS, type ShortcutInfo } from "./shortcuts";
import { isMac } from "./platform";

/*
 * Keyboard customization (TODO P3.9): a persisted map from a shortcut's action (`shortcutId`) to
 * the chord the person chose. `useHotkeys` matches the effective chord of each binding's default
 * chord (among customizable shortcuts each default chord is one action), and the shortcuts shown
 * in the UI (tooltips, menus, Settings) go through the same map, so they always agree. Hints that
 * aren't the editor's hotkeys (the composer's Enter = Send, fixed gestures) opt out (`Kbd fixed`):
 * remapping "Select children" (Enter) doesn't change them (H1 U14).
 */

/** A shortcut's stable id: its group and label ("Edit/Undo"). */
export const shortcutId = (s: Pick<ShortcutInfo, "group" | "label">) => `${s.group}/${s.label}`;

/** The customizable shortcut a default chord belongs to. */
function actionOf(defaultChord: string): ShortcutInfo | undefined {
  const n = normalizeChord(defaultChord);
  return SHORTCUTS.find((s) => !s.fixed && normalizeChord(s.keys) === n);
}

const MOD_ORDER = ["Mod", "Ctrl", "Alt", "Shift"] as const;
const NAMED: Record<string, string> = { escape: "Esc", esc: "Esc", enter: "Enter", return: "Enter", backspace: "Backspace", delete: "Delete", tab: "Tab", space: "Space", " ": "Space" };

/** Canonical form of a chord: modifiers in a fixed order, the key lowercased ("mod+shift+K" → "Mod+Shift+k"). */
export function normalizeChord(chord: string): string {
  const parts = chord.split("+");
  // "Mod+=" / "Mod++" style: an empty last part means the key is "+".
  let key = parts.pop() ?? "";
  if (key === "" && chord.endsWith("+")) key = "+";
  const mods = new Set(parts.filter(Boolean).map((p) => p.toLowerCase()));
  const canon = MOD_ORDER.filter((m) => mods.has(m.toLowerCase()) || (m === "Mod" && mods.has("cmd")));
  const k = NAMED[key.toLowerCase()] ?? (key.length === 1 ? key.toLowerCase() : key);
  return [...canon, k].join("+");
}

/** How a chord is written in the UI ("Mod+Shift+K"). */
export function displayChord(chord: string): string {
  const n = normalizeChord(chord).split("+");
  const k = n.pop()!;
  return [...n, k.length === 1 ? k.toUpperCase() : k].join("+");
}

interface Keymap {
  /** Action (`shortcutId`) → the chosen chord. */
  custom: Record<string, string>;
  assign: (action: ShortcutInfo, chord: string) => void;
  reset: (action: ShortcutInfo) => void;
  resetAll: () => void;
}

export const useKeymap = create<Keymap>()(
  persist(
    (set) => ({
      custom: {},
      assign: (a, c) =>
        set((s) => {
          const id = shortcutId(a);
          const custom = { ...s.custom };
          if (normalizeChord(c) === normalizeChord(a.keys)) delete custom[id];
          else custom[id] = displayChord(c);
          return { custom };
        }),
      reset: (a) =>
        set((s) => {
          const custom = { ...s.custom };
          delete custom[shortcutId(a)];
          return { custom };
        }),
      resetAll: () => set({ custom: {} }),
    }),
    {
      name: "vangogh.keymap",
    },
  ),
);

/** The chord that triggers what `defaultChord` triggers by default. */
export function effectiveChord(defaultChord: string): string {
  const a = actionOf(defaultChord);
  return (a && useKeymap.getState().custom[shortcutId(a)]) ?? defaultChord;
}

// Every shortcut the UI shows reflects customizations.
setShortcutRemap(effectiveChord);

const CODE_KEYS: Record<string, string> = { BracketLeft: "[", BracketRight: "]", Backslash: "\\", Equal: "=", Minus: "-", Slash: "/", Comma: ",", Period: ".", Semicolon: ";", Quote: "'", Backquote: "`" };

/** The chord a key press makes, or null for modifier-only presses (Settings ▸ Keyboard recorder). */
export function chordFromEvent(e: Pick<KeyboardEvent, "key" | "code" | "metaKey" | "ctrlKey" | "altKey" | "shiftKey">, mac = isMac): string | null {
  if (["Shift", "Control", "Alt", "Meta", "OS", "CapsLock", "Fn"].includes(e.key)) return null;
  const mods: string[] = [];
  if (mac ? e.metaKey : e.ctrlKey) mods.push("Mod");
  if (mac && e.ctrlKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  // Physical keys for letters, digits and symbols (Shift/Alt change e.key).
  let key = /^Key[A-Z]$/.test(e.code) ? e.code.slice(3) : /^Digit\d$/.test(e.code) ? e.code.slice(5) : (CODE_KEYS[e.code] ?? e.key);
  key = NAMED[key.toLowerCase()] ?? key;
  return displayChord([...mods, key].join("+"));
}
