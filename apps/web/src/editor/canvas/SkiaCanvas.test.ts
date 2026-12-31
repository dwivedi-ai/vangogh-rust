import { describe, expect, it } from "vitest";
import { enginePatches, engineOps } from "./SkiaCanvas";
import { duplicateOps } from "../doc/movePreview";
import { scene } from "../doc/test-utils";

describe("enginePatches", () => {
  it("passes previews through and hides layers being edited in place", () => {
    const out = enginePatches({ "1:1": { opacity: 0.5 }, "1:2": { editing: true, size: { w: 10, h: 5 } }, "1:3": undefined });
    expect(out).toEqual({ "1:1": { opacity: 0.5 }, "1:2": { size: { w: 10, h: 5 }, visible: false } });
  });
});

describe("engineOps", () => {
  it("gives ⌥-drag copies engine ids that sort below their originals, and drops the lift", () => {
    const doc = scene({ "1:1": ["frame", { w: 100, h: 100, children: { "1:2": ["rectangle", {}] } }] });
    const ops = engineOps(duplicateOps(doc, ["1:1"], 10, 0));
    const created = ops.flatMap((o) => (o.op === "create" ? [[o.node.id, o.node.parent, o.node.index]] : []));
    expect(created).toEqual([
      [`0:${2 ** 31 + 1}`, "0:1", doc.get("1:1")!.index],
      [`0:${2 ** 31 + 2}`, `0:${2 ** 31 + 1}`, doc.get("1:2")!.index],
    ]);
    expect(ops.some((o) => o.op === "move")).toBe(false);
    expect(ops.at(-1)).toMatchObject({ op: "set", id: "1:1", path: "transform" });
  });

  it("leaves other ops as they are", () => {
    const op = { op: "move" as const, id: "1:1", parent: "1:2", index: "V" };
    expect(engineOps([op, { op: "delete", id: "1:3" }])).toEqual([op, { op: "delete", id: "1:3" }]);
  });
});
