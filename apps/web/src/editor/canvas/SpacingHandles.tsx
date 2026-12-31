import { bandHit, screenRect, SpacingGrip, SpacingValue, useBandHover, useFrameHandles, useFrameDrag } from "./handleControls";
import type { AutoLayout, NodeId, Rect } from "@vangogh/engine";
import type { PointerEvent } from "react";
import { run } from "../doc/actions";
import { usePreview } from "../doc/preview";
import { gridGeometryOf } from "../doc/gridEngine";
import { gapValue, spacingDrag, spacingRegions, withSettings, type SpacingRegion } from "../doc/spacing";

/*
 * Padding and gap handles on a selected auto-layout frame (TODO P4.4, P4.7; Figma): hovering a
 * padding band or the space between two layers (or rows, or grid tracks) tints it and shows its value and a grip; dragging
 * the grip changes it live (Alt: the opposite side too, Shift: every side) and commits one
 * `autoLayout.set`. Only the grips take the pointer: pressing a band still selects, moves or
 * resizes as usual (hover is hit-tested from the pointer's position).
 */

const GAP_LABEL = { gap: "Gap between items", crossGap: "Gap between rows", columnGap: "Column gap", rowGap: "Row gap" } as const;

interface Band {
  region: SpacingRegion;
  /** Which value it shows: a gap key (shared by every gap of that kind) or a padding side. */
  key: string;
  /** Screen rects: what it covers, and where it reacts to the pointer. */
  rect: Rect;
  hit: Rect;
  padding: boolean;
  /** Grip across a horizontal band (top/bottom padding, row gaps)? */
  across: boolean;
}

interface Drag {
  band: number;
  al: AutoLayout;
  from: { x: number; y: number };
  settings: Record<string, number> | null;
}

function bands(regions: readonly SpacingRegion[], toScreen: (r: Rect) => Rect): Band[] {
  return regions.map((region) => {
    const rect = toScreen(region.rect);
    const across = region.kind === "padding" ? region.side === "top" || region.side === "bottom" : region.axis === "y";
    const hit = bandHit(rect, across, region.kind === "padding" ? region.side : undefined);
    return { region, key: region.kind === "gap" ? region.key : region.side, rect, hit, across, padding: region.kind === "padding" };
  });
}

export function SpacingHandles({ hidden }: { hidden: boolean }) {
  const { viewport, id, doc, version, ov, node, active } = useFrameHandles(hidden);
  const { drag, dragRef, setDrag } = useFrameDrag<Drag>(id);
  const regions = active ? spacingRegions(doc!, id!, ov, gridGeometryOf(doc!, id!, ov, version)) : null;
  const z = viewport.zoom;
  const list = regions && node?.autoLayout ? bands(regions, (r) => screenRect(viewport, r)) : [];
  const { svgRef, hover } = useBandHover(active, list, dragRef, true);
  if (!list.length || !id || !node?.autoLayout) return <svg ref={svgRef} className="cv-spacing-handles" aria-hidden="true" />;
  const al = (ov[id]?.autoLayout ?? node.autoLayout) as AutoLayout;

  const begin = (e: PointerEvent<Element>, band: number) => {
    if (e.button !== 0) return;
    e.stopPropagation();
    (e.currentTarget as Element).setPointerCapture(e.pointerId);
    setDrag({ band, al: node.autoLayout!, from: { x: e.clientX, y: e.clientY }, settings: null });
  };
  const move = (e: PointerEvent<Element>) => {
    const d = dragRef.current;
    if (!d || !(e.currentTarget as Element).hasPointerCapture(e.pointerId)) return;
    const settings = spacingDrag(d.al, list[d.band]!.region, (e.clientX - d.from.x) / z, (e.clientY - d.from.y) / z, { alt: e.altKey, shift: e.shiftKey });
    setDrag({ ...d, settings });
    usePreview.getState().set({ [id]: { autoLayout: withSettings(d.al, settings) } });
  };
  const end = () => {
    const d = dragRef.current;
    if (!d) return;
    setDrag(null);
    const changed = !!d.settings && JSON.stringify(withSettings(d.al, d.settings)) !== JSON.stringify(d.al);
    void run(changed ? { command: "autoLayout.set", args: { ids: [id], ...d.settings } } : null, { clear: [id] as NodeId[] });
  };

  // What's lit: the dragged or hovered band, and with it every band showing the same value
  // (all gaps; the opposite side with Alt / every side with Shift while dragging).
  const focus = drag ? drag.band : hover;
  const focusKey = focus === null ? null : list[focus]?.key;
  const changing = drag?.settings ? Object.keys(drag.settings) : [];
  const lit = (b: Band) =>
    b.key === focusKey || (b.region.kind !== "gap" && changing.includes(`padding${b.key[0]!.toUpperCase()}${b.key.slice(1)}`));
  const valueOf = (b: Band) => {
    const v = drag?.settings ? withSettings(drag.al, drag.settings) : al;
    return b.region.kind === "gap" ? gapValue(v, b.region.key) : v.padding[b.region.side];
  };
  const fb = focus === null ? null : list[focus]!;

  return (
    <>
      <svg ref={svgRef} className="cv-spacing-handles" aria-label="Padding and gap">
        {list.map((b, i) =>
          lit(b) ? <rect key={`t${i}`} className="cv-spacing__tint" data-kind={b.region.kind} x={b.rect.x} y={b.rect.y} width={Math.max(0, b.rect.w)} height={Math.max(0, b.rect.h)} /> : null,
        )}
        {fb ? (
          <SpacingGrip
            band={fb}
            label={fb.region.kind === "padding" ? `Padding ${fb.key}` : fb.region.key === "crossGap" && fb.region.axis === "x" ? "Gap between columns" : GAP_LABEL[fb.region.key]}
            value={valueOf(fb)}
            begin={(e) => begin(e, focus!)}
            move={move}
            end={end}
          />
        ) : null}
      </svg>
      {fb ? <SpacingValue band={fb} value={valueOf(fb)} /> : null}
    </>
  );
}
