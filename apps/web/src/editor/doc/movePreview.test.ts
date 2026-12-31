import { describe, expect, it } from "vitest";
import { worldBounds } from "./geometry";
import { duplicateOps, previewDoc, reparentOps } from "./movePreview";
import { PAGE, scene } from "./test-utils";

const doc = () =>
  scene({
    f: ["frame", { x: 100, y: 50, w: 400, h: 400, children: { inner: ["rectangle", { x: 5, y: 5, w: 10, h: 10 }] } }],
    r: ["rectangle", { x: 10, y: 10, w: 20, h: 20 }],
    g: ["group", { x: 0, y: 0, w: 50, h: 50, children: { gc: ["ellipse", { x: 1, y: 2, w: 5, h: 5 }] } }],
  });

describe("reparentOps", () => {
  it("moves layers into a frame on top, keeping their canvas position plus the offset", () => {
    const d = doc();
    const p = previewDoc(d, reparentOps(d, ["r", "inner"], "f", 200, 100));
    expect(p.get("r")!.parent).toBe("f");
    expect(worldBounds(p, "r")).toEqual({ x: 210, y: 110, w: 20, h: 20 });
    expect(worldBounds(p, "inner")).toEqual({ x: 305, y: 155, w: 10, h: 10 });
    expect(p.children("f").at(-1)).toBe("r");
    expect(d.get("r")!.parent).toBe(PAGE); // the live document is untouched
  });

  it("lists the moves before the positions: a drag only changes the ops at the end", () => {
    const d = doc();
    const ops = reparentOps(d, ["r", "inner", "g"], "f", 5, 5);
    expect(ops.map((o) => [o.op, "id" in o ? o.id : null])).toEqual([
      ["move", "r"],
      ["move", "g"],
      ["set", "r"],
      ["set", "inner"],
      ["set", "g"],
    ]);
  });

  it("moves layers out onto the page", () => {
    const d = doc();
    const p = previewDoc(d, reparentOps(d, ["inner"], PAGE, -10, 0));
    expect(p.get("inner")!.parent).toBe(PAGE);
    expect(worldBounds(p, "inner")).toEqual({ x: 95, y: 55, w: 10, h: 10 });
  });
});

describe("duplicateOps", () => {
  it("leaves a copy (with children) behind and moves the original on top of it", () => {
    const d = doc();
    const p = previewDoc(d, duplicateOps(d, ["g"], 30, 0));
    expect(worldBounds(p, "g")!.x).toBe(30);
    const copies = p.children(PAGE).filter((id) => id.startsWith("dup:"));
    expect(copies).toHaveLength(1);
    expect(p.children(copies[0]!)).toHaveLength(1); // the ellipse came along
    expect(worldBounds(p, copies[0]!)!.x).toBe(0);
    const order = p.children(PAGE);
    expect(order.indexOf("g")).toBeGreaterThan(order.indexOf(copies[0]!));
  });

  it("lists the originals' positions last", () => {
    const d = doc();
    const ops = duplicateOps(d, ["r", "g"], 30, 0);
    const first = ops.findIndex((o) => o.op === "set");
    expect(ops.slice(first).map((o) => [o.op, "id" in o ? o.id : null])).toEqual([
      ["set", "r"],
      ["set", "g"],
    ]);
    expect(ops.slice(0, first).map((o) => o.op)).toEqual(["create", "move", "create", "create", "move"]);
  });
});
