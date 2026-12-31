import type { ImageFilters, Paint } from "@vangogh/engine";
import { Button } from "@vangogh/ui";
import { useEffect, useState } from "react";
import { IMAGE_FILTER_NAMES, isNeutral, type ImagePaint } from "./images";

/*
 * Image adjustments (P3.4b; Figma's image settings): Exposure, Contrast, Saturation, Temperature,
 * Tint, Highlights and Shadows as sliders from −100 to 100 (left darker/less, right brighter/more).
 * Dragging previews; releasing commits one paint change.
 */

const LABELS: Record<(typeof IMAGE_FILTER_NAMES)[number], string> = {
  exposure: "Exposure",
  contrast: "Contrast",
  saturation: "Saturation",
  temperature: "Temperature",
  tint: "Tint",
  highlights: "Highlights",
  shadows: "Shadows",
};

/** The paint with adjustment `key` set to `v` (−1…1); all-zero adjustments are dropped. */
export function withAdjustment(p: ImagePaint, key: keyof ImageFilters, v: number): ImagePaint {
  const filters = { ...(p.filters ?? {}), [key]: v } as ImageFilters;
  return { ...p, filters: isNeutral(filters) ? undefined : filters };
}

/** One slider: it keeps the value being dragged or keyed until the document catches up. */
function AdjustmentSlider({ label, value, onChange }: { label: string; value: number; onChange: (v: number, final: boolean) => void }) {
  const [local, setLocal] = useState<number | null>(null);
  // Hand back to the document once it has caught up (or when the slider is left).
  useEffect(() => setLocal((l) => (l === value ? null : l)), [value]);
  const shown = local ?? value;
  const set = (raw: string, final: boolean) => {
    const v = Number(raw);
    setLocal(v);
    onChange(v, final);
  };
  return (
    <label className="ppick__adjrow">
      <span className="ppick__label">{label}</span>
      <input
        type="range"
        aria-label={label}
        min={-100}
        max={100}
        step={1}
        value={shown}
        onChange={(e) => set(e.currentTarget.value, false)}
        onPointerUp={(e) => set(e.currentTarget.value, true)}
        onKeyUp={(e) => set(e.currentTarget.value, true)}
        onDoubleClick={() => set("0", true)}
        onBlur={() => setLocal(null)}
      />
      <span className="ppick__adjval u-mono u-muted">{shown}</span>
    </label>
  );
}

export function ImageAdjustments({ paint, onChange }: { paint: ImagePaint; onChange: (p: Paint, final: boolean) => void }) {
  return (
    <div className="ppick__adjust" role="group" aria-label="Image adjustments">
      {IMAGE_FILTER_NAMES.map((key) => (
        <AdjustmentSlider key={key} label={LABELS[key]} value={Math.round((paint.filters?.[key] ?? 0) * 100)} onChange={(v, final) => onChange(withAdjustment(paint, key, v / 100), final)} />
      ))}
      {isNeutral(paint.filters) ? null : (
        <Button size="sm" variant="ghost" onClick={() => onChange({ ...paint, filters: undefined }, true)}>
          Reset adjustments
        </Button>
      )}
    </div>
  );
}
