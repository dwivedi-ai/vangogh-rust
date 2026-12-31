import { useFrameHandles, useFrameDrag } from "./handleControls";
import type { AutoLayout, GridTrack } from "@vangogh/engine";
import { Menu, MenuContent, MenuRadioGroup, MenuRadioItem, MenuTrigger } from "@vangogh/ui";
import { type CSSProperties, type PointerEvent } from "react";
import { run } from "../doc/actions";
import { worldToScreen, worldTransform } from "../doc/geometry";
import { IMPLICIT_GRID, resizedTrack, trackLabel, tracksOf, withTrack, type GridAxis, type GridGeometry } from "../doc/grid";
import { gridGeometryOf } from "../doc/gridEngine";
import { usePreview } from "../doc/preview";

/*
 * Grid auto layout on the canvas (TODO P4.4a, Figma): with a grid frame selected, its cells show as
 * dashed outlines and every column and row gets a size chip outside the frame ("1fr", "120",
 * "Hug"). A chip's menu switches the track between Fixed, Fill and Hug; dragging the grip at a
 * track's end resizes it (it becomes fixed), live, then one `autoLayout.set {grid}`. Gaps between
 * tracks are dragged with the spacing handles (`SpacingHandles`). The geometry is the layout
 * pass's own (`gridGeometryOf`), so the handles sit exactly on the tracks.
 */

/** Chips sit this far outside the frame (screen px), and need this much room to show. */
const CHIP_GAP = 6;
const CHIP_MIN = 28;

interface Drag {
  axis: GridAxis;
  k: number;
  size: number;
  from: number;
  next: GridTrack | null;
}

