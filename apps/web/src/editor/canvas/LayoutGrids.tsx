import { multiply, type NodeId } from "@vangogh/engine";
import { gridBands, gridFrames } from "../doc/layoutGrids";
import { useMemo } from "react";
import { colorToCss } from "../paint/color";
import { worldTransform } from "../doc/geometry";
import { usePreview } from "../doc/preview";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { useView } from "../viewState";

/*
 * Layout grids on the canvas (P4.5b; Figma's layout guides): each frame's visible columns, rows
 * and uniform grids drawn over it, clipped to it. ⌃G (Ctrl+⇧4) hides them all. The same band
 * maths as Rust `LayoutGrid::bands` (shared fixture `layout-grids.json`), which snapping uses too.
 */

export function LayoutGrids({ pageId }: { pageId: NodeId }) {
  const on = useView((s) => s.layoutGrids);
  const viewport = useEditor((s) => s.viewport);
  const doc = useDoc((s) => s.doc);
  const version = useDoc((s) => s.version);
  const ov = usePreview((s) => s.overrides);
  // Which frames have grids: found again only when the document changes.
  const frames = useMemo(() => (doc && on ? gridFrames(doc, pageId) : []), [doc, on, pageId, version]);
  if (!on || !doc || !frames.length) return null;
  const view = { a: viewport.zoom, b: 0, c: 0, d: viewport.zoom, e: viewport.panX, f: viewport.panY };
  return (
    <svg className="cv-layout-grids" aria-hidden="true">
      {frames.map((id) => {
        const n = doc.get(id);
        if (!n) return null;
        const size = ov[id]?.size ?? n.size;
        const m = multiply(view, worldTransform(doc, id, ov));
        const cid = `lg-${id.replace(/[^a-zA-Z0-9]/g, "_")}`;
        return (
          <g key={id} transform={`matrix(${m.a} ${m.b} ${m.c} ${m.d} ${m.e} ${m.f})`} data-layout-grid={id}>
            <clipPath id={cid}>
              <rect width={size.w} height={size.h} />
            </clipPath>
            <g clipPath={`url(#${cid})`}>
              {(n.layoutGrids ?? []).map((g, i) => {
                if (!g.visible) return null;
                const fill = colorToCss(g.color);
                if (g.pattern === "grid") {
                  const v = gridBands(g, size.w).map(([x]) => `M${x} 0V${size.h}`);
                  const h = gridBands(g, size.h).map(([y]) => `M0 ${y}H${size.w}`);
                  return <path key={i} d={[...v, ...h].join("")} stroke={fill} strokeWidth={1} vectorEffect="non-scaling-stroke" fill="none" />;
                }
                const cols = g.pattern === "columns";
                return (
                  <g key={i} fill={fill}>
                    {gridBands(g, cols ? size.w : size.h).map(([s, l], j) =>
                      cols ? <rect key={j} x={s} y={0} width={l} height={size.h} /> : <rect key={j} x={0} y={s} width={size.w} height={l} />,
                    )}
                  </g>
                );
              })}
            </g>
          </g>
        );
      })}
    </svg>
  );
}
