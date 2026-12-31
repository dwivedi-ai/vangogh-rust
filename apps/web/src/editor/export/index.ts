import { blobUrlsIn } from "../../api/assets";
import type { ExportFormat, ExportSetting, Node, NodeId, Rect } from "@vangogh/engine";
import { frameLike } from "../doc/kinds";
import { api } from "../../api";
import { activeSession } from "../doc/useFileSync";
import type { CSSProperties } from "react";
import { blendCss, visiblePaints } from "../paint/color";
import { svgId, transformAttr } from "./svg/paint";
import { elsToHtml, textEls } from "../text/richTextHtml";
import { textGeometry } from "../canvas/sharedEngine";
import { isVisibleMask, maskBlocks, OUTLINE_MASK_KINDS, outlineMaskNode } from "../doc/masks";
import { booleanFillEls, booleanStrokeEls, elsToMarkup, fillEls, frameClipMarkup, layerCapReach, loadClipper, strokeEls, svgKind } from "./svg/shapes";
import { paintChildren, strokeAlignOf, unionRects, worldBounds, worldTransform, type SceneDoc } from "../doc/geometry";
import { effectFilter, effectPadding, filterMarkup, shadowCutout } from "../doc/effects";
import { download } from "../../lib/download";
import { inlineFonts, textFaces } from "./svg/fonts";

/*
 * Export (P1.8.3, D19): PNG, JPG and PDF are drawn by the local server's Skia renderer (the same
 * engine as the canvas, with the system's fonts). SVG stays in the browser: layers are serialized
 * straight from the document with the SVG renderer's drawing rules, text as HTML inside
 * <foreignObject>, with the font files it may share embedded.
 */

export type { ExportFormat, ExportSetting };

export const DEFAULT_EXPORT: ExportSetting = { scale: 1, format: "png", suffix: "" };

const num = (v: number) => String(Math.round(v * 1000) / 1000);

/** React-style CSS properties → an inline style string. */
export function cssText(style: CSSProperties): string {
  const unitless = new Set(["fontWeight", "lineHeight", "opacity", "zIndex"]);
  return Object.entries(style)
    .filter(([, v]) => v !== undefined && v !== null && v !== "")
    .map(([k, v]) => `${k.replace(/[A-Z]/g, (m) => `-${m.toLowerCase()}`)}:${typeof v === "number" && !unitless.has(k) ? `${v}px` : String(v)}`)
    .join(";");
}

/** A layer's fills and strokes, as SVG (`svg/shapes.ts`, the engine's geometry). */
const fills = (n: Node) => elsToMarkup(fillEls(n, svgId("n", n.id)));
const strokes = (n: Node) => elsToMarkup(strokeEls(n, svgId("n", n.id)));

/** A parent's children, with masks applied like the canvas (`doc/masks.ts`). */
function childrenSvg(doc: SceneDoc, id: NodeId): string {
  const one = (c: NodeId) => nodeSvg(doc, c, transformAttr(doc.get(c)!.transform));
  return maskBlocks(doc, paintChildren(doc, id))
    .map((b) => {
      const inner = b.kids.map(one).join("");
      if (!b.mask) return inner;
      const m = doc.get(b.mask)!;
      const mid = svgId("mask", b.mask);
      const content =
        m.mask === "vector" && OUTLINE_MASK_KINDS.has(svgKind(m))
          ? `<g${transformAttr(m.transform) ? ` transform="${transformAttr(m.transform)}"` : ""}>${elsToMarkup(fillEls(outlineMaskNode(m), `${mid}-o`))}</g>`
          : one(b.mask);
      const type = m.mask === "luminance" ? "luminance" : "alpha";
      return `<mask id="${mid}" maskUnits="userSpaceOnUse" x="-1000000" y="-1000000" width="2000000" height="2000000" style="mask-type:${type}">${content}</mask><g mask="url(#${mid})">${inner}</g>`;
    })
    .join("");
}

