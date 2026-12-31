import type { Color, ImageScaleMode, Paint } from "@vangogh/engine";
import { Button, IconButton, NumberInput, Select } from "@vangogh/ui";
import { IconClose, IconFlipX, IconRotate, IconUploadImage } from "@vangogh/ui/icons";
import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { colorToCss, paintToCss, sortedStops, type GradientPaint } from "./color";
import { ColorPicker } from "./ColorPicker";
import { addStop, convertPaint, moveStop, PAINT_TYPES, paintType, recolorStop, removeStop, type PaintType } from "./gradients";
import { fillCrop, type ImagePaint } from "./images";
import { ImageAdjustments } from "./ImageAdjustments";
import { imagePaint, pickImageFiles, uploadImage } from "./imageUpload";
import { fileGuard } from "../doc/actions";
import { errorMessage, useProjectAssets } from "../../api/queries";
import { useEditor } from "../store";

/*
 * The paint picker (P1.5.3 + P3.3 + P3.4): Solid / Linear / Radial / Angular / Diamond / Image. Solid edits one
 * color; gradients show a stop bar (drag a stop to move it, click the bar to add one, Delete
 * removes it, flip and rotate) and edit the selected stop's color. Drags preview (`final =
 * false`) and commit once on release.
 */

interface PaintPickerProps {
  title: string;
  paint: Paint;
  onChange: (p: Paint, final: boolean, keys?: boolean) => void;
  onClose: () => void;
  swatches: readonly Color[];
  /** Only solid colors (page backgrounds, shadow colors). */
  solidOnly?: boolean;
  /** No alpha (page backgrounds). */
  opaque?: boolean;
  /** The selected stop changes (the canvas highlights it). */
  onStopSelect?: (index: number) => void;
}

/** Rotate the gradient's handles 90° clockwise around the box center. */
function rotate90(p: GradientPaint): GradientPaint {
  return { ...p, handles: p.handles.map((h) => ({ x: Math.round((1 - h.y) * 10000) / 10000, y: Math.round(h.x * 10000) / 10000 })) };
}

/** Reverse the stops (Figma's flip). */
function flip(p: GradientPaint): GradientPaint {
  return { ...p, stops: p.stops.map((s) => ({ ...s, position: Math.round((1 - s.position) * 10000) / 10000 })) };
}

function StopBar({ paint, selected, onSelect, onChange }: { paint: GradientPaint; selected: number; onSelect: (i: number) => void; onChange: (p: GradientPaint, final: boolean, keys?: boolean) => void }) {
  const bar = useRef<HTMLDivElement>(null);
  const drag = useRef<{ index: number; moved: boolean } | null>(null);
  const latest = useRef(paint);
  latest.current = paint;
  const at = (clientX: number) => {
    const r = bar.current!.getBoundingClientRect();
    return Math.min(1, Math.max(0, (clientX - r.left) / r.width));
  };
  const css = `linear-gradient(90deg, ${sortedStops(paint)
    .map((s) => `${colorToCss(s.color)} ${s.position * 100}%`)
    .join(", ")})`;

  const onKey = (e: KeyboardEvent<HTMLButtonElement>, i: number) => {
    const step = e.shiftKey ? 0.1 : 0.01;
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      e.preventDefault();
      onChange(moveStop(latest.current, i, latest.current.stops[i]!.position + (e.key === "ArrowLeft" ? -step : step)), false, true);
    } else if ((e.key === "Delete" || e.key === "Backspace") && paint.stops.length > 2) {
      e.preventDefault();
      e.stopPropagation(); // not the canvas's Delete
      onChange(removeStop(paint, i), true);
      onSelect(Math.max(0, i - 1));
    }
  };

  return (
    <div
      ref={bar}
      className="gstops"
      onPointerDown={(e) => {
        if (e.button !== 0 || e.target !== e.currentTarget) return;
        // Click on the bar: a new stop there, with the color already at that point.
        const { paint: next, index } = addStop(paint, at(e.clientX));
        onChange(next, true);
        onSelect(index);
      }}
    >
      <span className="gstops__fill" style={{ background: css }} />
      {paint.stops.map((s, i) => (
        <button
          key={i}
          type="button"
          className="gstops__stop"
          data-selected={i === selected || undefined}
          style={{ left: `${s.position * 100}%` }}
          aria-label={`Color stop ${Math.round(s.position * 100)}%`}
          aria-pressed={i === selected}
          onPointerDown={(e) => {
            if (e.button !== 0) return;
            e.stopPropagation();
            e.currentTarget.setPointerCapture(e.pointerId);
            drag.current = { index: i, moved: false };
            onSelect(i);
          }}
          onPointerMove={(e) => {
            const d = drag.current;
            if (!d || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
            d.moved = true;
            onChange(moveStop(latest.current, d.index, at(e.clientX)), false);
          }}
          onPointerUp={(e) => {
            const d = drag.current;
            drag.current = null;
            if (d?.moved) onChange(moveStop(latest.current, d.index, at(e.clientX)), true);
          }}
          onKeyDown={(e) => onKey(e, i)}
          onKeyUp={(e) => e.key.startsWith("Arrow") && onChange(latest.current, true, true)}
        >
          <span style={{ background: colorToCss(s.color) }} />
        </button>
      ))}
    </div>
  );
}

