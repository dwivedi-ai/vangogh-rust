import { run } from "../doc/actions";
import type { Guide, NodeId } from "@vangogh/engine";
import { frameLike } from "../doc/kinds";
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { isTyping } from "../../lib/hotkeys";
import { selectionBounds } from "../doc/geometry";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { useView } from "../viewState";
import { guidesOf, ownerOffset, placedGuides, rulerStep, type PlacedGuide } from "../doc/guides";
import { canvasSize } from "./viewport";

/*
 * Rulers and guides (P4.5a, P1.1.4; Figma): ⇧R shows rulers along the top and left of the canvas
 * (off by default), in page coordinates, with the selection's extent highlighted. Dragging out of
 * a ruler makes a guide — on the selected top-level frame, else on the page; dragging a guide moves
 * it, back onto its ruler removes it; a clicked guide is selected and Delete removes it. Guides
 * show with the rulers.
 */

/** Replace `owner`'s guides (one undo step). */
function commitGuides(owner: NodeId, guides: Guide[]): void {
  void run({ command: "node.setGuides", args: { id: owner, guides } });
}

const RULER = 18;

type Drag = { axis: "x" | "y"; at: number; overRuler: boolean; owner: NodeId | null; index: number | null };

const round = (v: number) => (useView.getState().snapToPixelGrid ? Math.round(v) : Math.round(v * 100) / 100);
const fmt = (v: number) => String(Math.round(v * 100) / 100);