function nodeSvg(doc: SceneDoc, id: NodeId, own: string | undefined): string {
  const n = doc.get(id);
  if (!n || !n.visible) return "";
  const blend = blendCss(n.blendMode);
  const fx = effectFilter(n, shadowCutout(n));
  const fxId = svgId("fx", id);
  const attrs = [
    own ? ` transform="${own}"` : "",
    n.opacity < 1 ? ` opacity="${num(n.opacity)}"` : "",
    blend ? ` style="mix-blend-mode:${blend}"` : "",
    fx ? ` filter="url(#${fxId})"` : "",
  ].join("");
  const fxDef = fx ? filterMarkup(fxId, fx) : "";
  const kids = () => childrenSvg(doc, id);
  switch (svgKind(n)) {
    case "frame": {
      const clip = svgId("clip", id);
      const clipDef = n.clipsContent ? `<clipPath id="${clip}">${frameClipMarkup(n)}</clipPath>` : "";
      // A clip isolates what it clips: the fills go inside, so layers blend with them (as Skia draws).
      return n.clipsContent
        ? `<g${attrs}>${fxDef}${clipDef}<g clip-path="url(#${clip})">${fills(n)}${kids()}</g>${strokes(n)}</g>`
        : `<g${attrs}>${fxDef}${fills(n)}<g>${kids()}</g>${strokes(n)}</g>`;
    }
    case "group":
      return `<g${attrs}>${fxDef}${kids()}</g>`;
    case "rectangle":
    case "ellipse":
    case "polygon":
    case "star":
    case "vector":
      return `<g${attrs}>${fxDef}${fills(n)}${strokes(n)}</g>`;
    case "line":
      return `<g${attrs}>${fxDef}${strokes(n)}</g>`;
    case "section":
      return `<g${attrs}>${fxDef}${fills(n)}${kids()}${strokes(n)}</g>`;
    case "booleanOp":
      return `<g${attrs}>${fxDef}${elsToMarkup([...booleanFillEls(doc, n, svgId("n", n.id)), ...booleanStrokeEls(doc, n, svgId("n", n.id))])}</g>`;
    case "text": {
      if (!n.text) return "";
      const html = elsToHtml(textEls(n.text, n.fills, n.size, { lines: textGeometry(n.id, 0, 0)?.lines }), cssText);
      return `<g${attrs}>${fxDef}<foreignObject width="${num(Math.max(1, n.size.w))}" height="${num(Math.max(1, n.size.h))}" overflow="visible">${html}</foreignObject></g>`;
    }
    default:
      return "";
  }
}

const inflate = (r: Rect, d: number): Rect => ({ x: r.x - d, y: r.y - d, w: r.w + 2 * d, h: r.h + 2 * d });

/**
 * Page bounds of a layer for export — Rust's `export_bounds`, so PNG/SVG and the PDF from one
 * Export dialog agree: room for a line's caps and arrowheads, a stroke past the box, and shadows
 * and blur. Groups and unclipped frames also take in what their visible layers draw (layers above
 * a mask count through it), under their own effects (H1 R15); sections too. Both run
 * crates/vangogh-render/tests/fixtures/export-bounds.json (H1.MIRR).
 */
export function exportBounds(doc: SceneDoc, id: NodeId): Rect {
  const n = doc.get(id)!;
  const align = strokeAlignOf(n);
  const stroke = n.kind !== "line" && visiblePaints(n.strokes).length ? (align === "outside" ? n.strokeWeight : align === "center" ? n.strokeWeight / 2 : 0) : 0;
  const line = Math.ceil(layerCapReach(n));
  const fx = Math.ceil(effectPadding(n));
  const own = inflate(worldBounds(doc, id), Math.max(line, fx, Math.ceil(stroke)));
  if (n.kind !== "group" && n.kind !== "section" && !(frameLike(n) && !n.clipsContent)) return own;
  let masked = false;
  const kids = paintChildren(doc, id).filter((c) => {
    const mask = isVisibleMask(doc, c);
    masked ||= mask;
    return (mask || !masked) && !!doc.get(c)?.visible;
  });
  return unionRects([own, ...kids.map((c) => inflate(exportBounds(doc, c), fx))])!;
}

