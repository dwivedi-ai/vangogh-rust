import { overlayMetrics } from "@vangogh/ui";
import type { Color, Node, NodeId } from "@vangogh/engine";
import { Popover, PopoverAnchor, PopoverContent, PopoverTrigger, Section } from "@vangogh/ui";
import { useMemo, useState } from "react";
import { colorToCss } from "./color";
import { ColorPicker } from "./ColorPicker";
import { run } from "../doc/actions";
import { useTextSession } from "../canvas/textSession";
import { usePreview } from "../doc/preview";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { coloredRuns, hex8, recolorPatch, selectionColors } from "./selectionColors";
import { useListGeneration } from "../../lib/listGeneration";

/*
 * Selection colors (P3.8): the colors used in and inside the selection; editing one recolors it
 * everywhere (`node.replaceColor`, one undo step). Shown for several layers or containers, like
 * Figma, and for a text whose parts have their own colors.
 */

/** Rows show at most this many colors; "See all" shows the rest. */
const SHOW = 6;

function ColorRow({ hex, color, count, ids }: { hex: string; color: Color; count: number; ids: NodeId[] }) {
  const [open, setOpen] = useState(false);
  // The color being replaced: it follows our own commits, so a second edit continues from the first.
  const [from, setFrom] = useState(hex);
  const affected = () => Object.keys(recolorPatch(docSnapshot().doc!, ids, from, color));
  const preview = (c: Color) => usePreview.getState().set(recolorPatch(docSnapshot().doc!, ids, from, c));
  const commit = (c: Color) => {
    const to = hex8(c);
    if (to === from) return;
    const clear = affected();
    void run({ command: "node.replaceColor", args: { ids, from, to } }, { clear });
    setFrom(to);
  };
  return (
    <Popover
      open={open}
      onOpenChange={(o) => {
        setOpen(o);
        if (o) setFrom(hex);
      }}
    >
      <PopoverAnchor asChild>
        <div className="fill-row selcolor">
          <PopoverTrigger asChild>
            <button type="button" className="fill-row__swatch" aria-label={`Selection color ${hex}`} title={`Change ${hex} everywhere in the selection`}>
              <span className="fill-row__chip" style={{ background: colorToCss(color) }} />
            </button>
          </PopoverTrigger>
          <button type="button" className="selcolor__hex" onClick={() => setOpen(true)} aria-label={`Edit ${hex}`}>
            {hex.slice(1, 7).toUpperCase()}
            {hex.length > 7 ? <span className="u-muted"> {Math.round((parseInt(hex.slice(7), 16) / 255) * 100)}%</span> : null}
          </button>
          <span className="selcolor__count u-muted" title={`Used ${count} time${count === 1 ? "" : "s"}`}>
            {count}×
          </span>
          <PopoverContent className="cpick-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
            <ColorPicker title="Selection color" color={color} onChange={(c, final) => (final ? commit(c) : preview(c))} onClose={() => setOpen(false)} />
          </PopoverContent>
        </div>
      </PopoverAnchor>
    </Popover>
  );
}

export function SelectionColorsSection({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  const version = useDoc((s) => s.version);
  const hasChildren = useDoc((s) => ids.some((id) => (s.doc?.children(id).length ?? 0) > 0));
  // The open text editor draws its own copy of the text: a recolor wouldn't show in it.
  const editing = useTextSession((s) => s.session !== null);
  const [all, setAll] = useState(false);
  // Recomputed after every edit (`version`) and for a new selection (`key`).
  const key = ids.join(",");
  const colors = useMemo(() => {
    const doc = docSnapshot().doc;
    return doc && version >= 0 ? selectionColors(doc, key.split(",")) : [];
  }, [key, version]);
  // Rows remount (closing an open picker) when the list changes under them (H1 U19).
  const gen = useListGeneration(colors);
  const applies = nodes.length > 1 || hasChildren || (!editing && nodes.some((n) => coloredRuns(n).length > 0));
  if (!applies || colors.length === 0) return null;
  const shown = all ? colors : colors.slice(0, SHOW);
  return (
    <Section title="Selection colors">
      <div className="selcolors">
        {shown.map((c, i) => (
          <ColorRow key={`${gen}:${i}`} hex={c.hex} color={c.color} count={c.count} ids={ids} />
        ))}
        {colors.length > SHOW ? (
          <button type="button" className="selcolors__more" onClick={() => setAll(!all)}>
            {all ? "Show fewer" : `See all ${colors.length} colors`}
          </button>
        ) : null}
      </div>
    </Section>
  );
}
