import type { NodeId, Rect } from "@vangogh/engine";
import { memo } from "react";
import type { Handle } from "../doc/commands";
import { componentTinted, inInstance, instanceSlots } from "../doc/kinds";
import { selectionBounds, worldBounds, worldCorners, worldToScreen, type Overrides, type Point, type Viewport } from "../doc/geometry";
import { handleCursor, handleZones } from "../doc/handleZones";
import { measure } from "../doc/measure";
import { pointsAttr, polygonPoints } from "../doc/polygon";
import { usePreview } from "../doc/preview";
import { useInSuggestion, useShownDoc } from "../doc/scene";
import { KIND_LABEL } from "../layers/labels";
import { useApp } from "../../state/app";
import { useEditor } from "../store";

/*
 * Canvas chrome drawn in screen space over the scene: hover and selection outlines, resize
 * handles, the size label, the marquee and the creation preview. Colors come from the theme
 * (the selection role, --ui-focus-color; docs/18).
 */


/** The size badge sits this far below the selection and is this tall (`.cv-size`); chips below it start after it. */
export const SIZE_BADGE_GAP = 8;
export const SIZE_BADGE_HEIGHT = 16;

const fmt = (v: number) => String(Math.round(v * 100) / 100);
const points = (pts: Point[]) => pts.map((p) => `${p.x},${p.y}`).join(" ");
const mid = (a: Point, b: Point): Point => ({ x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 });

function screenCorners(doc: Parameters<typeof worldCorners>[0], id: NodeId, ov: Overrides, v: Viewport): Point[] {
  return worldCorners(doc, id, ov).map((p) => worldToScreen(v, p));
}

/** Handle positions on a (possibly rotated) quad: corners + edge midpoints. */
function handlePoints(c: Point[]): Record<Handle, Point> {
  const [nw, ne, se, sw] = c as [Point, Point, Point, Point];
  return { nw, ne, se, sw, n: mid(nw, ne), e: mid(ne, se), s: mid(se, sw), w: mid(sw, nw) };
}

function Handles({ corners }: { corners: Point[] }) {
  const hp = handlePoints(corners);
  const [nw, , se] = corners as [Point, Point, Point, Point];
  // Grab zones reach only a little into small boxes, so their middle still moves (P1.2.5).
  const zones = handleZones(corners);
  // Rotate zones sit just outside each corner, along the diagonal (like Figma).
  const center = { x: (nw.x + se.x) / 2, y: (nw.y + se.y) / 2 };
  const out = (p: Point) => {
    const dx = p.x - center.x;
    const dy = p.y - center.y;
    const len = Math.hypot(dx, dy) || 1;
    return { x: p.x + (dx / len) * 12, y: p.y + (dy / len) * 12 };
  };
  return (
    <g className="cv-handles">
      {(["nw", "ne", "se", "sw"] as const).map((h) => {
        const p = out(hp[h]);
        return <circle key={`r-${h}`} className="cv-rotate" data-rotate={h} cx={p.x} cy={p.y} r={11} />;
      })}
      {/* Edges are invisible but draggable, like Figma; corners get visible squares (on top). */}
      {(["n", "e", "s", "w"] as const).map((h) => (
        <polygon key={h} className="cv-hit" data-handle={h} points={points(zones[h])} style={{ cursor: handleCursor(h, corners) }} />
      ))}
      {(["nw", "ne", "se", "sw"] as const).map((h) => (
        <g key={h} data-handle={h} style={{ cursor: handleCursor(h, corners) }}>
          <polygon className="cv-hit" points={points(zones[h])} />
          <rect className="cv-handle" x={hp[h].x - 4} y={hp[h].y - 4} width={8} height={8} rx={1} />
        </g>
      ))}
    </g>
  );
}

export interface CreationPreview {
  kind: "rect" | "ellipse" | "polygon" | "star" | "frame" | "section" | "slice" | "line" | "text";
  /** For lines: the two ends (page space). */
  line?: { x1: number; y1: number; x2: number; y2: number };
  /** Page space. */
  rect: Rect;
}

