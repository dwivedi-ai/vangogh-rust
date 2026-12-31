import { describe, expect, it } from "vitest";
import { dropTarget, pageDropPosition, zoneAt } from "./layerDrop";
import { PAGE, scene } from "./test-utils";

// Page children bottom → top: a, f, b. f contains c1, c2.
const doc = () =>
  scene({
    a: ["rectangle", {}],
    f: ["frame", { children: { c1: ["rectangle", {}], c2: ["rectangle", {}] } }],
    b: ["rectangle", {}],
  });

describe("zoneAt", () => {
  it("has an into zone only for containers", () => {
    const d = doc();
    expect(zoneAt(d, "a", 5, 32)).toBe("above");
    expect(zoneAt(d, "a", 20, 32)).toBe("below");
    expect(zoneAt(d, "f", 4, 32)).toBe("above");
    expect(zoneAt(d, "f", 16, 32)).toBe("into");
    expect(zoneAt(d, "f", 30, 32)).toBe("below");
  });
});

describe("dropTarget", () => {
  it("reorders among siblings (rows are topmost first)", () => {
    const d = doc();
    // Drop a above b → top of the page.
    expect(dropTarget(d, ["a"], "b", "above", {})).toEqual({ parent: PAGE, position: 2 });
    // Drop b below a → bottom.
    expect(dropTarget(d, ["b"], "a", "below", {})).toEqual({ parent: PAGE, position: 0 });
  });

  it("drops into containers on top, and below an expanded container means first child", () => {
    const d = doc();
    expect(dropTarget(d, ["a"], "f", "into", {})).toEqual({ parent: "f", position: 2 });
    expect(dropTarget(d, ["a"], "f", "below", { f: true })).toEqual({ parent: "f", position: 2 });
    expect(dropTarget(d, ["b"], "f", "below", {})).toEqual({ parent: PAGE, position: 1 });
    expect(dropTarget(d, ["a"], "f", "below", {})).toBeNull(); // already right below f
    expect(dropTarget(d, ["b"], "c1", "above", { f: true })).toEqual({ parent: "f", position: 1 });
  });

  it("refuses drops into the dragged layers themselves and no-ops", () => {
    const d = doc();
    expect(dropTarget(d, ["f"], "c1", "above", { f: true })).toBeNull();
    expect(dropTarget(d, ["f"], "f", "into", {})).toBeNull();
    expect(dropTarget(d, ["b"], "f", "above", {})).toBeNull(); // b is already right above f
  });
});

describe("pageDropPosition", () => {
  const pages = ["p1", "p2", "p3", "p4"];
  it("maps the slot under the pointer to a position among the other pages", () => {
    expect(pageDropPosition(pages, "p1", 4)).toBe(3); // to the end
    expect(pageDropPosition(pages, "p4", 0)).toBe(0); // to the start
    expect(pageDropPosition(pages, "p1", 2)).toBe(1); // between p2 and p3
    expect(pageDropPosition(pages, "p3", 1)).toBe(1); // between p1 and p2
  });
  it("is null for drops that leave the page where it is, or unknown pages", () => {
    expect(pageDropPosition(pages, "p2", 1)).toBeNull();
    expect(pageDropPosition(pages, "p2", 2)).toBeNull();
    expect(pageDropPosition(pages, "nope", 0)).toBeNull();
  });
});
