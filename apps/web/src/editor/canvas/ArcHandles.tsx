import type { ArcData, Node } from "@vangogh/engine";
import { useRef, useState, type PointerEvent } from "react";
import { previewNodes, run } from "../doc/actions";
import { effectiveNode, toLocal, worldTransform, worldToScreen, type Point } from "../doc/geometry";
import { usePreview } from "../doc/preview";
import { isFullArc } from "../doc/shapePaths";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";

/*
 * Ellipse arc handles (P3.2d; Figma "Create arcs, pie charts and rings"): on one selected ellipse,
 * the Sweep handle on the edge where the arc ends (dragging it makes a pie, its tooltip shows the
 * sweep as a percentage), the Start handle (with a dot) where it starts, and the Ratio handle that
 * opens a hole (a ring). Dragging previews; release commits one `ellipse.setArc`.
 */

const TAU = Math.PI * 2;
const FULL: ArcData = { startingAngle: 0, endingAngle: TAU, innerRadius: 0 };

type Kind = "sweep" | "start" | "ratio";

/** The arc after dragging `kind` to local point `p` (`prev`: the angle seen last, for unwrapping past ±180°). */
export function dragArc(arc: ArcData, kind: Kind, p: Point, size: { w: number; h: number }, prev: number): { arc: ArcData; angle: number } {
  const rx = size.w / 2 || 1;
  const ry = size.h / 2 || 1;
  const nx = (p.x - size.w / 2) / rx;
  const ny = (p.y - size.h / 2) / ry;
  if (kind === "ratio") return { arc: { ...arc, innerRadius: Math.min(0.99, Math.max(0, Math.hypot(nx, ny))) }, angle: prev };
  const raw = Math.atan2(ny, nx);
  // Continue from the last angle so a drag past ±180° keeps going round.
  let angle = raw;
  while (angle - prev > Math.PI) angle -= TAU;
  while (angle - prev < -Math.PI) angle += TAU;
  if (kind === "start") {
    const sweep = arc.endingAngle - arc.startingAngle;
    return { arc: { ...arc, startingAngle: angle, endingAngle: angle + sweep }, angle };
  }
  const sweep = Math.max(-TAU, Math.min(TAU, angle - arc.startingAngle));
  return { arc: { ...arc, endingAngle: arc.startingAngle + sweep }, angle };
}

const deg = (r: number) => Math.round(((r * 180) / Math.PI) * 100) / 100;

