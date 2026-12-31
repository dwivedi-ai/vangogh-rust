import type { NodeId, Rect } from "@vangogh/engine";
import { useEffect, useRef, useState, type PointerEvent } from "react";
import { worldToScreen, type Viewport } from "../doc/geometry";
import { usePreview } from "../doc/preview";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";

/** The selected auto-layout frame and the local preview, shared by track and spacing handles. */
export function useFrameHandles(hidden: boolean) {
  const tool = useEditor((s) => s.tool);
  const viewport = useEditor((s) => s.viewport);
  const id = useEditor((s) => (s.selection.length === 1 ? s.selection[0]! : null));
  const doc = useDoc((s) => s.doc);
  const version = useDoc((s) => s.version);
  const ov = usePreview((s) => s.overrides);
  const active = !hidden && !!id && !!doc && (tool === "move" || tool === "visual-edits");
  const node = active ? doc.get(id) : undefined;
  return { viewport, id, doc, version, ov, active, node };
}

/** Pointer-up can precede the next render. Always finish from the latest pointer state. */
export function useHandleDrag<T>(cancel: ((drag: T) => void) | null) {
  const [drag, update] = useState<T | null>(null);
  const dragRef = useRef<T | null>(null);
  const setDrag = (d: T | null) => {
    dragRef.current = d;
    update(d);
  };
  const cancelRef = useRef(cancel);
  cancelRef.current = cancel;
  const dragging = drag !== null && cancel !== null;
  useEffect(() => {
    if (!dragging) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || !dragRef.current) return;
      e.stopPropagation();
      cancelRef.current?.(dragRef.current);
      setDrag(null);
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [dragging]);
  return { drag, dragRef, setDrag };
}

export function useFrameDrag<T>(id: NodeId | null) {
  return useHandleDrag<T>(() => {
    if (id) usePreview.getState().clear([id]);
  });
}

export function screenRect(viewport: Viewport, r: Rect): Rect {
  return { ...worldToScreen(viewport, r), w: r.w * viewport.zoom, h: r.h * viewport.zoom };
}

interface Band {
  hit: Rect;
  across: boolean;
  padding?: boolean;
}

/** Thin gaps grow in both directions. Frame padding grows inward only. */
export function bandHit(rect: Rect, across: boolean, side?: string): Rect {
  const hit = { ...rect };
  const size = across ? "h" : "w";
  const extra = 8 - rect[size];
  if (extra > 0) {
    hit[across ? "y" : "x"] -= side === undefined ? extra / 2 : side === "bottom" || side === "right" ? extra : 0;
    hit[size] = 8;
  }
  return hit;
}

const inside = (r: Rect, x: number, y: number) => x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h;

function gripRect({ hit, across }: Band): Rect {
  const cx = hit.x + hit.w / 2;
  const cy = hit.y + hit.h / 2;
  return across ? { x: cx - 12, y: cy - 6, w: 24, h: 12 } : { x: cx - 6, y: cy - 12, w: 12, h: 24 };
}

/** Only grips capture presses. Observe moves globally so the gap itself stays transparent. */
export function useBandHover(active: boolean, bands: Band[], dragRef: React.RefObject<unknown>, stickyGrip = false) {
  const svgRef = useRef<SVGSVGElement>(null);
  const [hover, setHover] = useState<number | null>(null);
  const hoverRef = useRef<number | null>(null);
  const bandsRef = useRef(bands);
  bandsRef.current = bands;

  useEffect(() => {
    if (!active) {
      hoverRef.current = null;
      setHover(null);
      return;
    }
    const onMove = (e: globalThis.PointerEvent) => {
      if (dragRef.current || !svgRef.current) return;
      const box = svgRef.current.getBoundingClientRect();
      const x = e.clientX - box.left;
      const y = e.clientY - box.top;
      const all = bandsRef.current;
      const current = hoverRef.current === null ? null : all[hoverRef.current];
      if (stickyGrip && current && inside(gripRect(current), x, y)) return;
      // Gaps take priority over overlapping padding. Keep the first match within each kind.
      let found = all.findIndex((b) => !b.padding && inside(b.hit, x, y));
      if (found < 0) found = all.findIndex((b) => b.padding && inside(b.hit, x, y));
      hoverRef.current = found < 0 ? null : found;
      setHover(hoverRef.current);
    };
    window.addEventListener("pointermove", onMove);
    return () => window.removeEventListener("pointermove", onMove);
  }, [active, dragRef, stickyGrip]);
  return { svgRef, hover };
}

interface GripProps {
  band: Band;
  label: string;
  value: number;
  begin: (e: PointerEvent<Element>) => void;
  move: (e: PointerEvent<Element>) => void;
  end: () => void;
}

export function SpacingGrip({ band, label, value, begin, move, end }: GripProps) {
  const { hit, across } = band;
  const cx = hit.x + hit.w / 2;
  const cy = hit.y + hit.h / 2;
  const g = gripRect(band);
  return (
    <g
      className="cv-spacing__handle"
      data-overlay
      role="slider"
      aria-label={label}
      aria-valuenow={value}
      style={{ cursor: across ? "ns-resize" : "ew-resize" }}
      onPointerDown={begin}
      onPointerMove={move}
      onPointerUp={end}
      onLostPointerCapture={end}
    >
      <rect className="cv-spacing__hit" x={g.x} y={g.y} width={g.w} height={g.h} />
      <rect className="cv-spacing__grip" x={cx - (across ? 7 : 1.5)} y={cy - (across ? 1.5 : 7)} width={across ? 14 : 3} height={across ? 3 : 14} rx={1.5} />
    </g>
  );
}

export function SpacingValue({ band: { hit, across }, value }: Pick<GripProps, "band" | "value">) {
  const center = `translate(${hit.x + hit.w / 2}px, ${hit.y + hit.h / 2}px)`;
  return (
    <span className="cv-redlabel u-num" data-kind="spacing-value" style={{ transform: `${center} ${across ? "translate(14px, -50%)" : "translate(-50%, 14px)"}` }}>
      {value}
    </span>
  );
}
