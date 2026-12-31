import { describe, expect, it } from "vitest";
import { scene } from "../doc/test-utils";
import type { Node } from "@vangogh/engine";
import type { DocSnapshot } from "../doc/session";
import { libraryCopies, touchesOwnLibrary } from "./status";
import { swapSummary } from "./SwapLibraryView";

const none = { created: [], deleted: [], updated: [], reparented: [] };

describe("library signals without polling", () => {
  it("compares this file's library again only when a change can alter what it publishes", () => {
    const d = scene({
      "1:1": ["component", { name: "Card", x: 0, y: 0, w: 10, h: 10, children: { "1:2": ["rectangle", { x: 0, y: 0, w: 5, h: 5 }] } }],
      "2:1": ["frame", { name: "Screen", x: 50, y: 0, w: 100, h: 100 }],
    });
    expect(touchesOwnLibrary(d, { ...none, updated: ["1:2"] })).toBe(true); // inside a main
    expect(touchesOwnLibrary(d, { ...none, updated: ["1:1"] })).toBe(true);
    expect(touchesOwnLibrary(d, { ...none, updated: ["2:1"] })).toBe(false); // an ordinary frame
    expect(touchesOwnLibrary(d, { ...none, deleted: ["9:9"] })).toBe(true); // gone: unknown
    expect(touchesOwnLibrary(null, { ...none, updated: ["1:1"] })).toBe(false);
  });

  // Review-4 #11 (checked: not a bug): a layer moved out of a main is seen — its old parent, in the
  // main, is among the changed parents.
  it("sees a layer moved out of a main", () => {
    const d = scene({
      "1:1": ["component", { children: { "1:2": ["rectangle", {}] } }],
      "2:1": ["frame", {}],
    });
    const { changes } = d.applyLenient([{ op: "move", id: "1:2", parent: "2:1", index: "a" }]);
    expect(touchesOwnLibrary(d, changes)).toBe(true);
  });

  // Review-4 #10: a library variable sits under its collection; taking (or undoing) its update
  // must change what the file has of libraries, so Updates and the dot re-read.
  it("what the file has of libraries includes variables under their collections", () => {
    const d = scene({});
    const node = (id: string, kind: Node["kind"], parent: string, extra: Partial<Node> = {}) =>
      ({ ...d.get("0:1")!, id, kind, parent, index: "b", name: id, page: undefined, ...extra }) as Node;
    const lib = (version: string, key: string) => ({ library: { fileKey: "ds", key, version } });
    d.applyLenient([
      { op: "create", node: node("0:2", "definitions", "0:0") },
      { op: "create", node: node("5:1", "variableCollection", "0:2", lib("1", "1:1")) },
      { op: "create", node: node("5:2", "variable", "5:1", lib("1", "1:2")) },
    ]);
    const snap = () => ({ doc: d }) as DocSnapshot;
    const before = libraryCopies(snap());
    expect(before).toContain("5:2@1");
    d.applyLenient([{ op: "set", id: "5:2", path: "library.version", value: "2" }]);
    expect(libraryCopies(snap())).not.toBe(before);
  });

  it("sums up a swap's matches", () => {
    const i = (to?: string) => ({ key: "1:1", kind: "component" as const, name: "X", ...(to ? { to } : {}) });
    expect(swapSummary([i("2:1"), i("2:2"), i()])).toBe("2 matched · 1 none found");
    expect(swapSummary([i("2:1")])).toBe("1 matched");
  });
});
