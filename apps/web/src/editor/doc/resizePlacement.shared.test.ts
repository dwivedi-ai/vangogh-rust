import type { Document, Node } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixtures from "../../../../../crates/vangogh-commands/tests/fixtures/resize-placement.json";
import { constraintOverrides } from "./layout";

type Case = { name: string; target: string; w: number; h: number; document: Document; expect: Record<string, [number, number, number, number]> };

// The same cases as `node.resize` (crates/vangogh-commands/src/tests/shared.rs; H1.MIRR): while a
// group or frame is resized, the preview puts what it holds where the command will.
describe("resize preview placement (shared with node.resize)", () => {
  for (const c of fixtures as unknown as Case[]) {
    it(c.name, () => {
      const nodes = Object.values(c.document.nodes) as Node[];
      const tree = {
        get: (id: string) => nodes.find((n) => n.id === id),
        children: (id: string) => nodes.filter((n) => n.parent === id).sort((a, b) => (a.index < b.index ? -1 : 1)).map((n) => n.id),
      };
      const target = nodes.find((n) => n.name === c.target)!;
      const o = constraintOverrides(tree, target.id, target.size, { w: c.w, h: c.h });
      const got: Record<string, number[]> = {};
      for (const name of Object.keys(c.expect)) {
        const n = nodes.find((x) => x.name === name)!;
        const t = o[n.id]?.transform ?? n.transform;
        const s = o[n.id]?.size ?? n.size;
        got[name] = [t.e, t.f, s.w, s.h];
      }
      expect(got).toEqual(c.expect);
    });
  }
});