/** Pick a picture, upload it and make it the paint (keeping an image paint's scale mode). */
async function chooseImage(prev: Paint, onChange: (p: Paint, final: boolean) => void): Promise<void> {
  const current = fileGuard();
  const [file] = await pickImageFiles(false);
  if (!file || !current()) return;
  const info = await uploadImage(file, file.name);
  if (info && current()) onChange(imagePaint(info, prev), true);
}

const SCALE_MODES: { value: ImageScaleMode; label: string }[] = [
  { value: "fill", label: "Fill" },
  { value: "fit", label: "Fit" },
  { value: "crop", label: "Crop" },
  { value: "tile", label: "Tile" },
];



/** A hash can belong to several originals. Show the path and require a
 * deliberate choice even when there is only one candidate. The proposed
 * revision stays pinned while it is previewed. Never rewrite other uses. */
function RevisionChoices({ project, paint, apply }: {
  project: string; paint: ImagePaint; apply: (p: ImagePaint) => void;
}) {
  const { list } = useProjectAssets(project);
  if (list.isFetching) return <span role="status">Checking project assets…</span>;
  if (list.error) return <span role="alert">{errorMessage(list.error)}</span>;
  const choices = list.data?.assets.filter((a) => a.revisions.includes(paint.hash) && a.hash !== paint.hash &&
    !a.missing && a.width && a.height && /^[a-f0-9]{64}$/.test(a.hash));
  if (!choices?.length) return <span role="status">No newer image found in project assets.</span>;
  return <div style={{ maxHeight: "var(--ui-size-180)", overflowY: "auto" }}>
    {choices.map(({ id, path, hash, width, height }) => {
      const next = { ...paint, hash, width: width!, height: height! };
      return <div key={id}>
        <div className="u-truncate" title={path}>{path} · {width} × {height}</div>
        <div role="img" aria-label={`Preview ${path}`} style={{ height: "var(--ui-size-80)", background: paintToCss({ ...next, scaleMode: "fit" }) }} />
        <Button size="sm" onClick={() => apply(next)}>Update this fill</Button>
      </div>;
    })}
  </div>;
}

/** Image paints: a preview, Replace image…, scale mode and tile size. */
function ImagePanel({ paint, onChange }: { paint: ImagePaint; onChange: (p: Paint, final: boolean) => void }) {
  const project = useEditor((s) => s.projectId);
  const [check, setCheck] = useState(false);
  return (
    <div className="ppick__image">
      <div className="ppick__preview" style={{ background: paintToCss({ ...paint, scaleMode: paint.scaleMode === "tile" ? "tile" : "fit" }) }} role="img" aria-label={`Image, ${paint.width} × ${paint.height} px`} />
      <div className="ppick__imgrow">
        <Select<ImageScaleMode>
          ariaLabel="Image scale mode"
          value={paint.scaleMode}
          options={SCALE_MODES}
          onChange={(m) => onChange({ ...paint, scaleMode: m, crop: m === "crop" ? (paint.crop ?? fillCrop(paint, paint.width, paint.height)) : paint.crop }, true)}
        />
        {paint.scaleMode === "tile" ? (
          <NumberInput
            ariaLabel="Tile size"
            label=""
            value={Math.round(paint.scale * 100)}
            min={1}
            max={10000}
            precision={0}
            suffix="%"
            onPreview={(v) => v !== null && onChange({ ...paint, scale: v / 100 }, false)}
            onChange={(v) => onChange({ ...paint, scale: v / 100 }, true)}
          />
        ) : (
          <span className="ppick__dims u-mono u-muted">
            {paint.width} × {paint.height}
          </span>
        )}
      </div>
      <Button size="sm" icon={<IconUploadImage />} onClick={() => void chooseImage(paint, onChange)}>
        Replace image…
      </Button>
      {project && <>
        <Button size="sm" variant="ghost" aria-expanded={check} onClick={() => setCheck(!check)}>
          {check ? "Close updates" : "Check for image updates"}
        </Button>
        {check && <RevisionChoices project={project} paint={paint} apply={(next) => {
          setCheck(false);
          onChange(next, true);
        }} />}
      </>}
      <ImageAdjustments paint={paint} onChange={onChange} />
    </div>
  );
}

