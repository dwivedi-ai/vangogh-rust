import { DocMirror, type Node, type Op, type Transaction } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { childIndex, noteChanges } from "./hitIndex";
import { hitTest } from "./selection";

const node = (id: string, kind: Node["kind"], parent: string | null, index: string, x = 0, y = 0, w = 20, h = 20): Node => ({
  id,
  kind,
  parent,
  index,
  name: id,
  visible: true,
  locked: false,
  transform: { a: 1, b: 0, c: 0, d: 1, e: x, f: y },
  size: { w, h },
  opacity: 1,
  fills: [{ type: "solid", color: { r: 0, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }],
  strokes: [],
  strokeWeight: 0,
  cornerRadius: 0,
  clipsContent: kind === "frame",
});

const DIGITS = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const key = (i: number) => DIGITS[Math.floor(i / 3844) % 62]! + DIGITS[Math.floor(i / 62) % 62]! + DIGITS[i % 62]! + "V";

/** A page of `n` 20×20 rects on a 24 px grid, plus a frame "f" holding "c" (at the end). */
function page(n: number): DocMirror {
  const nodes: Record<string, Node> = { "0:0": node("0:0", "document", null, "V"), "0:1": node("0:1", "page", "0:0", "V") };
  const cols = Math.ceil(Math.sqrt(n));
  for (let i = 0; i < n; i++) nodes[`1:${i}`] = node(`1:${i}`, "rectangle", "0:1", key(i), (i % cols) * 24, Math.floor(i / cols) * 24);
  nodes["2:1"] = node("2:1", "frame", "0:1", "zzzV", -500, -500, 100, 100);
  nodes["2:2"] = node("2:2", "rectangle", "2:1", "V", 10, 10, 20, 20);
  return new DocMirror({ format: "vangogh/0", nodes });
}

let seq = 0;
/** Apply ops as the server would, noting the change set like the open file does. */
function edit(doc: DocMirror, ops: Op[]): void {
  const tx = { ops, actor: { type: "system" }, label: "t", id: `t${++seq}` } as unknown as Transaction;
  noteChanges(doc, doc.apply(tx));
}

const move = (id: string, x: number, y: number): Op => ({ op: "set", id, path: "transform", value: { a: 1, b: 0, c: 0, d: 1, e: x, f: y } });

describe("childIndex", () => {
  it("follows edits without rebuilding: the same answers as a fresh index", () => {
    const doc = page(400);
    const fresh = (p: { x: number; y: number }) => hitTest({ get: (id) => doc.get(id), children: (id) => doc.children(id) }, "0:1", p);
    const probe = () => {
      for (let i = 0; i < 200; i++) {
        const p = { x: ((i * 37) % 600) - 100, y: ((i * 53) % 600) - 100 };
        expect(hitTest(doc, "0:1", p)).toEqual(fresh(p));
      }
    };
    probe();
    const before = childIndex(doc, "0:1");
    edit(doc, [move("1:5", 300, 300)]); // into another layer's spot
    edit(doc, [{ op: "set", id: "1:7", path: "visible", value: false }]);
    edit(doc, [{ op: "set", id: "1:9", path: "locked", value: true }]);
    edit(doc, [move("2:1", 0, 0)]); // a frame: its child moves with it
    edit(doc, [move("1:11", -2000, 3000)]); // far outside where the index was built
    expect(childIndex(doc, "0:1")).toBe(before); // patched, not rebuilt
    probe();
    expect(hitTest(doc, "0:1", { x: -1990, y: 3010 })).toEqual(["1:11"]);
    expect(hitTest(doc, "0:1", { x: 15, y: 15 })).toEqual(["2:1", "2:2"]);
    // The page's children changed: rebuilt.
    edit(doc, [{ op: "delete", id: "1:3" }]);
    expect(childIndex(doc, "0:1")).not.toBe(before);
    probe();
  });

  it("starts over when it missed a change", () => {
    const doc = page(100);
    const before = childIndex(doc, "0:1");
    const tx = { ops: [move("1:1", 900, 900)], actor: { type: "system" }, label: "t", id: "x" } as unknown as Transaction;
    doc.apply(tx); // not noted
    expect(childIndex(doc, "0:1")).not.toBe(before);
    expect(hitTest(doc, "0:1", { x: 905, y: 905 })).toEqual(["1:1"]);
  });

  it.each([10_000, 100_000])("finds the moved layer and clears its old hit at %i layers", (n) => {
    const doc = page(n);
    expect(hitTest(doc, "0:1", { x: 29, y: 5 })).toEqual(["1:1"]);
    edit(doc, [move("1:1", -100, -100)]);
    expect(hitTest(doc, "0:1", { x: 29, y: 5 })).toBeNull();
    expect(hitTest(doc, "0:1", { x: -95, y: -95 })).toEqual(["1:1"]);
  });
});
