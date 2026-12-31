import type { ImageFilters, ImageScaleMode, Rect } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixtures from "../../../../../crates/vangogh-schema/tests/fixtures/image-paint.json";
import { filterMatrix, imagePlacement, toneTable } from "./images";

// The same cases as crates/vangogh-schema/tests/integration/image_paint.rs (`BLESS=1` there regenerates them).
type Case = Record<string, unknown> & { kind: string; expect: unknown };

describe("image paints (shared with Rust)", () => {
  for (const c of fixtures as Case[]) {
    it(`${c.kind} ${JSON.stringify(c).slice(0, 90)}`, () => {
      if (c.kind === "placement") {
        const t = imagePlacement(
          { width: c.iw as number, height: c.ih as number, scaleMode: c.mode as ImageScaleMode, scale: c.scale as number, crop: (c.crop as Rect | null) ?? undefined, rotation: c.rotation as number },
          c.w as number,
          c.h as number,
        );
        [t.a, t.b, t.c, t.d, t.e, t.f].forEach((v, i) => expect(v).toBeCloseTo((c.expect as number[])[i]!, 5));
      } else {
        const f = c.filters as ImageFilters;
        const want = c.expect as { matrix: number[]; tone: number[] };
        filterMatrix(f).forEach((v, i) => expect(v).toBeCloseTo(want.matrix[i]!, 5));
        toneTable(f, 9).forEach((v, i) => expect(v).toBeCloseTo(want.tone[i]!, 5));
      }
    });
  }
});
