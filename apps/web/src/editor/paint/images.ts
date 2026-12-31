import { imageAssetUrl } from "../../api/assets";
import type { ImageFilters, ImageScaleMode, Paint } from "@vangogh/engine";

/*
 * Image paints (P3.4): their pixels live in the project's blob store on the server
 * (`/api/files/:id/blobs/:hash`, content-addressed and cached forever). The open file sets the
 * base so the renderer, panels and export can turn a hash into a URL.
 */

export type ImagePaint = Extract<Paint, { type: "image" }>;

let fileId: string | null = null;

/** The file whose project serves blobs (set by the editor when a file opens). */
export function setImageFile(id: string | null): void {
  fileId = id;
}

export const currentImageFile = () => fileId;

let versionId: string | null = null;

/** While a version is previewed (versions/history.ts), its images come from it: the blob store may no longer have them. */
export function setImageVersion(id: string | null): void {
  versionId = id;
}

export function imageUrl(hash: string): string {
  return fileId ? imageAssetUrl(fileId, versionId, hash) : "";
}

type Affine6 = { a: number; b: number; c: number; d: number; e: number; f: number };

/** `outer ∘ inner` (apply `inner` first). */
const compose = (o: Affine6, i: Affine6): Affine6 => ({
  a: o.a * i.a + o.c * i.b,
  b: o.b * i.a + o.d * i.b,
  c: o.a * i.c + o.c * i.d,
  d: o.b * i.c + o.d * i.d,
  e: o.a * i.e + o.c * i.f + o.e,
  f: o.b * i.e + o.d * i.f + o.f,
});

/** Cos and sin of a turn in degrees, exact for quarter turns. */
function turnOf(deg: number): [number, number] {
  if (((deg % 90) + 90) % 90 === 0) {
    const q = (((Math.round(deg / 90) % 4) + 4) % 4) as 0 | 1 | 2 | 3;
    return ([[1, 0], [0, 1], [-1, 0], [0, -1]] as const)[q] as [number, number];
  }
  const r = (deg * Math.PI) / 180;
  return [Math.cos(r), Math.sin(r)];
}

/**
 * Affine (a, b, c, d, e, f) placing image pixels in a `w`×`h` box, the picture turned by its
 * `rotation` (degrees clockwise) first — same math as Rust `image_placement` (fixture image-paint.json).
 */
export function imagePlacement(p: Pick<ImagePaint, "width" | "height" | "scaleMode" | "scale" | "crop" | "rotation">, w: number, h: number): Affine6 {
  const iw0 = Math.max(1, p.width);
  const ih0 = Math.max(1, p.height);
  const [cos, sin] = turnOf(p.rotation ?? 0);
  const iw = iw0 * Math.abs(cos) + ih0 * Math.abs(sin);
  const ih = iw0 * Math.abs(sin) + ih0 * Math.abs(cos);
  const turn: Affine6 = { a: cos, b: sin, c: -sin, d: cos, e: iw / 2 - ((cos * iw0) / 2 - (sin * ih0) / 2), f: ih / 2 - ((sin * iw0) / 2 + (cos * ih0) / 2) };
  const centered = (s: number) => ({ a: s, b: 0, c: 0, d: s, e: (w - iw * s) / 2, f: (h - ih * s) / 2 });
  let place: Affine6;
  switch (p.scaleMode as ImageScaleMode) {
    case "fit":
      place = centered(Math.min(w / iw, h / ih));
      break;
    case "crop": {
      const c = p.crop ?? { x: 0, y: 0, w: 1, h: 1 };
      const sx = w / Math.max(1e-9, c.w * iw);
      const sy = h / Math.max(1e-9, c.h * ih);
      place = { a: sx, b: 0, c: 0, d: sy, e: -c.x * iw * sx, f: -c.y * ih * sy };
      break;
    }
    case "tile":
      place = { a: p.scale, b: 0, c: 0, d: p.scale, e: 0, f: 0 };
      break;
    default:
      place = centered(Math.max(w / iw, h / ih));
  }
  return compose(place, turn);
}

