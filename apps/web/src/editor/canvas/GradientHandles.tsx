import type { NodeId, Paint } from "@vangogh/engine";
import { useRef, type PointerEvent } from "react";
import { create } from "zustand";
import { colorToCss, sortedStops, type GradientPaint } from "../paint/color";
import { previewNodes, run } from "../doc/actions";
import { effectiveNode, toLocal, worldTransform, worldToScreen } from "../doc/geometry";
import { usePreview } from "../doc/preview";
import { useDoc } from "../doc/useFileSync";
import { moveHandle } from "../paint/gradients";
import { useEditor } from "../store";

/*
 * On-canvas gradient handles (P3.3), shown while a gradient's picker is open for one layer, like
 * Figma: the start/center handle and the end handle carry the first and last stop colors, the
 * width handle (radial, angular, diamond) sets the second axis. Dragging previews; release
 * commits one `node.setPaints`.
 */

interface GradientEditTarget {
  id: NodeId;
  list: "fills" | "strokes";
  /** Index in the paint list (bottom to top). */
  index: number;
}

export const useGradientEdit = create<{ target: GradientEditTarget | null; set: (t: GradientEditTarget | null) => void }>((set) => ({
  target: null,
  set: (target) => set({ target }),
}));

const HANDLE_LABEL = ["Gradient start", "Gradient end", "Gradient width"];

export function GradientHandles() {
  const target = useGradientEdit((s) => s.target);
  const viewport = useEditor((s) => s.viewport);
  const base = useDoc((s) => (target ? s.doc?.get(target.id) : undefined));
  const doc = useDoc((s) => s.doc);
  const override = usePreview((s) => (target ? s.overrides[target.id] : undefined));
  const ov = usePreview((s) => s.overrides);
  const drag = useRef<{ index: number; moved: boolean } | null>(null);
  // Only while that layer is the selection (the picker closes with it).
  const selected = useEditor((s) => (target ? s.selection.length === 1 && s.selection[0] === target.id : false));
  if (!target || !base || !doc || !selected) return null;
  const n = effectiveNode(base, override);
  const paints = n[target.list];
  const paint = paints[target.index];
  if (paint?.type !== "gradient") return null;

  const m = worldTransform(doc, n.id, ov);
  const toScreen = (h: { x: number; y: number }) => {
    const lx = h.x * n.size.w;
    const ly = h.y * n.size.h;
    return worldToScreen(viewport, { x: m.a * lx + m.c * ly + m.e, y: m.b * lx + m.d * ly + m.f });
  };
  const pts = paint.handles.map(toScreen);
  const stops = sortedStops(paint);
  const withHandle = (p: GradientPaint, i: number, e: PointerEvent<Element>): Paint[] => {
    const svg = (e.currentTarget as SVGElement).ownerSVGElement!.getBoundingClientRect();
    const world = { x: (e.clientX - svg.left - viewport.panX) / viewport.zoom, y: (e.clientY - svg.top - viewport.panY) / viewport.zoom };
    const local = toLocal(doc, n.id, world, ov) ?? { x: 0, y: 0 };
    const next = moveHandle(p, i, { x: n.size.w ? local.x / n.size.w : 0, y: n.size.h ? local.y / n.size.h : 0 });
    return paints.map((q, j) => (j === target.index ? next : q));
  };
  const shown = paint.kind === "linear" ? [0, 1] : [0, 1, 2];
  const ids = [target.id];

  return (
    <svg className="cv-gradient" data-overlay aria-label="Gradient handles">
      {shown.slice(1).map((i) => (
        <line key={`l${i}`} className="cv-gradient__axis" x1={pts[0]!.x} y1={pts[0]!.y} x2={pts[i]!.x} y2={pts[i]!.y} />
      ))}
      {shown.map((i) => {
        const color = i === 0 ? stops[0]!.color : i === 1 ? stops.at(-1)!.color : null;
        return (
          <g
            key={i}
            className="cv-gradient__handle"
            data-handle={i}
            role="slider"
            aria-label={HANDLE_LABEL[i]}
            aria-valuetext={`${Math.round((paint.handles[i]?.x ?? 0) * 100)}%, ${Math.round((paint.handles[i]?.y ?? 0) * 100)}%`}
            onPointerDown={(e) => {
              if (e.button !== 0) return;
              e.stopPropagation();
              (e.currentTarget as Element).setPointerCapture(e.pointerId);
              drag.current = { index: i, moved: false };
              // Esc cancels the drag: the preview goes, nothing is committed.
              const onKey = (ev: KeyboardEvent) => {
                if (ev.key !== "Escape" || !drag.current) return;
                ev.preventDefault();
                ev.stopImmediatePropagation();
                drag.current = null;
                usePreview.getState().clear(ids);
              };
              window.addEventListener("keydown", onKey, true);
              const off = () => {
                window.removeEventListener("keydown", onKey, true);
                window.removeEventListener("pointerup", off, true);
                window.removeEventListener("pointercancel", off, true);
              };
              window.addEventListener("pointerup", off, true);
              window.addEventListener("pointercancel", off, true);
            }}
            onPointerCancel={() => {
              drag.current = null;
              usePreview.getState().clear(ids);
            }}
            onPointerMove={(e) => {
              if (!drag.current || !(e.currentTarget as Element).hasPointerCapture(e.pointerId)) return;
              drag.current.moved = true;
              previewNodes(ids, () => ({ [target.list]: withHandle(paint, i, e) }));
            }}
            onPointerUp={(e) => {
              const d = drag.current;
              drag.current = null;
              if (!d?.moved) return;
              void run({ command: "node.setPaints", args: { ids, list: target.list, paints: withHandle(paint, i, e) } }, { clear: ids });
            }}
          >
            <circle cx={pts[i]!.x} cy={pts[i]!.y} r={i === 2 ? 4.5 : 7} className="cv-gradient__ring" />
            <circle cx={pts[i]!.x} cy={pts[i]!.y} r={i === 2 ? 3 : 5} fill={color ? colorToCss({ ...color, a: 1 }) : "var(--ui-white)"} />
          </g>
        );
      })}
    </svg>
  );
}
