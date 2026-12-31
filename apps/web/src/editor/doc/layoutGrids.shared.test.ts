import type { LayoutGrid } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixtures from "../../../../../crates/vangogh-schema/tests/fixtures/layout-grids.json";
import { gridBands } from "./layoutGrids";

// The same cases as crates/vangogh-schema/tests/integration/layout_grids.rs (`BLESS=1` there regenerates them).
// The fixture leaves out fields serde defaults; fill them in the same way.
const DEFAULTS = { align: "stretch", size: 10, gutter: 0, margin: 0, color: { r: 1, g: 0, b: 0, a: 0.1 }, visible: true };

describe("layout grid bands (shared with Rust)", () => {
  for (const c of fixtures as { grid: Partial<LayoutGrid>; extent: number; expect: [number, number][] }[]) {
    it(`${JSON.stringify(c.grid)} over ${c.extent}`, () => {
      const got = gridBands({ ...DEFAULTS, ...c.grid } as LayoutGrid, c.extent);
      expect(got.length).toBe(c.expect.length);
      got.forEach(([s, l], i) => {
        expect(s).toBeCloseTo(c.expect[i]![0], 9);
        expect(l).toBeCloseTo(c.expect[i]![1], 9);
      });
    });
  }
});
