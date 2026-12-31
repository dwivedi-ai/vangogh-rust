import type { Color } from "@vangogh/engine";
import { IconButton, NumberInput, Select, useCommitField } from "@vangogh/ui";
import { IconClose, IconEyedropper } from "@vangogh/ui/icons";
import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from "react";
import { useEyedropper } from "../canvas/eyedropper";
import { colorToCss, colorToHex } from "./color";
import { useEditor } from "../store";
import { colorToCssText, hslToRgb, hsvFor, hsvToRgb, parseCssColor, parseHex, rgbToHsl, to255, type Hsl, type Hsv } from "../../lib/colorMath";

/*
 * Figma's color picker (P1.5.3): saturation/brightness square, hue and alpha sliders, Hex / RGB /
 * CSS / HSL / HSB fields (UF2.26 P39), the eyedropper (the system one where the browser has it, else the canvas's:
 * UF2.22) and the colors already on the page.
 * Drags and arrow keys preview (`final = false`) and commit once on release (`final = true`), so
 * one gesture is one undo step.
 */

type Mode = "hex" | "rgb" | "css" | "hsl" | "hsb";

interface EyeDropperLike {
  open(): Promise<{ sRGBHex: string }>;
}
declare global {
  interface Window {
    EyeDropper?: new () => EyeDropperLike;
  }
}

interface ColorPickerProps {
  /** Color with its alpha (paint opacity folded in). */
  color: Color;
  /** `keys`: committed from arrow keys (the editor folds a burst into one undo step). */
  onChange: (color: Color, final: boolean, keys?: boolean) => void;
  /** Colors to offer as swatches (e.g. the ones used on this page). */
  swatches?: readonly Color[];
  /** Header title; omit when the picker sits under another header (gradients). */
  title?: string;
  onClose?: () => void;
  /** Hide the alpha slider and field (page backgrounds are opaque). */
  opaque?: boolean;
}

const clamp = (x: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, x));
const sameRgb = (a: Pick<Color, "r" | "g" | "b">, b: Pick<Color, "r" | "g" | "b">) =>
  to255(a.r) === to255(b.r) && to255(a.g) === to255(b.g) && to255(a.b) === to255(b.b);

let lastMode: Mode = "hex";

/** Pointer drag on an element: maps the pointer to 0–1 fractions of its box. */
function useDrag(onMove: (fx: number, fy: number, final: boolean) => void) {
  const latest = useRef(onMove);
  latest.current = onMove;
  const at = (e: PointerEvent<HTMLElement>, final: boolean) => {
    const r = e.currentTarget.getBoundingClientRect();
    latest.current(clamp((e.clientX - r.left) / r.width, 0, 1), clamp((e.clientY - r.top) / r.height, 0, 1), final);
  };
  return {
    onPointerDown: (e: PointerEvent<HTMLElement>) => {
      if (e.button !== 0) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      e.currentTarget.focus();
      at(e, false);
    },
    onPointerMove: (e: PointerEvent<HTMLElement>) => {
      if (e.currentTarget.hasPointerCapture(e.pointerId)) at(e, false);
    },
    onPointerUp: (e: PointerEvent<HTMLElement>) => {
      if (!e.currentTarget.hasPointerCapture(e.pointerId)) return;
      e.currentTarget.releasePointerCapture(e.pointerId);
      at(e, true);
    },
  };
}

/** Arrow keys preview; releasing the key commits. Shift = 10× steps. */
function arrowKeys(step: (dx: number, dy: number, final: boolean) => boolean) {
  return {
    onKeyDown: (e: KeyboardEvent<HTMLElement>) => {
      const k = e.shiftKey ? 10 : 1;
      const d = { ArrowLeft: [-k, 0], ArrowRight: [k, 0], ArrowUp: [0, k], ArrowDown: [0, -k] }[e.key];
      if (d && step(d[0]!, d[1]!, false)) e.preventDefault();
    },
    onKeyUp: (e: KeyboardEvent<HTMLElement>) => {
      if (e.key.startsWith("Arrow")) step(0, 0, true);
    },
  };
}

