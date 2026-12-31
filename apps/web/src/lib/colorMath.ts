import type { Color } from "@vangogh/engine";

/*
 * Color-model conversions for the color picker (P1.5.3). Everything is sRGB floats 0–1 with
 * hue in degrees [0, 360). HSB is Figma's name for HSV.
 */

export interface Hsv {
  h: number;
  s: number;
  v: number;
}

const clamp01 = (x: number) => Math.min(1, Math.max(0, x));

export function rgbToHsv({ r, g, b }: Pick<Color, "r" | "g" | "b">): Hsv {
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const d = max - min;
  let h = 0;
  if (d > 0) {
    if (max === r) h = ((g - b) / d) % 6;
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
    h *= 60;
    if (h < 0) h += 360;
  }
  return { h, s: max === 0 ? 0 : d / max, v: max };
}

export function hsvToRgb({ h, s, v }: Hsv): { r: number; g: number; b: number } {
  const hh = (((h % 360) + 360) % 360) / 60;
  const c = clamp01(v) * clamp01(s);
  const x = c * (1 - Math.abs((hh % 2) - 1));
  const m = clamp01(v) - c;
  const [r, g, b] = hh < 1 ? [c, x, 0] : hh < 2 ? [x, c, 0] : hh < 3 ? [0, c, x] : hh < 4 ? [0, x, c] : hh < 5 ? [x, 0, c] : [c, 0, x];
  return { r: r + m, g: g + m, b: b + m };
}

/**
 * HSV for a color, keeping `prev`'s hue (and saturation) where the color doesn't determine them
 * (greys and black), so dragging into a corner doesn't make the hue slider jump.
 */
export function hsvFor(c: Pick<Color, "r" | "g" | "b">, prev?: Hsv): Hsv {
  const next = rgbToHsv(c);
  if (!prev) return next;
  if (next.v === 0) return { h: prev.h, s: prev.s, v: 0 };
  if (next.s === 0) return { ...next, h: prev.h };
  return next;
}

export interface Hsl {
  h: number;
  s: number;
  l: number;
}

export function rgbToHsl(c: Pick<Color, "r" | "g" | "b">): Hsl {
  const { h, s, v } = rgbToHsv(c);
  const l = v * (1 - s / 2);
  return { h, s: l === 0 || l === 1 ? 0 : (v - l) / Math.min(l, 1 - l), l };
}

export function hslToRgb({ h, s, l }: Hsl): { r: number; g: number; b: number } {
  const ll = clamp01(l);
  const v = ll + clamp01(s) * Math.min(ll, 1 - ll);
  return hsvToRgb({ h, s: v === 0 ? 0 : 2 * (1 - ll / v), v });
}

/** The CSS a designer pastes: `rgb(…)`, or `rgba(…)` when not opaque (Figma's CSS colour model). */
export function colorToCssText(c: Color): string {
  const [r, g, b] = [to255(c.r), to255(c.g), to255(c.b)];
  const a = Math.round(clamp01(c.a) * 100) / 100;
  return a === 1 ? `rgb(${r}, ${g}, ${b})` : `rgba(${r}, ${g}, ${b}, ${a})`;
}

/**
 * Parse a CSS colour: hex, `rgb()`/`rgba()` and `hsl()`/`hsla()` in the comma or space syntax
 * (percent or plain numbers, `/ alpha`), and named colours through `named` (the browser's parser).
 * Null when it isn't a colour.
 */
export function parseCssColor(input: string, named: (s: string) => Color | null = namedColor): Color | null {
  const s = input.trim().toLowerCase();
  const hex = parseHex(s);
  if (hex) return hex;
  const m = /^(rgba?|hsla?)\(\s*([^)]*)\)$/.exec(s);
  if (!m) return /^[a-z]+$/.test(s) ? named(s) : null;
  const parts = m[2]!.split(/\s*[,/]\s*|\s+/).filter(Boolean);
  if (parts.length !== 3 && parts.length !== 4) return null;
  const num = (t: string, scale: number): number | null => {
    const pct = t.endsWith("%");
    const n = Number(pct ? t.slice(0, -1) : t.replace(/deg$/, ""));
    return Number.isFinite(n) ? (pct ? n / 100 : n / scale) : null;
  };
  const alpha = parts[3] === undefined ? 1 : num(parts[3], 1);
  if (alpha === null) return null;
  if (m[1]!.startsWith("rgb")) {
    const [r, g, b] = parts.slice(0, 3).map((t) => num(t, 255));
    if (r == null || g == null || b == null) return null;
    return { r: clamp01(r), g: clamp01(g), b: clamp01(b), a: clamp01(alpha) };
  }
  const h = Number(parts[0]!.replace(/deg$/, ""));
  const [sat, light] = parts.slice(1, 3).map((t) => (t.endsWith("%") ? num(t, 1) : num(t, 100)));
  if (!Number.isFinite(h) || sat == null || light == null) return null;
  return { ...hslToRgb({ h: ((h % 360) + 360) % 360, s: clamp01(sat), l: clamp01(light) }), a: clamp01(alpha) };
}

/** A named CSS colour ("rebeccapurple") through the browser's own parser; null without a canvas. */
function namedColor(name: string): Color | null {
  if (typeof document === "undefined") return null;
  const ctx = document.createElement("canvas").getContext?.("2d");
  if (!ctx) return null;
  ctx.fillStyle = "#010203";
  ctx.fillStyle = name;
  const out = String(ctx.fillStyle);
  return out === "#010203" && name !== "#010203" ? null : parseCssColor(out, () => null);
}

/** 0–255 integer channel. */
export const to255 = (x: number) => Math.round(clamp01(x) * 255);

/** Parse "#RGB" / "#RRGGBB" / "#RRGGBBAA" (with or without #). Null when invalid. */
export function parseHex(input: string): Color | null {
  const m = /^#?([0-9a-f]{3}|[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(input.trim());
  if (!m) return null;
  let h = m[1]!;
  if (h.length === 3) h = [...h].map((c) => c + c).join("");
  const n = (i: number) => parseInt(h.slice(i, i + 2), 16) / 255;
  return { r: n(0), g: n(2), b: n(4), a: h.length === 8 ? n(6) : 1 };
}

/** Distinct solid colors in some paints, most used first (for "colors on this page" swatches). */
export function commonColors(paints: Iterable<{ color: Color; opacity: number }>, limit = 18): Color[] {
  const counts = new Map<string, { c: Color; n: number }>();
  for (const p of paints) {
    const c = { ...p.color, a: p.color.a * p.opacity };
    const key = `${to255(c.r)},${to255(c.g)},${to255(c.b)},${to255(c.a)}`;
    const e = counts.get(key);
    if (e) e.n += 1;
    else counts.set(key, { c, n: 1 });
  }
  return [...counts.values()].sort((a, b) => b.n - a.n).slice(0, limit).map((e) => e.c);
}
