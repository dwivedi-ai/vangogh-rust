import { invert, multiply, type Affine, type Node, type NodeId, type Paint, type Rect } from "@vangogh/engine";
import { useEffect, useRef, type PointerEvent as ReactPointerEvent } from "react";
import { create } from "zustand";
import { previewNodes, runAsOneStep } from "../doc/actions";
import { effectiveNode, worldTransform, type Point } from "../doc/geometry";
import { usePreview } from "../doc/preview";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { fillCrop, imagePlacement, imageUrl, type ImagePaint } from "../paint/images";
import { useEditor } from "../store";

/*
 * Crop mode for image fills (P3.4a; Figma "Crop an image"): double-clicking an image layer shows
 * the whole picture faded around the layer, with handles on the layer's box. Dragging a handle
 * crops (the picture stays put; corners keep the aspect, Ctrl frees it); dragging inside moves the
 * picture under the box. Enter, Esc or a click outside the picture ends it. Each drag is one
 * undo step (`node.setGeometry` + `node.setPaints`).
 */

export const useImageCrop = create<{ target: { id: NodeId; index: number } | null; set: (t: { id: NodeId; index: number } | null) => void }>((set) => ({
  target: null,
  set: (target) => set({ target }),
}));

/** The topmost visible image fill of a layer (its index), or -1. */
export function imageFillIndex(fills: readonly Paint[]): number {
  for (let i = fills.length - 1; i >= 0; i--) if (fills[i]!.type === "image" && fills[i]!.visible) return i;
  return -1;
}

type Box = { x: number; y: number; w: number; h: number };

/** The paint in crop mode, showing what it shows now (Fill/Fit/Tile become their fill crop). */
export function toCropMode(p: ImagePaint, w: number, h: number): ImagePaint {
  return p.scaleMode === "crop" ? { ...p, crop: p.crop ?? { x: 0, y: 0, w: 1, h: 1 } } : { ...p, scaleMode: "crop", crop: fillCrop(p, w, h) };
}

/** Where the whole (turned) picture of a crop-mode paint lies in a `w`×`h` layer, local pixels. */
export function cropImageRect(p: ImagePaint, w: number, h: number): Box {
  const c = p.crop ?? { x: 0, y: 0, w: 1, h: 1 };
  const iw = w / c.w;
  const ih = h / c.h;
  return { x: (0 - c.x) * iw, y: (0 - c.y) * ih, w: iw, h: ih };
}

/** The crop that shows `box` of a picture lying at `img` (same coordinates). */
export function cropOf(img: Box, box: Box): Rect {
  const clamp = (v: number) => Math.min(1, Math.max(0, v));
  const x = clamp((box.x - img.x) / img.w);
  const y = clamp((box.y - img.y) / img.h);
  return { x, y, w: Math.min(1 - x, box.w / img.w), h: Math.min(1 - y, box.h / img.h) };
}

/** The picture moved by `d` under a `w`×`h` box, still covering it. */
export function movePicture(img: Box, d: Point, w: number, h: number): Box {
  return { ...img, x: Math.min(0, Math.max(w - img.w, img.x + d.x)), y: Math.min(0, Math.max(h - img.h, img.y + d.y)) };
}

/**
 * The box after dragging handle (hx, hy) — each −1 (left/top), 0 or 1 — by `d`, kept inside the
 * picture; corners keep the box's aspect unless `free`.
 */
export function resizeBox(box: Box, hx: number, hy: number, d: Point, img: Box, free: boolean): Box {
  let x0 = box.x;
  let y0 = box.y;
  let x1 = box.x + box.w;
  let y1 = box.y + box.h;
  if (hx < 0) x0 += d.x;
  if (hx > 0) x1 += d.x;
  if (hy < 0) y0 += d.y;
  if (hy > 0) y1 += d.y;
  if (hx && hy && !free) {
    // Corners: the axis that changed more (relatively) drives, the other follows the aspect.
    const aspect = box.w / box.h;
    const w = Math.abs(x1 - x0);
    const h = Math.abs(y1 - y0);
    if (Math.abs(w - box.w) / box.w >= Math.abs(h - box.h) / box.h) {
      const nh = w / aspect;
      if (hy < 0) y0 = y1 - nh;
      else y1 = y0 + nh;
    } else {
      const nw = h * aspect;
      if (hx < 0) x0 = x1 - nw;
      else x1 = x0 + nw;
    }
  }
  x0 = Math.max(img.x, Math.min(x0, x1 - 1));
  y0 = Math.max(img.y, Math.min(y0, y1 - 1));
  x1 = Math.min(img.x + img.w, Math.max(x1, x0 + 1));
  y1 = Math.min(img.y + img.h, Math.max(y1, y0 + 1));
  return { x: x0, y: y0, w: x1 - x0, h: y1 - y0 };
}

