import { IconPlus } from "@vangogh/ui/icons";
import { SIZE_BADGE_GAP, SIZE_BADGE_HEIGHT } from "../canvas/SelectionOverlay";
import { useScreenRect } from "../canvas/useScreenRect";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { addVariant } from "./componentActions";

/** Below the set's size badge, never over it. */
const BELOW = SIZE_BADGE_GAP + SIZE_BADGE_HEIGHT + 6;

/**
 * The + below a selected component set (Figma § 5): adds a variant, a copy of the last one, under
 * the others. Its exact place and look in Figma are unconfirmed (U14); here it sits under the size
 * badge, centred, so both stay readable at every zoom.
 */
export function AddVariantButton() {
  const id = useEditor((s) => (s.selection.length === 1 ? s.selection[0]! : null));
  const isSet = useDoc((s) => !!id && s.doc?.get(id)?.kind === "componentSet");
  const r = useScreenRect(isSet ? id : null);
  if (!isSet || !id || !r) return null;
  return (
    <button
      type="button"
      className="ds-add-variant"
      data-overlay
      aria-label="Add variant"
      title="Add variant"
      style={{ transform: `translate(${r.left + r.width / 2}px, ${r.top + r.height + BELOW}px) translateX(-50%)` }}
      onPointerDown={(e) => e.stopPropagation()}
      onClick={() => void addVariant(id)}
    >
      <IconPlus aria-hidden />
    </button>
  );
}
