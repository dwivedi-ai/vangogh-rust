import { act, render, screen } from "@testing-library/react";
import { TooltipProvider } from "@vangogh/ui";
import { describe, expect, it, vi } from "vitest";
import { useApp } from "../state/app";
import { CommandPalette } from "./CommandPalette";

vi.mock("../navigation", () => ({ useNavigate: () => () => {} }));
vi.mock("../api/queries", () => ({ useProjects: () => ({ data: [] }), useAllFiles: () => ({ data: [] }) }));

/*
 * M-01: the palette fades out (--ui-dur-close) after it closes. Meanwhile it is inert and out of
 * the accessibility tree, and reopened at once it is the same surface (no second set of ids).
 * jsdom has no animations: the palette reports a live animation name per state, so Radix's
 * Presence keeps it mounted until animationend, as in the app.
 */
const computed = window.getComputedStyle.bind(window);
vi.spyOn(window, "getComputedStyle").mockImplementation((el, pseudo) => {
  const real = computed(el, pseudo);
  if (!(el instanceof HTMLElement) || !el.classList.contains("palette")) return real;
  Object.defineProperty(real, "animationName", { get: () => (el.dataset.state === "closed" ? "t-out" : "t-in") });
  return real;
});

describe("command palette while it fades out", () => {
  it("is inert and hidden, and reopening brings back the one surface with focus in the query", () => {
    Element.prototype.scrollIntoView = vi.fn();
    act(() => useApp.getState().setCommandOpen(true));
    render(<TooltipProvider><CommandPalette /></TooltipProvider>);
    const surface = screen.getByRole("dialog", { name: "Command palette" });
    const query = screen.getByRole("combobox");
    expect(document.activeElement).toBe(query);
    expect(surface.hasAttribute("inert")).toBe(false);

    act(() => useApp.getState().setCommandOpen(false));
    expect(surface.isConnected).toBe(true); // still fading out
    expect(surface.hasAttribute("inert")).toBe(true);
    expect(surface.getAttribute("aria-hidden")).toBe("true");
    expect(screen.queryByRole("dialog", { name: "Command palette" })).toBeNull();
    expect(screen.queryAllByLabelText("Command palette")).toHaveLength(0); // nor found by its name

    act(() => useApp.getState().setCommandOpen(true));
    expect(screen.getAllByRole("dialog", { name: "Command palette" })).toEqual([surface]);
    expect(surface.hasAttribute("inert")).toBe(false);
    expect(surface.hasAttribute("aria-hidden")).toBe(false);
    expect(surface.getAttribute("aria-label")).toBe("Command palette");
    expect(surface.hasAttribute("aria-labelledby")).toBe(true);
    expect(document.activeElement).toBe(query);
    const ids = [...document.querySelectorAll("[id]")].map((e) => e.id).filter(Boolean);
    expect(new Set(ids).size).toBe(ids.length);
    const list = screen.getByRole("listbox", { name: "Results" });
    expect(query.getAttribute("aria-controls")).toBe(list.id);
    expect(document.getElementById(query.getAttribute("aria-activedescendant")!)?.getAttribute("role")).toBe("option");
    act(() => useApp.getState().setCommandOpen(false));
  });
});
