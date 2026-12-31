import type { Color, ColorStop, GradientKind, Paint, Vec2 } from "@vangogh/engine";
import { paintColor, sortedStops, type GradientPaint } from "./color";

/*
 * Gradient paint editing (P3.3), pure: switching paint types the way Figma does, and adding,
 * moving, recoloring and removing color stops. Handles are in box units (see `Paint`).
 */

export type PaintType = "solid" | GradientKind | "image";

export const PAINT_TYPES: { value: PaintType; label: string }[] = [
  { value: "solid", label: "Solid" },
  { value: "linear", label: "Linear" },
  { value: "radial", label: "Radial" },
  { value: "angular", label: "Angular" },
  { value: "diamond", label: "Diamond" },
  { value: "image", label: "Image" },
];

export const paintType = (p: Paint): PaintType => (p.type === "solid" ? "solid" : p.type === "image" ? "image" : p.kind);

/** Figma's default handles: linear runs top to bottom; the others grow from the center. */
function defaultHandles(kind: GradientKind): Vec2[] {
  return kind === "linear"
    ? [
        { x: 0.5, y: 0 },
        { x: 0.5, y: 1 },
        { x: 0, y: 0 },
      ]
    : [
        { x: 0.5, y: 0.5 },
        { x: 1, y: 0.5 },
        { x: 0.5, y: 1 },
      ];
}

/**
 * The paint as another type: solid → gradient fades its color out; gradient → solid keeps the
 * first stop. Becoming an image needs a picture, so the picker asks for one (`to === "image"`
 * returns the paint unchanged here).
 */
export function convertPaint(p: Paint, to: PaintType): Paint {
  if (paintType(p) === to || to === "image") return p;
  const visible = p.visible;
  if (to === "solid") {
    const c = paintColor(p);
    return { type: "solid", color: c, opacity: p.opacity, visible };
  }
  if (p.type === "gradient") return { ...p, kind: to, handles: defaultHandles(to) };
  const base = paintColor(p);
  const c = { ...base, a: base.a };
  return {
    type: "gradient",
    kind: to,
    stops: [
      { position: 0, color: c },
      { position: 1, color: { ...c, a: 0 } },
    ],
    handles: defaultHandles(to),
    opacity: p.opacity,
    visible,
  };
}

const lerp = (a: number, b: number, t: number) => a + (b - a) * t;

/** The gradient's color at `position` (between its stops). */
export function colorAt(p: GradientPaint, position: number): Color {
  const stops = sortedStops(p);
  if (position <= stops[0]!.position) return stops[0]!.color;
  for (let i = 1; i < stops.length; i++) {
    const a = stops[i - 1]!;
    const b = stops[i]!;
    if (position <= b.position) {
      const t = b.position === a.position ? 0 : (position - a.position) / (b.position - a.position);
      return { r: lerp(a.color.r, b.color.r, t), g: lerp(a.color.g, b.color.g, t), b: lerp(a.color.b, b.color.b, t), a: lerp(a.color.a, b.color.a, t) };
    }
  }
  return stops.at(-1)!.color;
}

const clamp01 = (v: number) => Math.min(1, Math.max(0, v));
const round4 = (v: number) => Math.round(v * 10000) / 10000;

/** Add a stop at `position` with the color the gradient already has there. Returns the paint and the new stop's index. */
export function addStop(p: GradientPaint, position: number): { paint: GradientPaint; index: number } {
  const pos = round4(clamp01(position));
  const stop: ColorStop = { position: pos, color: colorAt(p, pos) };
  return { paint: { ...p, stops: [...p.stops, stop] }, index: p.stops.length };
}

export function moveStop(p: GradientPaint, index: number, position: number): GradientPaint {
  return { ...p, stops: p.stops.map((s, i) => (i === index ? { ...s, position: round4(clamp01(position)) } : s)) };
}

export function recolorStop(p: GradientPaint, index: number, color: Color): GradientPaint {
  return { ...p, stops: p.stops.map((s, i) => (i === index ? { ...s, color } : s)) };
}

/** Remove a stop (a gradient keeps at least two). */
export function removeStop(p: GradientPaint, index: number): GradientPaint {
  return p.stops.length <= 2 ? p : { ...p, stops: p.stops.filter((_, i) => i !== index) };
}

/** Handles moved: index 0 (start/center), 1 (end), 2 (width). */
export function moveHandle(p: GradientPaint, index: number, to: Vec2): GradientPaint {
  const r = (v: number) => Math.round(v * 10000) / 10000;
  return { ...p, handles: p.handles.map((h, i) => (i === index ? { x: r(to.x), y: r(to.y) } : h)) };
}
