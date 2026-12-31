import type { AutoLayout, CrossAlign, GridLine, GridTrack, GridTracks, Node, NodeId } from "@vangogh/engine";
import { NumberInput, Select, useCommitField } from "@vangogh/ui";
import { IconAlignCenterX, IconAlignCenterY, IconColumns, IconHeight, IconRows, IconWidth } from "@vangogh/ui/icons";
import { useState } from "react";
import { Bindable } from "../designSystem/binding";
import { run } from "../doc/actions";
import { IMPLICIT_GRID, parseTrack, trackLabel, withTrack, type GridAxis } from "../doc/grid";
import { same } from "../doc/layout";

/*
 * Design ▸ Auto layout for grids (TODO P4.4a, Figma): the column and row counts and gaps, then
 * every track's size, typed like Figma's track menu: "120" (fixed px), "2fr" (fill), "Hug". A
 * layer inside a grid gets Grid cell fields: where it starts (1-based, Auto = placed in reading
 * order), how many tracks it spans, and its alignment inside its cell.
 */

function setAutoLayout(ids: readonly NodeId[], settings: Record<string, unknown>) {
  void run({ command: "autoLayout.set", args: { ids: [...ids], ...settings } });
}

/** One track's size: a small text field that takes "120", "1fr" or "hug". */
function TrackField({ axis, k, track, onCommit }: { axis: GridAxis; k: number; track: GridTrack; onCommit: (t: GridTrack) => void }) {
  const [draft, setDraft] = useState<string | null>(null);
  const shown = trackLabel(track);
  const commit = () => {
    const t = draft === null ? null : parseTrack(draft);
    setDraft(null);
    if (t && trackLabel(t) !== shown) onCommit(t);
  };
  const field = useCommitField({ commit, cancel: () => setDraft(null) });
  return (
    <input
      className="grid-track u-num"
      aria-label={`${axis === "columns" ? "Column" : "Row"} ${k + 1} size`}
      title={`${axis === "columns" ? "Column" : "Row"} ${k + 1}: a size in px, a share like 1fr, or Hug`}
      value={draft ?? shown}
      spellCheck={false}
      onChange={(e) => setDraft(e.target.value)}
      onFocus={(e) => e.currentTarget.select()}
      {...field}
      onKeyDown={(e) => {
        if (e.key === "Enter") {
          commit();
          e.currentTarget.select();
        } else field.onKeyDown(e);
      }}
    />
  );
}

function TrackList({ axis, grid, ids }: { axis: GridAxis; grid: GridTracks; ids: NodeId[] }) {
  const commit = (k: number, track: GridTrack) => {
    const next = withTrack(grid, axis, k, track);
    setAutoLayout(ids, { grid: { [axis]: next[axis] } });
  };
  return (
    <div className="grid-tracks" role="group" aria-label={axis === "columns" ? "Column sizes" : "Row sizes"}>
      <span className="grid-tracks__label">{axis === "columns" ? "Columns" : "Rows"}</span>
      <div className="grid-tracks__list">
        {grid[axis].map((t, k) => (
          <TrackField key={`${k}:${trackLabel(t)}`} axis={axis} k={k} track={t} onCommit={(next) => commit(k, next)} />
        ))}
      </div>
    </div>
  );
}

/** The grid's counts, gaps and track sizes (frames with grid auto layout). */
export function GridFields({ frames, ids }: { frames: (Node & { autoLayout: AutoLayout })[]; ids: NodeId[] }) {
  const g = frames[0]!.autoLayout.grid ?? IMPLICIT_GRID;
  const count = (axis: GridAxis) => (
    <NumberInput
      ariaLabel={axis === "columns" ? "Columns" : "Rows"}
      label={axis === "columns" ? <IconColumns /> : <IconRows />}
      min={0}
      max={256}
      precision={0}
      zeroLabel="Implicit"
      value={same(frames, (n) => n.autoLayout!.grid?.[axis].length ?? 0)}
      onChange={(v) => setAutoLayout(ids, v < 1 ? { grid: { [axis]: [] } } : { [axis]: v })}
    />
  );
  return (
    <>
      <div className="grid2">
        {count("columns")}
        {count("rows")}
        <Bindable nodes={frames} path="autoLayout.grid.columnGap">
          <NumberInput ariaLabel="Column gap" label={<IconWidth />} min={0} value={same(frames, (n) => n.autoLayout!.grid?.columnGap ?? 0)} onChange={(v) => setAutoLayout(ids, { columnGap: v })} />
        </Bindable>
        <Bindable nodes={frames} path="autoLayout.grid.rowGap">
          <NumberInput ariaLabel="Row gap" label={<IconHeight />} min={0} value={same(frames, (n) => n.autoLayout!.grid?.rowGap ?? 0)} onChange={(v) => setAutoLayout(ids, { rowGap: v })} />
        </Bindable>
      </div>
      {/* Per-track sizes only when every selected grid has the same tracks. */}
      {(["columns", "rows"] as const).map((axis) => {
        if (!g[axis].length || (frames.length > 1 && same(frames, (n) => JSON.stringify(n.autoLayout!.grid?.[axis])) === "mixed")) return null;
        return <TrackList key={axis} axis={axis} grid={g} ids={ids} />;
      })}
    </>
  );
}

