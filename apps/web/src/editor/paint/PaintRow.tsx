import { overlayMetrics } from "@vangogh/ui";
import type { Color, NodeId, Paint } from "@vangogh/engine";
import { IconButton, NumberInput, Popover, PopoverAnchor, PopoverContent, PopoverTrigger, useCommitField } from "@vangogh/ui";
import { IconHidden, IconMinus, IconUnlink, IconVisible } from "@vangogh/ui/icons";
import { useMemo, useRef, useState, type ReactNode } from "react";
import { commonColors, parseHex } from "../../lib/colorMath";
import { colorToHex, paintToCss } from "./color";
import { VariableChipName } from "../designSystem/paintBinding";
import { docSnapshot } from "../doc/useFileSync";
import { PAINT_TYPES, paintType } from "./gradients";
import { PaintPicker } from "./PaintPicker";
import { useEditor } from "../store";

/** What the opacity field shows: a solid's color alpha × opacity, a gradient's opacity. */
export const paintAlpha = (p: Paint) => (p.type === "solid" ? p.color.a * p.opacity : p.opacity);

/** Colors used on a page (fills, strokes, gradient stops), most used first. */
function pageColors(pageId: NodeId | null): Color[] {
  const doc = docSnapshot().doc;
  if (!doc || !pageId) return [];
  const colors: { color: Color; opacity: number }[] = [];
  for (const id of doc.subtree(pageId)) {
    const n = doc.get(id);
    if (!n) continue;
    for (const p of [...n.fills, ...n.strokes]) {
      if (!p.visible) continue;
      if (p.type === "solid") colors.push(p);
      else if (p.type === "gradient") colors.push(...p.stops.map((s) => ({ color: s.color, opacity: p.opacity })));
    }
  }
  return commonColors(colors);
}

interface PaintRowProps {
  label: string;
  paint: Paint;
  /** `final = false` while a picker drag is in progress (preview only); `keys` = from arrow keys. */
  onChange: (next: Paint, final: boolean, keys?: boolean) => void;
  onToggleVisible?: () => void;
  onRemove?: () => void;
  /** Replaces the opacity field (`false`: nothing). */
  trailing?: ReactNode;
  /** Show the hex with its leading "#" (the page's canvas colour, Atelier E-01b). */
  hash?: boolean;
  /** No alpha (page backgrounds). */
  opaque?: boolean;
  /** Only solid colors (page backgrounds, shadow colors). */
  solidOnly?: boolean;
  grip?: ReactNode;
  /** The picker opened or closed (the canvas shows gradient handles while it's open). */
  onPickerOpen?: (open: boolean, stop: number) => void;
  /** The paint's colour is bound to a variable: its name shows as a chip (Figma), with Detach. */
  bound?: { variable: NodeId | "mixed"; onDetach: () => void };
}

export function PaintRow({ label, paint, onChange, onToggleVisible, onRemove, trailing, hash, opaque, solidOnly, grip, onPickerOpen, bound }: PaintRowProps) {
  const solid = paint.type === "solid" ? paint : null;
  const hex = solid ? colorToHex(solid.color) : "";
  const alpha = paintAlpha(paint);
  const [draft, setDraft] = useState<string | null>(null);
  const [open, setOpenState] = useState(false);
  const stopRef = useRef(0);
  const setOpen = (o: boolean) => {
    setOpenState(o);
    onPickerOpen?.(o, stopRef.current);
  };
  const pageId = useEditor((s) => s.pageId);
  const swatches = useMemo(() => (open ? pageColors(pageId) : []), [open, pageId]);
  const typeLabel = PAINT_TYPES.find((t) => t.value === paintType(paint))!.label;

  const commitHex = () => {
    const c = draft === null ? null : parseHex(draft);
    setDraft(null);
    if (solid && c && colorToHex(c) !== hex) onChange({ ...solid, color: { ...c, a: alpha }, opacity: 1 }, true);
  };
  const hexField = useCommitField({ commit: commitHex, cancel: () => setDraft(null) });

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverAnchor asChild>
        <div className="paint-row" data-hidden={!paint.visible || undefined}>
          {grip}
          {/* The field (swatch, value, opacity); show/hide and remove take their own action slots beside it. */}
          <div className="fill-row" data-hidden={!paint.visible || undefined}>
          <PopoverTrigger asChild>
            <button type="button" className="fill-row__swatch" aria-label={`${label} color`} title={`Pick ${label.toLowerCase()} color`}>
              <span className="fill-row__chip" style={{ background: paintToCss(paint) }} />
            </button>
          </PopoverTrigger>
          {/* Opens left of the panel (row inset 12 + 8 gap), like Figma. */}
          <PopoverContent className="cpick-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
            <PaintPicker
              title={label}
              paint={paint}
              solidOnly={solidOnly}
              opaque={opaque}
              swatches={swatches}
              onChange={onChange}
              onClose={() => setOpen(false)}
              onStopSelect={(i) => {
                stopRef.current = i;
                if (open) onPickerOpen?.(true, i);
              }}
            />
          </PopoverContent>
          {bound ? (
            <span className="fill-row__bound">
              <VariableChipName variable={bound.variable} />
              <IconButton label="Detach variable" icon={<IconUnlink />} size="sm" tooltip={false} className="fill-row__detach" onClick={bound.onDetach} />
            </span>
          ) : solid ? (
            <>
            {hash ? <span className="fill-row__hash u-mono" aria-hidden>#</span> : null}
            <input
              className="fill-row__hex u-mono"
              aria-label={`${label} hex`}
              value={draft ?? hex.slice(1)}
              spellCheck={false}
              onChange={(e) => setDraft(e.target.value)}
              onFocus={(e) => e.currentTarget.select()}
              {...hexField}
            />
            </>
          ) : (
            <button type="button" className="fill-row__kind" onClick={() => setOpen(true)} aria-label={`${label}: ${typeLabel}${paint.type === "gradient" ? " gradient" : ""} — edit`}>
              {typeLabel}
            </button>
          )}
          {bound ? null : trailing ?? (
            <NumberInput
              className="fill-row__pct"
              ariaLabel={`${label} opacity`}
              label=""
              value={Math.round(alpha * 100)}
              min={0}
              max={100}
              precision={0}
              suffix="%"
              onChange={(v) => onChange(solid ? { ...solid, color: { ...solid.color, a: v / 100 }, opacity: 1 } : { ...paint, opacity: v / 100 }, true)}
            />
          )}
          </div>
          {onToggleVisible ? (
            <IconButton label={paint.visible ? `Hide ${label.toLowerCase()}` : `Show ${label.toLowerCase()}`} icon={paint.visible ? <IconVisible /> : <IconHidden />} size="sm" tooltip={false} onClick={onToggleVisible} />
          ) : null}
          {onRemove ? <IconButton label={`Remove ${label.toLowerCase()}`} icon={<IconMinus />} size="sm" tooltip={false} onClick={onRemove} /> : null}
        </div>
      </PopoverAnchor>
    </Popover>
  );
}
