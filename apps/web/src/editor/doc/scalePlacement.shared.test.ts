import { DocMirror, type Document } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixtures from "../../../../../crates/vangogh-commands/tests/fixtures/scale-placement.json";
import { scaleOverrides } from "./scale";

type Case = { name: string; factor: number; origin: { x: number; y: number }; roots: string[]; document: Document; expect: Record<string, [number, number, number, number]> };

// The same cases as `node.scale` (crates/vangogh-commands/src/tests/shared.rs; H1.MIRR): the live
// preview puts every layer where the command will (position in its parent, and size).
describe("scale preview placement (shared with node.scale)", () => {
  for (const c of fixtures as unknown as Case[]) {
    it(c.name, () => {
      const doc = new DocMirror(c.document);
      const o = scaleOverrides(doc, c.roots, c.factor, c.origin);
      const got: Record<string, number[]> = {};
      for (const name of Object.keys(c.expect)) {
        const n = Object.values(c.document.nodes).find((x) => x.name === name)!;
        const t = o[n.id]?.transform ?? n.transform;
        const s = o[n.id]?.size ?? n.size;
        got[name] = [t.e, t.f, s.w, s.h];
      }
      expect(got).toEqual(c.expect);
    });
  }
});