export function Rulers({ pageId }: { pageId: NodeId }) {
  const on = useView((s) => s.rulers);
  const selected = useView((s) => s.selectedGuide);
  const viewport = useEditor((s) => s.viewport);
  const selection = useEditor((s) => s.selection);
  const doc = useDoc((s) => s.doc);
  useDoc((s) => s.version);
  const [drag, setDragState] = useState<Drag | null>(null);
  const dragRef = useRef<Drag | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const setDrag = (d: Drag | null) => {
    dragRef.current = d;
    setDragState(d);
  };

  // Delete removes the selected guide; Esc deselects it.
  useEffect(() => {
    if (!on || !selected) return;
    const onKey = (e: KeyboardEvent) => {
      if (isTyping(e.target)) return;
      if (e.key === "Escape") {
        e.stopImmediatePropagation();
        useView.getState().selectGuide(null);
      } else if (e.key === "Delete" || e.key === "Backspace") {
        const d = docSnapshot().doc;
        if (!d) return;
        e.preventDefault();
        e.stopImmediatePropagation();
        commitGuides(selected.owner, guidesOf(d, selected.owner).filter((_, i) => i !== selected.index));
        useView.getState().selectGuide(null);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [on, selected]);
  // Guides are deselected by any canvas selection.
  useEffect(() => {
    if (selection.length) useView.getState().selectGuide(null);
  }, [selection]);

  if (!on || !doc) return null;
  const { zoom, panX, panY } = viewport;
  const W = canvasSize.width;
  const H = canvasSize.height;
  const sx = (x: number) => x * zoom + panX;
  const sy = (y: number) => y * zoom + panY;
  const guides = placedGuides(doc, pageId);

  const pagePoint = (e: { clientX: number; clientY: number }) => {
    const r = rootRef.current!.getBoundingClientRect();
    return { sx: e.clientX - r.left, sy: e.clientY - r.top, x: (e.clientX - r.left - panX) / zoom, y: (e.clientY - r.top - panY) / zoom };
  };
  const follow = (e: ReactPointerEvent) => {
    const d = dragRef.current;
    if (!d) return;
    const p = pagePoint(e);
    setDrag({ ...d, at: round(d.axis === "x" ? p.x : p.y), overRuler: d.axis === "x" ? p.sx < RULER : p.sy < RULER });
  };
  const finish = () => {
    const d = dragRef.current;
    setDrag(null);
    const cur = docSnapshot().doc;
    if (!d || !cur) return;
    if (d.owner !== null && d.index !== null) {
      // A moved guide: back on the ruler removes it.
      const list = guidesOf(cur, d.owner);
      if (d.overRuler) {
        commitGuides(d.owner, list.filter((_, i) => i !== d.index));
        useView.getState().selectGuide(null);
      } else {
        const offset = round(ownerOffset(cur, d.owner, d.axis, d.at));
        if (list[d.index]?.offset !== offset) commitGuides(d.owner, list.map((g, i) => (i === d.index ? { ...g, offset } : g)));
      }
      return;
    }
    if (d.overRuler) return;
    // A new guide: on the selected top-level frame, else on the page.
    const sel = useEditor.getState().selection;
    const one = sel.length === 1 ? cur.get(sel[0]!) : undefined;
    const owner = one && frameLike(one) && one.parent === pageId ? one.id : pageId;
    commitGuides(owner, [...guidesOf(cur, owner), { axis: d.axis, offset: round(ownerOffset(cur, owner, d.axis, d.at)) }]);
  };
  const capture = (e: ReactPointerEvent<Element>) => {
    e.stopPropagation();
    e.preventDefault();
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
  };

  // Ticks every `step` page px, labelled; minor ticks between when there's room.
  const step = rulerStep(zoom);
  const minor = step / 5;
  const ticks = (len: number, pan: number) => {
    const out: { at: number; v: number; major: boolean }[] = [];
    const start = Math.floor(-pan / zoom / minor) * minor;
    for (let v = start; v * zoom + pan <= len; v += minor) {
      const k = Math.round(v / minor);
      out.push({ at: v * zoom + pan, v: Math.round(v * 1000) / 1000, major: k % 5 === 0 });
    }
    return out;
  };
  const sb = selection.length ? selectionBounds(doc, selection) : null;

  const lineFor = (g: { axis: "x" | "y"; at: number; span: [number, number] | null }) =>
    g.axis === "x"
      ? { x1: sx(g.at), x2: sx(g.at), y1: g.span ? sy(g.span[0]) : 0, y2: g.span ? sy(g.span[1]) : H }
      : { y1: sy(g.at), y2: sy(g.at), x1: g.span ? sx(g.span[0]) : 0, x2: g.span ? sx(g.span[1]) : W };
  const moving = (g: PlacedGuide) => drag?.owner === g.owner && drag.index === g.index;

  return (
    <div ref={rootRef} className="cv-rulers">
      <svg className="cv-rguides" aria-label="Guides">
        {guides.map((g) => {
          // The guide being dragged keeps its (pointer-capturing) hit line; the drag line shows instead.
          const l = lineFor(g);
          const isSel = selected?.owner === g.owner && selected.index === g.index;
          return (
            <g key={`${g.owner}:${g.index}`} data-guide={`${g.owner}:${g.index}`} data-axis={g.axis} data-selected={isSel || undefined}>
              {moving(g) ? null : <line {...l} className="cv-rguide" />}
              <line
                {...l}
                className="cv-rguide__hit"
                data-overlay
                style={{ cursor: g.axis === "x" ? "ew-resize" : "ns-resize" }}
                onPointerDown={(e) => {
                  if (e.button !== 0) return;
                  capture(e);
                  useView.getState().selectGuide({ owner: g.owner, index: g.index });
                  setDrag({ axis: g.axis, at: g.at, overRuler: false, owner: g.owner, index: g.index });
                }}
                onPointerMove={follow}
                onPointerUp={finish}
                onLostPointerCapture={finish}
              />
            </g>
          );
        })}
        {drag ? (
          <g data-guide-drag>
            <line {...lineFor({ axis: drag.axis, at: drag.at, span: null })} className="cv-rguide" data-removing={drag.overRuler || undefined} />
            {drag.overRuler ? null : (
              <text x={drag.axis === "x" ? sx(drag.at) + 6 : RULER + 6} y={drag.axis === "x" ? RULER + 14 : sy(drag.at) - 6} className="cv-rguide__label">
                {fmt(drag.at)}
              </text>
            )}
          </g>
        ) : null}
      </svg>
      {/* Top ruler: vertical guides come out of the left one, horizontal ones out of this one. */}
      <svg
        className="cv-ruler cv-ruler--top"
        data-overlay
        role="slider"
        aria-label="Horizontal ruler: drag down to add a guide"
        aria-valuenow={0}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          capture(e);
          setDrag({ axis: "y", at: round(pagePoint(e).y), overRuler: true, owner: null, index: null });
        }}
        onPointerMove={follow}
        onPointerUp={finish}
      >
        {sb ? <rect className="cv-ruler__sel" x={sx(sb.x)} y={0} width={sb.w * zoom} height={RULER} /> : null}
        {ticks(W, panX).map((t) => (
          <g key={t.at}>
            <line x1={t.at} x2={t.at} y1={t.major ? 8 : 13} y2={RULER} className="cv-ruler__tick" />
            {t.major ? (
              <text x={t.at + 3} y={10} className="cv-ruler__label">
                {fmt(t.v)}
              </text>
            ) : null}
          </g>
        ))}
      </svg>
      <svg
        className="cv-ruler cv-ruler--left"
        data-overlay
        role="slider"
        aria-label="Vertical ruler: drag right to add a guide"
        aria-valuenow={0}
        onPointerDown={(e) => {
          if (e.button !== 0) return;
          capture(e);
          setDrag({ axis: "x", at: round(pagePoint(e).x), overRuler: true, owner: null, index: null });
        }}
        onPointerMove={follow}
        onPointerUp={finish}
      >
        {sb ? <rect className="cv-ruler__sel" x={0} y={sy(sb.y)} width={RULER} height={sb.h * zoom} /> : null}
        {ticks(H, panY).map((t) => (
          <g key={t.at}>
            <line y1={t.at} y2={t.at} x1={t.major ? 8 : 13} x2={RULER} className="cv-ruler__tick" />
            {t.major ? (
              <text x={10} y={t.at + 3} className="cv-ruler__label" transform={`rotate(-90 10 ${t.at + 3})`}>
                {fmt(t.v)}
              </text>
            ) : null}
          </g>
        ))}
      </svg>
      <div className="cv-ruler__corner" data-overlay />
    </div>
  );
}
