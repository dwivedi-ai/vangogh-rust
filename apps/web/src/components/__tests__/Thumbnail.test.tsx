import { act, fireEvent, render } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { Thumbnail } from "../Thumbnail";

describe("Thumbnail", () => {
  it("keeps the placeholder until the rendering loads, then shows only the image", () => {
    const { container } = render(<Thumbnail src="/api/files/f1/thumbnail?v=1" />);
    const box = container.querySelector(".thumb")!;
    // A quiet surface while loading: no glyph (it would flash), nothing drawn.
    expect(box.querySelector(".thumb__fallback")).not.toBeNull();
    expect(box.querySelector(".thumb__fallback svg")).toBeNull();
    expect(box.hasAttribute("data-loaded")).toBe(false);
    act(() => void fireEvent.load(box.querySelector("img")!));
    expect(box.hasAttribute("data-loaded")).toBe(true);
    expect(box.querySelector(".thumb__fallback")).toBeNull();
  });

  it("swaps a new version in place, without the placeholder flashing", () => {
    const { container, rerender } = render(<Thumbnail src="/t?v=1" />);
    act(() => void fireEvent.load(container.querySelector("img")!));
    rerender(<Thumbnail src="/t?v=2" />);
    expect(container.querySelector("img")!.getAttribute("src")).toBe("/t?v=2");
    expect(container.querySelector(".thumb__fallback")).toBeNull();
  });

  it("shows the file glyph, never a made-up screen, when the rendering fails", () => {
    const { container } = render(<Thumbnail src="/t?v=1" />);
    act(() => void fireEvent.error(container.querySelector("img")!));
    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector(".thumb__fallback svg.vg-icon-page")).not.toBeNull();
    expect(container.querySelectorAll("rect, pattern")).toHaveLength(0); // no mock layers or dots
  });

  it("shows only the file glyph for a file without a rendering", () => {
    const { container } = render(<Thumbnail src={null} />);
    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector(".thumb__fallback svg.vg-icon-page")).not.toBeNull();
    expect(container.querySelectorAll("rect, pattern")).toHaveLength(0);
  });
});
