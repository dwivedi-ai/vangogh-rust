import { overlayMetrics } from "@vangogh/ui";
import { LibraryButton } from "../designSystem/LibraryPicker";
import { frameLike } from "../doc/kinds";
import { StyleRow } from "../designSystem/StyleRow";
import { linkedStyle } from "../designSystem/styles";
import type { GridAlign, GridPattern, LayoutGrid, Node, NodeId } from "@vangogh/engine";
import { IconButton, NumberInput, Popover, PopoverAnchor, PopoverContent, PopoverTrigger, Section, Select } from "@vangogh/ui";
import { IconClose, IconColumns, IconGuides, IconHidden, IconMinus, IconPlus, IconRows, IconVisible } from "@vangogh/ui/icons";
import { useState } from "react";
import { previewNodes, run } from "../doc/actions";
import { usePreview } from "../doc/preview";
import { PaintRow } from "../paint/PaintRows";
import { paintColor } from "../paint/color";

/*
 * Layout guides (P4.5b; Figma UI3's "Layout guide" section, formerly layout grid): a frame's
 * uniform grid, columns and rows. + adds a 10 px grid (Figma); each row shows/hides or removes
 * one, and its settings pick the type, count (Auto), alignment, width, margin, gutter and colour.
 * One `node.setLayoutGrids` per change.
 */

/** Figma's defaults for a new grid of each kind. */
export function newGrid(pattern: GridPattern): LayoutGrid {
  const lines = pattern !== "grid";
  return { pattern, count: lines ? 5 : undefined, align: "stretch", size: lines ? 64 : 10, gutter: lines ? 20 : 0, margin: lines ? 20 : 0, color: { r: 1, g: 0, b: 0, a: 0.1 }, visible: true };
}

/** A row's label: "Grid 10px", "5 columns", "Rows (Auto)". */
function gridLabel(g: LayoutGrid): string {
  if (g.pattern === "grid") return `Grid ${g.size}px`;
  const what = g.pattern === "columns" ? "columns" : "rows";
  return g.count == null ? `${what[0]!.toUpperCase()}${what.slice(1)} (Auto)` : `${g.count} ${g.count === 1 ? what.slice(0, -1) : what}`;
}

const PATTERNS: { value: GridPattern; label: string }[] = [
  { value: "grid", label: "Grid" },
  { value: "columns", label: "Columns" },
  { value: "rows", label: "Rows" },
];
const alignOptions = (p: GridPattern): { value: GridAlign; label: string }[] => [
  { value: "stretch", label: "Stretch" },
  { value: "start", label: p === "rows" ? "Top" : "Left" },
  { value: "center", label: "Center" },
  { value: "end", label: p === "rows" ? "Bottom" : "Right" },
];

