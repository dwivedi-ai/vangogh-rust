import { IDENTITY, multiply, type Affine, type Color, type ImageScaleMode, type Node, type NodeKind, type Paint, type StrokeCap, type StrokeJoin, type WindingRule } from "@vangogh/engine";
import { fillArea, networkFromPath, normalizeNetwork, transformNetwork } from "../doc/vector";
import { BUNDLED_FONT_FAMILY } from "../doc/richText";
import { parseSvgPath } from "../doc/vectorPath";

/*
 * SVG import (TODO P1.8.2, P1.8.2b): an SVG becomes a frame (its viewBox size) holding layers for
 * the shapes vanGogh can represent — rect, circle, ellipse, line, text, and path / polygon / polyline
 * as vectors (P3.1) — with fills, strokes (caps, joins), fill rules, opacity and transforms. A `<g>`
 * stays a group (with its opacity; its transform is baked into its layers and the server fits the
 * group's box around them, like Figma's import). An `<image>` becomes a rectangle with an image
 * fill once `attachImages` has uploaded its picture to the blob store. Anything else unknown is
 * counted and reported, not guessed. The result is a `node.paste` payload, so an import is one
 * undoable command like any paste.
 */

interface SvgImport {
  /** Frame + layers, ids unique within the list; the frame's transform is page space at (0, 0). */
  nodes: Node[];
  /** Size of the frame. */
  w: number;
  h: number;
  /** Elements that couldn't be imported yet, by tag (e.g. { path: 3 }). */
  skipped: Record<string, number>;
  /** `<image>` layers waiting for their picture (`attachImages`). */
  images: SvgImage[];
}

interface SvgImage {
  /** The rectangle that gets the image fill. */
  id: string;
  /** `href` as written: a `data:` URI or a URL. */
  href: string;
  scaleMode: ImageScaleMode;
  /** No width/height in the markup: the layer takes the picture's natural size. */
  natural: boolean;
}

/** An uploaded picture (the blob store's answer). */
export interface LoadedImage {
  hash: string;
  width: number;
  height: number;
}

export class SvgImportError extends Error {}

interface Style {
  fill: string | null;
  fillOpacity: number;
  stroke: string | null;
  strokeOpacity: number;
  strokeWidth: number;
  opacity: number;
  fontSize: number;
  fontFamily: string;
  fontWeight: number;
  fillRule: WindingRule;
  lineCap: StrokeCap;
  lineJoin: StrokeJoin;
}

const ROOT_STYLE: Style = {
  fill: "#000", fillOpacity: 1, stroke: null, strokeOpacity: 1, strokeWidth: 1, opacity: 1, fontSize: 16, fontFamily: BUNDLED_FONT_FAMILY, fontWeight: 400,
  fillRule: "nonzero", lineCap: "none", lineJoin: "miter",
};

const NAMED: Record<string, string> = {
  black: "#000000", white: "#ffffff", red: "#ff0000", green: "#008000", lime: "#00ff00", blue: "#0000ff", yellow: "#ffff00",
  cyan: "#00ffff", aqua: "#00ffff", magenta: "#ff00ff", fuchsia: "#ff00ff", gray: "#808080", grey: "#808080", silver: "#c0c0c0",
  maroon: "#800000", olive: "#808000", navy: "#000080", purple: "#800080", teal: "#008080", orange: "#ffa500",
};

/** A CSS color → sRGB 0–1 (hex, rgb()/rgba(), common names). Null for none/transparent/unknown. */
export function parseColor(raw: string | null | undefined): Color | null {
  if (!raw) return null;
  let v = raw.trim().toLowerCase();
  if (v === "none" || v === "transparent" || v.startsWith("url(")) return null;
  if (v === "currentcolor") v = "#000000";
  v = NAMED[v] ?? v;
  const hex = /^#([0-9a-f]{3,8})$/.exec(v)?.[1];
  if (hex && [3, 4, 6, 8].includes(hex.length)) {
    const full = hex.length <= 4 ? [...hex].map((c) => c + c).join("") : hex;
    const n = (i: number) => parseInt(full.slice(i, i + 2), 16) / 255;
    return { r: n(0), g: n(2), b: n(4), a: full.length === 8 ? n(6) : 1 };
  }
  const fn = /^rgba?\(([^)]*)\)$/.exec(v)?.[1];
  if (fn) {
    const parts = fn.split(/[\s,/]+/).filter(Boolean);
    if (parts.length < 3) return null;
    const ch = (p: string) => (p.endsWith("%") ? parseFloat(p) / 100 : parseFloat(p) / 255);
    const a = parts[3] === undefined ? 1 : parts[3].endsWith("%") ? parseFloat(parts[3]) / 100 : parseFloat(parts[3]);
    const c = { r: ch(parts[0]!), g: ch(parts[1]!), b: ch(parts[2]!), a };
    return Object.values(c).every((x) => Number.isFinite(x)) ? clampColor(c) : null;
  }
  return null;
}