export function PaintPicker({ title, paint, onChange, onClose, swatches, solidOnly, opaque, onStopSelect }: PaintPickerProps) {
  const [stop, setStop] = useState(0);
  const type = paintType(paint);
  const gradient = paint.type === "gradient" ? paint : null;
  const selected = gradient ? Math.min(stop, gradient.stops.length - 1) : 0;
  useEffect(() => onStopSelect?.(selected), [selected, onStopSelect]);
  const select = (i: number) => setStop(i);
  // Stable unless the color really changes: the picker re-syncs from it (and would undo a preview).
  const stopColor = gradient?.stops[selected]?.color;
  const solidColor = paint.type === "solid" ? paint.color : null;
  const solidAlpha = paint.type === "solid" ? paint.color.a * paint.opacity : 1;
  const pickerColor = useMemo(
    () => stopColor ?? (solidColor ? { ...solidColor, a: solidAlpha } : { r: 0, g: 0, b: 0, a: 1 }),
    [stopColor, solidColor, solidAlpha],
  );

  return (
    <div className="ppick">
      <div className="cpick__head">
        {solidOnly ? (
          <span className="cpick__title">{title}</span>
        ) : (
          <Select<PaintType>
            ariaLabel={`${title} type`}
            variant="ghost"
            className="ppick__type"
            value={type}
            onChange={(t) => {
              setStop(0);
              if (t === "image") void chooseImage(paint, onChange);
              else onChange(convertPaint(paint, t), true);
            }}
            options={PAINT_TYPES}
          />
        )}
        <span className="ppick__sp" />
        {gradient ? (
          <>
            <IconButton label="Flip gradient" icon={<IconFlipX />} size="sm" onClick={() => onChange(flip(gradient), true)} />
            <IconButton label="Rotate 90°" icon={<IconRotate />} size="sm" onClick={() => onChange(rotate90(gradient), true)} />
          </>
        ) : null}
        {paint.type === "image" ? (
          // Figma's image Rotate 90°: the picture turns clockwise in its layer (CAT.3).
          <IconButton label="Rotate image 90°" icon={<IconRotate />} size="sm" onClick={() => onChange({ ...paint, rotation: ((paint.rotation ?? 0) + 90) % 360 || undefined }, true)} />
        ) : null}
        <IconButton label="Close" icon={<IconClose />} size="sm" tooltip={false} onClick={onClose} />
      </div>
      {gradient ? (
        <div className="ppick__stops">
          <StopBar paint={gradient} selected={selected} onSelect={select} onChange={(p, final, keys) => onChange(p, final, keys)} />
          <div className="ppick__stoprow">
            <span className="ppick__label">Stop</span>
            <NumberInput
              ariaLabel="Stop position"
              label=""
              value={Math.round(gradient.stops[selected]!.position * 1000) / 10}
              min={0}
              max={100}
              precision={1}
              suffix="%"
              onPreview={(v) => v !== null && onChange(moveStop(gradient, selected, v / 100), false)}
              onChange={(v) => onChange(moveStop(gradient, selected, v / 100), true)}
            />
            <span className="ppick__hint u-muted">{gradient.stops.length > 2 ? "Delete removes a stop" : "Click the bar to add"}</span>
          </div>
        </div>
      ) : null}
      {paint.type === "image" ? (
        <ImagePanel paint={paint} onChange={onChange} />
      ) : (
      <ColorPicker
        color={pickerColor}
        opaque={opaque}
        swatches={swatches}
        onChange={(c, final, keys) =>
          gradient ? onChange(recolorStop(gradient, selected, c), final, keys) : onChange({ ...(paint as Extract<Paint, { type: "solid" }>), color: c, opacity: 1 }, final, keys)
        }
      />
      )}
    </div>
  );
}
