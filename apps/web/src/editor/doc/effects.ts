import type { Effect, Node } from "@vangogh/engine";
import { frameLike } from "./kinds";
import { visiblePaints } from "../paint/color";
import { layerCapReach, shapeD } from "../export/svg/shapes";

/*
 * Layer effects → an SVG filter (P3.5) for the SVG export (the canvas draws them in the engine).
 * Drop shadows go under the layer, inner shadows over it, then a layer blur blurs the result —
 * Figma's order. Blur is Figma's radius (≈ 2σ). Background blur needs the native renderer (it
 * blurs what's behind the layer), so it's ignored here.
 */

interface FilterPrimitive {
  tag: string;
  attrs: Record<string, string | number>;
}

interface EffectFilter {
  /** Region in the layer's local coordinates (userSpaceOnUse). */
  x: number;
  y: number;
  width: number;
  height: number;
  prims: FilterPrimitive[];
}

const r3 = (v: number) => Math.round(v * 1000) / 1000;
const rgb = (c: { r: number; g: number; b: number }) => `rgb(${Math.round(c.r * 255)} ${Math.round(c.g * 255)} ${Math.round(c.b * 255)})`;

const EFFECT_TYPES: ReadonlySet<string> = new Set(["dropShadow", "innerShadow", "layerBlur", "backgroundBlur"] satisfies Effect["type"][]);

/** Whether this build knows an effect type (a newer server's unknown effects are skipped, as Rust does). */
export const isKnownEffect = (e: Effect): boolean => EFFECT_TYPES.has(e.type);

/** Visible effects this build can draw, bottom to top. */
function visibleEffects(n: Pick<Node, "effects">): Effect[] {
  return (n.effects ?? []).filter((e) => e.visible && isKnownEffect(e));
}

/**
 * How far a layer's shadows and blur reach past what it draws — Rust's `effects::padding`, which
 * sizes exports (inner shadows and background blur stay inside the layer).
 */
export function effectPadding(n: Pick<Node, "effects">): number {
  let pad = 0;
  for (const e of visibleEffects(n)) {
    if (e.type === "dropShadow") pad = Math.max(pad, Math.max(Math.abs(e.x), Math.abs(e.y)) + e.blur * 1.5 + Math.max(0, e.spread) + 2);
    else if (e.type === "layerBlur") pad = Math.max(pad, e.blur * 1.5 + 2);
  }
  return pad;
}

/**
 * How far outside the box an inner shadow reads: it's made from everything outside the shape,
 * blurred and offset, so the filter region must hold that much of the outside, or the blur reads
 * nothing past the box and the shadow fades out at straight edges (Skia's flood is unbounded).
 * It draws only inside the shape, so exports aren't sized by it (`effectPadding`).
 */
function innerShadowReach(n: Pick<Node, "effects">): number {
  let reach = 0;
  for (const e of visibleEffects(n)) {
    if (e.type === "innerShadow") reach = Math.max(reach, Math.max(Math.abs(e.x), Math.abs(e.y)) + e.blur * 1.5 + Math.abs(e.spread) + 2);
  }
  return reach;
}

/** Fields that decide where a layer draws (its filter region). */
export type FilterNode = Pick<Node, "effects" | "size" | "kind" | "clipsContent" | "strokes" | "strokeWeight" | "strokeStyle" | "line" | "vector">;

/** A layer's filled outline, which cuts its drop shadows out (`shapeD`). */
type ShadowCutout = { d: string; evenodd: boolean };

/**
 * What cuts a drop shadow out under a layer (Figma's default, CAT.2; Skia's `shape_mask`): its
 * filled outline, whose coverage is the mask whatever its paints' opacity. Null for layers without
 * a filled outline (text, groups, strokes only): they cut by what they draw.
 */
export function shadowCutout(n: Node): ShadowCutout | null {
  return n.kind !== "text" && visiblePaints(n.fills).length ? shapeD(n) : null;
}

/** Half-size of an unbounded filter region (as for masks): far past anything on a canvas. */
const UNBOUNDED = 1_000_000;

