import { describe, expect, it } from "vitest";
import { inFolders } from "./folders";

const byName = (names: string[]) => inFolders(names, (n) => n.split("/").slice(0, -1));

describe("inFolders", () => {
  it("lists a folder once, where it first appears (L3)", () => {
    expect(byName(["Brand/a", "Other", "Brand/b"])).toEqual(["Brand/a", "Brand/b", "Other"]);
    expect(byName(["Other", "Brand/a", "Top", "Brand/b"])).toEqual(["Other", "Top", "Brand/a", "Brand/b"]);
  });

  it("keeps subfolders inside their folder, in first-appearance order", () => {
    expect(byName(["A/B/C/x", "A/D/y", "A/B/z", "Q/w", "A/B/C/v"])).toEqual(["A/B/C/x", "A/B/C/v", "A/B/z", "A/D/y", "Q/w"]);
    expect(byName(["A/x", "A/B/y", "A/z"])).toEqual(["A/x", "A/z", "A/B/y"]);
  });

  it("changes nothing when folders are already together", () => {
    const names = ["a", "b", "F/c", "F/G/d", "H/e"];
    expect(byName(names)).toEqual(names);
  });
});
