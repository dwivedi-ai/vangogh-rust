import { DocMirror, type Document } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixture from "../../../../../crates/vangogh-render/tests/fixtures/export-bounds.json";
import { exportBounds } from "./index";

// The same document and answers as `vangogh_render::export_bounds` (crates/vangogh-render/tests/
// export_bounds.rs; H1.MIRR): PNG/PDF (native) and SVG (here) exports get the same size.
describe("export bounds (shared with Rust)", () => {
  const doc = new DocMirror(fixture.document as unknown as Document);
  for (const [id, want] of Object.entries(fixture.bounds as Record<string, { x: number; y: number; w: number; h: number }>)) {
    it(`${doc.get(id)!.name} (${id})`, () => {
      const b = exportBounds(doc, id);
      for (const k of ["x", "y", "w", "h"] as const) expect(b[k]).toBeCloseTo(want[k], 6);
    });
  }
});
