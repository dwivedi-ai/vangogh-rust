import { describe, expect, it } from "vitest";
import { colorToCssText, commonColors, hslToRgb, hsvFor, hsvToRgb, parseCssColor, parseHex, rgbToHsl, rgbToHsv, to255 } from "./colorMath";

const rgb255 = (c: { r: number; g: number; b: number }) => [to255(c.r), to255(c.g), to255(c.b)];

describe("colorMath", () => {
  it("round-trips RGB ↔ HSV", () => {
    for (const hex of ["#1473E6", "#FF0000", "#00FF00", "#0000FF", "#808080", "#000000", "#FFFFFF", "#D9D9D9", "#7A3EF0"]) {
      const c = parseHex(hex)!;
      expect(rgb255(hsvToRgb(rgbToHsv(c)))).toEqual(rgb255(c));
    }
    expect(rgbToHsv({ r: 1, g: 0, b: 0 })).toEqual({ h: 0, s: 1, v: 1 });
    expect(rgbToHsv({ r: 0, g: 0, b: 1 }).h).toBe(240);
    expect(rgb255(hsvToRgb({ h: 120, s: 1, v: 0.5 }))).toEqual([0, 128, 0]);
  });

  it("keeps the hue for greys and black", () => {
    const prev = { h: 210, s: 0.8, v: 0.9 };
    expect(hsvFor({ r: 0, g: 0, b: 0 }, prev)).toEqual({ h: 210, s: 0.8, v: 0 });
    expect(hsvFor({ r: 0.5, g: 0.5, b: 0.5 }, prev)).toEqual({ h: 210, s: 0, v: 0.5 });
    expect(hsvFor({ r: 1, g: 0, b: 0 }, prev).h).toBe(0);
  });

  it("parses hex with alpha and rejects junk", () => {
    expect(parseHex("fff")).toEqual({ r: 1, g: 1, b: 1, a: 1 });
    expect(parseHex("#00000080")!.a).toBeCloseTo(128 / 255);
    expect(parseHex("#12")).toBeNull();
    expect(parseHex("zzzzzz")).toBeNull();
  });

  it("lists the most used colors first, folding paint opacity into alpha", () => {
    const red = { r: 1, g: 0, b: 0, a: 1 };
    const blue = { r: 0, g: 0, b: 1, a: 1 };
    const out = commonColors([
      { color: blue, opacity: 1 },
      { color: red, opacity: 1 },
      { color: red, opacity: 1 },
      { color: red, opacity: 0.5 },
    ]);
    expect(out).toEqual([red, blue, { ...red, a: 0.5 }]);
  });

  it("round-trips RGB ↔ HSL (UF2.26 P39)", () => {
    for (const hex of ["#1473E6", "#FF0000", "#808080", "#000000", "#FFFFFF", "#7A3EF0", "#2D9D78"]) {
      const c = parseHex(hex)!;
      expect(rgb255(hslToRgb(rgbToHsl(c)))).toEqual(rgb255(c));
    }
    expect(rgbToHsl({ r: 1, g: 0, b: 0 })).toEqual({ h: 0, s: 1, l: 0.5 });
    expect(rgbToHsl({ r: 1, g: 1, b: 1 })).toEqual({ h: 0, s: 0, l: 1 });
    expect(rgb255(hslToRgb({ h: 120, s: 1, l: 0.25 }))).toEqual([0, 128, 0]);
  });

  it("parses and prints CSS colours", () => {
    const rgba = (c: ReturnType<typeof parseCssColor>) => c && [...rgb255(c), Math.round(c.a * 100) / 100];
    expect(rgba(parseCssColor("rgb(20, 115, 230)"))).toEqual([20, 115, 230, 1]);
    expect(rgba(parseCssColor("rgba(20,115,230,0.5)"))).toEqual([20, 115, 230, 0.5]);
    expect(rgba(parseCssColor("rgb(20 115 230 / 40%)"))).toEqual([20, 115, 230, 0.4]);
    expect(rgba(parseCssColor("rgb(100%, 0%, 50%)"))).toEqual([255, 0, 128, 1]);
    expect(rgba(parseCssColor("hsl(120, 100%, 25%)"))).toEqual([0, 128, 0, 1]);
    expect(rgba(parseCssColor("hsla(240deg 100% 50% / 0.25)"))).toEqual([0, 0, 255, 0.25]);
    expect(rgba(parseCssColor(" #1473E6 "))).toEqual([20, 115, 230, 1]);
    expect(rgba(parseCssColor("tomato", (n) => (n === "tomato" ? { r: 1, g: 99 / 255, b: 71 / 255, a: 1 } : null)))).toEqual([255, 99, 71, 1]);
    expect(parseCssColor("rgb(1, 2)")).toBeNull();
    expect(parseCssColor("rgb(a, b, c)")).toBeNull();
    expect(parseCssColor("hsl(x, 1%, 1%)")).toBeNull();
    expect(parseCssColor("notacolor", () => null)).toBeNull();
    expect(colorToCssText({ r: 20 / 255, g: 115 / 255, b: 230 / 255, a: 1 })).toBe("rgb(20, 115, 230)");
    expect(colorToCssText({ r: 1, g: 0, b: 0, a: 0.5 })).toBe("rgba(255, 0, 0, 0.5)");
    // What the picker prints, it parses back.
    const c = { r: 0.3, g: 0.6, b: 0.9, a: 0.75 };
    expect(rgba(parseCssColor(colorToCssText(c)))).toEqual(rgba(c));
  });
});
