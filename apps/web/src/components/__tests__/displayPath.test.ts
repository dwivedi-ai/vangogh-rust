import { describe, expect, it } from "vitest";
import { folderName, shortPath } from "../displayPath";

describe("shortPath", () => {
  it("shows the home folder as ~", () => {
    expect(shortPath("/home/ada/vangogh-workspace")).toBe("~/vangogh-workspace");
    expect(shortPath("/Users/ada/Studio/vanGogh")).toBe("~/Studio/vanGogh");
    expect(shortPath("/home/ada")).toBe("~");
  });
  it("keeps the last two folders of a deep path", () => {
    expect(shortPath("/tmp/claude-1000/s/1/scratchpad/preview/root/workspace")).toBe("…/root/workspace");
    expect(shortPath("/home/ada/a/b/c/d")).toBe("…/c/d");
  });
  it("leaves short paths alone", () => {
    expect(shortPath("/srv/designs")).toBe("/srv/designs");
    expect(shortPath("/")).toBe("/");
  });
  it("handles Windows paths", () => {
    expect(shortPath("C:\\Users\\ada\\Designs")).toBe("~\\Designs");
  });
});

describe("folderName", () => {
  it("is the last folder", () => {
    expect(folderName("/home/ada/Studio/Checkout/")).toBe("Checkout");
    expect(folderName("C:\\Work\\Shop")).toBe("Shop");
  });
});