function GridRow({ grid, onChange, onRemove }: { grid: LayoutGrid; onChange: (g: LayoutGrid, final: boolean) => void; onRemove: () => void }) {
  const [open, setOpen] = useState(false);
  const Icon = grid.pattern === "grid" ? IconGuides : grid.pattern === "columns" ? IconColumns : IconRows;
  const label = gridLabel(grid);
  const num = (key: "size" | "gutter" | "margin", name: string, min = 0) => (
    <NumberInput
      ariaLabel={`Layout guide ${name.toLowerCase()}`}
      label=""
      value={grid[key]}
      min={min}
      onPreview={(v) => v !== null && onChange({ ...grid, [key]: v }, false)}
      onChange={(v) => onChange({ ...grid, [key]: Math.max(min, v) }, true)}
    />
  );
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverAnchor asChild>
        <div className="fx-row" data-hidden={!grid.visible || undefined}>
          <PopoverTrigger asChild>
            <IconButton label={`${label} settings`} icon={<Icon />} size="sm" tooltip={false} active={open} />
          </PopoverTrigger>
          <span className="fx-row__type u-truncate">{label}</span>
          <IconButton label={grid.visible ? `Hide ${label}` : `Show ${label}`} icon={grid.visible ? <IconVisible /> : <IconHidden />} size="sm" tooltip={false} onClick={() => onChange({ ...grid, visible: !grid.visible }, true)} />
          <IconButton label={`Remove ${label}`} icon={<IconMinus />} size="sm" tooltip={false} onClick={onRemove} />
          <PopoverContent className="fx-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
            <div className="fx-pop__head">
              <span className="fx-pop__title">Layout guide</span>
              <IconButton label="Close" icon={<IconClose />} size="sm" tooltip={false} onClick={() => setOpen(false)} />
            </div>
            <div className="fx-pop__body">
              <div className="fx-pop__row">
                <span className="fx-pop__label">Type</span>
                <Select<GridPattern> ariaLabel="Layout guide type" value={grid.pattern} options={PATTERNS} onChange={(p) => onChange({ ...newGrid(p), color: grid.color, visible: grid.visible }, true)} />
              </div>
              {grid.pattern === "grid" ? (
                <div className="fx-pop__row">
                  <span className="fx-pop__label">Size</span>
                  {num("size", "Size", 1)}
                </div>
              ) : (
                <>
                  <div className="fx-pop__row">
                    <span className="fx-pop__label">Count</span>
                    <NumberInput
                      ariaLabel="Layout guide count"
                      label=""
                      value={grid.count ?? "mixed"}
                      mixedLabel="Auto"
                      min={1}
                      max={1000}
                      precision={0}
                      onChange={(v) => onChange({ ...grid, count: Math.max(1, Math.round(v)) }, true)}
                    />
                  </div>
                  <div className="fx-pop__row">
                    <span className="fx-pop__label">{grid.pattern === "rows" ? "Align" : "Type"}</span>
                    <Select<GridAlign> ariaLabel="Layout guide alignment" value={grid.align} options={alignOptions(grid.pattern)} onChange={(a) => onChange({ ...grid, align: a }, true)} />
                  </div>
                  {grid.align !== "stretch" || grid.count == null ? (
                    <div className="fx-pop__row">
                      <span className="fx-pop__label">{grid.pattern === "rows" ? "Height" : "Width"}</span>
                      {num("size", grid.pattern === "rows" ? "Height" : "Width", 1)}
                    </div>
                  ) : null}
                  <div className="fx-pop__row">
                    <span className="fx-pop__label">{grid.align === "stretch" ? "Margin" : "Offset"}</span>
                    {num("margin", "Margin")}
                  </div>
                  <div className="fx-pop__row">
                    <span className="fx-pop__label">Gutter</span>
                    {num("gutter", "Gutter")}
                  </div>
                </>
              )}
              <div className="fx-pop__row">
                <span className="fx-pop__label">Color</span>
                <PaintRow
                  label="Layout guide color"
                  paint={{ type: "solid", color: { ...grid.color, a: 1 }, opacity: grid.color.a, visible: true }}
                  solidOnly
                  onChange={(p, final) => onChange({ ...grid, color: { ...paintColor(p), a: paintColor(p).a * p.opacity } }, final)}
                />
              </div>
            </div>
          </PopoverContent>
        </div>
      </PopoverAnchor>
    </Popover>
  );
}

/** Frames only; with several selected, their grids when they agree. */
export function LayoutGridSection({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  if (!nodes.length || !nodes.every((n) => frameLike(n))) return null;
  const key = (n: Node) => JSON.stringify(n.layoutGrids ?? []);
  const mixed = new Set(nodes.map(key)).size > 1;
  const grids = mixed ? [] : (nodes[0]!.layoutGrids ?? []);
  const commit = (next: LayoutGrid[], final: boolean) => {
    if (!final) {
      previewNodes(ids, () => ({ layoutGrids: next }));
      return;
    }
    void run({ command: "node.setLayoutGrids", args: { ids, grids: next } }, { clear: ids });
  };
  return (
    <Section
      title="Layout guide"
      actions={
        <>
          <LibraryButton slot="grid" nodes={nodes} />
          <IconButton label="Add layout guide" icon={<IconPlus />} size="sm" tooltip={false} onClick={() => commit([...grids, newGrid("grid")], true)} />
        </>
      }
    >
      {linkedStyle(nodes, "grid") ? <StyleRow nodes={nodes} slot="grid" /> : null}
      {mixed ? <p className="list-note">Mixed — adding one replaces them on every frame.</p> : null}
      {linkedStyle(nodes, "grid") ? null : grids.map((g, i) => (
        <GridRow
          key={i}
          grid={g}
          onChange={(next, final) => commit(grids.map((x, j) => (j === i ? next : x)), final)}
          onRemove={() => {
            usePreview.getState().clear(ids);
            commit(grids.filter((_, j) => j !== i), true);
          }}
        />
      ))}
    </Section>
  );
}
