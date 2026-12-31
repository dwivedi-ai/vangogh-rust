import { formatShortcut, Kbd, shortcutLabel } from "@vangogh/ui";
import { render } from "@testing-library/react";
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { matchChord } from "./hotkeys";
import { SHORTCUTS } from "./shortcuts";
import { chordFromEvent, displayChord, effectiveChord, normalizeChord, shortcutId, useKeymap } from "./keymap";

const press = (key: string, code: string, mods: Partial<Record<"metaKey" | "ctrlKey" | "altKey" | "shiftKey", boolean>> = {}) =>
  ({ key, code, metaKey: false, ctrlKey: false, altKey: false, shiftKey: false, ...mods }) as KeyboardEvent;

afterEach(() => useKeymap.getState().resetAll());

describe("formatShortcut", () => {
  it("writes macOS modifiers in Apple's order ⌃⌥⇧⌘ (Figma's menus), others as given", () => {
    expect(formatShortcut("Mod+Shift+Z", true).join("")).toBe("⇧⌘Z");
    expect(formatShortcut("Mod+Ctrl+M", true).join("")).toBe("⌃⌘M");
    expect(formatShortcut("Mod+Alt+]", true).join("")).toBe("⌥⌘]");
    expect(formatShortcut("Ctrl+Alt+H", true).join("")).toBe("⌃⌥H");
    expect(formatShortcut("Mod+Shift+K", false)).toEqual(["Ctrl", "Shift", "K"]);
    expect(formatShortcut("Shift+1", true)).toEqual(["⇧", "1"]);
  });
  it("as prose: glyphs run together on macOS, keys joined with + elsewhere (toasts)", () => {
    expect(shortcutLabel("Mod+Alt+V", true)).toBe("⌥⌘V");
    expect(shortcutLabel("Mod+Alt+V", false)).toBe("Ctrl+Alt+V");
  });
});

describe("keymap", () => {
  it("normalizes and displays chords", () => {
    expect(normalizeChord("shift+mod+K")).toBe("Mod+Shift+k");
    expect(normalizeChord("Mod+Shift+\\\\")).toBe("Mod+Shift+\\\\");
    expect(normalizeChord("esc")).toBe("Esc");
    expect(displayChord("mod+alt+m")).toBe("Mod+Alt+M");
  });

  it("records chords from physical keys", () => {
    expect(chordFromEvent(press("K", "KeyK", { metaKey: true, shiftKey: true }), true)).toBe("Mod+Shift+K");
    expect(chordFromEvent(press("k", "KeyK", { ctrlKey: true }), false)).toBe("Mod+K");
    expect(chordFromEvent(press("˚", "KeyK", { altKey: true }), true)).toBe("Alt+K");
    expect(chordFromEvent(press("!", "Digit1", { shiftKey: true }), true)).toBe("Shift+1");
    expect(chordFromEvent(press("Enter", "Enter", { metaKey: true }), true)).toBe("Mod+Enter");
    expect(chordFromEvent(press("Shift", "ShiftLeft", { shiftKey: true }), true)).toBeNull();
  });

  it("remaps shortcuts for matching and display", () => {
    const group = SHORTCUTS.find((s) => s.keys === "Mod+G")!;
    useKeymap.getState().assign(group, "Mod+Shift+K");
    expect(effectiveChord("Mod+g")).toBe("Mod+Shift+K");
    expect(matchChord(press("K", "KeyK", { ctrlKey: true, shiftKey: true }), effectiveChord("Mod+g"))).toBe(true);
    const { container } = render(createElement(Kbd, { shortcut: "Mod+G" }));
    expect(container.textContent).toBe(formatShortcut("Mod+Shift+K").join(""));
    // Assigning the default again removes the customization.
    useKeymap.getState().assign(group, "mod+g");
    expect(useKeymap.getState().custom).toEqual({});
  });

  it("is keyed by action, and hints that aren't hotkeys keep their keys (H1 U14)", () => {
    const children = SHORTCUTS.find((s) => s.label.startsWith("Select children"))!;
    useKeymap.getState().assign(children, "Shift+C");
    expect(useKeymap.getState().custom).toEqual({ [shortcutId(children)]: "Shift+C" });
    expect(effectiveChord("Enter")).toBe("Shift+C");
    // The composer's Send (Enter) and the fixed "Finish the path" row aren't that action.
    const send = render(createElement(Kbd, { shortcut: "Enter", fixed: true }));
    expect(send.container.textContent).toBe(formatShortcut("Enter").join(""));
    const finish = SHORTCUTS.find((s) => s.fixed && s.keys === "Enter")!;
    expect(finish).toBeTruthy();
    // Undo (Mod+Z) is untouched by it.
    expect(effectiveChord("Mod+Z")).toBe("Mod+Z");
  });

});