const clamp01 = (x: number) => Math.min(1, Math.max(0, x));
const clampColor = (c: Color): Color => ({ r: clamp01(c.r), g: clamp01(c.g), b: clamp01(c.b), a: clamp01(c.a) });

const num = (el: Element, name: string, fallback = 0): number => {
  const v = parseFloat(el.getAttribute(name) ?? "");
  return Number.isFinite(v) ? v : fallback;
};

/** `transform="…"` → an affine (translate, scale, rotate, skewX/Y, matrix; composed left to right). */
export function parseTransform(raw: string | null): Affine {
  if (!raw) return IDENTITY;
  let m = IDENTITY;
  for (const [, fn, args] of raw.matchAll(/(matrix|translate|scale|rotate|skewX|skewY)\s*\(([^)]*)\)/g)) {
    const a = args!.split(/[\s,]+/).filter(Boolean).map(Number);
    let t: Affine = IDENTITY;
    switch (fn) {
      case "matrix":
        if (a.length === 6) t = { a: a[0]!, b: a[1]!, c: a[2]!, d: a[3]!, e: a[4]!, f: a[5]! };
        break;
      case "translate":
        t = { ...IDENTITY, e: a[0] ?? 0, f: a[1] ?? 0 };
        break;
      case "scale":
        t = { ...IDENTITY, a: a[0] ?? 1, d: a[1] ?? a[0] ?? 1 };
        break;
      case "rotate": {
        const r = ((a[0] ?? 0) * Math.PI) / 180;
        const rot = { a: Math.cos(r), b: Math.sin(r), c: -Math.sin(r), d: Math.cos(r), e: 0, f: 0 };
        const [cx = 0, cy = 0] = [a[1], a[2]];
        t = multiply(multiply({ ...IDENTITY, e: cx, f: cy }, rot), { ...IDENTITY, e: -cx, f: -cy });
        break;
      }
      case "skewX":
        t = { ...IDENTITY, c: Math.tan(((a[0] ?? 0) * Math.PI) / 180) };
        break;
      case "skewY":
        t = { ...IDENTITY, b: Math.tan(((a[0] ?? 0) * Math.PI) / 180) };
        break;
    }
    if (Object.values(t).every(Number.isFinite)) m = multiply(m, t);
  }
  return m;
}

