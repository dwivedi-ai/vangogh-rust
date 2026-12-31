import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { Menu, MenuContent, MenuItem, MenuSub, MenuSubContent, MenuSubTrigger, MenuTrigger, shouldRestoreFocus } from "@vangogh/ui";
import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { RenameField, useMenuRename } from "./RenameField";

describe("a closing menu's focus rule (M-01: back to the trigger unless the action moved it)", () => {
  it("restores only when focus was lost with the menu", () => {
    const menu = document.createElement("div");
    const row = menu.appendChild(document.createElement("div"));
    const field = document.body.appendChild(document.createElement("input"));
    expect(shouldRestoreFocus(menu, document.body, false)).toBe(true); // fell to the body with the menu
    expect(shouldRestoreFocus(menu, null, false)).toBe(true);
    expect(shouldRestoreFocus(menu, row, false)).toBe(true); // still on a row of the closing menu
    expect(shouldRestoreFocus(menu, field, false)).toBe(false); // the action focused a field
    expect(shouldRestoreFocus(menu, document.body, true)).toBe(false); // a press after the close decided
    field.remove();
  });
});

/**
 * Keeps a closing surface mounted as the pop-out does in the app: Radix's Presence waits for
 * animationend when the (live) computed animation name changes as the surface closes. jsdom has
 * no animations, so surfaces marked "t-leave" report one per state.
 */
const leaving = { className: "t-leave" };
const computed = window.getComputedStyle.bind(window);
vi.spyOn(window, "getComputedStyle").mockImplementation((el, pseudo) => {
  const real = computed(el, pseudo);
  if (!(el instanceof HTMLElement) || !el.classList.contains("t-leave")) return real;
  Object.defineProperty(real, "animationName", { get: () => (el.dataset.state === "closed" ? "t-out" : "t-in") });
  return real;
});

function Named({ onCommit, nested = false }: { onCommit: (name: string) => void; nested?: boolean }) {
  const [renaming, setRenaming] = useState(false);
  const rename = useMenuRename(() => setRenaming(true));
  return (
    <>
      {renaming ? <RenameField value="Make it blue" ariaLabel="Session name" onCommit={(n) => { onCommit(n); setRenaming(false); }} onCancel={() => setRenaming(false)} /> : <span>Make it blue</span>}
      <Menu>
        <MenuTrigger asChild>
          <button type="button">Session actions</button>
        </MenuTrigger>
        <MenuContent onCloseAutoFocus={rename.onCloseAutoFocus} {...(nested ? leaving : {})}>
          {nested ? (
            <MenuSub>
              <MenuSubTrigger>File</MenuSubTrigger>
              <MenuSubContent {...(nested ? leaving : {})}>
                <MenuItem onSelect={rename.select}>Rename</MenuItem>
              </MenuSubContent>
            </MenuSub>
          ) : (
            <MenuItem onSelect={rename.select}>Rename</MenuItem>
          )}
          <MenuItem onSelect={() => {}}>Export</MenuItem>
        </MenuContent>
      </Menu>
    </>
  );
}

const open = () => {
  const trigger = screen.getByRole("button", { name: "Session actions" });
  trigger.focus();
  fireEvent.keyDown(trigger, { key: "Enter" });
  return trigger;
};

describe("useMenuRename", () => {
  afterEach(() => vi.useRealTimers());
  it("opens the field focused as Rename is chosen, and the menu's close leaves it there", async () => {
    const onCommit = vi.fn();
    render(<Named onCommit={onCommit} />);
    open();
    vi.useFakeTimers();
    act(() => screen.getByRole("menuitem", { name: "Rename" }).click());
    // The field opens and takes focus in the same event as the choice (typing straight after the
    // click lands in it), not once the menu's content has unmounted after its pop-out.
    const field = screen.getByRole("textbox", { name: "Session name" });
    expect(document.activeElement).toBe(field);
    await act(async () => { await vi.advanceTimersByTimeAsync(1); }); // Radix's 0 ms restore runs
    expect(document.activeElement).toBe(field);
    fireEvent.change(field, { target: { value: "Login polish" } });
    fireEvent.keyDown(field, { key: "Enter" });
    expect(onCommit).toHaveBeenCalledWith("Login polish");
  });

  it("from a submenu (Main menu ▸ File ▸ Rename), the closing submenu can't take focus back", async () => {
    const onCommit = vi.fn();
    render(<Named onCommit={onCommit} nested />);
    open();
    const file = screen.getByRole("menuitem", { name: "File" });
    file.focus();
    fireEvent.keyDown(file, { key: "ArrowRight" });
    const item = await screen.findByRole("menuitem", { name: "Rename" });
    vi.useFakeTimers();
    act(() => item.click());
    // (The rest of the page is aria-hidden by the modal menu until its pop-out ends.)
    const field = screen.getByRole("textbox", { name: "Session name", hidden: true });
    expect(document.activeElement).toBe(field);
    // Still playing its pop-out, the pointer leaves the row as the surface stops taking hits: Radix's
    // item leave would focus its menu, and the field's blur would end the rename.
    expect(item.isConnected).toBe(true);
    act(() => { fireEvent.pointerOut(item, { pointerType: "mouse", relatedTarget: document.body }); });
    expect(document.activeElement).toBe(field);
    await act(async () => { await vi.advanceTimersByTimeAsync(1); });
    expect(document.activeElement).toBe(field);
    fireEvent.change(field, { target: { value: "Renamed file" } });
    fireEvent.keyDown(field, { key: "Enter" });
    expect(onCommit).toHaveBeenCalledWith("Renamed file");
  });

  it("other items still give focus back to the trigger", async () => {
    render(<Named onCommit={() => {}} />);
    const trigger = open();
    act(() => screen.getByRole("menuitem", { name: "Export" }).click());
    await waitFor(() => expect(document.activeElement).toBe(trigger));
  });
});