/**
 * How far a layer's own drawing can reach past its box: a line's caps and arrowheads (the export
 * rule), or a stroke — up to 4× its weight, for an outside stroke's miter joins at SVG's limit.
 */
function inkReach(n: FilterNode): number {
  if (n.kind === "line") return layerCapReach(n);
  if (!n.strokes.some((p) => p.visible)) return 0;
  const w = n.strokeStyle?.weights;
  return Math.max(Math.max(n.strokeWeight, w ? Math.max(w.top, w.right, w.bottom, w.left) : 0) * 4, layerCapReach(n));
}

/**
 * The filter for a layer's visible effects, or null when there's nothing to draw. Its region holds
 * everything the layer draws plus the effects' reach: strokes and arrowheads past the box, and for
 * groups and unclipped frames their layers wherever they are (unbounded).
 */
export function effectFilter(n: FilterNode, cutout: ShadowCutout | null = null): EffectFilter | null {
  const fx = visibleEffects(n).filter((e) => e.type !== "backgroundBlur");
  if (!fx.length) return null;
  const prims: FilterPrimitive[] = [];
  const merge: string[] = [];
  const over: string[] = [];
  fx.forEach((e, i) => {
    if (e.type === "layerBlur") return;
    const id = `fx${i}`;
    if (e.type === "dropShadow") {
      let src = "SourceAlpha";
      if (e.spread) {
        prims.push({ tag: "feMorphology", attrs: { in: src, operator: e.spread > 0 ? "dilate" : "erode", radius: r3(Math.abs(e.spread)), result: `${id}m` } });
        src = `${id}m`;
      }
      prims.push({ tag: "feGaussianBlur", attrs: { in: src, stdDeviation: r3(e.blur / 2), result: `${id}b` } });
      prims.push({ tag: "feOffset", attrs: { in: `${id}b`, dx: r3(e.x), dy: r3(e.y), result: `${id}o` } });
      prims.push({ tag: "feFlood", attrs: { "flood-color": rgb(e.color), "flood-opacity": r3(e.color.a), result: `${id}c` } });
      if (e.showShadowBehindNode) {
        prims.push({ tag: "feComposite", attrs: { in: `${id}c`, in2: `${id}o`, operator: "in", result: id } });
      } else {
        // Figma's default: the layer's shape cuts the shadow out by its coverage (CAT.2; Skia's
        // `shape_mask`): its outline drawn anti-aliased, else what the layer draws.
        const { w, h } = n.size;
        if (cutout && w > 0 && h > 0 && !prims.some((pr) => pr.attrs.result === "fxshape")) {
          const shape = `<svg xmlns="http://www.w3.org/2000/svg" width="${r3(w)}" height="${r3(h)}" viewBox="0 0 ${r3(w)} ${r3(h)}"><path d="${cutout.d}"${cutout.evenodd ? ' fill-rule="evenodd"' : ""}/></svg>`;
          prims.push({ tag: "feImage", attrs: { href: `data:image/svg+xml,${encodeURIComponent(shape)}`, x: 0, y: 0, width: r3(w), height: r3(h), preserveAspectRatio: "none", result: "fxshape" } });
        }
        prims.push({ tag: "feComposite", attrs: { in: `${id}c`, in2: `${id}o`, operator: "in", result: `${id}s` } });
        prims.push({ tag: "feComposite", attrs: { in: `${id}s`, in2: prims.some((pr) => pr.attrs.result === "fxshape") ? "fxshape" : "SourceAlpha", operator: "out", result: id } });
      }
      merge.push(id);
    } else {
      // Inner: shadow of everything outside the shape, kept inside the shape.
      prims.push({ tag: "feFlood", attrs: { "flood-color": "#000", "flood-opacity": 1, result: `${id}f` } });
      prims.push({ tag: "feComposite", attrs: { in: `${id}f`, in2: "SourceAlpha", operator: "out", result: `${id}i` } });
      let src = `${id}i`;
      if (e.spread) {
        prims.push({ tag: "feMorphology", attrs: { in: src, operator: e.spread > 0 ? "dilate" : "erode", radius: r3(Math.abs(e.spread)), result: `${id}m` } });
        src = `${id}m`;
      }
      prims.push({ tag: "feGaussianBlur", attrs: { in: src, stdDeviation: r3(e.blur / 2), result: `${id}b` } });
      prims.push({ tag: "feOffset", attrs: { in: `${id}b`, dx: r3(e.x), dy: r3(e.y), result: `${id}o` } });
      prims.push({ tag: "feFlood", attrs: { "flood-color": rgb(e.color), "flood-opacity": r3(e.color.a), result: `${id}c` } });
      prims.push({ tag: "feComposite", attrs: { in: `${id}c`, in2: `${id}o`, operator: "in", result: `${id}s` } });
      prims.push({ tag: "feComposite", attrs: { in: `${id}s`, in2: "SourceAlpha", operator: "in", result: id } });
      over.push(id);
    }
  });
  const blur = fx.find((e) => e.type === "layerBlur");
  if (merge.length || over.length) {
    prims.push({ tag: "feMerge", attrs: { result: "fxall" } });
  }
  if (blur) prims.push({ tag: "feGaussianBlur", attrs: { in: merge.length || over.length ? "fxall" : "SourceGraphic", stdDeviation: r3(blur.blur / 2) } });
  const open = n.kind === "group" || (frameLike(n) && !n.clipsContent);
  const p = open ? UNBOUNDED : Math.ceil(Math.max(inkReach(n) + effectPadding(n), innerShadowReach(n)));
  return {
    x: -p,
    y: -p,
    width: r3(n.size.w + p * 2),
    height: r3(n.size.h + p * 2),
    prims: prims.map((pr) => (pr.tag === "feMerge" ? { ...pr, attrs: { ...pr.attrs, nodes: [...merge, "SourceGraphic", ...over].join(" ") } } : pr)),
  };
}

