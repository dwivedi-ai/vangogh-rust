import { describe, expect, it } from "vitest";
import { elementLink } from "./links";

describe("elementLink", () => {
  it("opens the file with the element focused", () => {
    expect(elementLink("f_01", "3:17", "http://localhost:5173")).toBe("http://localhost:5173/files/f_01?node=3%3A17");
  });
});
