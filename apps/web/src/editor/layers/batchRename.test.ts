import { describe, expect, it } from "vitest";
import { renamed } from "./batchRename";

describe("batch rename", () => {
  const names = ["Rectangle 1", "Rectangle 2", "Card"];
  it("numbers, pads and keeps the current name", () => {
    expect(renamed(names, { match: "", to: "Item $n", start: 1 })).toEqual(["Item 1", "Item 2", "Item 3"]);
    expect(renamed(names, { match: "", to: "$&-$nn", start: 9 })).toEqual(["Rectangle 1-09", "Rectangle 2-10", "Card-11"]);
  });

  it("replaces only the match when one is given", () => {
    expect(renamed(names, { match: "Rectangle", to: "Box", start: 1 })).toEqual(["Box 1", "Box 2", "Card"]);
    expect(renamed(["a-a"], { match: "a", to: "b$n", start: 3 })).toEqual(["b3-b3"]);
  });
});
