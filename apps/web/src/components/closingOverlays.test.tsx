import { act, fireEvent, render, screen } from "@testing-library/react";
import { Menu, MenuContent, MenuItem, MenuTrigger, Popover, PopoverContent, PopoverTrigger } from "@vangogh/ui";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";

/*
 * M-01: overlays fade out (--ui-dur-close) after they close. Meanwhile the closing surface must be
 * out of the way: inert (no focus, no keys) and out of the accessibility tree, so a new one opening
 * at once (Create alias for the next mode) is the only one a person, or a test, can reach.
 * jsdom has no animations: surfaces marked "t-leave" report a live animation name per state, so
 * Radix's Presence keeps them mounted until animationend, as in the app.
 */
const computed = window.getComputedStyle.bind(window);
vi.spyOn(window, "getComputedStyle").mockImplementation((el, pseudo) => {
  const real = computed(el, pseudo);
  if (!(el instanceof HTMLElement) || !el.classList.contains("t-leave")) return real;
  Object.defineProperty(real, "animationName", { get: () => (el.dataset.state === "closed" ? "t-out" : "t-in") });
  return real;
});

function TwoPickers() {
  return (
    <>
      {["Light", "Dark"].map((mode) => (
        <Popover key={mode}>
          <PopoverTrigger>{`Create alias ${mode}`}</PopoverTrigger>
          <PopoverContent className="t-leave" aria-label="Create alias">
            <div role="option" aria-selected={false}>surface</div>
          </PopoverContent>
        </Popover>
      ))}
    </>
  );
}

describe("closing overlays (still fading out)", () => {
  it("a popover that closes leaves the accessibility tree and takes no focus while it fades", () => {
    render(<TwoPickers />);
    fireEvent.click(screen.getByText("Create alias Light"));
    const first = screen.getByRole("dialog", { name: "Create alias" });
    fireEvent.keyDown(first, { key: "Escape" });
    expect(first.isConnected).toBe(true); // still fading out
    expect(first.hasAttribute("inert")).toBe(true);
    expect(first.getAttribute("aria-hidden")).toBe("true");
    expect(screen.queryByRole("dialog", { name: "Create alias" })).toBeNull();
    expect(screen.queryAllByLabelText("Create alias")).toHaveLength(0); // nor found by its name
    fireEvent.click(screen.getByText("Create alias Dark"));
    // Only the new picker's option is reachable.
    expect(screen.getAllByRole("dialog", { name: "Create alias" })).toHaveLength(1);
    expect(screen.getAllByRole("option", { name: "surface" })).toHaveLength(1);
    act(() => { first.dispatchEvent(Object.assign(new Event("animationend"), { animationName: "t-out" })); });
    expect(first.isConnected).toBe(false);
  });

  it("an open popover is reachable as before", () => {
    render(<TwoPickers />);
    fireEvent.click(screen.getByText("Create alias Light"));
    const open = screen.getByRole("dialog", { name: "Create alias" });
    expect(open.hasAttribute("inert")).toBe(false);
    expect(open.hasAttribute("aria-hidden")).toBe(false);
  });

  it("a closing menu is inert and hidden too", () => {
    render(
      <Menu>
        <MenuTrigger>Actions</MenuTrigger>
        <MenuContent className="t-leave">
          <MenuItem onSelect={() => {}}>Export</MenuItem>
        </MenuContent>
      </Menu>,
    );
    const trigger = screen.getByRole("button", { name: "Actions" });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    const menu = screen.getByRole("menu");
    expect(menu.hasAttribute("inert")).toBe(false);
    act(() => screen.getByRole("menuitem", { name: "Export" }).click());
    expect(menu.isConnected).toBe(true);
    expect(menu.hasAttribute("inert")).toBe(true);
    expect(menu.getAttribute("aria-hidden")).toBe("true");
    expect(screen.queryByRole("menu")).toBeNull();
  });

  it("a closing menu can't be found by its trigger's name (a field labelled like the chosen option)", () => {
    // P39: the colour format menu, labelled by its trigger "CSS", next to the CSS field.
    render(
      <>
        <Menu>
          <MenuTrigger>CSS</MenuTrigger>
          <MenuContent className="t-leave">
            <MenuItem onSelect={() => {}}>HSL</MenuItem>
          </MenuContent>
        </Menu>
        <input aria-label="CSS" />
      </>,
    );
    const trigger = screen.getByRole("button", { name: "CSS" });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    const menu = screen.getByRole("menu");
    expect(menu.getAttribute("aria-labelledby")).toBe(trigger.id); // open: named by its trigger
    act(() => screen.getByRole("menuitem", { name: "HSL" }).click());
    expect(menu.isConnected).toBe(true); // still fading out
    expect(menu.hasAttribute("aria-labelledby")).toBe(false);
    expect(screen.getAllByLabelText("CSS")).toEqual([document.querySelector("input")]);
    // ...and it does go once its pop-out ends.
    act(() => { menu.dispatchEvent(Object.assign(new Event("animationend"), { animationName: "t-out" })); });
    expect(menu.isConnected).toBe(false);
  });

  it("Esc while a menu fades out reaches the popover under it (P39: Esc after picking a colour format)", () => {
    const onOpenChange = vi.fn();
    function Picker() {
      const [open, setOpen] = useState(true);
      return (
        <Popover open={open} onOpenChange={(o) => { onOpenChange(o); setOpen(o); }}>
          <PopoverTrigger>Fill color</PopoverTrigger>
          <PopoverContent aria-label="Color picker">
            <Menu>
              <MenuTrigger>Color format</MenuTrigger>
              <MenuContent className="t-leave">
                <MenuItem onSelect={() => {}}>HSL</MenuItem>
              </MenuContent>
            </Menu>
          </PopoverContent>
        </Popover>
      );
    }
    render(<Picker />);
    const trigger = screen.getByRole("button", { name: "Color format" });
    trigger.focus();
    fireEvent.keyDown(trigger, { key: "Enter" });
    const menu = screen.getByRole("menu");
    act(() => screen.getByRole("menuitem", { name: "HSL" }).click());
    expect(menu.isConnected).toBe(true); // still fading out, the topmost layer
    act(() => { fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" }); });
    expect(menu.isConnected).toBe(false); // the fade ended at once...
    expect(onOpenChange).toHaveBeenCalledWith(false); // ...and Esc closed the picker under it
  });
});