export function ArcHandles({ hidden }: { hidden: boolean }) {
  const viewport = useEditor((s) => s.viewport);
  const one = useEditor((s) => (s.selection.length === 1 ? s.selection[0]! : null));
  const tool = useEditor((s) => s.tool);
  const base = useDoc((s) => (one ? s.doc?.get(one) : undefined));
  const doc = useDoc((s) => s.doc);
  const ov = usePreview((s) => s.overrides);
  const drag = useRef<{ kind: Kind; angle: number; arc: ArcData; moved: boolean } | null>(null);
  const [active, setActive] = useState<Kind | null>(null);
  if (hidden || tool !== "move" || !one || !base || !doc || base.kind !== "ellipse" || base.locked) return null;
  const n: Node = effectiveNode(base, ov[one]);
  const arc = n.arc ?? FULL;
  const m = worldTransform(doc, n.id, ov);
  const at = (a: number, r: number) => {
    const lx = n.size.w / 2 + (n.size.w / 2) * r * Math.cos(a);
    const ly = n.size.h / 2 + (n.size.h / 2) * r * Math.sin(a);
    return worldToScreen(viewport, { x: m.a * lx + m.c * ly + m.e, y: m.b * lx + m.d * ly + m.f });
  };
  // Edge handles sit a little inside the edge, clear of the selection's resize handles (as in Figma).
  const center = at(0, 0);
  const onEdge = (a: number) => {
    const p = at(a, 1);
    const d = Math.hypot(p.x - center.x, p.y - center.y);
    const k = d > 0 ? Math.min(10, d / 4) / d : 0;
    return { x: p.x + (center.x - p.x) * k, y: p.y + (center.y - p.y) * k };
  };
  // Too small on screen to hold handles without covering the layer (dragging it must move it).
  const edge = at(0, 1);
  const top = at(-Math.PI / 2, 1);
  if (Math.min(Math.hypot(edge.x - center.x, edge.y - center.y), Math.hypot(top.x - center.x, top.y - center.y)) < 24) return null;
  const full = isFullArc(arc);
  const sweep = arc.endingAngle - arc.startingAngle;
  // A whole ellipse shows only the Arc handle (Figma); a pie or ring adds Start and Ratio.
  const handles: { kind: Kind; p: Point; label: string; value: string }[] = [
    { kind: "sweep", p: onEdge(arc.endingAngle), label: "Arc sweep", value: `${Math.round((sweep / TAU) * 1000) / 10}%` },
    ...(full
      ? []
      : [
          { kind: "start" as const, p: onEdge(arc.startingAngle), label: "Arc start", value: `${deg(arc.startingAngle)}°` },
          { kind: "ratio" as const, p: at(arc.startingAngle + sweep / 2, arc.innerRadius), label: "Arc ratio", value: `${Math.round(arc.innerRadius * 100)}%` },
        ]),
  ];
  const ids = [one];
  const local = (e: PointerEvent<Element>): Point => {
    const svg = (e.currentTarget as SVGElement).ownerSVGElement!.getBoundingClientRect();
    const world = { x: (e.clientX - svg.left - viewport.panX) / viewport.zoom, y: (e.clientY - svg.top - viewport.panY) / viewport.zoom };
    return toLocal(doc, one, world, ov) ?? { x: 0, y: 0 };
  };
  const tip = active ? handles.find((h) => h.kind === active) : null;

  return (
    <svg className="cv-gradient" data-overlay aria-label="Arc handles">
      {handles.map((h) => (
        <g
          key={h.kind}
          className="cv-gradient__handle"
          data-arc-handle={h.kind}
          role="slider"
          aria-label={h.label}
          aria-valuetext={h.value}
          onPointerDown={(e) => {
            if (e.button !== 0) return;
            e.stopPropagation();
            (e.currentTarget as Element).setPointerCapture(e.pointerId);
            // A whole ellipse's sweep starts from nothing (its end handle sits on its start).
            drag.current = { kind: h.kind, angle: h.kind === "start" || full ? arc.startingAngle : arc.endingAngle, arc, moved: false };
            setActive(h.kind);
          }}
          onPointerMove={(e) => {
            const d = drag.current;
            if (!d || !(e.currentTarget as Element).hasPointerCapture(e.pointerId)) return;
            d.moved = true;
            const next = dragArc(d.arc, d.kind, local(e), n.size, d.angle);
            d.angle = next.angle;
            d.arc = next.arc;
            previewNodes(ids, () => ({ arc: next.arc }));
          }}
          onPointerUp={() => {
            const d = drag.current;
            drag.current = null;
            setActive(null);
            if (!d?.moved) return;
            const a = d.arc;
            void run(
              { command: "ellipse.setArc", args: { ids, startingAngle: deg(a.startingAngle), endingAngle: deg(a.endingAngle), innerRadius: Math.round(a.innerRadius * 1000) / 1000 } },
              { clear: ids },
            );
          }}
          onPointerCancel={() => {
            drag.current = null;
            setActive(null);
            usePreview.getState().clear(ids);
          }}
        >
          <circle cx={h.p.x} cy={h.p.y} r={h.kind === "ratio" ? 4.5 : 6} className="cv-gradient__ring" />
          {h.kind === "start" ? <circle cx={h.p.x} cy={h.p.y} r={2} fill="var(--ui-focus-color)" /> : null}
        </g>
      ))}
      {tip ? (
        <text x={tip.p.x + 12} y={tip.p.y - 12} className="cv-arc__tip" fill="var(--ui-white)" fontSize="var(--ui-size-11)" style={{ paintOrder: "stroke", stroke: "var(--ui-focus-color)", strokeWidth: 3 }}>
          {tip.kind === "sweep" ? `Sweep ${tip.value}` : tip.kind === "ratio" ? `Ratio ${tip.value}` : `Start ${tip.value}`}
        </text>
      ) : null}
    </svg>
  );
}
