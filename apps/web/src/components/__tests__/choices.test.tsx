import { fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { expect, it } from "vitest";
import { ChoiceSamples } from "../ChoiceSamples";
import { CollectionEmpty } from "../CollectionEmpty";
import { NoMatches } from "../NoMatches";
import { rovingIndex } from "../roving";

it("moves a radio selection with arrows, Home and End, wrapping at the ends", () => {
  expect(rovingIndex(0, "ArrowRight", 3)).toBe(1);
  expect(rovingIndex(2, "ArrowDown", 3)).toBe(0);
  expect(rovingIndex(0, "ArrowLeft", 3)).toBe(2);
  expect(rovingIndex(1, "ArrowUp", 3)).toBe(0);
  expect(rovingIndex(1, "Home", 3)).toBe(0);
  expect(rovingIndex(0, "End", 3)).toBe(2);
  expect(rovingIndex(0, "Enter", 3)).toBeNull();
  expect(rovingIndex(0, "ArrowRight", 0)).toBeNull();
});

function Theme() {
  const [value, setValue] = useState<"dark" | "light" | "contrast">("dark");
  return (
    <ChoiceSamples label="Theme" value={value} onChange={setValue} choices={[
      { value: "dark", label: "Dark", sample: null },
      { value: "contrast", label: "Dark high contrast", sample: null },
      { value: "light", label: "Light", sample: null },
    ]} />
  );
}

it("is one tab stop whose arrow keys choose and focus the next sample", () => {
  render(<Theme />);
  const group = screen.getByRole("radiogroup", { name: "Theme" });
  const [dark, contrast, light] = screen.getAllByRole("radio");
  expect(group).toBeTruthy();
  expect(dark!.getAttribute("aria-checked")).toBe("true");
  expect([dark, contrast, light].map((r) => r!.tabIndex)).toEqual([0, -1, -1]);
  dark!.focus();
  fireEvent.keyDown(dark!, { key: "ArrowRight" });
  expect(contrast!.getAttribute("aria-checked")).toBe("true");
  expect(document.activeElement).toBe(contrast);
  fireEvent.keyDown(contrast!, { key: "End" });
  expect(light!.getAttribute("aria-checked")).toBe("true");
  expect(light!.tabIndex).toBe(0);
  fireEvent.click(dark!);
  expect(dark!.getAttribute("aria-checked")).toBe("true");
});

it("shows an empty collection as one sentence and one action", () => {
  render(<CollectionEmpty action={<button>New file</button>}>Start the first file in this project.</CollectionEmpty>);
  expect(screen.getByText("Start the first file in this project.").tagName).toBe("P");
  expect(screen.getAllByRole("button")).toHaveLength(1);
});

it("offers Clear search for a search and Clear filters otherwise", () => {
  let cleared = 0;
  const { rerender } = render(<NoMatches query="  hero " clear={() => cleared++} />);
  expect(screen.getByText("No files match “hero”.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
  rerender(<NoMatches query="" clear={() => cleared++} />);
  fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
  expect(cleared).toBe(2);
});