export function GridHandles({ hidden }: { hidden: boolean }) {
  const { viewport, id, doc, version, ov, node } = useFrameHandles(hidden);
  const { drag, dragRef, setDrag } = useFrameDrag<Drag>(id);
  const al = node ? ((ov[id!]?.autoLayout ?? node.autoLayout) as AutoLayout | null | undefined) : null;
  const g: GridGeometry | null = node && al?.mode === "grid" ? gridGeometryOf(doc!, id!, ov, version) : null;
  const m = g ? worldTransform(doc!, id!, ov) : null;
  if (!g || !m || !al || Math.abs(m.b) > 1e-9 || Math.abs(m.c) > 1e-9 || m.a <= 0 || m.d <= 0) return null;

  const z = viewport.zoom;
  const sx = (x: number) => worldToScreen(viewport, { x: m.e + x * m.a, y: 0 }).x;
  const sy = (y: number) => worldToScreen(viewport, { x: 0, y: m.f + y * m.d }).y;
  // Above a top-level frame's name label or screen header (ScreenHeader: 24 / 28 px up), on a page or in a section.
  const top = sy(0) - (doc!.isScreen(id!) ? (node!.screen ? 28 : 24) : 0);
  const left = sx(0);
  const grid = al.grid ?? IMPLICIT_GRID;
  const columns = tracksOf(grid, "columns", g.columns.length);
  const rows = tracksOf(grid, "rows", g.rows.length);
  const x0 = sx(g.columns[0]?.[0] ?? 0);
  const x1 = sx(g.columns.length ? g.columns[g.columns.length - 1]![0] + g.columns[g.columns.length - 1]![1] : 0);
  const y0 = sy(g.rows[0]?.[0] ?? 0);
  const y1 = sy(g.rows.length ? g.rows[g.rows.length - 1]![0] + g.rows[g.rows.length - 1]![1] : 0);

  // Merge the single edited track into the latest document. A drag can
  // outlive another client's edit to a gap, another track or the other axis.
  const current = node!.autoLayout?.grid ?? IMPLICIT_GRID;
  const setTrack = (axis: GridAxis, k: number, track: GridTrack | null) => {
    const patch = track && node!.autoLayout?.mode === "grid" && JSON.stringify(track) !== JSON.stringify(current[axis][k])
      ? { [axis]: withTrack(current, axis, k, track)[axis] }
      : null;
    void run(patch ? { command: "autoLayout.set", args: { ids: [id], grid: patch } } : null, { clear: [id!] });
  };
  const begin = (e: PointerEvent<Element>, axis: GridAxis, k: number) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    e.preventDefault();
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    const size = (axis === "columns" ? g.columns : g.rows)[k]![1];
    setDrag({ axis, k, size, from: axis === "columns" ? e.clientX : e.clientY, next: null });
  };
  const move = (e: PointerEvent<Element>) => {
    const d = dragRef.current;
    if (!d || !(e.currentTarget as Element).hasPointerCapture(e.pointerId)) return;
    const delta = ((d.axis === "columns" ? e.clientX : e.clientY) - d.from) / z;
    const next = resizedTrack(d.size, delta);
    setDrag({ ...d, next });
    usePreview.getState().set({ [id!]: { autoLayout: { ...node!.autoLayout!, grid: withTrack(current, d.axis, d.k, next) } } });
  };
  const end = () => {
    const d = dragRef.current;
    if (!d) return;
    setDrag(null);
    setTrack(d.axis, d.k, d.next);
  };

  const chip = (axis: GridAxis, k: number, t: GridTrack, style: CSSProperties, len: number) => (
    <Menu key={`${axis}${k}`}>
      <MenuTrigger asChild>
        <button
          type="button"
          className="cv-grid-chip u-num"
          data-overlay
          data-axis={axis}
          data-active={(drag?.axis === axis && drag.k === k) || undefined}
          style={style}
          aria-label={`${axis === "columns" ? "Column" : "Row"} ${k + 1}: ${trackLabel(t)}`}
          title={`${axis === "columns" ? "Column" : "Row"} ${k + 1}`}
        >
          <span className="cv-grid-chip__label">{len >= CHIP_MIN ? trackLabel(t) : null}</span>
        </button>
      </MenuTrigger>
      <MenuContent align="center">
        <MenuRadioGroup
          value={t.kind}
          onValueChange={(v) => {
            const size = (axis === "columns" ? g.columns : g.rows)[k]![1];
            setTrack(axis, k, v === "fixed" ? resizedTrack(size, 0) : v === "fr" ? { kind: "fr", fr: 1 } : { kind: "hug" });
          }}
        >
          <MenuRadioItem value="fixed">Fixed {axis === "columns" ? "width" : "height"}</MenuRadioItem>
          <MenuRadioItem value="fr">Fill</MenuRadioItem>
          <MenuRadioItem value="hug">Hug contents</MenuRadioItem>
        </MenuRadioGroup>
      </MenuContent>
    </Menu>
  );

  return (
    <>
      <svg className="cv-grid-handles" aria-hidden="true">
        {g.columns.map(([cl, cw], c) =>
          g.rows.map(([rt, rh], r) => (
            <rect key={`${c}:${r}`} className="cv-grid__cell" x={sx(cl)} y={sy(rt)} width={Math.max(0, cw * m.a * z)} height={Math.max(0, rh * m.d * z)} />
          )),
        )}
      </svg>
      <div className="cv-grid-chips" aria-label="Grid tracks" role="group">
        {g.columns.map(([cl, cw], k) => {
          const w = cw * m.a * z;
          return chip("columns", k, columns[k]!, { transform: `translate(${sx(cl)}px, ${top - CHIP_GAP}px) translateY(-100%)`, width: Math.max(4, w) }, w);
        })}
        {g.rows.map(([rt, rh], k) => {
          const h = rh * m.d * z;
          return chip("rows", k, rows[k]!, { transform: `translate(${left - CHIP_GAP}px, ${sy(rt)}px) translateX(-100%)`, height: Math.max(4, h) }, h);
        })}
        {g.columns.map(([cl, cw], k) => (
          <span
            key={`gc${k}`}
            className="cv-grid-grip"
            data-overlay
            data-axis="columns"
            role="slider"
            aria-label={`Column ${k + 1} width`}
            aria-valuenow={Math.round(cw)}
            style={{ transform: `translate(${sx(cl + cw)}px, ${top - CHIP_GAP}px) translate(-50%, -100%)` }}
            onPointerDown={(e) => begin(e, "columns", k)}
            onPointerMove={move}
            onPointerUp={end}
            onLostPointerCapture={end}
          />
        ))}
        {g.rows.map(([rt, rh], k) => (
          <span
            key={`gr${k}`}
            className="cv-grid-grip"
            data-overlay
            data-axis="rows"
            role="slider"
            aria-label={`Row ${k + 1} height`}
            aria-valuenow={Math.round(rh)}
            style={{ transform: `translate(${left - CHIP_GAP}px, ${sy(rt + rh)}px) translate(-100%, -50%)` }}
            onPointerDown={(e) => begin(e, "rows", k)}
            onPointerMove={move}
            onPointerUp={end}
            onLostPointerCapture={end}
          />
        ))}
      </div>
      {/* The content box the tracks fill, for orientation while a track is dragged. */}
      {drag ? <span className="cv-grid-extent" style={{ transform: `translate(${x0}px, ${y0}px)`, width: x1 - x0, height: y1 - y0 }} /> : null}
    </>
  );
}
