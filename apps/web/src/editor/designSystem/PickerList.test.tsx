import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { PickerList, type PickerItem } from "./PickerList";

const item = (id: string, section: string, group: string): PickerItem => ({ id, label: id, search: id, section, group, preview: null });

describe("picker list", () => {
  it("shows each section and group once, and ↑/↓ follow the rows shown (L3)", () => {
    Element.prototype.scrollIntoView = vi.fn(); // (jsdom has none)
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});
    const items = [item("bg", "Colors", "color"), item("sm", "Colors", "space"), item("fg", "Colors", "color"), item("h1", "Styles", "")];
    const { container } = render(<PickerList title="Apply variable" items={items} empty="None" onPick={() => {}} onClose={() => {}} />);
    expect([...container.querySelectorAll(".vpick__group")].map((g) => g.textContent)).toEqual(["color", "space"]);
    expect([...container.querySelectorAll(".vpick__collection")].map((g) => g.textContent)).toEqual(["Colors", "Styles"]);
    expect(errors.mock.calls.some((c) => String(c[0]).includes("same key"))).toBe(false);
    const input = screen.getByRole("combobox", { name: "Search" });
    const option = (id: string) => container.querySelector<HTMLElement>(`[role="option"][data-id="${id}"]`)!.id;
    expect(input.getAttribute("aria-activedescendant")).toBe(option("bg"));
    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(input.getAttribute("aria-activedescendant")).toBe(option("fg"));
    errors.mockRestore();
  });

  it("gives each list its own option ids (a closing picker and a new one can share the page)", () => {
    Element.prototype.scrollIntoView = vi.fn();
    const items = [item("bg", "Colors", "color")];
    const { container } = render(<><PickerList title="A" items={items} empty="None" onPick={() => {}} onClose={() => {}} /><PickerList title="B" items={items} empty="None" onPick={() => {}} onClose={() => {}} /></>);
    const ids = [...container.querySelectorAll('[role="option"]')].map((o) => o.id);
    expect(ids).toHaveLength(2);
    expect(new Set(ids).size).toBe(2);
  });
});
