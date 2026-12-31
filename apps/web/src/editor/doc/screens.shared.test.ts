import { DocMirror, type Document } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixture from "../../../../../crates/vangogh-doc/tests/fixtures/screens.json";

// The same document as crates/vangogh-doc/tests/integration/screens.rs (H1.MIRR): screens are frames on a page or
// directly in a section, not frames inside frames or groups.
describe("screens (shared with Doc::is_screen)", () => {
  const doc = new DocMirror(fixture.document as unknown as Document);
  const page = doc.pages()[0]!;

  it("counts frames on the page and in sections, nested ones too", () => {
    const ids = Object.keys(fixture.document.nodes).filter((id) => doc.isScreen(id)).sort();
    expect(ids).toEqual(fixture.screens);
  });

  it("lists a page's screens in canvas order, inside sections where they sit", () => {
    expect(doc.screens(page).map((id) => doc.get(id)!.name)).toEqual(["Welcome", "Email", "Settings"]);
  });
});
