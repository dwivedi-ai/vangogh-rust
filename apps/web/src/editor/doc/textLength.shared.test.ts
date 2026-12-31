import type { TextData, TextLength } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixture from "../../../../../crates/vangogh-schema/tests/fixtures/text-length.json";
import { lengthEq, lengthPx, lineHeightPx, scaledLength } from "./richText";

// The same cases as `vangogh_schema::TextLength` (crates/vangogh-schema/tests/integration/text_length.rs; H1.MIRR).
type Len = TextLength;
describe("text lengths (shared with Rust)", () => {
  for (const c of fixture.lengths as { name: string; length: Len; fontSize: number; px: number; scaledBy3: Len }[]) {
    it(c.name, () => {
      expect(lengthPx(c.length, c.fontSize)).toBeCloseTo(c.px, 9);
      expect(scaledLength(c.length, 3)).toEqual(c.scaledBy3);
    });
  }
  it("compares like Rust's PartialEq", () => {
    for (const c of fixture.equal as { a: Len; b: Len; equal: boolean }[]) expect(lengthEq(c.a, c.b)).toBe(c.equal);
  });
  for (const c of fixture.lineHeight as { name: string; lineHeight: Len | null; fontSize: number; px: number | null }[]) {
    it(`line height: ${c.name}`, () => {
      const t = { characters: "Hi", fontFamily: "Geist", fontWeight: 400, fontSize: 16, letterSpacing: 0, align: "left", resize: "autoWidth", ...(c.lineHeight === null ? {} : { lineHeight: c.lineHeight }) } as TextData;
      expect(lineHeightPx(t, c.fontSize) ?? null).toBe(c.px);
    });
  }
});
