import { describe, expect, it } from "vitest";
import { scene } from "../doc/test-utils";
import { backdropOf, thumbStamp } from "./NodeThumb";

describe("a layer's picture stamp", () => {
  it("invalidates only text-bearing pictures when font bytes change", () => {
    const d = scene({ "1:1": ["component", { children: { "1:2": ["text", {}] } }], "2:1": ["rectangle", {}] });
    expect(thumbStamp(d, "1:1", "new")).not.toBe(thumbStamp(d, "1:1", "old"));
    expect(thumbStamp(d, "2:1", "new")).toBe(thumbStamp(d, "2:1", "old"));
  });

  it("changes when the layer or one inside it changes, not when others do", () => {
    const d = scene({ "1:1": ["component", { children: { "1:2": ["rectangle", {}] } }], "2:1": ["frame", {}] });
    const before = thumbStamp(d, "1:1");
    expect(thumbStamp(d, "1:1")).toBe(before);
    d.applyLenient([{ op: "set", id: "2:1", path: "name", value: "Other" }]);
    expect(thumbStamp(d, "1:1")).toBe(before);
    d.applyLenient([{ op: "set", id: "1:2", path: "name", value: "Inner" }]);
    expect(thumbStamp(d, "1:1")).not.toBe(before);
  });

  it("changes when a variable or nested main the layer uses changes", () => {
    const d = scene({
      "1:1": ["component", { children: { "1:2": ["rectangle", { boundVariables: { "fills/0/color": "5:2" } }], "1:3": ["instance", { instance: { componentId: "3:1" } }] } }],
      "3:1": ["component", { children: { "3:2": ["rectangle", {}] } }],
      "5:1": ["variableCollection", { children: { "5:2": ["variable", {}] } }],
    });
    const before = thumbStamp(d, "1:1");
    d.applyLenient([{ op: "set", id: "3:2", path: "name", value: "Changed" }]);
    const nested = thumbStamp(d, "1:1");
    expect(nested).not.toBe(before);
    d.applyLenient([{ op: "set", id: "5:2", path: "name", value: "Changed" }]);
    expect(thumbStamp(d, "1:1")).not.toBe(nested);
  });
});

describe("a layer's picture stamp across edits (review-4 #12)", () => {
  const tiles = (n: number) =>
    scene(
      Object.fromEntries(
        Array.from({ length: n }, (_, i) => [
          `1${i}:1`,
          ["component", { children: { [`1${i}:2`]: ["rectangle", { boundVariables: { "fills/0/color": "5:2" } }], [`1${i}:3`]: ["instance", { instance: { componentId: "3:1" } }] } }],
        ]),
      ) as Parameters<typeof scene>[0],
    );
  it("an edit elsewhere doesn't walk what each tile uses again", () => {
    const d = tiles(40);
    d.applyLenient([
      { op: "create", node: { ...d.get("10:2")!, id: "3:1", kind: "component", parent: "0:1", index: "z", boundVariables: undefined } },
    ]);
    const before = Array.from({ length: 40 }, (_, i) => thumbStamp(d, `1${i}:1`));
    const subtree = d.subtree.bind(d);
    let walks = 0;
    d.subtree = (id) => (walks++, subtree(id));
    d.applyLenient([{ op: "set", id: "0:1", path: "name", value: "Page" }]);
    expect(Array.from({ length: 40 }, (_, i) => thumbStamp(d, `1${i}:1`))).toEqual(before);
    expect(walks).toBe(0);
    // The main they nest changes: every tile's stamp does.
    d.applyLenient([{ op: "set", id: "3:1", path: "name", value: "Nested" }]);
    const after = Array.from({ length: 40 }, (_, i) => thumbStamp(d, `1${i}:1`));
    expect(after.every((s, i) => s !== before[i])).toBe(true);
  });

  it("changes when a main it nests comes back (undo of its delete)", () => {
    const d = scene({ "1:1": ["component", { children: { "1:3": ["instance", { instance: { componentId: "3:1" } }] } }], "3:1": ["component", {}] });
    const main = d.get("3:1")!;
    d.applyLenient([{ op: "delete", id: "3:1" }]);
    const gone = thumbStamp(d, "1:1");
    d.applyLenient([{ op: "create", node: main }]);
    expect(thumbStamp(d, "1:1")).not.toBe(gone);
  });
});

describe("a layer's backdrop", () => {
  const solid = (r: number, opacity = 1) => ({ type: "solid" as const, color: { r, g: r, b: r, a: 1 }, opacity, visible: true });
  it("is the nearest opaque fill above it, else the page's background", () => {
    const d = scene({
      "1:1": ["frame", { fills: [solid(0.96)], children: { "1:2": ["componentSet", { fills: [solid(0.5, 0.2)], children: { "1:3": ["component", { fills: [solid(0)] }] } }] } }],
      "2:1": ["component", {}],
    });
    // The set's translucent fill doesn't count; the frame's does (the component's own fill never does).
    expect(backdropOf(d, "1:3")?.r).toBe(0.96);
    d.applyLenient([{ op: "set", id: "1:1", path: "fills", value: [] }]);
    expect(backdropOf(d, "1:3")).toEqual(d.get("0:1")?.page?.background ?? null);
  });
});
