import type { ParagraphStyle, TextData } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixtures from "../../../../../crates/vangogh-render/tests/fixtures/list-markers.json";
import { listMarkers } from "./richText";

type Case = { name: string; characters: string; paragraphs: ParagraphStyle[]; markers: (string | null)[] };

// The same cases as `vangogh_render::list_markers` (crates/vangogh-render/tests/integration/list_markers.rs; H1 D12).
describe("list markers (shared with Rust)", () => {
  for (const c of fixtures as Case[]) {
    it(c.name, () => {
      const t = { characters: c.characters, paragraphs: c.paragraphs } as TextData;
      expect(listMarkers(t).map((m) => m ?? null)).toEqual(c.markers);
    });
  }
});