const H_ALIGN: { value: CrossAlign | ""; label: string }[] = [
  { value: "", label: "Auto" },
  { value: "start", label: "Left" },
  { value: "center", label: "Center" },
  { value: "end", label: "Right" },
];
const V_ALIGN: { value: CrossAlign | ""; label: string }[] = [
  { value: "", label: "Auto" },
  { value: "start", label: "Top" },
  { value: "center", label: "Center" },
  { value: "end", label: "Bottom" },
];

/** Where layers sit in their grid: start track (1-based; empty = Auto), span, alignment in the cell. */
export function GridCellFields({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  const line = (axis: "gridColumn" | "gridRow") => ({
    start: same(nodes, (n) => n.layout?.[axis]?.start ?? -1),
    span: same(nodes, (n) => n.layout?.[axis]?.span ?? 1),
  });
  const set = (args: Record<string, unknown>) => void run({ command: "node.setLayout", args: { ids: [...ids], ...args } });
  const setLine = (axis: "gridColumn" | "gridRow", patch: Partial<GridLine>) => {
    // One command for all layers: keep each layer's other half when only one of them is mixed.
    const lines = nodes.map((n) => ({ ...(n.layout?.[axis] ?? { span: 1 }), ...patch }));
    const first = JSON.stringify(lines[0]);
    if (lines.every((l) => JSON.stringify(l) === first)) {
      const l = lines[0]!;
      set({ [axis]: l.start === undefined && l.span === 1 ? null : l });
    } else for (const [i, n] of nodes.entries()) void run({ command: "node.setLayout", args: { ids: [n.id], [axis]: lines[i] } });
  };
  const startField = (axis: "gridColumn" | "gridRow", label: string) => {
    const { start } = line(axis);
    return (
      <NumberInput
        ariaLabel={`${label} start`}
        label={label === "Column" ? "C" : "R"}
        min={0}
        max={256}
        precision={0}
        zeroLabel="Auto"
        value={start === "mixed" ? "mixed" : start + 1}
        onChange={(v) => setLine(axis, { start: v >= 1 ? Math.round(v) - 1 : undefined })}
      />
    );
  };
  const spanField = (axis: "gridColumn" | "gridRow", label: string) => {
    const { span } = line(axis);
    return <NumberInput ariaLabel={`${label} span`} label="×" min={1} max={256} precision={0} value={span} onChange={(v) => setLine(axis, { span: Math.max(1, Math.round(v)) })} />;
  };
  // A retained stack baseline resolves to start in a grid cell.
  const cellAlign = (a?: CrossAlign) => (a === "baseline" ? "start" : a ?? "");
  const justify = same(nodes, (n) => cellAlign(n.layout?.justifySelf));
  const align = same(nodes, (n) => cellAlign(n.layout?.alignSelf));
  return (
    <div className="grid-cell" role="group" aria-label="Grid cell">
      <span className="pos-block__label">Grid cell</span>
      <div className="grid4">
        {startField("gridColumn", "Column")}
        {spanField("gridColumn", "Column")}
        {startField("gridRow", "Row")}
        {spanField("gridRow", "Row")}
      </div>
      <div className="grid2">
        <Select<CrossAlign | "">
          ariaLabel="Horizontal alignment in cell"
          leading={<IconAlignCenterX className="grid-cell__icon" />}
          value={justify === "mixed" ? "" : justify}
          options={H_ALIGN}
          onChange={(v) => set({ justifySelf: v || null })}
        />
        <Select<CrossAlign | "">
          ariaLabel="Vertical alignment in cell"
          leading={<IconAlignCenterY className="grid-cell__icon" />}
          value={align === "mixed" ? "" : align}
          options={V_ALIGN}
          onChange={(v) => set({ alignSelf: v || null })}
        />
      </div>
    </div>
  );
}