/**
 * A standalone SVG of layers (with their contents), sized to their combined page bounds and
 * drawn in the order given (bottom first).
 */
export function layersToSvg(doc: SceneDoc, ids: readonly NodeId[]): { svg: string; width: number; height: number } {
  const boxes = ids.map((id) => exportBounds(doc, id));
  const x0 = Math.min(...boxes.map((b) => b.x));
  const y0 = Math.min(...boxes.map((b) => b.y));
  const x1 = Math.max(...boxes.map((b) => b.x + b.w));
  const y1 = Math.max(...boxes.map((b) => b.y + b.h));
  // Place each layer by its world transform, shifted so the bounds start at (0, 0).
  const body = ids
    .map((id) => {
      const world = worldTransform(doc, id);
      return nodeSvg(doc, id, transformAttr({ ...world, e: world.e - x0, f: world.f - y0 }));
    })
    .join("");
  const w = Math.max(1, Math.ceil(x1 - x0));
  const h = Math.max(1, Math.ceil(y1 - y0));
  return {
    svg: `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">${body}</svg>`,
    width: w,
    height: h,
  };
}

/** A standalone SVG of one layer (and its contents), sized to its page bounds; a slice, what lies inside it. */
export function layerToSvg(doc: SceneDoc, id: NodeId): { svg: string; width: number; height: number } {
  return doc.get(id)?.kind === "slice" ? sliceToSvg(doc, id) : layersToSvg(doc, [id]);
}

/** A slice's export (P3.9a): its page's layers, clipped to the slice. */
function sliceToSvg(doc: SceneDoc, id: NodeId): { svg: string; width: number; height: number } {
  const b = worldBounds(doc, id);
  let page: NodeId = id;
  while (doc.get(page) && doc.get(page)!.kind !== "page") page = doc.get(page)!.parent!;
  // Translate the page as a whole, keeping top-level masks and their contents together.
  const body = `<g transform="translate(${num(-b.x)} ${num(-b.y)})">${childrenSvg(doc, page)}</g>`;
  const w = Math.max(1, Math.ceil(b.w));
  const h = Math.max(1, Math.ceil(b.h));
  return {
    svg: `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><defs><clipPath id="slice-area"><rect width="${w}" height="${h}"/></clipPath></defs><g clip-path="url(#slice-area)">${body}</g></svg>`,
    width: w,
    height: h,
  };
}

/** Layers in paint order (bottom first), so a multi-layer export stacks like the canvas. */
export function paintOrder(doc: SceneDoc, ids: readonly NodeId[]): NodeId[] {
  const want = new Set(ids);
  const out: NodeId[] = [];
  const walk = (id: NodeId) => {
    if (want.has(id)) out.push(id);
    for (const c of paintChildren(doc, id)) walk(c);
  };
  const root = (id: NodeId): NodeId => {
    let cur = id;
    for (let p = doc.get(cur)?.parent; p; p = doc.get(cur)?.parent) cur = p;
    return cur;
  };
  for (const r of new Set(ids.map(root))) walk(r);
  return out;
}

/**
 * Layers drawn together as one PNG or JPG by the server's renderer (P1.8.3). Waits for this
 * client's edits to reach the server first, so the image matches the canvas.
 */
async function nativeImage(ids: readonly NodeId[], format: "png" | "jpg", scale: number): Promise<Blob> {
  const session = activeSession();
  if (!session?.fileId) throw new Error("Image export needs an open file");
  await session.whenIdle();
  return api.exportImage(session.fileId, ids, format, scale);
}

/** Selected layers as one PNG (at `scale`, transparent background; Copy as PNG). */
export function selectionPng(doc: SceneDoc, ids: readonly NodeId[], scale = 2): Promise<Blob> {
  return nativeImage(paintOrder(doc, ids), "png", scale);
}

/** Images inlined into exported SVGs, least recently used first (W21: bounded, failures not kept). */
const imageData = new Map<string, Promise<string | null>>();
const IMAGE_CACHE = 32;

