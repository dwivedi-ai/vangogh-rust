import type { Constraints } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixtures from "../../../../../crates/vangogh-doc/tests/fixtures/constraints.json";
import { constrainedBox } from "./layout";

type Box = { x: number; y: number; w: number; h: number };
type Case = { old: { w: number; h: number }; new: { w: number; h: number }; box: Box; constraints: Constraints; expect: Box };

// The same cases as `vangogh_doc::layout::constrained_box` (crates/vangogh-doc/tests/integration/constraints.rs; H1 D12).
describe("constraints (shared with Rust)", () => {
  for (const c of fixtures as Case[]) {
    const { horizontal, vertical } = c.constraints;
    it(`${horizontal}/${vertical} ${c.old.w}×${c.old.h} → ${c.new.w}×${c.new.h}`, () => {
      const got = constrainedBox(c.old, c.new, c.box, c.constraints);
      for (const k of ["x", "y", "w", "h"] as const) expect(got[k]).toBeCloseTo(c.expect[k], 9);
    });
  }
});
