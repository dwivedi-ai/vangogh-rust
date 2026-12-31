import type { NodeId, Rect } from "@vangogh/engine";
import type { PointerEvent } from "react";
import { run } from "../doc/actions";
import { parentDelta, screenToWorld, translated, type Point, type SceneDoc } from "../doc/geometry";
import { usePreview } from "../doc/preview";
import { gridPacked, gridSwap, packed, smartGrid, smartRow, swapOrder, type SmartGrid, type SmartRow } from "../doc/smartSelection";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { bandHit, screenRect, SpacingGrip, SpacingValue, useBandHover, useHandleDrag } from "./handleControls";

/** Smart selection reorders a row by insertion or a grid by swapping cells. Both preview
 * page-space deltas, then commit the final packed positions in one node.setGeometry. */
type Layout = SmartRow | SmartGrid;
type Axis = "x" | "y";
type Drag = { from: Point; layout: Layout } & (
  | { kind: "gap"; axis: Axis; band: number; value: number }
  | { kind: "swap"; id: NodeId; order: NodeId[]; delta: Point }
);

const LABEL = "Spacing between the selected layers";

function gap(layout: Layout, axis: Axis) {
  return "axis" in layout ? layout.gap : axis === "x" ? layout.colGap : layout.rowGap;
}

function placement(layout: Layout, drag: Drag | null) {
  const order = drag?.kind === "swap" ? drag.order : layout.ids;
  const spacing = (axis: Axis) => drag?.kind === "gap" && drag.axis === axis ? drag.value : gap(layout, axis);
  const moves = "axis" in layout
    ? drag && packed(layout, order, spacing(layout.axis))
    : gridPacked(layout, order, spacing("x"), spacing("y"));
  return { order, spacing, moves };
}

interface Gap {
  axis: Axis;
  rect: Rect;
}

/** Bands span only the overlap of neighboring layers. */
function rowBands(row: SmartRow, ordered: Rect[]): Gap[] {
  const axis = row.axis;
  const cross = axis === "x" ? "y" : "x";
  const size = axis === "x" ? "w" : "h";
  const thickness = axis === "x" ? "h" : "w";
  return ordered.slice(1).map((next, i) => {
    const prev = ordered[i]!;
    const start = prev[axis] + prev[size];
    const side = Math.max(prev[cross], next[cross]);
    const length = Math.max(0, next[axis] - start);
    const overlap = Math.max(0, Math.min(prev[cross] + prev[thickness], next[cross] + next[thickness]) - side);
    const rect = axis === "x" ? { x: start, y: side, w: length, h: overlap } : { x: side, y: start, w: overlap, h: length };
    return { axis, rect };
  });
}

/** Column bands precede row bands so the vertical grip wins at an intersection. */
function gridBands(grid: SmartGrid, colGap: number, rowGap: number): Gap[] {
  const width = grid.colWidths.reduce((a, w) => a + w, 0) + colGap * (grid.cols - 1);
  const height = grid.rowHeights.reduce((a, h) => a + h, 0) + rowGap * (grid.rows - 1);
  const bands: Gap[] = [];
  let { x, y } = grid.origin;
  for (const w of grid.colWidths.slice(0, -1)) {
    x += w;
    bands.push({ axis: "x", rect: { x, y: grid.origin.y, w: colGap, h: height } });
    x += colGap;
  }
  for (const h of grid.rowHeights.slice(0, -1)) {
    y += h;
    bands.push({ axis: "y", rect: { x: grid.origin.x, y, w: width, h: rowGap } });
    y += rowGap;
  }
  return bands;
}

function transforms(doc: SceneDoc, moves: Map<NodeId, Point>) {
  return Array.from(moves, ([id, d]) => {
    const p = parentDelta(doc, id, d.x, d.y);
    const n = doc.get(id)!;
    return { id, transform: translated(n.transform, p.x, p.y), size: n.size };
  });
}

export function SmartHandles({ hidden }: { hidden: boolean }) {
  const tool = useEditor((s) => s.tool);
  const selection = useEditor((s) => s.selection);
  const doc = useDoc((s) => s.doc);
  useDoc((s) => s.version);
  const active = !hidden && doc && (tool === "move" || tool === "visual-edits");
  const layout = active ? smartRow(doc, selection) ?? smartGrid(doc, selection) : null;
  if (!layout || !doc) return <svg className="cv-spacing-handles" aria-hidden="true" />;
  return <Handles key={"axis" in layout ? "row" : "grid"} layout={layout} doc={doc} />;
}

