import { describe, expect, it } from "vitest";
import { percent } from "../doc/richText";
import { featureToggles, lengthField, toLength } from "./TypographySection";

describe("typography length fields (UF2.8)", () => {
  it("reads value + unit across the selection, Mixed when either differs", () => {
    expect(lengthField([percent(150), percent(150)], "px")).toEqual({ value: 150, unit: "%" });
    expect(lengthField([24], "px")).toEqual({ value: 24, unit: "px" });
    expect(lengthField([undefined], "px")).toEqual({ value: 0, unit: "px" }); // Auto
    expect(lengthField([24, percent(24)], "px").value).toBe("mixed");
    expect(lengthField([24, 30], "px").value).toBe("mixed");
  });

  it("shows zero letter spacing as 0% (Figma's default unit), whatever unit stored it", () => {
    expect(lengthField([0], "%")).toEqual({ value: 0, unit: "%" });
    expect(lengthField([0, percent(0)], "%")).toEqual({ value: 0, unit: "%" });
    expect(lengthField([1.5], "%")).toEqual({ value: 1.5, unit: "px" });
  });

  it("writes px as a number and % as the percent object", () => {
    expect(toLength(24, "px")).toBe(24);
    expect(toLength(-2, "%")).toEqual(percent(-2));
    expect(toLength(3, undefined)).toBe(3);
  });
});

describe("OpenType toggles (P3.6e)", () => {
  it("lists only the features the font has, plus its stylistic sets, and keeps any that are set", () => {
    const tags = (has?: string[], set?: string[]) => featureToggles(has, set).map((f) => f.tag);
    expect(tags(["kern", "liga", "tnum", "ss02", "cv11"])).toEqual(["tnum", "liga", "ss02", "cv11"]);
    expect(featureToggles(["ss02"]).at(-1)!.label).toBe("Stylistic set 2");
    expect(tags(["kern"], ["zero"])).toEqual(["zero"]);
    expect(tags(undefined)).toContain("frac"); // font not installed: the common ones
    expect(tags([])).toEqual([]);
  });
});
