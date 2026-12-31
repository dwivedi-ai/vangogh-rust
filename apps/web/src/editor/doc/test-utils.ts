// Test helpers: build small documents tersely. Only imported by *.test.ts files.

import { DocMirror, type Affine, type Node, type NodeKind } from "@vangogh/engine";

export interface Spec extends Partial<Omit<Node, "id" | "kind" | "parent" | "transform" | "size">> {
  x?: number;
  y?: number;
  w?: number;
  h?: number;
  transform?: Affine;
  children?: Record<string, [NodeKind, Spec]>;
}

/**
 * `scene({ "1:1": ["frame", { x: 0, y: 0, w: 100, h: 100, children: {...} }] })` → a DocMirror with
 * document "0:0" and page "0:1". Sibling order follows object key order (first = bottom).
 */
export function scene(top: Record<string, [NodeKind, Spec]>): DocMirror {
  const nodes: Record<string, Node> = {};
  const base = (id: string, kind: NodeKind, parent: string | null, index: string): Node => ({
    id,
    kind,
    parent,
    index,
    name: id,
    visible: true,
    locked: false,
    transform: { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 },
    size: { w: 0, h: 0 },
    opacity: 1,
    fills: [],
    strokes: [],
    strokeWeight: 0,
    cornerRadius: 0,
    clipsContent: false,
  });
  nodes["0:0"] = base("0:0", "document", null, "a");
  nodes["0:1"] = { ...base("0:1", "page", "0:0", "a"), page: { background: { r: 0.1, g: 0.1, b: 0.1, a: 1 } } };
  const add = (parent: string, kids: Record<string, [NodeKind, Spec]>) => {
    Object.entries(kids).forEach(([id, [kind, spec]], i) => {
      const { x = 0, y = 0, w = 10, h = 10, transform, children, ...rest } = spec;
      nodes[id] = {
        ...base(id, kind, parent, `a${String(i).padStart(3, "0")}`),
        transform: transform ?? { a: 1, b: 0, c: 0, d: 1, e: x, f: y },
        size: { w, h },
        clipsContent: kind === "frame",
        ...rest,
      };
      if (children) add(id, children);
    });
  };
  add("0:1", top);
  return new DocMirror({ format: "vangogh/0", nodes });
}

export const PAGE = "0:1";