export const SelectionOverlay = memo(function SelectionOverlay({ marquee, creation, hideHandles }: { marquee: Rect | null; creation: CreationPreview | null; hideHandles: boolean }) {
  const viewport = useEditor((s) => s.viewport);
  const selection = useEditor((s) => s.selection);
  const hover = useEditor((s) => s.hover);
  // Preferences ▸ Highlight layers on hover (on by default); Select elements always shows what it would pick.
  const highlightOnHover = useApp((s) => s.highlightOnHover);
  const hoverForced = useEditor((s) => s.hoverFromLayers || s.tool === "select-elements");
  const showHover = highlightOnHover || hoverForced;
  const tool = useEditor((s) => s.tool);
  // Outlines go where layers are drawn: a suggestion's After view while it is shown.
  const shown = useShownDoc();
  const ov = usePreview((s) => s.overrides);
  // Tree-changing drags (drop into a frame, Alt-duplicate) preview a whole document.
  const dragDoc = usePreview((s) => s.doc);
  const guides = usePreview((s) => s.guides);
  const spacings = usePreview((s) => s.spacings);
  const dropTarget = usePreview((s) => s.dropTarget);
  // Where layers dragged inside auto layout will land (P4.4).
  const slot = usePreview((s) => s.slot);
  const insertion = usePreview((s) => s.insertion);
  const doc = dragDoc ?? shown;
  // A layer the suggestion in view holds is outlined, without handles: it changes once accepted.
  const held = useInSuggestion(selection);
  const measuring = useEditor((s) => s.measuring);
  // Vector edit mode draws its own points and path instead of a box (Figma).
  const editingVector = useEditor((s) => s.editingVector);
  // The in-place text editor draws its own outline; the layer's (stale) box would sit under it.
  const editingText = useEditor((s) => s.editingText);
  if (!doc) return null;

  const live = selection.filter((id) => doc.get(id) && id !== editingVector && id !== editingText);
  const outlines = live.map((id) => ({ id, c: screenCorners(doc, id, ov, viewport) }));
  const hoverCorners = hover && !live.includes(hover) && doc.get(hover) ? screenCorners(doc, hover, ov, viewport) : null;
  const single = live.length === 1 ? outlines[0] : undefined;
  const bounds = live.length ? selectionBounds(doc, live, ov) : null;
  const screenBounds = bounds ? { ...worldToScreen(viewport, bounds), w: bounds.w * viewport.zoom, h: bounds.h * viewport.zoom } : null;
  const size = single ? (ov[single.id]?.size ?? doc.get(single.id)!.size) : bounds;
  const handleTool = tool === "move" || tool === "scale";
  // Layers inside an instance keep their main's place and size (Figma): no handles.
  const showHandles = !!single && handleTool && !hideHandles && !held && !doc.get(single.id)!.locked && !inInstance(doc.get(single.id));
  const showGroupHandles = live.length > 1 && handleTool && !hideHandles && !held && live.every((id) => !doc.get(id)!.locked && !inInstance(doc.get(id)));
  const tinted = (id: NodeId) => componentTinted(doc, id) || undefined;
  // Figma § 3: a hovered or selected instance shows its slots with a pink border.
  const slotOutlines = [...new Set([...live, ...(hover && showHover ? [hover] : [])])].flatMap((id) => instanceSlots(doc, id)).map((id) => ({ id, c: screenCorners(doc, id, ov, viewport) }));
  // Alt: distances from the selection to the hovered layer, or to the selection's parent.
  let redlines: { x1: number; y1: number; x2: number; y2: number; value: number }[] = [];
  let measureTarget: NodeId | null = null;
  if (measuring && bounds && tool === "move" && !hideHandles && !marquee) {
    const parent = doc.get(live[0]!)?.parent;
    const parentNode = parent ? doc.get(parent) : undefined;
    measureTarget = hover && !live.includes(hover) && doc.get(hover) ? hover : parentNode && parentNode.kind !== "page" ? parentNode.id : null;
    if (measureTarget) {
      const tb = worldBounds(doc, measureTarget, ov);
      redlines = measure(bounds, tb).map((l) => {
        const a = worldToScreen(viewport, { x: l.x1, y: l.y1 });
        const b = worldToScreen(viewport, { x: l.x2, y: l.y2 });
        return { x1: a.x, y1: a.y, x2: b.x, y2: b.y, value: l.value };
      });
    }
  }
  // Equal-spacing markers: the gap as a line with end ticks, in screen space.
  const gaps = spacings.map((g) => {
    const a = worldToScreen(viewport, g.axis === "x" ? { x: g.from, y: g.at } : { x: g.at, y: g.from });
    const b = worldToScreen(viewport, g.axis === "x" ? { x: g.to, y: g.at } : { x: g.at, y: g.to });
    return { axis: g.axis, a, b, value: g.value };
  });
  const creationScreen = creation ? { ...worldToScreen(viewport, creation.rect), w: creation.rect.w * viewport.zoom, h: creation.rect.h * viewport.zoom } : null;

  return (
    <>
      <svg className="cv-overlay" aria-hidden="true" data-ds={single ? tinted(single.id) : undefined}>
        {slotOutlines.map((o) => (
          <polygon key={`slot:${o.id}`} className="cv-outline" data-kind="slot" points={points(o.c)} />
        ))}
        {hoverCorners && showHover ? <polygon className="cv-outline" data-kind="hover" data-ds={tinted(hover!)} points={points(hoverCorners)} /> : null}
        {dropTarget && doc.get(dropTarget) && doc.get(dropTarget)!.kind !== "page" ? (
          <polygon className="cv-outline" data-kind="drop" points={points(screenCorners(doc, dropTarget, ov, viewport))} />
        ) : null}
        {slot ? (
          <rect
            className="cv-slot"
            {...(() => {
              const a = worldToScreen(viewport, slot);
              return { x: a.x, y: a.y, width: slot.w * viewport.zoom, height: slot.h * viewport.zoom };
            })()}
          />
        ) : null}
        {insertion
          ? (() => {
              const a = worldToScreen(viewport, { x: insertion.x1, y: insertion.y1 });
              const b = worldToScreen(viewport, { x: insertion.x2, y: insertion.y2 });
              return <line className="cv-insertion" x1={a.x} y1={a.y} x2={b.x} y2={b.y} />;
            })()
          : null}
        {guides.map((g, i) => {
          const a = worldToScreen(viewport, g.axis === "x" ? { x: g.at, y: g.from } : { x: g.from, y: g.at });
          const b = worldToScreen(viewport, g.axis === "x" ? { x: g.at, y: g.to } : { x: g.to, y: g.at });
          return <line key={i} className="cv-guide" x1={a.x} y1={a.y} x2={b.x} y2={b.y} />;
        })}
        {gaps.map((g, i) => {
          const t = 4; // half tick length (screen px)
          const tick = (p: Point) => (g.axis === "x" ? `M${p.x} ${p.y - t}V${p.y + t}` : `M${p.x - t} ${p.y}H${p.x + t}`);
          return <path key={`s${i}`} className="cv-spacing" d={`M${g.a.x} ${g.a.y}L${g.b.x} ${g.b.y}${tick(g.a)}${tick(g.b)}`} />;
        })}
        {outlines.map((o) =>
          doc.get(o.id)?.kind === "line" ? (
            <line key={o.id} className="cv-outline" data-kind="selection" x1={o.c[0]!.x} y1={o.c[0]!.y} x2={o.c[1]!.x} y2={o.c[1]!.y} />
          ) : (
            <polygon key={o.id} className="cv-outline" data-kind="selection" data-ds={tinted(o.id)} points={points(o.c)} />
          ),
        )}
        {live.length > 1 && screenBounds ? <rect className="cv-outline" data-kind="group" x={screenBounds.x} y={screenBounds.y} width={screenBounds.w} height={screenBounds.h} /> : null}
        {showHandles && doc.get(single!.id)?.kind === "line" ? (
          <g className="cv-handles">
            {(["start", "end"] as const).map((end) => {
              const p = end === "start" ? single!.c[0]! : single!.c[1]!;
              return (
                <g key={end} data-line-end={end} style={{ cursor: "move" }}>
                  <circle className="cv-hit" cx={p.x} cy={p.y} r={8} />
                  <circle className="cv-handle" cx={p.x} cy={p.y} r={4} />
                </g>
              );
            })}
          </g>
        ) : showHandles ? (
          <Handles corners={single!.c} />
        ) : null}
        {showGroupHandles && screenBounds ? (
          <Handles
            corners={[
              { x: screenBounds.x, y: screenBounds.y },
              { x: screenBounds.x + screenBounds.w, y: screenBounds.y },
              { x: screenBounds.x + screenBounds.w, y: screenBounds.y + screenBounds.h },
              { x: screenBounds.x, y: screenBounds.y + screenBounds.h },
            ]}
          />
        ) : null}
        {measureTarget ? <polygon className="cv-redline" data-kind="target" points={points(screenCorners(doc, measureTarget, ov, viewport))} /> : null}
        {redlines.map((l, i) => (
          <line key={`m${i}`} className="cv-redline" x1={l.x1} y1={l.y1} x2={l.x2} y2={l.y2} />
        ))}
        {marquee ? <rect className="cv-marquee" x={marquee.x} y={marquee.y} width={marquee.w} height={marquee.h} /> : null}
        {creation?.kind === "line" && creation.line ? (
          (() => {
            const a = worldToScreen(viewport, { x: creation.line.x1, y: creation.line.y1 });
            const b = worldToScreen(viewport, { x: creation.line.x2, y: creation.line.y2 });
            return <line className="cv-create" x1={a.x} y1={a.y} x2={b.x} y2={b.y} />;
          })()
        ) : creationScreen ? (
          creation!.kind === "polygon" || creation!.kind === "star" ? (
            <polygon
              className="cv-create"
              points={pointsAttr(polygonPoints({ kind: creation!.kind, size: { w: creationScreen.w, h: creationScreen.h } }).map((p) => ({ x: p.x + creationScreen.x, y: p.y + creationScreen.y })))}
            />
          ) : creation!.kind === "ellipse" ? (
            <ellipse className="cv-create" cx={creationScreen.x + creationScreen.w / 2} cy={creationScreen.y + creationScreen.h / 2} rx={creationScreen.w / 2} ry={creationScreen.h / 2} />
          ) : (
            <rect className="cv-create" x={creationScreen.x} y={creationScreen.y} width={creationScreen.w} height={creationScreen.h} />
          )
        ) : null}
      </svg>
      {/* Select elements: name the element under the pointer (any depth), above its outline. */}
      {tool === "select-elements" && hoverCorners && hover ? (
        <span
          className="cv-badge"
          style={{ transform: `translate(${Math.min(...hoverCorners.map((p) => p.x))}px, ${Math.min(...hoverCorners.map((p) => p.y)) - 4}px) translateY(-100%)` }}
        >
          {doc.get(hover)!.name}
          <span className="cv-badge__kind">{doc.isScreen(hover) ? "Screen" : KIND_LABEL[doc.get(hover)!.kind]}</span>
        </span>
      ) : null}
      {screenBounds && size && !marquee ? (
        <span className="cv-size u-num" data-ds={live.every((id) => componentTinted(doc, id)) || undefined} style={{ transform: `translate(${screenBounds.x + screenBounds.w / 2}px, ${screenBounds.y + screenBounds.h + SIZE_BADGE_GAP}px) translateX(-50%)` }}>
          {single && doc.get(single.id)?.kind === "line" ? fmt(size.w) : `${fmt(size.w)} × ${fmt(size.h)}`}
        </span>
      ) : null}
      {redlines.map((l, i) => (
        <span key={`ml${i}`} className="cv-redlabel u-num" style={{ transform: `translate(${(l.x1 + l.x2) / 2}px, ${(l.y1 + l.y2) / 2}px) translate(-50%, -50%)` }}>
          {fmt(l.value)}
        </span>
      ))}
      {gaps.map((g, i) => (
        <span key={`sl${i}`} className="cv-redlabel u-num" data-kind="spacing" style={{ transform: `translate(${(g.a.x + g.b.x) / 2}px, ${(g.a.y + g.b.y) / 2}px) ${g.axis === "x" ? "translate(-50%, calc(-100% - 6px))" : "translate(6px, -50%)"}` }}>
          {fmt(g.value)}
        </span>
      ))}
      {creationScreen && creation!.kind !== "line" && creation!.rect.w > 0 ? (
        <span className="cv-size u-num" style={{ transform: `translate(${creationScreen.x + creationScreen.w / 2}px, ${creationScreen.y + creationScreen.h + SIZE_BADGE_GAP}px) translateX(-50%)` }}>
          {fmt(Math.round(creation!.rect.w))} × {fmt(Math.round(creation!.rect.h))}
        </span>
      ) : null}
    </>
  );
});