const HANDLES: [number, number][] = [
  [-1, -1], [0, -1], [1, -1], [1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0],
];
const CURSOR: Record<string, string> = { "-1,-1": "nwse-resize", "1,1": "nwse-resize", "1,-1": "nesw-resize", "-1,1": "nesw-resize", "0,-1": "ns-resize", "0,1": "ns-resize", "-1,0": "ew-resize", "1,0": "ew-resize" };

const apply = (m: Affine, p: Point): Point => ({ x: m.a * p.x + m.c * p.y + m.e, y: m.b * p.x + m.d * p.y + m.f });
const r3 = (v: number) => Math.round(v * 1000) / 1000;

export function ImageCrop() {
  const target = useImageCrop((s) => s.target);
  const viewport = useEditor((s) => s.viewport);
  const selection = useEditor((s) => s.selection);
  const base = useDoc((s) => (target ? s.doc?.get(target.id) : undefined));
  const override = usePreview((s) => (target ? s.overrides[target.id] : undefined));
  const ov = usePreview((s) => s.overrides);
  const drag = useRef<{ kind: "move" | "handle"; hx: number; hy: number; start: Point; moved: boolean; inv: Affine } | null>(null);
  // The layer as the drag found it (the overlay itself follows the preview).
  const start = useRef<{ node: Node; img: Box; paint: ImagePaint } | null>(null);

  // Crop mode ends when its layer stops being the selection or goes away.
  const live = !!target && !!base && selection.length === 1 && selection[0] === target.id;
  useEffect(() => {
    if (target && !live) useImageCrop.getState().set(null);
  }, [target, live]);
  useEffect(() => {
    if (!target) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Enter" && e.key !== "Escape") return;
      e.preventDefault();
      e.stopImmediatePropagation();
      useImageCrop.getState().set(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [target]);

  if (!target || !base || !live) return null;
  const doc = docSnapshot().doc;
  if (!doc) return null;
  const n = effectiveNode(base, override);
  const raw = n.fills[target.index];
  if (raw?.type !== "image") return null;
  const { w, h } = n.size;
  const paint = toCropMode(raw, w, h);
  const img = cropImageRect(paint, w, h);
  const view: Affine = { a: viewport.zoom, b: 0, c: 0, d: viewport.zoom, e: viewport.panX, f: viewport.panY };
  const m = multiply(view, worldTransform(doc, n.id, ov));
  const place = imagePlacement(paint, w, h);
  const pm = multiply(m, place);
  const box = [{ x: 0, y: 0 }, { x: w, y: 0 }, { x: w, y: h }, { x: 0, y: h }].map((p) => apply(m, p));
  const boxD = `M${box.map((p) => `${r3(p.x)} ${r3(p.y)}`).join(" L")} Z`;

  /** Commit (or preview) the layer at `boxL` (its old local coordinates) over the picture at `imgL`. */
  const result = (imgL: Box, boxL: Box) => {
    const transform = multiply(n0().transform, { a: 1, b: 0, c: 0, d: 1, e: boxL.x, f: boxL.y });
    const next: ImagePaint = { ...paint, crop: cropOf(imgL, boxL) };
    const fills = n0().fills.map((p, i) => (i === target.index ? next : p));
    return { transform, size: { w: boxL.w, h: boxL.h }, fills };
  };
  const snapshot = () => ({ node: n, img, paint });
  const n0 = () => start.current?.node ?? n;

  const local = (e: ReactPointerEvent, inv: Affine) => {
    const r = (e.currentTarget as Element).closest("svg")!.getBoundingClientRect();
    return apply(inv, { x: e.clientX - r.left, y: e.clientY - r.top });
  };

  const onDown = (e: ReactPointerEvent<SVGElement>, kind: "move" | "handle", hx = 0, hy = 0) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.preventDefault();
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    const inv = invert(m);
    if (!inv) return;
    start.current = snapshot();
    drag.current = { kind, hx, hy, start: local(e, inv), moved: false, inv };
  };
  const compute = (e: ReactPointerEvent, g: NonNullable<typeof drag.current>) => {
    const s = start.current!;
    const p = local(e, g.inv);
    const d = { x: p.x - g.start.x, y: p.y - g.start.y };
    const nn = s.node;
    if (g.kind === "move") return result(movePicture(s.img, d, nn.size.w, nn.size.h), { x: 0, y: 0, w: nn.size.w, h: nn.size.h });
    return result(s.img, resizeBox({ x: 0, y: 0, w: nn.size.w, h: nn.size.h }, g.hx, g.hy, d, s.img, e.ctrlKey));
  };
  const onMove = (e: ReactPointerEvent<SVGElement>) => {
    const g = drag.current;
    if (!g || !(e.currentTarget as Element).hasPointerCapture(e.pointerId)) return;
    g.moved = true;
    const r = compute(e, g);
    previewNodes([target.id], () => r);
  };
  const onUp = (e: ReactPointerEvent<SVGElement>) => {
    const g = drag.current;
    drag.current = null;
    if (!g?.moved) {
      start.current = null;
      return;
    }
    const r = compute(e, g);
    const nn = start.current!.node;
    start.current = null;
    const resized = r.size.w !== nn.size.w || r.size.h !== nn.size.h || r.transform.e !== nn.transform.e || r.transform.f !== nn.transform.f;
    void runAsOneStep(
      [
        resized ? { command: "node.setGeometry", args: { items: [{ id: target.id, transform: r.transform, size: r.size }] } } : null,
        { command: "node.setPaints", args: { ids: [target.id], list: "fills", paints: r.fills } },
      ],
      [target.id],
    );
  };

  return (
    <svg className="cv-crop" data-overlay data-crop={target.id} aria-label="Crop image" onPointerDown={(e) => {
      // A press outside the picture ends crop mode (Figma: a click on the canvas applies it).
      e.stopPropagation();
      useImageCrop.getState().set(null);
    }}>
      <defs>
        <clipPath id="cv-crop-outside">
          <path d={`M-100000 -100000 H100000 V100000 H-100000 Z ${boxD}`} clipRule="evenodd" />
        </clipPath>
      </defs>
      {/* The whole picture, faded outside the box; dragging it moves the picture. */}
      <g clipPath="url(#cv-crop-outside)" opacity={0.45}>
        <image
          href={imageUrl(paint.hash)}
          width={paint.width}
          height={paint.height}
          preserveAspectRatio="none"
          transform={`matrix(${pm.a} ${pm.b} ${pm.c} ${pm.d} ${pm.e} ${pm.f})`}
          style={{ cursor: "move" }}
          onPointerDown={(e) => onDown(e, "move")}
          onPointerMove={onMove}
          onPointerUp={onUp}
        />
      </g>
      <path className="cv-crop__box" d={boxD} fill="transparent" style={{ cursor: "move" }} onPointerDown={(e) => onDown(e, "move")} onPointerMove={onMove} onPointerUp={onUp} />
      {HANDLES.map(([hx, hy]) => {
        const p = apply(m, { x: ((hx + 1) / 2) * w, y: ((hy + 1) / 2) * h });
        return (
          <rect
            key={`${hx},${hy}`}
            className="cv-crop__handle"
            data-crop-handle={`${hx},${hy}`}
            x={p.x - 4}
            y={p.y - 4}
            width={8}
            height={8}
            style={{ cursor: CURSOR[`${hx},${hy}`] }}
            onPointerDown={(e) => onDown(e, "handle", hx, hy)}
            onPointerMove={onMove}
            onPointerUp={onUp}
          />
        );
      })}
    </svg>
  );
}