function Handles({ layout, doc }: { layout: Layout; doc: SceneDoc }) {
  const viewport = useEditor((s) => s.viewport);
  const row = "axis" in layout;
  const { drag, dragRef, setDrag } = useHandleDrag<Drag>(row ? (d) => usePreview.getState().clear(d.layout.ids) : null);
  const { order, spacing, moves } = placement(row && drag ? drag.layout : layout, drag);
  const boxes = new Map(layout.ids.map((id, i) => {
    const b = layout.boxes[i]!;
    // Do not round an idle row. A dragged layer follows the pointer until release.
    const d = drag?.kind === "swap" && drag.id === id ? drag.delta : moves?.get(id);
    return [id, d ? { ...b, x: b.x + d.x, y: b.y + d.y } : b];
  }));
  const gaps = row ? rowBands(layout, order.map((id) => boxes.get(id)!)) : gridBands(layout, spacing("x"), spacing("y"));
  const bands = gaps.map(({ axis, rect }) => ({ axis, across: axis === "y", hit: bandHit(screenRect(viewport, rect), axis === "y") }));
  const { svgRef, hover } = useBandHover(true, bands, dragRef);
  const focus = drag?.kind === "gap" ? drag.band : hover;
  const fb = focus !== null && drag?.kind !== "swap" ? bands[focus] : undefined;

  const capture = (e: PointerEvent<Element>) => {
    e.stopPropagation();
    e.currentTarget.setPointerCapture(e.pointerId);
    return { from: { x: e.clientX, y: e.clientY }, layout };
  };
  const move = (e: PointerEvent<Element>) => {
    const current = dragRef.current;
    if (!current || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
    const d = row ? current : { ...current, layout };
    const delta = { x: (e.clientX - d.from.x) / viewport.zoom, y: (e.clientY - d.from.y) / viewport.zoom };
    let next: Drag;
    if (d.kind === "gap") {
      next = { ...d, value: Math.max(0, Math.round(gap(d.layout, d.axis) + delta[d.axis])) };
    } else {
      const box = svgRef.current!.getBoundingClientRect();
      const point = screenToWorld(viewport, { x: e.clientX - box.left, y: e.clientY - box.top });
      const order = "axis" in d.layout ? swapOrder(d.layout, d.id, point) : gridSwap(d.layout, d.id, point);
      next = { ...d, order, delta };
    }
    setDrag(next);
    const moves = placement(next.layout, next).moves!;
    if (next.kind === "swap") moves.set(next.id, delta);
    usePreview.getState().set(Object.fromEntries(transforms(doc, moves).map(({ id, transform }) => [id, { transform }])));
  };
  const end = () => {
    const d = dragRef.current;
    if (!d) return;
    setDrag(null);
    const items = transforms(doc, placement(row ? d.layout : layout, d).moves!).filter(({ id, transform }) => {
      const n = doc.get(id)!.transform;
      return Math.abs(n.e - transform.e) > 1e-6 || Math.abs(n.f - transform.f) > 1e-6;
    });
    void run(items.length ? { command: "node.setGeometry", args: { items } } : null, { clear: layout.ids });
  };

  return (
    <>
      <svg ref={svgRef} className="cv-spacing-handles" aria-label={LABEL}>
        {bands.map(({ axis, hit }, i) => axis === fb?.axis ? (
          <rect key={i} className="cv-spacing__tint" data-kind="gap" x={hit.x} y={hit.y} width={hit.w} height={hit.h} />
        ) : null)}
        {fb ? (
          <SpacingGrip
            band={fb}
            label={row ? LABEL : fb.across ? "Space between rows" : "Space between columns"}
            value={spacing(fb.axis)}
            begin={(e) => {
              if (e.button === 0) setDrag({ ...capture(e), kind: "gap", axis: fb.axis, band: focus!, value: gap(layout, fb.axis) });
            }}
            move={move}
            end={end}
          />
        ) : null}
        {drag?.kind !== "gap" && layout.ids.map((id) => {
          const b = screenRect(viewport, boxes.get(id)!);
          return (
            <g
              key={id}
              className="cv-smart__dot"
              data-overlay
              role="button"
              aria-label={`Move “${doc.get(id)?.name ?? id}” in the ${row ? "row" : "grid"}`}
              data-dragging={drag?.id === id ? "" : undefined}
              onPointerDown={(e) => {
                if (e.button === 0) setDrag({ ...capture(e), kind: "swap", id, order: layout.ids, delta: { x: 0, y: 0 } });
              }}
              onPointerMove={move}
              onPointerUp={end}
              onLostPointerCapture={end}
            >
              <circle cx={b.x + b.w / 2} cy={b.y + b.h / 2} r={9} className="cv-spacing__hit" />
              <circle cx={b.x + b.w / 2} cy={b.y + b.h / 2} r={4} className="cv-smart__pip" />
            </g>
          );
        })}
      </svg>
      {fb ? <SpacingValue band={fb} value={spacing(fb.axis)} /> : null}
    </>
  );
}
