import type { Color, Node, NodeId, Paint } from "@vangogh/engine";
import { IconButton, Section } from "@vangogh/ui";
import { IconDrag, IconPlus } from "@vangogh/ui/icons";
import { useRef, useState, type DragEvent, type ReactNode } from "react";
import { useListGeneration } from "../../lib/listGeneration";
import { useGradientEdit } from "../canvas/GradientHandles";
import { colorToHex, isKnownPaint } from "./color";
import { LibraryButton } from "../designSystem/LibraryPicker";
import { paintBinding } from "../designSystem/paintBinding";
import { StyleRow } from "../designSystem/StyleRow";
import { linkedStyle } from "../designSystem/styles";
import { previewNodes, run } from "../doc/actions";
import { usePreview } from "../doc/preview";
import { PaintRow, paintAlpha } from "./PaintRow";

export { PaintRow } from "./PaintRow";

/*
 * Fill and stroke lists (P1.5.3): every paint of a layer, top-most first like Figma, each with a
 * swatch that opens the color picker, hex, opacity, show/hide and remove; drag the grip to
 * reorder. All edits go through `node.setPaints` (one undo step each); picker drags preview.
 */

/** Identity of a paint list for "is it the same on every selected layer?". */
export function paintKey(paints: readonly Paint[]): string {
  return paints.map((p) => (p.type === "solid" ? `${colorToHex(p.color)}:${paintAlpha(p).toFixed(3)}:${p.visible}` : JSON.stringify(p))).join("|");
}

/** Move the paint at panel row `from` to panel row `to` (rows are top-most first). */
export function reorderPaints(paints: readonly Paint[], from: number, to: number): Paint[] {
  const rows = [...paints].reverse();
  const [p] = rows.splice(from, 1);
  rows.splice(to, 0, p!);
  return rows.reverse();
}

interface PaintsSectionProps {
  title: string;
  list: "fills" | "strokes";
  nodes: Node[];
  ids: NodeId[];
  /** Color of a newly added paint. */
  addColor: Color;
  children?: ReactNode;
}

export function PaintsSection({ title, list, nodes, ids, addColor, children }: PaintsSectionProps) {
  const keys = new Set(nodes.map((n) => paintKey(n[list])));
  const mixed = keys.size > 1;
  const paints = mixed ? [] : nodes[0]![list];
  const rows = [...paints].reverse();
  // Rows remount (closing an open picker) when the list changes under them (H1 U19).
  const gen = useListGeneration(paints);
  const label = title;
  const slot = list === "fills" ? "fill" : "stroke";
  const styled = linkedStyle(nodes, slot) !== null;
  const [drag, setDrag] = useState<{ from: number; over: number | null } | null>(null);
  const rowsEl = useRef<HTMLDivElement>(null);

  const commit = (next: Paint[], mergeKey?: string) => {
    void run({ command: "node.setPaints", args: { ids, list, paints: next } }, { clear: ids, mergeKey });
  };
  const change = (next: Paint[], final: boolean, keys?: boolean) => {
    // Show it right away (also while a commit is in flight); arrow-key bursts are one undo step.
    previewNodes(ids, () => ({ [list]: next }));
    if (final) commit(next, keys ? `paints:${list}:${ids.join(",")}` : undefined);
  };
  const add = () => commit([...(mixed ? [] : paints), { type: "solid", color: addColor, opacity: 1, visible: true }]);
  const at = (row: number) => paints.length - 1 - row;

  /** Panel row a drag over `e` would drop at (0 = top). */
  const dropRow = (e: DragEvent) => {
    const els = [...(rowsEl.current?.querySelectorAll<HTMLElement>("[data-paint-row]") ?? [])];
    const i = els.findIndex((el) => e.clientY < el.getBoundingClientRect().top + el.offsetHeight / 2);
    return i < 0 ? els.length : i;
  };

  return (
    <Section
      title={title}
      actions={
        <>
          <LibraryButton slot={slot} nodes={nodes} />
          <IconButton label={`Add ${label.toLowerCase()}`} icon={<IconPlus />} size="sm" tooltip={false} onClick={add} />
        </>
      }
    >
      {styled ? (
        <StyleRow nodes={nodes} slot={slot} />
      ) : mixed ? (
        <p className="prop-note">Mixed — add a {label.toLowerCase()} to replace them all.</p>
      ) : rows.length ? (
        <div
          ref={rowsEl}
          className="paint-rows"
          onDragOver={(e) => {
            if (!drag) return;
            e.preventDefault();
            const over = dropRow(e);
            if (over !== drag.over) setDrag({ ...drag, over });
          }}
          onDrop={(e) => {
            if (!drag) return;
            e.preventDefault();
            const over = dropRow(e);
            const to = over > drag.from ? over - 1 : over;
            setDrag(null);
            if (to !== drag.from) commit(reorderPaints(paints, drag.from, to));
          }}
        >
          {rows.map((p, row) =>
            // A paint this build doesn't know (newer server) keeps its place in the list but has no row.
            !isKnownPaint(p) ? null : (
            <div
              key={`${gen}:${row}`}
              data-paint-row
              className="paint-rows__row"
              data-dragging={drag?.from === row || undefined}
              data-drop={drag && drag.over === row && drag.from !== row && drag.from !== row - 1 ? "above" : drag && drag.over === rows.length && row === rows.length - 1 && drag.from !== row ? "below" : undefined}
            >
              <PaintRow
                label={label}
                paint={p}
                grip={
                  rows.length > 1 ? (
                    <span
                      className="paint-rows__grip"
                      draggable
                      aria-hidden
                      title="Drag to reorder"
                      onDragStart={(e) => {
                        const rowEl = e.currentTarget.closest<HTMLElement>("[data-paint-row]");
                        if (rowEl) e.dataTransfer.setDragImage(rowEl, 12, rowEl.offsetHeight / 2);
                        e.dataTransfer.effectAllowed = "move";
                        e.dataTransfer.setData("text/plain", String(row));
                        setDrag({ from: row, over: null });
                      }}
                      onDragEnd={() => setDrag(null)}
                    >
                      <IconDrag />
                    </span>
                  ) : null
                }
                onChange={(next, final, keys) => change(paints.map((q, i) => (i === at(row) ? next : q)), final, keys)}
                onPickerOpen={(open) => useGradientEdit.getState().set(open && ids.length === 1 ? { id: ids[0]!, list, index: at(row) } : null)}
                bound={paintBinding(nodes, ids, list, at(row))}
                onToggleVisible={() => commit(paints.map((q, i) => (i === at(row) ? { ...q, visible: !q.visible } : q)))}
                onRemove={() => {
                  usePreview.getState().clear(ids);
                  commit(paints.filter((_, i) => i !== at(row)));
                }}
              />
            </div>
          ))}
        </div>
      ) : null}
      {children}
    </Section>
  );
}
