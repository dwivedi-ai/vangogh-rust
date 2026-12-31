import type { NodeId } from "@vangogh/engine";
import { IconMode } from "@vangogh/ui/icons";
import { useDoc } from "../doc/useFileSync";

/** A Layers row's tag for explicit variable modes (Figma: mode icon + mode name after the layer name). */
export function ModeTag({ modes }: { modes: Record<NodeId, NodeId> }) {
  const label = useDoc((s) =>
    Object.entries(modes)
      .map(([col, mode]) => s.doc?.get(col)?.variableCollection?.modes.find((m) => m.modeId === mode)?.name)
      .filter(Boolean)
      .join(", "),
  );
  if (!label) return null;
  return (
    <span className="mode-tag" title={`Variable mode: ${label}`}>
      <IconMode aria-hidden />
      <span className="u-truncate">{label}</span>
    </span>
  );
}
