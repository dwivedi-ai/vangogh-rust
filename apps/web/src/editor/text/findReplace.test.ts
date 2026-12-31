import { DocMirror, type Document } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixtures from "../../../../../crates/vangogh-commands/tests/fixtures/find.json";
import { findMatches, occurrences } from "./findReplace";

const o = { matchCase: false, wholeWord: false };

type Case = { name: string; text: string; find: string; matchCase: boolean; wholeWord: boolean; expect: [number, number][] };

describe("find & replace matching (shared with text.findReplace)", () => {
  // The same cases as the Rust command's `occurrences` (crates/vangogh-commands/src/text.rs; H1.MIRR).
  for (const c of fixtures as Case[]) {
    it(c.name, () => {
      expect(occurrences(c.text, c.find, { matchCase: c.matchCase, wholeWord: c.wholeWord })).toEqual(c.expect);
    });
  }

  it("walks text layers in document order and skips locked ones", () => {
    const base = { visible: true, locked: false, transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }, size: { w: 10, h: 10 }, opacity: 1, fills: [], strokes: [], strokeWeight: 0, cornerRadius: 0, clipsContent: false };
    const text = (characters: string) => ({ characters, fontFamily: "Geist", fontWeight: 400, fontSize: 16, letterSpacing: 0, align: "left" as const, resize: "autoWidth" as const });
    const doc: Document = {
      format: "vangogh/0",
      nodes: {
        "0:1": { ...base, id: "0:1", kind: "document", parent: null, index: "V", name: "Doc" },
        "0:2": { ...base, id: "0:2", kind: "page", parent: "0:1", index: "V", name: "Page", page: { background: { r: 1, g: 1, b: 1, a: 1 } } },
        "1:1": { ...base, id: "1:1", kind: "text", parent: "0:2", index: "V", name: "A", text: text("milk and milk") },
        "1:2": { ...base, id: "1:2", kind: "text", parent: "0:2", index: "W", name: "B", text: text("milk"), locked: true },
        "1:3": { ...base, id: "1:3", kind: "text", parent: "0:2", index: "X", name: "C", text: text("Milk") },
      },
    } as unknown as Document;
    const m = findMatches(new DocMirror(doc), "0:2", "milk", o);
    expect(m.map((x) => `${x.id}@${x.start}`)).toEqual(["1:1@0", "1:1@9", "1:3@0"]);
  });
});