/** SVG markup of a filter (for export), with `<feMergeNode>` children expanded. */
export function filterMarkup(id: string, f: EffectFilter): string {
  const attrs = (a: Record<string, string | number>) =>
    Object.entries(a)
      .filter(([k]) => k !== "nodes")
      .map(([k, v]) => ` ${k}="${v}"`)
      .join("");
  const body = f.prims
    .map((p) =>
      p.tag === "feMerge"
        ? `<feMerge${attrs(p.attrs)}>${String(p.attrs.nodes)
            .split(" ")
            .map((n) => `<feMergeNode in="${n}"/>`)
            .join("")}</feMerge>`
        : `<${p.tag}${attrs(p.attrs)}/>`,
    )
    .join("");
  return `<filter id="${id}" x="${f.x}" y="${f.y}" width="${f.width}" height="${f.height}" filterUnits="userSpaceOnUse" color-interpolation-filters="sRGB">${body}</filter>`;
}

/** CSS for the Inspect tab (box-shadow / filter / backdrop-filter). */
export function effectsCss(n: Pick<Node, "effects">): string[] {
  const fx = visibleEffects(n);
  const px = (v: number) => `${r3(v)}px`;
  const col = (c: { r: number; g: number; b: number; a: number }) => `rgb(${Math.round(c.r * 255)} ${Math.round(c.g * 255)} ${Math.round(c.b * 255)} / ${r3(c.a)})`;
  const shadows = fx
    .filter((e) => e.type === "dropShadow" || e.type === "innerShadow")
    .reverse() // CSS lists the top shadow first
    .map((e) => (e.type === "dropShadow" || e.type === "innerShadow" ? `${e.type === "innerShadow" ? "inset " : ""}${px(e.x)} ${px(e.y)} ${px(e.blur)} ${px(e.spread)} ${col(e.color)}` : ""));
  const out: string[] = [];
  if (shadows.length) out.push(`box-shadow: ${shadows.join(", ")};`);
  const blur = fx.find((e) => e.type === "layerBlur");
  if (blur) out.push(`filter: blur(${px(blur.blur / 2)});`);
  const bg = fx.find((e) => e.type === "backgroundBlur");
  if (bg) out.push(`backdrop-filter: blur(${px(bg.blur / 2)});`);
  return out;
}
