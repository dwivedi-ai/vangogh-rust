import { describe, expect, it } from "vitest";
import { keepInView } from "../useKeepActiveInView";

function strip(left: number, width: number, scrollWidth: number) {
  const el = document.createElement("div");
  Object.defineProperties(el, { scrollWidth: { value: scrollWidth }, clientWidth: { value: width } });
  el.getBoundingClientRect = () => ({ left, right: left + width }) as DOMRect;
  el.style.scrollPaddingInlineStart = "32px";
  return el;
}
const item = (left: number, width: number) => ({ getBoundingClientRect: () => ({ left, right: left + width }) as DOMRect }) as HTMLElement;

describe("keepInView", () => {
  it("scrolls a clipped active tab fully into view, past the edge padding", () => {
    const s = strip(0, 300, 700);
    keepInView(s, item(360, 60));
    expect(s.scrollLeft).toBe(152); // 420 − (300 − 32)
  });

  it("scrolls back for an item before the visible part", () => {
    const s = strip(0, 300, 700);
    s.scrollLeft = 200;
    keepInView(s, item(-40, 60));
    expect(s.scrollLeft).toBe(128); // 200 − (32 + 40)
  });

  it("leaves a strip that fits alone", () => {
    const s = strip(0, 300, 300);
    keepInView(s, item(360, 60));
    expect(s.scrollLeft).toBe(0);
  });
});
