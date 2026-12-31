import type { NodeId } from "@vangogh/engine";
import { NumberInput, Section } from "@vangogh/ui";
import { useEffect, useState } from "react";
import { exec } from "../doc/actions";
import { selectionBounds } from "../doc/geometry";
import { topLevelIds } from "../doc/selection";
import { docSnapshot } from "../doc/useFileSync";
import { useEditor } from "../store";

/*
 * The Scale section (Scale tool K, Figma): scale the selection by a factor about one of nine
 * anchor points of its bounds, with everything about it — one `node.scale`.
 */

const ANCHORS = [
  ["top left", 0, 0],
  ["top", 0.5, 0],
  ["top right", 1, 0],
  ["left", 0, 0.5],
  ["center", 0.5, 0.5],
  ["right", 1, 0.5],
  ["bottom left", 0, 1],
  ["bottom", 0.5, 1],
  ["bottom right", 1, 1],
] as const;

export function ScaleSection({ ids }: { ids: NodeId[] }) {
  const tool = useEditor((s) => s.tool);
  const [anchor, setAnchor] = useState(0);
  // The field shows the total factor applied to this selection (1× for a new one); a new value
  // scales by what's left to get there, so typing 2 then 3, or ↑↑, never compounds.
  const [factor, setFactor] = useState(1);
  const key = ids.join(",");
  useEffect(() => setFactor(1), [key]);
  if (tool !== "scale" || !ids.length) return null;
  const apply = (f: number) => {
    const doc = docSnapshot().doc;
    const b = doc ? selectionBounds(doc, topLevelIds(doc, ids)) : null;
    if (!b || f === factor) return;
    setFactor(f);
    const [, ax, ay] = ANCHORS[anchor]!;
    void exec("node.scale", { ids, factor: f / factor, origin: { x: b.x + b.w * ax, y: b.y + b.h * ay } });
  };
  return (
    <Section title="Scale">
      <div className="scale-row">
        <div className="scale-anchor" role="radiogroup" aria-label="Scale from">
          {ANCHORS.map(([name], i) => (
            <button key={name} type="button" role="radio" aria-checked={anchor === i} aria-label={`Scale from ${name}`} title={`From the ${name}`} className="scale-anchor__dot" onClick={() => setAnchor(i)} />
          ))}
        </div>
        {/* Typing a factor scales the layers as they are now. */}
        <NumberInput ariaLabel="Scale factor" label="×" value={factor} min={0.01} max={100} step={0.1} precision={3} onChange={apply} />
      </div>
    </Section>
  );
}