/** The turned picture's size (what fill/fit/crop work on). */
function turnedSize(p: Pick<ImagePaint, "width" | "height" | "rotation">): { w: number; h: number } {
  const [cos, sin] = turnOf(p.rotation ?? 0);
  return { w: p.width * Math.abs(cos) + p.height * Math.abs(sin), h: p.width * Math.abs(sin) + p.height * Math.abs(cos) };
}

/** The part of the (turned) image Fill mode shows in a `w`×`h` box, as a crop rect (switching Fill → Crop keeps the look, like Figma). */
export function fillCrop(p: Pick<ImagePaint, "width" | "height" | "rotation">, w: number, h: number) {
  const t = turnedSize(p);
  const s = Math.max(w / t.w, h / t.h);
  const cw = Math.min(1, w / (t.w * s));
  const ch = Math.min(1, h / (t.h * s));
  return { x: (1 - cw) / 2, y: (1 - ch) / 2, w: cw, h: ch };
}

/** Adjustment names in Figma's order (Rust `IMAGE_FILTER_NAMES`). */
export const IMAGE_FILTER_NAMES = ["exposure", "contrast", "saturation", "temperature", "tint", "highlights", "shadows"] as const;

export const isNeutral = (f: ImageFilters | undefined | null): boolean => !f || IMAGE_FILTER_NAMES.every((k) => !f[k]);

/** The adjustments' row-major 4×5 colour matrix (Rust `ImageFilters::color_matrix`; SVG `feColorMatrix` values). */
export function filterMatrix(f: ImageFilters): number[] {
  type M = number[][];
  const id = (k: [number, number, number]): M => {
    const m = [0, 1, 2, 3].map(() => [0, 0, 0, 0, 0]);
    k.forEach((v, i) => (m[i]![i] = v));
    m[3]![3] = 1;
    return m;
  };
  const then = (a: M, b: M): M =>
    [0, 1, 2, 3].map((i) => [0, 1, 2, 3, 4].map((j) => [0, 1, 2, 3].reduce((s, k) => s + b[i]![k]! * a[k]![j]!, 0) + (j === 4 ? b[i]![4]! : 0)));
  const e = 2 ** (f.exposure ?? 0);
  const k = 1 + (f.contrast ?? 0);
  const contrast = id([k, k, k]);
  for (let i = 0; i < 3; i++) contrast[i]![4] = (1 - k) / 2;
  const s = 1 + (f.saturation ?? 0);
  const luma = [0.2126, 0.7152, 0.0722];
  const sat = id([1, 1, 1]);
  for (let i = 0; i < 3; i++) for (let j = 0; j < 3; j++) sat[i]![j] = (1 - s) * luma[j]! + (i === j ? s : 0);
  const t = f.temperature ?? 0;
  const g = f.tint ?? 0;
  const warm = id([1 + 0.2 * t, 1 - 0.2 * g, 1 - 0.2 * t]);
  return then(then(then(id([e, e, e]), contrast), sat), warm).flat();
}

/** The highlights/shadows tone curve (Rust `ImageFilters::tone`). */
function tone(f: ImageFilters, x: number): number {
  const dark = x * (1 - x) * (1 - x) * 6.75;
  const light = x * x * (1 - x) * 6.75;
  return Math.min(1, Math.max(0, x + 0.25 * ((f.shadows ?? 0) * dark + (f.highlights ?? 0) * light)));
}

/** The tone curve at `n` evenly spaced points (SVG `feFuncR` `tableValues`). */
export const toneTable = (f: ImageFilters, n: number): number[] => Array.from({ length: n }, (_, i) => tone(f, i / Math.max(1, n - 1)));

/** CSS background for an image paint in a box (swatches, text fills). */
export function imageCss(p: ImagePaint): string {
  const url = imageUrl(p.hash);
  if (!url) return "rgb(128 128 128)";
  const size = p.scaleMode === "fit" ? "contain" : p.scaleMode === "tile" ? `${Math.round(p.width * p.scale)}px ${Math.round(p.height * p.scale)}px` : "cover";
  return `url("${url}") ${p.scaleMode === "tile" ? "0 0" : "center"} / ${size} ${p.scaleMode === "tile" ? "repeat" : "no-repeat"}`;
}