export function ColorPicker({ color, onChange, swatches = [], title, onClose, opaque }: ColorPickerProps) {
  const [hsv, setHsv] = useState<Hsv>(() => hsvFor(color));
  const [alpha, setAlpha] = useState(color.a);
  const [mode, setMode] = useState<Mode>(lastMode);
  const [hexDraft, setHexDraft] = useState<string | null>(null);
  const current = useRef({ hsv, alpha });
  current.current = { hsv, alpha };

  // Follow the color from outside (a commit landing, undo, AI edits) without losing the hue.
  useEffect(() => {
    const { hsv: h, alpha: a } = current.current;
    if (!sameRgb(hsvToRgb(h), color)) setHsv(hsvFor(color, h));
    if (Math.abs(a - color.a) > 1 / 512) setAlpha(color.a);
  }, [color]);

  const emit = (next: Hsv, a: number, final: boolean, keys = false) => {
    setHsv(next);
    setAlpha(a);
    onChange({ ...hsvToRgb(next), a }, final, keys);
  };
  const rgb = hsvToRgb(hsv);
  const hex = colorToHex({ ...rgb, a: 1 });
  const opaqueCss = colorToCss({ ...rgb, a: 1 });
  // The hue at full saturation and brightness, in the document's colour profile (P3.8b).
  const hueCss = colorToCss({ ...hsvToRgb({ h: hsv.h, s: 1, v: 1 }), a: 1 });
  const hueSpace = hueCss.startsWith("color(display-p3") ? " in display-p3" : "";

  const sv = useDrag((fx, fy, final) => emit({ h: current.current.hsv.h, s: fx, v: 1 - fy }, current.current.alpha, final));
  const hue = useDrag((fx, _fy, final) => emit({ ...current.current.hsv, h: Math.min(fx * 360, 359.999) }, current.current.alpha, final));
  const alp = useDrag((fx, _fy, final) => emit(current.current.hsv, Math.round(fx * 100) / 100, final));

  const svKeys = arrowKeys((dx, dy, final) => {
    const h = current.current.hsv;
    emit({ h: h.h, s: clamp(h.s + dx / 100, 0, 1), v: clamp(h.v + dy / 100, 0, 1) }, current.current.alpha, final, true);
    return true;
  });
  const hueKeys = arrowKeys((dx, dy, final) => {
    const h = current.current.hsv;
    emit({ ...h, h: (h.h + dx + dy + 360) % 360 }, current.current.alpha, final, true);
    return true;
  });
  const alphaKeys = arrowKeys((dx, dy, final) => {
    emit(current.current.hsv, clamp(Math.round((current.current.alpha + (dx + dy) / 100) * 100) / 100, 0, 1), final, true);
    return true;
  });

  const setChannel = (patch: Partial<{ r: number; g: number; b: number }>) => {
    const next = { ...rgb, ...patch };
    emit(hsvFor(next, hsv), alpha, true);
  };

  const pickFromScreen = async () => {
    if (!window.EyeDropper) {
      // No system eyedropper (Firefox, Safari): the canvas eyedropper picks for this picker (P40).
      useEyedropper.getState().setOnPick((c) => emit(hsvFor(c, current.current.hsv), current.current.alpha, true));
      useEditor.getState().setTool("eyedropper");
      return;
    }
    try {
      const { sRGBHex } = await new window.EyeDropper().open();
      const c = parseHex(sRGBHex);
      if (c) emit(hsvFor(c, current.current.hsv), current.current.alpha, true);
    } catch {
      // Cancelled with Esc.
    }
  };

  const commitHex = () => {
    const c = hexDraft === null ? null : parseHex(hexDraft);
    setHexDraft(null);
    if (c) emit(hsvFor(c, hsv), hexDraft!.replace("#", "").length === 8 ? c.a : alpha, true);
  };
  const hexField = useCommitField({ commit: commitHex, cancel: () => setHexDraft(null) });

  // CSS: one text field; a typed alpha (rgba/hsla/#RRGGBBAA) sets the opacity too.
  const [cssDraft, setCssDraft] = useState<string | null>(null);
  const commitCss = () => {
    const c = cssDraft === null ? null : parseCssColor(cssDraft);
    setCssDraft(null);
    if (c) emit(hsvFor(c, hsv), opaque ? 1 : c.a, true);
  };
  const cssField = useCommitField({ commit: commitCss, cancel: () => setCssDraft(null) });

  // HSL keeps the picker's hue for greys, like HSB.
  const hsl = { ...rgbToHsl(rgb), h: hsv.h };
  const setHsl = (patch: Partial<Hsl>) => emit(hsvFor(hslToRgb({ ...hsl, ...patch }), { ...hsv, h: patch.h ?? hsv.h }), alpha, true);

  return (
    <div className="cpick" data-opaque={opaque || undefined}>
      {title !== undefined ? (
        <div className="cpick__head">
          <span className="cpick__title">{title}</span>
          {onClose ? <IconButton label="Close" icon={<IconClose />} size="sm" tooltip={false} onClick={onClose} /> : null}
        </div>
      ) : null}
      <div
        className="cpick__sv"
        style={{ background: `linear-gradient(to top, var(--ui-black), transparent), linear-gradient(to right${hueSpace}, var(--ui-white), ${hueCss})` }}
        tabIndex={0}
        role="slider"
        aria-label="Saturation and brightness"
        aria-valuetext={`Saturation ${Math.round(hsv.s * 100)}%, brightness ${Math.round(hsv.v * 100)}%`}
        aria-valuenow={Math.round(hsv.s * 100)}
        {...sv}
        {...svKeys}
      >
        <span className="cpick__thumb" style={{ left: `${hsv.s * 100}%`, top: `${(1 - hsv.v) * 100}%`, background: opaqueCss }} />
      </div>
      <div className="cpick__controls">
        <IconButton label={window.EyeDropper ? "Pick a color from the screen" : "Pick a color from the canvas"} shortcut="I" icon={<IconEyedropper />} size="sm" onClick={() => void pickFromScreen()} />
        <div className="cpick__sliders">
          <div className="cpick__bar cpick__bar--hue" tabIndex={0} role="slider" aria-label="Hue" aria-valuemin={0} aria-valuemax={360} aria-valuenow={Math.round(hsv.h)} {...hue} {...hueKeys}>
            <span className="cpick__knob" style={{ left: `${(hsv.h / 360) * 100}%`, background: hueCss }} />
          </div>
          {opaque ? null : (
            <div className="cpick__bar cpick__bar--alpha" tabIndex={0} role="slider" aria-label="Opacity" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(alpha * 100)} {...alp} {...alphaKeys}>
              <span className="cpick__alpha-fill" style={{ background: `linear-gradient(to right, transparent, ${opaqueCss})` }} />
              <span className="cpick__knob" style={{ left: `${alpha * 100}%`, background: colorToCss({ ...rgb, a: alpha }) }} />
            </div>
          )}
        </div>
      </div>
      <div className="cpick__fields">
        <Select<Mode>
          ariaLabel="Color format"
          variant="ghost"
          className="cpick__mode"
          value={mode}
          onChange={(m) => {
            lastMode = m;
            setMode(m);
          }}
          options={[
            { value: "hex", label: "Hex" },
            { value: "rgb", label: "RGB" },
            { value: "css", label: "CSS" },
            { value: "hsl", label: "HSL" },
            { value: "hsb", label: "HSB" },
          ]}
        />
        {mode === "hex" ? (
          <input
            className="cpick__hex u-mono"
            aria-label="Hex"
            value={hexDraft ?? hex.slice(1)}
            spellCheck={false}
            onChange={(e) => setHexDraft(e.target.value)}
            onFocus={(e) => e.currentTarget.select()}
            {...hexField}
          />
        ) : mode === "css" ? (
          <input
            className="cpick__hex u-mono"
            aria-label="CSS"
            value={cssDraft ?? colorToCssText({ ...rgb, a: opaque ? 1 : alpha })}
            spellCheck={false}
            onChange={(e) => setCssDraft(e.target.value)}
            onFocus={(e) => e.currentTarget.select()}
            {...cssField}
          />
        ) : mode === "hsl" ? (
          <div className="cpick__triple">
            <NumberInput ariaLabel="Hue" label="" value={Math.round(hsl.h)} min={0} max={360} precision={0} onChange={(v) => setHsl({ h: v % 360 })} />
            <NumberInput ariaLabel="Saturation" label="" value={Math.round(hsl.s * 100)} min={0} max={100} precision={0} onChange={(v) => setHsl({ s: v / 100 })} />
            <NumberInput ariaLabel="Lightness" label="" value={Math.round(hsl.l * 100)} min={0} max={100} precision={0} onChange={(v) => setHsl({ l: v / 100 })} />
          </div>
        ) : mode === "rgb" ? (
          <div className="cpick__triple">
            {(["r", "g", "b"] as const).map((k) => (
              <NumberInput key={k} ariaLabel={k.toUpperCase()} label="" value={to255(rgb[k])} min={0} max={255} precision={0} onChange={(v) => setChannel({ [k]: v / 255 })} />
            ))}
          </div>
        ) : (
          <div className="cpick__triple">
            <NumberInput ariaLabel="Hue" label="" value={Math.round(hsv.h)} min={0} max={360} precision={0} onChange={(v) => emit({ ...hsv, h: v % 360 }, alpha, true)} />
            <NumberInput ariaLabel="Saturation" label="" value={Math.round(hsv.s * 100)} min={0} max={100} precision={0} onChange={(v) => emit({ ...hsv, s: v / 100 }, alpha, true)} />
            <NumberInput ariaLabel="Brightness" label="" value={Math.round(hsv.v * 100)} min={0} max={100} precision={0} onChange={(v) => emit({ ...hsv, v: v / 100 }, alpha, true)} />
          </div>
        )}
        {opaque ? null : (
          <NumberInput className="cpick__pct" ariaLabel="Opacity percent" label="" value={Math.round(alpha * 100)} min={0} max={100} precision={0} suffix="%" onChange={(v) => emit(hsv, v / 100, true)} />
        )}
      </div>
      {swatches.length ? (
        <div className="cpick__swatches">
          <span className="cpick__label">On this page</span>
          <div className="cpick__grid">
            {swatches.map((c) => {
              const label = `${colorToHex(c)}${c.a < 1 ? ` ${Math.round(c.a * 100)}%` : ""}`;
              return (
                <button
                  key={label}
                  type="button"
                  className="cpick__swatch"
                  title={label}
                  aria-label={`Use ${label}`}
                  onClick={() => emit(hsvFor(c, hsv), opaque ? 1 : c.a, true)}
                >
                  <span style={{ background: colorToCss(c) }} />
                </button>
              );
            })}
          </div>
        </div>
      ) : null}
    </div>
  );
}