async function fetchDataUri(url: string): Promise<string | null> {
  try {
    const res = await fetch(url);
    if (!res.ok) return null;
    const blob = await res.blob();
    return await new Promise<string>((done, fail) => {
      const r = new FileReader();
      r.onload = () => done(String(r.result));
      r.onerror = () => fail(r.error);
      r.readAsDataURL(blob);
    });
  } catch {
    return null;
  }
}

/** One image as a data URI. Blobs are content-addressed, so kept (LRU); a failed fetch is retried next time. */
export function imageDataUri(url: string): Promise<string | null> {
  let p = imageData.get(url);
  if (p) imageData.delete(url); // re-inserted below as the most recent
  else {
    const fetched = fetchDataUri(url);
    void fetched.then((data) => {
      if ((!data || data.length > 1024 * 1024) && imageData.get(url) === fetched) imageData.delete(url);
    });
    p = fetched;
  }
  imageData.set(url, p);
  while (imageData.size > IMAGE_CACHE) imageData.delete(imageData.keys().next().value!);
  return p;
}

/**
 * A standalone SVG must include every referenced image, even when copied
 * from a historical version. A local server URL won't work in another app.
 */
export async function inlineImages(svg: string): Promise<string> {
  const urls = blobUrlsIn(svg);
  if (!urls.length) return svg;
  const datas = await Promise.all(urls.map(imageDataUri));
  let out = svg;
  urls.forEach((u, i) => {
    const data = datas[i];
    if (!data) throw new Error(`Image ${u.slice(-64, -52)} is unavailable. Restore its original revision or replace its fill.`);
    out = out.replaceAll(`href="${u}"`, `href="${data}"`);
  });
  return out;
}

/** "Card" + 2x PNG → "Card@2x.png" (Figma's naming). */
export function exportFileName(name: string, s: ExportSetting): string {
  const base = (name.trim() || "Layer").replace(/[\\/:*?"<>|\u0000-\u001f]/g, "-");
  const scale = s.format === "svg" || s.format === "pdf" || s.scale === 1 ? "" : `@${s.scale}x`;
  return `${base}${s.suffix}${scale}.${s.format}`;
}

/** Export one layer with one setting: returns the file name and contents. */
export async function exportLayer(doc: SceneDoc, id: NodeId, s: ExportSetting): Promise<{ name: string; blob: Blob }> {
  const n = doc.get(id)!;
  const name = exportFileName(n.name, s);
  if (s.format === "svg") {
    await loadClipper(); // only SVG needs boolean stroke paths
    // A slice shows its page's layers.
    let root = id;
    while (n.kind === "slice" && doc.get(root) && doc.get(root)!.kind !== "page") root = doc.get(root)!.parent!;
    const svg = await inlineFonts(await inlineImages(layerToSvg(doc, id).svg), textFaces(doc, root));
    return { name, blob: new Blob([svg], { type: "image/svg+xml" }) };
  }
  if (s.format === "pdf") {
    // Vector PDFs come from the local server's Skia renderer (the browser can't write PDFs).
    const session = activeSession();
    if (!session?.fileId) throw new Error("PDF export needs an open file");
    await session.whenIdle();
    return { name, blob: await api.exportPdf(session.fileId, [id], n.name) };
  }
  // JPGs have no transparency: the server draws them over white (U17).
  return { name, blob: await nativeImage([id], s.format, s.scale) };
}

/** Export each layer with its settings and download the files. Returns the number of files. */
export async function exportAndDownload(doc: SceneDoc, jobs: readonly { id: NodeId; settings: readonly ExportSetting[] }[]): Promise<number> {
  let count = 0;
  for (const { id, settings } of jobs) {
    for (const s of settings) {
      const { name, blob } = await exportLayer(doc, id, s);
      download(blob, name);
      count += 1;
    }
  }
  return count;
}

/** `name` usable as a file name on every OS (`fallback` when empty). */
export function safeFileName(name: string, fallback: string): string {
  return name.trim().replace(/[\\/:*?"<>|]/g, "-") || fallback;
}
