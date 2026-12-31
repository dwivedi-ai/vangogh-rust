import { describe, expect, it } from "vitest";
import { titleIfTruncated } from "./text";

describe("titleIfTruncated", () => {
  const label = (scrollWidth: number, clientWidth: number) => {
    const el = document.createElement("span");
    el.textContent = "Kind=secondary, Size=md, State=default";
    Object.defineProperty(el, "scrollWidth", { value: scrollWidth });
    Object.defineProperty(el, "clientWidth", { value: clientWidth });
    return el;
  };
  it("shows the full text only while it is cut off", () => {
    const cut = label(240, 120);
    titleIfTruncated({ currentTarget: cut });
    expect(cut.title).toBe("Kind=secondary, Size=md, State=default");
    const whole = label(120, 120);
    whole.title = "stale";
    titleIfTruncated({ currentTarget: whole });
    expect(whole.hasAttribute("title")).toBe(false);
  });
});
