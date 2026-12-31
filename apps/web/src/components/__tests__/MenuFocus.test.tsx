import { Menu, MenuContent, MenuItem, MenuTrigger, Popover, PopoverContent, PopoverTrigger } from "@vangogh/ui";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

// A closing menu gives focus back to its trigger in a 0 ms timer (Radix). A press that lands before
// that timer (the toolbar's Shapes menu, then drawing at once on a busy page) has moved on: the
// trigger mustn't take focus back (it then kept Esc from deselecting the new layer).
function pick(beforeSelect?: () => void) {
  render(
    <Menu>
      <MenuTrigger asChild>
        <button type="button">Shapes options</button>
      </MenuTrigger>
      <MenuContent>
        <MenuItem>Polygon</MenuItem>
      </MenuContent>
    </Menu>,
  );
  const trigger = screen.getByRole("button", { name: "Shapes options" });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  beforeSelect?.();
  fireEvent.click(screen.getByRole("menuitem", { name: "Polygon" }));
  return trigger;
}

beforeEach(() => vi.useFakeTimers());
const timers = () => act(async () => { await vi.advanceTimersByTimeAsync(1); });

describe("menu focus on close", () => {
  it("gives focus back to the trigger after picking an item", async () => {
    const trigger = pick();
    expect(screen.queryByRole("menuitem")).toBeNull();
    await timers();
    expect(document.activeElement).toBe(trigger);
  });

  it("leaves focus where a press made after the menu closed put it", async () => {
    const trigger = pick();
    // The canvas's press, before the restore's timer has run: it blurs whatever has focus.
    fireEvent.pointerDown(document.body);
    (document.activeElement as HTMLElement | null)?.blur();
    await timers();
    expect(document.activeElement).not.toBe(trigger);
    expect(document.activeElement).toBe(document.body);
  });

  it("leaves focus alone when the press lands while the closed menu is still on screen", async () => {
    // A menu closed before its pop-in animation was seen to start (a quick pick on a busy page)
    // stays mounted until that animation ends (Radix's Presence); the press on the canvas then
    // lands after the close but before the unmount, and the restore comes after both.
    let animation = "none";
    const real = window.getComputedStyle;
    vi.spyOn(window, "getComputedStyle").mockImplementation((el, pseudo) => {
      const style = real.call(window, el, pseudo);
      if (!(el as Element).classList?.contains("bui-menu")) return style;
      return new Proxy(style, { get: (t, k) => (k === "animationName" ? animation : Reflect.get(t, k, t)) });
    });
    vi.stubGlobal("CSS", { ...globalThis.CSS, escape: (s: string) => s });
    const trigger = pick(() => (animation = "bui-pop-in"));
    const menu = document.querySelector(".bui-menu");
    expect(menu?.getAttribute("data-state")).toBe("closed"); // closed, still on screen
    fireEvent.pointerDown(document.body);
    (document.activeElement as HTMLElement | null)?.blur();
    await act(async () => {
      menu!.dispatchEvent(Object.assign(new Event("animationend"), { animationName: "bui-pop-in" }));
    });
    expect(document.querySelector(".bui-menu")).toBeNull();
    await timers();
    expect(document.activeElement).not.toBe(trigger);
  });
});

// Pick a font, then T, a click on the canvas and type: the closing picker took focus from the new
// text a moment later, and the letters ran as canvas shortcuts.
describe("popover focus on close", () => {
  const popover = (open: boolean) => (
    <>
      <Popover open={open}>
        <PopoverTrigger asChild><button type="button">Opener</button></PopoverTrigger>
        <PopoverContent><input aria-label="Inside" /></PopoverContent>
      </Popover>
      <input aria-label="New text" />
    </>
  );

  it("a closing popover leaves focus with the field that took it", async () => {
    const { rerender } = render(popover(false));
    screen.getByRole("button", { name: "Opener" }).focus();
    rerender(popover(true));
    screen.getByRole("textbox", { name: "Inside" }).focus();
    rerender(popover(false));
    const field = screen.getByRole("textbox", { name: "New text" });
    field.focus();
    await timers();
    expect(document.activeElement).toBe(field);
  });

  it("a closing popover gives focus back when nothing took it", async () => {
    const { rerender } = render(popover(false));
    rerender(popover(true));
    screen.getByRole("textbox", { name: "Inside" }).focus();
    rerender(popover(false));
    await timers();
    expect(document.activeElement).toBe(screen.getByRole("button", { name: "Opener" }));
  });
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});