/** Presentation attributes and inline `style` (inline wins), inherited from the parent style. */
function styleOf(el: Element, parent: Style): Style {
  const inline: Record<string, string> = {};
  for (const decl of (el.getAttribute("style") ?? "").split(";")) {
    const [k, v] = decl.split(":");
    if (k && v) inline[k.trim().toLowerCase()] = v.trim();
  }
  const get = (name: string) => inline[name] ?? el.getAttribute(name) ?? undefined;
  const float = (name: string, fallback: number) => {
    const v = parseFloat(get(name) ?? "");
    return Number.isFinite(v) ? v : fallback;
  };
  const weight = get("font-weight");
  return {
    fill: get("fill") ?? parent.fill,
    fillOpacity: float("fill-opacity", parent.fillOpacity),
    stroke: get("stroke") ?? parent.stroke,
    strokeOpacity: float("stroke-opacity", parent.strokeOpacity),
    strokeWidth: float("stroke-width", parent.strokeWidth),
    // Group opacity multiplies down onto the shapes (groups are flattened).
    opacity: parent.opacity * float("opacity", 1),
    fontSize: float("font-size", parent.fontSize),
    fontFamily: get("font-family")?.split(",")[0]?.replace(/["']/g, "").trim() || parent.fontFamily,
    fontWeight: weight === "bold" ? 700 : weight === "normal" ? 400 : float("font-weight", parent.fontWeight),
    fillRule: get("fill-rule") === "evenodd" ? "evenodd" : get("fill-rule") === "nonzero" ? "nonzero" : parent.fillRule,
    lineCap: ({ butt: "none", round: "round", square: "square" } as const)[get("stroke-linecap") as "butt"] ?? parent.lineCap,
    lineJoin: ({ miter: "miter", round: "round", bevel: "bevel" } as const)[get("stroke-linejoin") as "miter"] ?? parent.lineJoin,
  };
}

const solid = (color: Color, opacity: number): Paint => ({ type: "solid", color: { ...color, a: 1 }, opacity: clamp01(color.a * opacity), visible: true });

/** Turn SVG markup into a frame of layers. Throws `SvgImportError` for markup that isn't an SVG. */
export function svgToNodes(text: string, name = "SVG", fontFamily = BUNDLED_FONT_FAMILY): SvgImport {
  const parsed = new DOMParser().parseFromString(text, "image/svg+xml");
  const svg = parsed.documentElement;
  if (!svg || svg.nodeName.toLowerCase() !== "svg" || parsed.getElementsByTagName("parsererror").length) {
    throw new SvgImportError("That file isn't a readable SVG.");
  }
  const vb = (svg.getAttribute("viewBox") ?? "").split(/[\s,]+/).map(Number);
  const hasVb = vb.length === 4 && vb.every(Number.isFinite) && vb[2]! > 0 && vb[3]! > 0;
  const w = num(svg, "width", hasVb ? vb[2]! : 100) || 100;
  const h = num(svg, "height", hasVb ? vb[3]! : 100) || 100;
  // viewBox → frame space.
  const root: Affine = hasVb ? multiply({ ...IDENTITY, a: w / vb[2]!, d: h / vb[3]! }, { ...IDENTITY, e: -vb[0]!, f: -vb[1]! }) : IDENTITY;

  let seq = 1;
  const nextId = () => `1:${seq++}`;
  const frameId = nextId();
  const base = (kind: NodeKind, label: string, index: number, parent = frameId): Node => ({
    id: nextId(),
    kind,
    parent,
    index: `a${String(index).padStart(5, "0")}V`,
    name: label,
    visible: true,
    locked: false,
    transform: IDENTITY,
    size: { w: 0, h: 0 },
    opacity: 1,
    fills: [],
    strokes: [],
    strokeWeight: 0,
    cornerRadius: 0,
    clipsContent: false,
  });
  const frame: Node = { ...base("frame", name, 0), id: frameId, parent: null, index: "a0V", size: { w, h }, clipsContent: true };
  const nodes: Node[] = [frame];
  const skipped: Record<string, number> = {};
  const images: SvgImage[] = [];
  const counts: Record<string, number> = {};
  const label = (el: Element, fallback: string) => {
    const id = el.getAttribute("id")?.trim();
    if (id) return id;
    counts[fallback] = (counts[fallback] ?? 0) + 1;
    return `${fallback} ${counts[fallback]}`;
  };
  const paints = (st: Style, n: Node, strokeOnly = false) => {
    const fill = strokeOnly ? null : parseColor(st.fill);
    const stroke = parseColor(st.stroke);
    n.fills = fill ? [solid(fill, st.fillOpacity)] : [];
    n.strokes = stroke && st.strokeWidth > 0 ? [solid(stroke, st.strokeOpacity)] : [];
    n.strokeWeight = n.strokes.length ? st.strokeWidth : 0;
    n.opacity = clamp01(st.opacity);
  };

  const walk = (el: Element, m: Affine, parent: Style, into = frameId) => {
    const tag = el.localName;
    if (["defs", "style", "title", "desc", "metadata", "clipPath", "mask", "linearGradient", "radialGradient", "pattern", "symbol", "filter"].includes(tag)) return;
    if (el.getAttribute("display") === "none" || el.getAttribute("visibility") === "hidden") return;
    const st = styleOf(el, parent);
    const t = multiply(m, parseTransform(el.getAttribute("transform")));
    const at = (x: number, y: number) => multiply(t, { ...IDENTITY, e: x, f: y });
    switch (tag) {
      case "svg":
      case "a":
        for (const c of el.children) walk(c, t, st, into);
        return;
      case "g": {
        // The group keeps its own opacity; its layers don't multiply it in again.
        const g = base("group", label(el, "Group"), nodes.length, into);
        g.opacity = clamp01(styleOf(el, { ...parent, opacity: 1 }).opacity);
        const at0 = nodes.push(g);
        for (const c of el.children) walk(c, t, { ...st, opacity: 1 }, g.id);
        if (nodes.length === at0) nodes.pop(); // nothing in it was imported
        return;
      }
      case "image": {
        const href = el.getAttribute("href") ?? el.getAttributeNS("http://www.w3.org/1999/xlink", "href");
        if (!href?.trim()) return;
        const [iw, ih] = [num(el, "width"), num(el, "height")];
        const n = base("rectangle", label(el, "Image"), nodes.length, into);
        n.transform = at(num(el, "x"), num(el, "y"));
        n.size = { w: Math.max(0, iw), h: Math.max(0, ih) };
        n.opacity = clamp01(st.opacity);
        const fit = el.getAttribute("preserveAspectRatio")?.trim() ?? "";
        images.push({ id: n.id, href: href.trim(), scaleMode: fit === "none" ? "crop" : /\bslice\b/.test(fit) ? "fill" : "fit", natural: iw <= 0 || ih <= 0 });
        nodes.push(n);
        return;
      }
      case "rect": {
        const rw = num(el, "width");
        const rh = num(el, "height");
        if (rw <= 0 || rh <= 0) return;
        const n = base("rectangle", label(el, "Rectangle"), nodes.length, into);
        n.transform = at(num(el, "x"), num(el, "y"));
        n.size = { w: rw, h: rh };
        const rx = num(el, "rx", num(el, "ry"));
        n.cornerRadius = Math.max(0, Math.min(rx, rw / 2, rh / 2));
        paints(st, n);
        nodes.push(n);
        return;
      }
      case "circle":
      case "ellipse": {
        const rx = tag === "circle" ? num(el, "r") : num(el, "rx");
        const ry = tag === "circle" ? num(el, "r") : num(el, "ry");
        if (rx <= 0 || ry <= 0) return;
        const n = base("ellipse", label(el, "Ellipse"), nodes.length, into);
        n.transform = at(num(el, "cx") - rx, num(el, "cy") - ry);
        n.size = { w: rx * 2, h: ry * 2 };
        paints(st, n);
        nodes.push(n);
        return;
      }
      case "line": {
        const [x1, y1, x2, y2] = [num(el, "x1"), num(el, "y1"), num(el, "x2"), num(el, "y2")];
        const len = Math.hypot(x2 - x1, y2 - y1);
        if (len <= 0) return;
        const r = Math.atan2(y2 - y1, x2 - x1);
        const n = base("line", label(el, "Line"), nodes.length, into);
        n.transform = multiply(at(x1, y1), { a: Math.cos(r), b: Math.sin(r), c: -Math.sin(r), d: Math.cos(r), e: 0, f: 0 });
        n.size = { w: len, h: 0 };
        n.line = { startCap: "none", endCap: "none" };
        paints(st, n, true);
        if (!n.strokes.length) return; // an unstroked line draws nothing
        nodes.push(n);
        return;
      }
      case "path":
      case "polygon":
      case "polyline": {
        let d = el.getAttribute("d") ?? "";
        if (tag !== "path") {
          const pts = (el.getAttribute("points") ?? "").trim().split(/[\s,]+/).map(Number);
          if (pts.length < 4 || pts.some((v) => !Number.isFinite(v))) return;
          const pairs = [];
          for (let i = 0; i + 1 < pts.length; i += 2) pairs.push(`${pts[i]} ${pts[i + 1]}`);
          d = `M${pairs.join(" L")}${tag === "polygon" ? " Z" : ""}`;
        }
        let els;
        try {
          els = parseSvgPath(d);
        } catch {
          skipped[tag] = (skipped[tag] ?? 0) + 1;
          return;
        }
        // The element's transform is baked into the points; the layer just sits at their bounds.
        const net = transformNetwork(networkFromPath(els, st.fillRule), t);
        if (!net.segments.length) return;
        const { net: vector, box } = normalizeNetwork(net);
        const n = base("vector", label(el, tag === "path" ? "Vector" : tag === "polygon" ? "Polygon" : "Polyline"), nodes.length, into);
        n.transform = { ...IDENTITY, e: box.x, f: box.y };
        n.size = { w: box.w, h: box.h };
        n.vector = vector;
        paints(st, n);
        // Nothing to see: no paint, or only a fill on a path without area (SVG draws nothing either).
        if (!n.strokes.length && (!n.fills.length || fillArea(vector) < 1e-6)) return;
        if (n.strokes.length && (st.lineCap !== "none" || st.lineJoin !== "miter")) n.strokeStyle = { dashes: [], cap: st.lineCap, join: st.lineJoin };
        nodes.push(n);
        return;
      }
      case "text": {
        const characters = (el.textContent ?? "").replace(/\s+/g, " ").trim();
        if (!characters) return;
        const n = base("text", characters.slice(0, 40), nodes.length, into);
        // SVG text sits on its baseline; the layer's box starts about a cap height above it.
        n.transform = at(num(el, "x"), num(el, "y") - st.fontSize * 0.8);
        // Its size comes from the server, which measures auto-width text as the paste applies.
        n.text = { characters, fontFamily: st.fontFamily, fontWeight: Math.min(1000, Math.max(1, st.fontWeight)), fontSize: st.fontSize, letterSpacing: 0, align: "left", resize: "autoWidth" };
        const fill = parseColor(st.fill);
        n.fills = fill ? [solid(fill, st.fillOpacity)] : [];
        n.opacity = clamp01(st.opacity);
        nodes.push(n);
        return;
      }
      default:
        skipped[tag] = (skipped[tag] ?? 0) + 1;
    }
  };
  const rootStyle = styleOf(svg, { ...ROOT_STYLE, fontFamily });
  for (const c of svg.children) walk(c, root, rootStyle);
  return { nodes, w, h, skipped, images };
}

/**
 * Give each `<image>` layer its picture: `load` fetches and uploads an href (null when it can't:
 * a broken or blocked URL, not a PNG/JPEG/GIF/WebP). Each href loads once. Only a `data:` URI or
 * an absolute http(s) URL is loaded: pasted or dropped markup has no base, so a relative href
 * would name vanGogh's own server. Layers whose picture didn't load are left out and counted in
 * `skipped.image`. Mutates `result`.
 */
export async function attachImages(result: SvgImport, load: (href: string) => Promise<LoadedImage | null>): Promise<void> {
  const loads = new Map<string, Promise<LoadedImage | null>>();
  const failed = new Set<string>();
  for (const img of result.images) {
    const absolute = /^(data:|https?:\/\/)/i.test(img.href);
    if (!loads.has(img.href)) loads.set(img.href, absolute ? load(img.href).catch(() => null) : Promise.resolve(null));
    const pic = await loads.get(img.href)!;
    const n = result.nodes.find((x) => x.id === img.id);
    if (!n) continue;
    if (!pic) {
      failed.add(n.id);
      continue;
    }
    if (img.natural) n.size = { w: pic.width, h: pic.height };
    n.fills = [{ type: "image", hash: pic.hash, width: pic.width, height: pic.height, scaleMode: img.scaleMode, scale: 1, opacity: 1, visible: true }];
  }
  if (!failed.size) return;
  result.nodes = result.nodes.filter((n) => !failed.has(n.id));
  // A group that held only pictures that failed goes too.
  for (let pruned = true; pruned; ) {
    const parents = new Set(result.nodes.map((n) => n.parent));
    const before = result.nodes.length;
    result.nodes = result.nodes.filter((n) => n.kind !== "group" || parents.has(n.id));
    pruned = result.nodes.length !== before;
  }
  result.skipped.image = (result.skipped.image ?? 0) + failed.size;
}

/** "3 paths and 1 image" — for the toast after an import. */
export function describeSkipped(skipped: Record<string, number>): string | null {
  const parts = Object.entries(skipped).map(([tag, n]) => `${n} ${tag}${n === 1 ? "" : tag.endsWith("s") ? "es" : "s"}`);
  if (!parts.length) return null;
  return parts.length === 1 ? parts[0]! : `${parts.slice(0, -1).join(", ")} and ${parts.at(-1)}`;
}
