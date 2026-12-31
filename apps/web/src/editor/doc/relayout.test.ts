import type { AutoLayout, Transaction } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { chainRoot, changedNodes, subtreeNodes, syntheticIndex } from "./layoutTree";
import { KeptChains, relayoutWith, type Subtree } from "./relayout";
import { scene } from "./test-utils";

const al: AutoLayout = { mode: "horizontal", wrap: false, gap: 10, crossGap: 0, padding: { top: 0, right: 0, bottom: 0, left: 0 }, mainAlign: "start", crossAlign: "start", wrapAlign: "start", strokesInLayout: false, reverseZ: false };
const doc = scene({
  s: ["frame", { w: 400, h: 400, children: {
    outer: ["frame", { autoLayout: { ...al, mode: "vertical" }, children: {
      row: ["frame", { autoLayout: al, children: { a: ["rectangle", { w: 40 }], b: ["rectangle", { w: 40, x: 50 }] } }],
    } }],
    loose: ["rectangle", {}],
  } }],
});
const isAl = (id: string) => !!doc.get(id)?.autoLayout;

describe("live re-layout plumbing (the layout itself is Rust's: vangogh-layout-web)", () => {
  it("finds the top of an auto-layout chain", () => {
    expect(chainRoot(doc, "a", isAl)).toBe("outer");
    expect(chainRoot(doc, "row", isAl)).toBe("outer");
    expect(chainRoot(doc, "loose", isAl)).toBeNull();
  });

  it("keeps the subtree as the document has it, and sends the preview's layers: a reorder as synthetic indexes", () => {
    expect(subtreeNodes(doc, "outer")!.map((n) => n.id)).toEqual(["outer", "row", "a", "b"]);
    const inside = new Set(["outer", "row", "a", "b"]);
    const changed = changedNodes(doc, inside, { a: { size: { w: 60, h: 10 }, editing: true }, loose: { opacity: 0.5 } }, { parent: "row", ids: ["b", "a"] });
    expect(changed.map((n) => n.id)).toEqual(["a", "b"]);
    const [a, b] = changed;
    expect(a!.size.w).toBe(60);
    expect("editing" in a!).toBe(false);
    expect(b!.index < a!.index).toBe(true);
    // Nothing previewed in the subtree: nothing sent.
    expect(changedNodes(doc, inside, { loose: { opacity: 0.5 } }, null)).toEqual([]);
  });

  it("gives reordered children valid fractional indexes, in order (never ending in 0)", () => {
    const valid = /^[0-9A-Za-z]*[1-9A-Za-z]$/; // FractionalIndex::is_valid: base-62 digits, no trailing "0"
    const keys = [0, 1, 9, 10, 100, 12345].map(syntheticIndex);
    expect(keys.every((k) => valid.test(k))).toBe(true);
    expect([...keys].sort()).toEqual(keys);
  });

  /** A stand-in for the layout module that records what it is sent. */
  const fake = () => {
    const log: string[] = [];
    let made = 0;
    const chains = new KeptChains((nodes) => {
      const n = ++made;
      log.push(`new ${n}: ${JSON.parse(nodes).map((x: { id: string }) => x.id).join(" ")}`);
      const tree: Subtree = {
        relayout: (changed, dirty) => {
          log.push(`relayout ${n}: ${JSON.parse(changed).map((x: { id: string }) => x.id).join(" ")} / ${JSON.parse(dirty).join(" ")}`);
          return JSON.stringify([
            { op: "set", id: "b", path: "transform", value: { a: 1, b: 0, c: 0, d: 1, e: 70, f: 0 } },
            { op: "set", id: "row", path: "size", value: { w: 110, h: 10 } },
            { op: "set", id: "row", path: "name", value: "ignored" },
          ]);
        },
        gridGeometry: () => "null",
        free: () => void log.push(`free ${n}`),
      };
      return tree;
    });
    return { chains, log };
  };

  it("turns the engine's set ops into transform/size overrides for the affected chains only", () => {
    const { chains, log } = fake();
    const out = relayoutWith(chains, doc, { a: { size: { w: 60, h: 10 } }, loose: { opacity: 0.5 } }, null);
    expect(log).toEqual(["new 1: outer row a b", "relayout 1: a / a"]);
    expect(out).toEqual({ b: { transform: { a: 1, b: 0, c: 0, d: 1, e: 70, f: 0 } }, row: { size: { w: 110, h: 10 } } });
  });

  it("sends a chain once per document revision, freeing the one it replaces", () => {
    const d = scene({ s: ["frame", { w: 400, h: 400, children: { row: ["frame", { autoLayout: al, children: { a: ["rectangle", { w: 40 }] } }] } }] });
    const { chains, log } = fake();
    relayoutWith(chains, d, { a: { size: { w: 50, h: 10 } } }, null);
    relayoutWith(chains, d, { a: { size: { w: 60, h: 10 } } }, null);
    expect(log).toEqual(["new 1: row a", "relayout 1: a / a", "relayout 1: a / a"]);
    // The document changes: the chain is sent again, as it is now.
    d.apply({ ops: [{ op: "set", id: "a", path: "name", value: "A" }], actor: { type: "system" }, label: "t", id: "t" } as Transaction);
    relayoutWith(chains, d, { a: { size: { w: 70, h: 10 } } }, null);
    expect(log.slice(3)).toEqual(["free 1", "new 2: row a", "relayout 2: a / a"]);
    chains.clear();
    expect(log.at(-1)).toBe("free 2");
  });
});
