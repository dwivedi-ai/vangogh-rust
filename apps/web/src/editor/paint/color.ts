import type { BlendMode, Color, ColorProfile, Paint } from "@vangogh/engine";
import { to255 as byte } from "../../lib/colorMath";
import { imageCss } from "./images";

// Color helpers shared by the panels, overlays and the renderer. Colors are sRGB floats 0–1.


/**
 * The open document's colour profile (P3.8b): its colours are values in this space, so CSS shows
 * them as `color(display-p3 …)` in a Display P3 file. Set by `useColorProfile`.
 */
let profile: ColorProfile = "srgb";

/** Follow the document's colour profile; true when it changed. */
export function setColorProfile(p: ColorProfile): boolean {
  const changed = p !== profile;
  profile = p;
  return changed;
}

/** CSS color for a document color, with an extra alpha multiplier (paint opacity). */
export function colorToCss(c: Color, opacity = 1): string {
  const a = Math.round(Math.min(1, Math.max(0, c.a * opacity)) * 1000) / 1000;
  const alpha = a >= 1 ? "" : ` / ${a}`;
  if (profile === "displayP3") {
    const f = (v: number) => Math.round(v * 10000) / 10000;
    return `color(display-p3 ${f(c.r)} ${f(c.g)} ${f(c.b)}${alpha})`;
  }
  return `rgb(${byte(c.r)} ${byte(c.g)} ${byte(c.b)}${alpha})`;
}

/** "#RRGGBB" (uppercase, alpha dropped) — what the panels show and commands accept. */
export function colorToHex(c: Color): string {
  return `#${[c.r, c.g, c.b].map((v) => byte(v).toString(16).padStart(2, "0")).join("").toUpperCase()}`;
}

export type GradientPaint = Extract<Paint, { type: "gradient" }>;

const GRADIENT_KINDS: ReadonlySet<string> = new Set(["linear", "radial", "angular", "diamond"] satisfies GradientPaint["kind"][]);

/**
 * Whether this build knows a paint. A document from a newer server may hold paint types or
 * gradient kinds this client can't draw: they're skipped (as Rust does), never crashed on.
 */
export function isKnownPaint(p: Paint): boolean {
  return p.type === "solid" || p.type === "image" || (p.type === "gradient" && GRADIENT_KINDS.has(p.kind));
}

/** One color that stands for a paint (a gradient's first stop): swatches, contrast, digests. */
export function paintColor(p: Paint): Color {
  if (p.type === "solid") return p.color;
  if (p.type === "gradient" && isKnownPaint(p)) return sortedStops(p)[0]?.color ?? { r: 0, g: 0, b: 0, a: 1 };
  return { r: 0.5, g: 0.5, b: 0.5, a: 1 };
}

export const sortedStops = (p: GradientPaint) => [...p.stops].sort((a, b) => a.position - b.position);

const r2 = (v: number) => Math.round(v * 100) / 100;
const pct = (v: number) => `${r2(v * 100)}%`;

/** A gradient's color stops as CSS, sorted, with the paint's opacity folded in; `map` re-projects positions. */
export function cssStops(p: GradientPaint, map = (t: number) => t): string {
  return sortedStops(p)
    .map((s) => `${colorToCss(s.color, p.opacity)} ${pct(map(Math.min(1, Math.max(0, s.position))))}`)
    .join(", ");
}

/** CSS angle of a direction (0deg = up, clockwise). */
function cssAngle(dx: number, dy: number): number {
  const a = r2((((Math.atan2(dx, -dy) * 180) / Math.PI) % 360 + 360) % 360);
  return a === 360 ? 0 : a;
}

/**
 * CSS for a paint in a box of `size` px (swatches, text fills, Inspect): a color, or the CSS
 * gradient closest to how Skia draws it — vangogh-codegen's `gradient_css`, from the handles in
 * pixels. Linear is exact (stops re-projected onto CSS's gradient line); radial is exact with
 * axis-aligned handles; angular starts where Skia's does (CSS sweeps evenly in the box, Skia in
 * handle space — the canvas draws it there); CSS has no diamond: it shows as radial.
 */
export function paintToCss(p: Paint, size: { w: number; h: number } = { w: 1, h: 1 }): string {
  if (!isKnownPaint(p)) return "transparent";
  if (p.type === "solid") return colorToCss(p.color, p.opacity);
  if (p.type === "image") return imageCss(p);
  const { w, h } = size;
  const at = (i: number, fx: number, fy: number) => ({ x: (p.handles[i]?.x ?? fx) * w, y: (p.handles[i]?.y ?? fy) * h });
  const c = at(0, 0.5, 0.5);
  const e = at(1, 1, 0.5);
  const v = at(2, 0.5, 1);
  const [ux, uy, vx, vy] = [e.x - c.x, e.y - c.y, v.x - c.x, v.y - c.y];
  const of = (x: number, total: number) => (total > 0 ? pct(x / total) : `${r2(x)}px`);
  // Skia blends the stored values; CSS blends `color()` stops in Oklab unless told otherwise.
  const space = profile === "displayP3" ? " in display-p3" : "";
  switch (p.kind) {
    case "linear": {
      const len = Math.hypot(ux, uy);
      if (len < 1e-9) return `linear-gradient(${space ? `${space.trim()}, ` : ""}${cssStops(p)})`;
      const [dx, dy] = [ux / len, uy / len];
      const line = Math.abs(w * dx) + Math.abs(h * dy);
      const off = (c.x - w / 2) * dx + (c.y - h / 2) * dy;
      return `linear-gradient(${cssAngle(ux, uy)}deg${space}, ${cssStops(p, (t) => (line > 1e-9 ? (off + t * len) / line + 0.5 : t))})`;
    }
    case "angular":
      return `conic-gradient(from ${cssAngle(ux, uy)}deg at ${of(c.x, w)} ${of(c.y, h)}${space}, ${cssStops(p)})`;
    default: {
      const [ru, rv] = [Math.hypot(ux, uy), Math.hypot(vx, vy)];
      const [rx, ry] = Math.abs(ux) <= 1e-6 * Math.max(ru, 1) && Math.abs(uy) > 1e-6 * Math.max(ru, 1) ? [rv, ru] : [ru, rv];
      return `radial-gradient(${of(rx, w)} ${of(ry, h)} at ${of(c.x, w)} ${of(c.y, h)}${space}, ${cssStops(p)})`;
    }
  }
}

/** Paints drawn bottom to top (hidden, fully transparent and unknown ones are skipped). */
export function visiblePaints(paints: readonly Paint[]): Paint[] {
  return paints.filter((p) => isKnownPaint(p) && p.visible && p.opacity > 0 && (p.type === "image" || (p.type === "gradient" ? p.stops.some((s) => s.color.a > 0) : p.color.a > 0)));
}

/** CSS `mix-blend-mode` for a layer blend mode (undefined = normal). */
export function blendCss(mode: BlendMode | undefined): string | undefined {
  return mode && mode !== "normal" ? mode.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`) : undefined;
}
