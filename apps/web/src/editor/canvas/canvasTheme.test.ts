import { describe, expect, it } from "vitest";
import { canvasTheme } from "./pageBackground";

const grey = (v: number, a = 1) => ({ r: v, g: v, b: v, a });

describe("canvasTheme", () => {
  it("keeps the app theme when the page colour suits it", () => {
    expect(canvasTheme(grey(0.118), "dark", "comfortable")).toBeUndefined();
    expect(canvasTheme(grey(0.118), "dark-high-contrast", "compact")).toBeUndefined();
    expect(canvasTheme(grey(0.96), "light", "comfortable")).toBeUndefined();
    expect(canvasTheme(undefined, "light", "comfortable")).toBeUndefined();
  });
  it("matches a contrasting page so canvas labels stay legible", () => {
    expect(canvasTheme(grey(0.118), "light", "comfortable")).toBe("dark");
    expect(canvasTheme(grey(0.96), "dark", "compact")).toBe("light compact");
  });
  it("ignores a mostly transparent page colour", () => {
    expect(canvasTheme(grey(0.1, 0.2), "light", "comfortable")).toBeUndefined();
  });
});
