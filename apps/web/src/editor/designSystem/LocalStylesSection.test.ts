import type { Node } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { inFolders } from "../../lib/folders";
import { dropMoves, styleRows } from "./LocalStylesSection";
import { groupOf } from "./variables";

const style = (name: string) => ({ id: name, name }) as unknown as Node;

/** The document order after `moves` (each `style.reorder`: its final place among the styles). */
function apply(order: string[], moves: { id: string; position: number }[]): string[] {
  const out = [...order];
  for (const m of moves) {
    out.splice(out.indexOf(m.id), 1);
    out.splice(m.position, 0, m.id);
  }
  return out;
}
const shown = (order: string[]) => inFolders(order.map(style), (n) => groupOf(n.name)).map((n) => n.name);

describe("local styles list (L3)", () => {
  it("lists a folder once with all its styles", () => {
    const rows = styleRows(["Brand/a", "Other", "Brand/b"].map(style));
    expect(rows.map((r) => (r.kind === "folder" ? `f:${r.path}` : r.node.name))).toEqual(["f:Brand", "Brand/a", "Brand/b", "Other"]);
  });

  // Review-4 #14: a drop is placed in the list as shown, not by document order (which a folder's
  // interleaved styles make differ from it); the drop landed elsewhere, or not at all.
  it("drops a style where the person dropped it in the list as shown", () => {
    const doc = ["A/x", "B", "A/y", "A/z"];
    expect(shown(doc)).toEqual(["A/x", "A/y", "A/z", "B"]);
    const drop = (id: string, before: string) => shown(apply(doc, dropMoves(doc.map(style), id, before)));
    // A/x to the end of its folder (dropped on B, the row after it).
    expect(drop("A/x", "B")).toEqual(["A/y", "A/z", "A/x", "B"]);
    expect(drop("A/z", "A/y")).toEqual(["A/x", "A/z", "A/y", "B"]);
    expect(drop("B", "A/x")).toEqual(["B", "A/x", "A/y", "A/z"]);
    // Dropped where it is: nothing to do.
    expect(dropMoves(doc.map(style), "A/y", "A/z")).toEqual([]);
    // Into another folder's rows: it stays in its own (the name decides).
    expect(dropMoves(doc.map(style), "B", "A/y")).toEqual([]);
  });
});
