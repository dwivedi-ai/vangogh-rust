import { describe, expect, it } from "vitest";
import fixtures from "../../../../../crates/vangogh-geometry/tests/fixtures/svg-path.json";
import { parseSvgPath, toSvgD } from "./vectorPath";

// Rust also checks `bounds` (`path_bounds`); the web has no use for path bounds.
type Case = { d: string; svg: string | null };

// The same cases as `vangogh_geometry::path` (crates/vangogh-geometry/tests/svg_path.rs; H1 D12).
describe("SVG path data (shared with Rust)", () => {
  for (const c of fixtures as Case[]) {
    it(JSON.stringify(c.d), () => {
      let els;
      try {
        els = parseSvgPath(c.d);
      } catch {
        expect(c.svg).toBeNull();
        return;
      }
      expect(toSvgD(els)).toBe(c.svg);
    });
  }
});
