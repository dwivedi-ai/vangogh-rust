import { describe, expect, it } from "vitest";
import { act, renderHook } from "@testing-library/react";
import { vi } from "vitest";
import { CHORDS } from "./shortcuts";
import { isMac, matchChord, onCanvasContext, repeating, useHotkeys } from "./hotkeys";

const key = (k: string, code: string, mods: Partial<Pick<KeyboardEvent, "ctrlKey" | "metaKey" | "altKey" | "shiftKey">> = {}) =>
  ({ key: k, code, ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...mods }) as KeyboardEvent;

describe.runIf(!isMac)("matchChord (Windows/Linux)", () => {
  it("matches Mod as Ctrl and physical keys under Alt", () => {
    expect(matchChord(key("g", "KeyG", { ctrlKey: true, altKey: true }), "Mod+Alt+g")).toBe(true);
    expect(matchChord(key("g", "KeyG", { ctrlKey: true }), "Mod+Alt+g")).toBe(false);
    expect(matchChord(key("Ó", "KeyH", { altKey: true, shiftKey: true }), "Alt+Shift+h")).toBe(true);
    expect(matchChord(key("h", "KeyH", { altKey: true }), "Alt+Shift+h")).toBe(false);
  });

  it("treats Ctrl as Mod off macOS", () => {
    expect(matchChord(key("t", "KeyT", { ctrlKey: true, altKey: true }), "Ctrl+Alt+t")).toBe(true);
    expect(matchChord(key("t", "KeyT", { altKey: true }), "Ctrl+Alt+t")).toBe(false);
    expect(matchChord(key("t", "KeyT", { ctrlKey: true }), "t")).toBe(false);
  });
});

describe.runIf(!isMac)("Figma's chords on Windows/Linux (UF2.9)", () => {
  it("binds booleans to Alt+Shift, mask to Ctrl+Alt+M, front/back to Ctrl+Shift+]/[", () => {
    expect(matchChord(key("U", "KeyU", { altKey: true, shiftKey: true }), CHORDS.union)).toBe(true);
    expect(matchChord(key("u", "KeyU", { ctrlKey: true, altKey: true }), CHORDS.union)).toBe(false);
    expect(matchChord(key("E", "KeyE", { altKey: true, shiftKey: true }), CHORDS.exclude)).toBe(true);
    expect(matchChord(key("m", "KeyM", { ctrlKey: true, altKey: true }), CHORDS.mask)).toBe(true);
    expect(matchChord(key("}", "BracketRight", { ctrlKey: true, shiftKey: true }), CHORDS.bringToFront)).toBe(true);
    expect(matchChord(key("{", "BracketLeft", { ctrlKey: true, shiftKey: true }), CHORDS.sendToBack)).toBe(true);
    expect(matchChord(key("]", "BracketRight", { ctrlKey: true }), CHORDS.bringToFront)).toBe(false);
    expect(matchChord(key("?", "Slash", { shiftKey: true }), CHORDS.removeStroke)).toBe(true);
    expect(matchChord(key("/", "Slash", { altKey: true }), CHORDS.removeFill)).toBe(true);
    expect(matchChord(key("\\", "Backslash", { ctrlKey: true }), CHORDS.hideUi)).toBe(true);
    expect(matchChord(key("\\", "Backslash", { ctrlKey: true, shiftKey: true }), CHORDS.hideUi)).toBe(false);
    expect(matchChord(key("Backspace", "Backspace", { ctrlKey: true }), CHORDS.ungroupAlt)).toBe(true);
    expect(matchChord(key("1", "Digit1", { altKey: true }), CHORDS.layersTab)).toBe(true);
    // View toggles (P1.1.4, P4.5b, UF1.14): ⇧R, Ctrl+⇧4, Ctrl+⇧' (a shifted quote is ").
    expect(matchChord(key("R", "KeyR", { shiftKey: true }), CHORDS.rulers)).toBe(true);
    expect(matchChord(key("$", "Digit4", { ctrlKey: true, shiftKey: true }), CHORDS.layoutGrids)).toBe(true);
    expect(matchChord(key('"', "Quote", { ctrlKey: true, shiftKey: true }), CHORDS.snapPixelGrid)).toBe(true);
  });
});

describe("useHotkeys key repeat", () => {
  it("ignores held keys unless the handler is `repeating` (held ⌘= keeps zooming)", () => {
    const once = vi.fn();
    const held = vi.fn();
    renderHook(() => useHotkeys({ "Mod+-": once, "Mod+=": repeating(held) }));
    const fire = (k: string, code: string, repeat: boolean) =>
      act(() => {
        window.dispatchEvent(new KeyboardEvent("keydown", { key: k, code, ctrlKey: !isMac, metaKey: isMac, repeat, cancelable: true }));
      });
    fire("-", "Minus", false);
    fire("-", "Minus", true);
    fire("=", "Equal", false);
    fire("=", "Equal", true);
    fire("=", "Equal", true);
    expect([once.mock.calls.length, held.mock.calls.length]).toEqual([1, 3]);
  });
});

describe("onCanvasContext", () => {
  const on = (el: Element, mods: Partial<KeyboardEvent> = {}) => onCanvasContext({ target: el, key: "Tab", metaKey: false, ctrlKey: false, altKey: false, ...mods } as unknown as KeyboardEvent);
  it("leaves plain keys to a focused control — a checkbox in a label included", () => {
    document.body.innerHTML = '<label><input type="checkbox" id="c"> Clip</label><div role="switch" id="s"></div><div id="d"></div>';
    expect(on(document.getElementById("c")!)).toBe(false);
    expect(on(document.getElementById("s")!)).toBe(false);
    expect(on(document.getElementById("d")!)).toBe(true);
    // Chords still reach the canvas from a control.
    expect(on(document.getElementById("c")!, { ctrlKey: true })).toBe(true);
  });
});
