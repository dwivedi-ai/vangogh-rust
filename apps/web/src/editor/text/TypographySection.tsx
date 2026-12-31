import { FittedList, menuMetrics, overlayMetrics } from "@vangogh/ui";
import { Bindable } from "../designSystem/binding";
import { LibraryButton } from "../designSystem/LibraryPicker";
import { StyleRow } from "../designSystem/StyleRow";
import { linkedStyle } from "../designSystem/styles";
import type { Node, NodeId, TextAlign, TextAlignV, TextCase, TextData, TextDecoration, TextDecorationStyle, TextLength, TextResize, TextStyle } from "@vangogh/engine";
import { IconButton, NumberInput, Popover, PopoverAnchor, PopoverClose, PopoverContent, PopoverTrigger, Section, Select, Spinner, Tooltip, toast, type NumberUnit, type NumberValue } from "@vangogh/ui";
import { IconAdjust, IconAlignBottom, IconAlignCenterY, IconAlignTop, IconAutoHeight, IconAutoWidth, IconCheck, IconChevronDown, IconClose, IconDownload, IconFixedSize, IconJustify, IconLetterSpacing, IconLineHeight, IconList, IconMaxLines, IconMinus, IconNumberedList, IconSearch, IconStrike, IconTextCenter, IconTextLeft, IconTextRight, IconUnderline, IconWarning } from "@vangogh/ui/icons";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { fontKey } from "../../api/fonts";
import type { FontFamilyInfo } from "../../api/types";
import { errorMessage, useFonts, useGoogleFonts, useInstallGoogleFont } from "../../api/queries";
import { ApiError } from "../../api/types";
import { firstSelectable, fontRows, selectable, stepRow, type FontRow } from "./fontRows";
import { useTextSession } from "../canvas/textSession";
import { fontStack } from "./richTextHtml";
import { exec, previewNodes, runAsOneStep } from "../doc/actions";
import { usePreview } from "../doc/preview";
import { isPercent, lengthPx, lengthValue, withLengthValue, MAX_FONT_SIZE, MAX_LETTER_SPACING, MAX_LINES, MAX_TEXT_SPACING, paragraph, percent, resolve, spans, type ResolvedStyle } from "../doc/richText";
import { common, mapRangeStyle, paragraphsIn, relativeTextCommands, stylesIn, type CharNumber } from "../doc/textEdits";
import { FONT_WEIGHTS } from "../layers/labels";
import { scrollToRow, useRowHeight, useScrollWindow, visibleRange } from "../../lib/virtual";

/*
 * The Typography section (docs/09, Figma UI3): font, style, size, line height, letter spacing,
 * alignment, resizing, and a Type settings popover (decoration, case, lists, paragraph spacing and
 * indent, truncation, OpenType features). While a layer's text is being edited, character
 * properties apply to the text selection (or to what typing at the caret produces) — otherwise to
 * whole layers (`text.setStyle`, which also drops range styles of that property).
 */

const H_ALIGN: { value: TextAlign; label: string; icon: ReactNode }[] = [
  { value: "left", label: "Align text left", icon: <IconTextLeft /> },
  { value: "center", label: "Align text center", icon: <IconTextCenter /> },
  { value: "right", label: "Align text right", icon: <IconTextRight /> },
  { value: "justify", label: "Justify text", icon: <IconJustify /> },
];
const V_ALIGN: { value: TextAlignV; label: string; icon: ReactNode }[] = [
  { value: "top", label: "Align text top", icon: <IconAlignTop /> },
  { value: "middle", label: "Align text middle", icon: <IconAlignCenterY /> },
  { value: "bottom", label: "Align text bottom", icon: <IconAlignBottom /> },
];
const RESIZE: { value: TextResize; label: string; icon: ReactNode }[] = [
  { value: "autoWidth", label: "Auto width", icon: <IconAutoWidth /> },
  { value: "autoHeight", label: "Auto height", icon: <IconAutoHeight /> },
  { value: "fixed", label: "Fixed size", icon: <IconFixedSize /> },
];
const DECORATION: { value: TextDecoration; label: string; icon: ReactNode }[] = [
  { value: "none", label: "No decoration", icon: <IconMinus /> },
  { value: "underline", label: "Underline", icon: <IconUnderline /> },
  { value: "strikethrough", label: "Strikethrough", icon: <IconStrike /> },
];
const CASE: { value: TextCase; label: string; text: string }[] = [
  { value: "original", label: "As typed", text: "—" },
  { value: "upper", label: "Uppercase", text: "AG" },
  { value: "lower", label: "Lowercase", text: "ag" },
  { value: "title", label: "Title case", text: "Ag" },
  { value: "smallCaps", label: "Small caps", text: "ᴀɢ" },
];
/** OpenType features offered as toggles (`on` = the value that turns the feature on). */
const FEATURES: { tag: string; label: string; on: number }[] = [
  { tag: "tnum", label: "Tabular numbers", on: 1 },
  { tag: "pnum", label: "Proportional numbers", on: 1 },
  { tag: "zero", label: "Slashed zero", on: 1 },
  { tag: "frac", label: "Fractions", on: 1 },
  { tag: "sups", label: "Superscript", on: 1 },
  { tag: "subs", label: "Subscript", on: 1 },
  { tag: "case", label: "Case-sensitive forms", on: 1 },
  { tag: "liga", label: "No ligatures", on: 0 },
  { tag: "dlig", label: "Discretionary ligatures", on: 1 },
  { tag: "calt", label: "No contextual alternates", on: 0 },
];

/**
 * The OpenType toggles for a font (P3.6e): the common features it has, then its stylistic sets
 * and character variants; any feature already set stays listed so it can be turned off. Without
 * the font's list (not installed), the common ones.
 */
export function featureToggles(has: readonly string[] | undefined, set: readonly string[] = []): { tag: string; label: string; on: number }[] {
  const listed = (tag: string) => !has || has.includes(tag) || set.includes(tag);
  const numbered = (has ?? [])
    .filter((t) => /^(ss\d\d|cv\d\d)$/.test(t))
    .map((tag) => ({ tag, label: `${tag.startsWith("ss") ? "Stylistic set" : "Character variant"} ${Number(tag.slice(2))}`, on: 1 }));
  return [...FEATURES.filter((f) => listed(f.tag)), ...numbered];
}

const DECORATION_STYLES: { value: TextDecorationStyle; label: string }[] = [
  { value: "solid", label: "Solid" },
  { value: "dotted", label: "Dotted" },
  { value: "wavy", label: "Wavy" },
];
const LENGTH_UNITS: NumberUnit[] = [
  { id: "px", suffix: "px" },
  { id: "%", suffix: "%" },
];

type Mixed<T> = T | "mixed";

/** The style options of a family: its faces, or generic weights (with italics) for unknown fonts. */
function styleOptions(info: FontFamilyInfo | undefined, current: { weight: number; italic: boolean } | null) {
  const faces = info?.styles.length
    ? info.styles
    : FONT_WEIGHTS.flatMap((w) => [
        { weight: Number(w.value), italic: false, name: w.label },
        { weight: Number(w.value), italic: true, name: w.value === "400" ? "Italic" : `${w.label} Italic` },
      ]);
  const options = faces.map((f) => ({ value: `${f.weight}${f.italic ? "i" : ""}`, label: f.name }));
  if (current) {
    const v = `${current.weight}${current.italic ? "i" : ""}`;
    if (!options.some((o) => o.value === v)) options.push({ value: v, label: `${current.weight}${current.italic ? " Italic" : ""}` });
  }
  return options;
}

function parseStyleValue(v: string): { fontWeight: number; italic: boolean } {
  return { fontWeight: parseInt(v, 10), italic: v.endsWith("i") };
}

/** Every resolved style in the layers' text (all spans). */
function allStyles(nodes: readonly Node[]): ResolvedStyle[] {
  return nodes.flatMap((n) => spans(n.text!).map((s) => resolve(n.text!, s.style)));
}

function same<T>(values: T[]): Mixed<T> {
  const k = JSON.stringify(values[0]);
  return values.every((v) => JSON.stringify(v) === k) ? values[0]! : "mixed";
}

const num = (v: Mixed<number>): NumberValue => (v === "mixed" ? "mixed" : Math.round(v * 100) / 100);

/** Figma's units: line height px ("24") or % ("150%"); letter spacing px ("1.5px") or % ("-2%"). */
const LINE_HEIGHT_UNITS: NumberUnit[] = [
  { id: "px", suffix: "" },
  { id: "%", suffix: "%" },
];
const LETTER_SPACING_UNITS: NumberUnit[] = [
  { id: "px", suffix: "px" },
  { id: "%", suffix: "%" },
];
const unitOf = (l: TextLength) => (isPercent(l) ? "%" : "px");
export const toLength = (v: number, unit: string | undefined): TextLength => (unit === "%" ? percent(v) : v);

/** Font size and letter spacing as numbers the panel nudges per character (Mixed ↑/↓, `+N`; UF2.7b). */
const SIZE: CharNumber = { read: (r) => r.fontSize, patch: (_r, v) => ({ fontSize: v }) };
const SPACING: CharNumber = {
  read: (r) => lengthValue(r.letterSpacingLength),
  // Each span keeps its own unit: +1 on 2% and 1px gives 3% and 2px.
  patch: (r, v) => ({ letterSpacing: withLengthValue(r.letterSpacingLength, v) }),
};

/**
 * A length field's value and unit across the selection ("mixed" when either differs). Zero
 * letter spacing reads as 0% (Figma's default unit for new text), so a bare number typed into a
 * new text's field is a percentage.
 */
export function lengthField(values: (TextLength | undefined)[], zeroUnit: string): { value: NumberValue; unit: string } {
  const units = same(values.map((l) => (l === undefined || lengthValue(l) === 0 ? zeroUnit : unitOf(l))));
  const nums = same(values.map((l) => (l === undefined ? 0 : lengthValue(l))));
  return { value: units === "mixed" ? "mixed" : num(nums), unit: units === "mixed" ? zeroUnit : units };
}

export function TypographySection({ nodes, ids }: { nodes: Node[]; ids: NodeId[] }) {
  const session = useTextSession((s) => s.session);
  const editing = session && session.id && ids.length === 1 && session.id === ids[0] ? session : null;
  const fonts = useFonts();

  // Values: the text selection while editing, else every character of the selected layers.
  const styles = editing ? stylesIn(editing.model, editing.selection) : allStyles(nodes);
  const bases: TextData[] = editing ? [editing.model] : nodes.map((n) => n.text!);
  if (editing?.pending) {
    const p = editing.pending;
    styles.splice(0, styles.length, ...styles.map((s) => {
      const r = { ...s, ...(p as Partial<ResolvedStyle>) };
      // The pending style holds lengths as written; resolve them like `resolve` does.
      const ls = p.letterSpacing ?? s.letterSpacingLength;
      return { ...r, letterSpacingLength: ls, letterSpacing: lengthPx(ls, r.fontSize) };
    }));
  }
  const family = common(styles, "fontFamily");
  const weight = common(styles, "fontWeight");
  const italic = common(styles, "italic");
  const size = common(styles, "fontSize");
  const spacing = lengthField(styles.map((s) => s.letterSpacingLength), "%");
  const decoration = common(styles, "decoration");
  const textCase = common(styles, "case");
  const base = <T,>(get: (t: TextData) => T) => same(bases.map(get));
  const lineHeight = lengthField(bases.map((t) => t.lineHeight), "px");
  const align = base((t) => t.align);
  const alignV = base((t) => t.alignV ?? "top");
  const resize = base((t) => t.resize);
  const paraSpacing = base((t) => t.paragraphSpacing ?? 0);
  const paraIndent = base((t) => t.paragraphIndent ?? 0);
  const truncate = base((t) => t.truncate ?? false);
  const maxLines = base((t) => t.maxLines ?? 0);
  const list = editing
    ? same(paragraphsIn(editing.model, editing.selection).map((i) => paragraph(editing.model, i).list ?? "none"))
    : same(bases.flatMap((t) => (t.paragraphs?.length ? t.paragraphs.map((p) => p.list ?? "none") : ["none"])));
  const feature = (tag: string): Mixed<number | undefined> => same(styles.map((s) => s.features[tag]));
  const decorationStyle = common(styles, "decorationStyle");
  // Decoration offset and thickness are lengths as written (px or %): the runs' or the layers'.
  const decoLength = (key: "decorationOffset" | "decorationThickness") =>
    lengthField(
      // While editing, the layer's (the selection's own overrides show on the canvas).
      editing
        ? [editing.model[key]]
        : nodes.flatMap((n) => spans(n.text!).map((sp) => sp.style?.[key] ?? n.text![key])),
      "px",
    );
  const decoOffset = decoLength("decorationOffset");
  const decoThickness = decoLength("decorationThickness");
  const trim = base((t) => t.verticalTrim ?? "standard");
  const axisValue = (tag: string, fallback: number): Mixed<number> => same(styles.map((s) => s.variations[tag] ?? fallback));

  /** Character properties: the editing selection, or whole layers. */
  const setChar = (patch: TextStyle) => {
    if (editing) editing.styleSelection(patch);
    else void exec("text.setStyle", { ids, ...patch });
  };
  /** Layer settings (also while editing: they belong to the layer). */
  const setBase = (patch: Partial<TextData>, args: Record<string, unknown> = patch) => {
    if (editing) editing.setBase(patch);
    else void exec("text.setStyle", { ids, ...args });
  };
  /**
   * Mixed values change each character from its own value (Figma): the edited selection's spans,
   * or every layer's base and runs (server-side commands, one undo step).
   */
  const charEach = (prop: CharNumber, key: "fontSize" | "letterSpacing") => ({
    onChangeEach: (f: (v: number) => number) => {
      if (editing) return editing.styleEach(prop, f);
      void runAsOneStep(nodes.flatMap((n) => relativeTextCommands(n.id, n.text!, key, prop, f)), ids);
    },
    onPreviewEach: editing
      ? undefined
      : (f: ((v: number) => number) | null) =>
          f ? previewNodes(ids, (n) => ({ text: mapRangeStyle(n.text!, { start: 0, end: n.text!.characters.length }, prop, f) })) : usePreview.getState().clear(ids),
  });
  /** Line height is the layer's (never Mixed while editing one): each layer from its own value, in its unit; Auto stays. */
  const lineHeightEach = {
    onChangeEach: (f: (v: number) => number) =>
      void runAsOneStep(
        nodes
          .filter((n) => n.text!.lineHeight !== undefined)
          .map((n) => {
            const lh = n.text!.lineHeight!;
            const v = f(lengthValue(lh));
            return { command: "text.setStyle", args: { ids: [n.id], lineHeight: v ? withLengthValue(lh, v) : "auto" } };
          }),
      ),
  };
  const setList = (kind: "bullet" | "ordered" | "none") => {
    if (editing) editing.list(kind);
    else void exec("text.setList", { ids, list: kind });
  };

  const info = useMemo(() => {
    const name = fontKey(family);
    return family === "mixed" ? undefined : fonts.data?.families.find((f) => fontKey(f.family) === name);
  }, [family, fonts.data]);
  const missing = family !== "mixed" && fonts.isSuccess && !info;
  const styleValue = weight === "mixed" || italic === "mixed" ? "" : `${weight}${italic ? "i" : ""}`;
  const options = styleOptions(info, weight === "mixed" || italic === "mixed" ? null : { weight, italic });
  const setTags = [...new Set(styles.flatMap((s) => Object.keys(s.features)))];
  const toggles = featureToggles(info?.features, setTags);

  return (
    <Section title="Typography" actions={<LibraryButton slot="text" nodes={nodes} label="Text styles" />}>
      {/* A text style stands in for the font settings until it's detached (Figma). */}
      {linkedStyle(nodes, "text") ? (
        <StyleRow nodes={nodes} slot="text" />
      ) : (
      <>
      <FontPicker value={family} missing={missing} onChange={(f) => setChar({ fontFamily: f })} />
      <div className="grid2">
        <Select
          ariaLabel="Font style"
          value={styleValue}
          onChange={(v) => setChar(parseStyleValue(v))}
          options={[...(styleValue === "" ? [{ value: "", label: "Mixed", disabled: true }] : []), ...options]}
        />
        <Bindable nodes={nodes} path="text.fontSize">
          <NumberInput ariaLabel="Font size" label="Aa" min={1} max={MAX_FONT_SIZE} value={num(size)} onChange={(v) => setChar({ fontSize: v })} {...charEach(SIZE, "fontSize")} />
        </Bindable>
        <Bindable nodes={nodes} path="text.lineHeight">
        <NumberInput
          ariaLabel="Line height"
          label={<IconLineHeight />}
          min={0}
          max={MAX_TEXT_SPACING}
          zeroLabel="Auto"
          units={LINE_HEIGHT_UNITS}
          unit={lineHeight.unit}
          value={lineHeight.value}
          {...lineHeightEach}
          onChange={(v, unit) => {
            const l = v ? toLength(v, unit) : undefined;
            setBase({ lineHeight: l }, { lineHeight: l ?? "auto" });
          }}
        />
        </Bindable>
        <Bindable nodes={nodes} path="text.letterSpacing">
        <NumberInput
          ariaLabel="Letter spacing"
          label={<IconLetterSpacing />}
          step={0.1}
          min={-MAX_LETTER_SPACING}
          max={MAX_LETTER_SPACING}
          units={LETTER_SPACING_UNITS}
          unit={spacing.unit}
          value={spacing.value}
          onChange={(v, unit) => setChar({ letterSpacing: toLength(v, unit) })}
          {...charEach(SPACING, "letterSpacing")}
        />
        </Bindable>
      </div>
      </>
      )}
      <div className="seg-row">
        <div className="seg" role="radiogroup" aria-label="Text alignment">
          {H_ALIGN.map((a) => (
            <IconButton key={a.value} label={a.label} icon={a.icon} size="sm" role="radio" aria-checked={align === a.value} active={align === a.value} onClick={() => align !== a.value && setBase({ align: a.value })} />
          ))}
        </div>
        <div className="seg" role="radiogroup" aria-label="Vertical alignment">
          {V_ALIGN.map((a) => (
            <IconButton key={a.value} label={a.label} icon={a.icon} size="sm" role="radio" aria-checked={alignV === a.value} active={alignV === a.value} onClick={() => alignV !== a.value && setBase({ alignV: a.value })} />
          ))}
        </div>
      </div>
      <div className="seg-row">
        <div className="seg" role="radiogroup" aria-label="Resizing">
          {RESIZE.map((a) => (
            <IconButton key={a.value} label={a.label} icon={a.icon} size="sm" role="radio" aria-checked={resize === a.value} active={resize === a.value} onClick={() => resize !== a.value && setBase({ resize: a.value })} />
          ))}
        </div>
        <Popover>
          <PopoverAnchor asChild>
            <span className="type-set__anchor">
              <PopoverTrigger asChild>
                <IconButton label="Type settings" icon={<IconAdjust />} size="sm" />
              </PopoverTrigger>
            </span>
          </PopoverAnchor>
          <PopoverContent className="fx-pop type-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
            <div className="fx-pop__head">
              <span className="fx-pop__title">Type settings</span>
              <PopoverClose asChild>
                <IconButton label="Close" icon={<IconClose />} size="sm" tooltip={false} />
              </PopoverClose>
            </div>
            <div className="fx-pop__body">
              <div className="fx-pop__row">
                <span className="fx-pop__label">Decoration</span>
                <div className="seg" role="radiogroup" aria-label="Decoration">
                  {DECORATION.map((d) => (
                    <IconButton key={d.value} label={d.label} icon={d.icon} size="sm" role="radio" aria-checked={decoration === d.value} active={decoration === d.value} onClick={() => setChar({ decoration: d.value })} />
                  ))}
                </div>
              </div>
              {decoration !== "none" && decoration !== "mixed" ? (
                <>
                  <div className="fx-pop__row">
                    <span className="fx-pop__label">Style</span>
                    <div className="seg" role="radiogroup" aria-label="Decoration style">
                      {DECORATION_STYLES.map((d) => (
                        <button key={d.value} type="button" className="seg__btn" role="radio" aria-checked={decorationStyle === d.value} onClick={() => setChar({ decorationStyle: d.value })}>
                          {d.label}
                        </button>
                      ))}
                    </div>
                  </div>
                  <div className="fx-pop__row">
                    <span className="fx-pop__label">Offset</span>
                    <div className="grid2">
                      <NumberInput
                        ariaLabel="Decoration offset"
                        label="↧"
                        min={-1000}
                        max={1000}
                        zeroLabel="Auto"
                        units={LENGTH_UNITS}
                        unit={decoOffset.unit}
                        value={decoOffset.value}
                        onChange={(v, unit) =>
                          editing ? setChar({ decorationOffset: toLength(v, unit) }) : setBase({}, { decorationOffset: v ? toLength(v, unit) : "auto" })
                        }
                      />
                      <NumberInput
                        ariaLabel="Decoration thickness"
                        label="≡"
                        min={0}
                        max={1000}
                        zeroLabel="Auto"
                        units={LENGTH_UNITS}
                        unit={decoThickness.unit}
                        value={decoThickness.value}
                        onChange={(v, unit) =>
                          editing ? setChar({ decorationThickness: toLength(v, unit) }) : setBase({}, { decorationThickness: v ? toLength(v, unit) : "auto" })
                        }
                      />
                    </div>
                  </div>
                </>
              ) : null}
              <div className="fx-pop__row">
                <span className="fx-pop__label">Case</span>
                <div className="seg" role="radiogroup" aria-label="Letter case">
                  {CASE.map((c) => (
                    <Tooltip key={c.value} content={c.label}>
                      <button type="button" className="seg__btn type-pop__case" role="radio" aria-label={c.label} aria-checked={textCase === c.value} onClick={() => setChar({ case: c.value })}>
                        {c.text}
                      </button>
                    </Tooltip>
                  ))}
                </div>
              </div>
              <div className="fx-pop__row">
                <span className="fx-pop__label">List</span>
                <div className="seg" role="radiogroup" aria-label="List style">
                  {(
                    [
                      { value: "none", label: "No list", icon: <IconMinus /> },
                      { value: "bullet", label: "Bulleted list", icon: <IconList /> },
                      { value: "ordered", label: "Numbered list", icon: <IconNumberedList /> },
                    ] as const
                  ).map((l) => (
                    <IconButton key={l.value} label={l.label} icon={l.icon} size="sm" role="radio" aria-checked={list === l.value} active={list === l.value} onClick={() => setList(l.value)} />
                  ))}
                </div>
              </div>
              <div className="fx-pop__row">
                <span className="fx-pop__label">Paragraph</span>
                <div className="grid2">
                  <Bindable nodes={nodes} path="text.paragraphSpacing"><NumberInput ariaLabel="Paragraph spacing" label="¶" min={0} max={MAX_TEXT_SPACING} value={num(paraSpacing)} onChange={(v) => setBase({ paragraphSpacing: v || undefined }, { paragraphSpacing: v })} /></Bindable>
                  <Bindable nodes={nodes} path="text.paragraphIndent"><NumberInput ariaLabel="Paragraph indent" label="⇥" min={0} max={MAX_TEXT_SPACING} value={num(paraIndent)} onChange={(v) => setBase({ paragraphIndent: v || undefined }, { paragraphIndent: v })} /></Bindable>
                </div>
              </div>
              <div className="fx-pop__row">
                <span className="fx-pop__label">Truncate</span>
                <div className="type-pop__trunc">
                  <div className="seg" role="radiogroup" aria-label="Truncate text">
                    {[false, true].map((on) => (
                      <button key={String(on)} type="button" className="seg__btn" role="radio" aria-checked={truncate === on} onClick={() => setBase({ truncate: on || undefined }, { truncate: on })}>
                        {on ? "On" : "Off"}
                      </button>
                    ))}
                  </div>
                  <NumberInput
                    ariaLabel="Max lines"
                    label={<IconMaxLines />}
                    min={0}
                    max={MAX_LINES}
                    precision={0}
                    zeroLabel="Auto"
                    disabled={truncate !== true}
                    value={num(maxLines)}
                    onChange={(v) => setBase({ maxLines: v || undefined }, { maxLines: v })}
                  />
                </div>
              </div>
              <div className="fx-pop__row">
                <span className="fx-pop__label">Vertical trim</span>
                <div className="seg" role="radiogroup" aria-label="Vertical trim">
                  {(
                    [
                      { value: "standard", label: "Standard" },
                      { value: "capHeight", label: "Cap height" },
                    ] as const
                  ).map((v) => (
                    <button key={v.value} type="button" className="seg__btn" role="radio" aria-checked={trim === v.value} onClick={() => trim !== v.value && setBase({ verticalTrim: v.value === "standard" ? undefined : v.value }, { verticalTrim: v.value })}>
                      {v.label}
                    </button>
                  ))}
                </div>
              </div>
              {(info?.axes ?? []).some((a) => a.tag !== "wght") ? (
                <div className="type-pop__axes" role="group" aria-label="Variable axes">
                  <span className="fx-pop__label">Variable axes</span>
                  {(info?.axes ?? [])
                    .filter((a) => a.tag !== "wght")
                    .map((a) => (
                      <NumberInput
                        key={a.tag}
                        ariaLabel={`Axis ${a.tag}`}
                        label={<code className="u-mono">{a.tag}</code>}
                        min={a.min}
                        max={a.max}
                        value={num(axisValue(a.tag, a.default))}
                        onChange={(v) => setChar({ variations: { [a.tag]: v } })}
                      />
                    ))}
                </div>
              ) : null}
              <div className="type-pop__features" role="group" aria-label="OpenType features">
                <span className="fx-pop__label">OpenType features</span>
                {toggles.length === 0 ? <span className="u-muted">This font has none of these features.</span> : null}
                {toggles.map((f) => {
                  const v = feature(f.tag);
                  const on = v === f.on;
                  return (
                    <label key={f.tag} className="type-pop__feature">
                      <input
                        type="checkbox"
                        checked={on}
                        ref={(el) => {
                          if (el) el.indeterminate = v === "mixed";
                        }}
                        onChange={() => setChar({ features: { [f.tag]: on ? (f.on === 1 ? 0 : 1) : f.on } })}
                      />
                      <span>{f.label}</span>
                      <code className="u-mono u-muted">{f.tag}</code>
                    </label>
                  );
                })}
              </div>
            </div>
          </PopoverContent>
        </Popover>
      </div>
    </Section>
  );
}

/** The font picker: a field showing the family (in its own font), opening a searchable list. */
export function FontPicker({ value, missing, onChange, side = "left", label = "Font", preload = true }: { value: Mixed<string> | null; missing: boolean; onChange: (family: string) => void; side?: "left" | "bottom"; label?: string; preload?: boolean }) {
  const [open, setOpen] = useState(false);
  const shown = value === "mixed" ? "Mixed" : value ?? "Choose font";
  // The catalog is read once per session, before the list opens, so the list opens at its full length
  // (its scroll extent doesn't jump when the Google families arrive).
  useGoogleFonts(preload || open);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button type="button" className="bui-select font-pick" aria-label={`${label}: ${shown}${missing ? " (not installed)" : ""}`} aria-haspopup="listbox">
          <span className="u-truncate" style={value === "mixed" || value === null ? undefined : { fontFamily: fontStack(value) }}>
            {shown}
          </span>
          {missing ? (
            <Tooltip content="This font is missing. The canvas uses a fallback.">
              <IconWarning className="font-pick__warn" aria-hidden />
            </Tooltip>
          ) : null}
          <IconChevronDown />
        </button>
      </PopoverTrigger>
      <PopoverContent className="font-pop" side={side} align="start" sideOffset={side === "left" ? overlayMetrics.inspector : overlayMetrics.menu}>
        <FontList
          value={value}
          onPick={(f) => {
            setOpen(false);
            if (f !== value) onChange(f);
          }}
        />
      </PopoverContent>
    </Popover>
  );
}

/** Whether the browser says it's online (Google Fonts need it to download). */
function useOnline(): boolean {
  const [online, setOnline] = useState(() => (typeof navigator === "undefined" ? true : navigator.onLine));
  useEffect(() => {
    const on = () => setOnline(true);
    const off = () => setOnline(false);
    window.addEventListener("online", on);
    window.addEventListener("offline", off);
    return () => {
      window.removeEventListener("online", on);
      window.removeEventListener("offline", off);
    };
  }, []);
  return online;
}

/**
 * Searchable, virtualized font list (systems have a thousand families or more): only the rows in
 * view render — and so only their fonts load — each name drawn in its own font. Below the
 * installed families, the Google Fonts catalog (CAT.1): picking one downloads it, then applies it.
 */
function FontList({ value, onPick }: { value: Mixed<string> | null; onPick: (family: string) => void }) {
  const fonts = useFonts();
  const google = useGoogleFonts();
  const install = useInstallGoogleFont();
  const online = useOnline();
  // A download that failed for lack of a connection marks the section offline until a try works
  // (picking a family tries again unless the browser itself is offline).
  const [unreachable, setUnreachable] = useState(false);
  const offline = !online || unreachable;
  const [query, setQuery] = useState("");
  const listRef = useRef<HTMLDivElement>(null);
  const families = useMemo(() => fonts.data?.families ?? [], [fonts.data]);
  const selected = value && fontKey(value);
  const selectedIndex = () => Math.max(0, families.findIndex((f) => fontKey(f.family) === selected));
  const rows = useMemo(() => fontRows(families, google.data?.families ?? null, query, offline), [families, google.data, query, offline]);
  const [active, setActive] = useState(selectedIndex);
  const win = useScrollWindow(listRef);
  const metric = useRef<HTMLDivElement>(null);
  const rowHeight = useRowHeight(metric);
  const range = visibleRange(win.scrollTop, win.height, rowHeight, rows.length, 0, 6);
  const downloading = install.isPending ? install.variables : null;

  // Keep the active row in view (keyboard, opening on the current font).
  useLayoutEffect(() => {
    const el = listRef.current;
    if (!el || !rowHeight) return;
    const top = scrollToRow(el.scrollTop, el.clientHeight, rowHeight, active);
    if (top !== null) el.scrollTop = active === 0 ? 0 : top;
  }, [active, rows, rowHeight]);

  const pick = (row: FontRow | undefined) => {
    if (row?.kind === "font") onPick(row.family);
    else if (row?.kind === "google" && !install.isPending) {
      if (!online) {
        toast({ tone: "warning", title: "You're offline", description: `“${row.family}” downloads from Google Fonts once you're connected.` });
        return;
      }
      install.mutate(row.family, {
        onSuccess: () => {
          setUnreachable(false);
          onPick(row.family);
        },
        onError: (err) => {
          if (err instanceof ApiError && err.code === "offline") setUnreachable(true);
          toast({ tone: "danger", title: `Couldn't download “${row.family}”`, description: errorMessage(err) });
        },
      });
    }
  };

  return (
    <>
      <div className="font-pop__search">
        <IconSearch aria-hidden />
        <input
          autoFocus
          aria-label="Search fonts"
          placeholder="Search fonts"
          value={query}
          role="combobox"
          aria-expanded="true"
          aria-controls="font-pop-list"
          aria-activedescendant={selectable(rows[active]) ? `font-opt-${active}` : undefined}
          onChange={(e) => {
            setQuery(e.target.value);
            setActive(0);
          }}
          onKeyDown={(e) => {
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
              e.preventDefault();
              setActive((a) => stepRow(rows, a, e.key === "ArrowDown" ? 1 : -1));
              listRef.current?.setAttribute("data-nav", "keys");
            } else if (e.key === "PageDown" || e.key === "PageUp") {
              e.preventDefault();
              setActive((a) => stepRow(rows, a, e.key === "PageDown" ? 12 : -12));
            } else if (e.key === "Enter") {
              e.preventDefault();
              pick(rows[selectable(rows[active]) ? active : firstSelectable(rows)]);
            }
          }}
        />
        {query ? (
          <button type="button" className="font-pop__clear" aria-label="Clear search" onClick={(e) => { setQuery(""); setActive(selectedIndex()); (e.currentTarget.previousElementSibling as HTMLElement | null)?.focus(); }}>
            <IconClose aria-hidden />
          </button>
        ) : null}
      </div>
      <FittedList rows={menuMetrics.rows} surface=".font-pop" className="font-pop__list" role="listbox" id="font-pop-list" aria-label="Fonts" aria-busy={install.isPending || undefined} ref={listRef}
        data-full={rows.length >= menuMetrics.rows || undefined}
        onPointerMove={() => listRef.current?.setAttribute("data-nav", "pointer")}>
        {fonts.isPending ? (
          <div className="font-pop__note">
            <Spinner label="Loading fonts" /> Loading fonts…
          </div>
        ) : null}
        {fonts.isError ? <div className="font-pop__note">Couldn’t list this computer’s fonts.</div> : null}
        <div ref={metric} aria-hidden className="u-row-metric font-pop__metric" />
        <div style={{ height: range.start * rowHeight }} aria-hidden />
        {rows.slice(range.start, range.end).map((r, k) => {
          const i = range.start + k;
          if (r.kind === "header")
            return (
              <div key="google-header" className="font-pop__header" role="presentation" data-list-row>
                {r.label}
                {/* M-01: the download consequence, said once for the group rather than on every row. */}
                {offline ? <span className="font-pop__tag">Offline</span> : <span className="font-pop__tag">Downloads on selection<IconDownload aria-hidden /></span>}
              </div>
            );
          if (r.kind === "note")
            return (
              <div key="google-note" className="font-pop__note" role="presentation" data-row data-list-row>
                {r.text}
              </div>
            );
          const isGoogle = r.kind === "google";
          const busy = isGoogle && downloading === r.family;
          return (
            <div
              key={`${r.kind}:${r.family}`}
              id={`font-opt-${i}`}
              role="option"
              aria-selected={fontKey(r.family) === selected}
              aria-posinset={i + 1}
              aria-setsize={rows.length}
              aria-busy={busy || undefined}
              aria-label={isGoogle ? `${r.family}, Google Fonts, ${busy ? "downloading" : "downloads when picked"}` : undefined}
              data-active={i === active || undefined}
              data-google={isGoogle || undefined}
              className="font-pop__opt"
              onPointerMove={() => i !== active && setActive(i)}
              onClick={() => pick(r)}
            >
              <span className="u-truncate" style={isGoogle ? undefined : { fontFamily: fontStack(r.family) }}>
                {r.family}
              </span>
              {busy ? <Spinner label={`Downloading ${r.family}`} /> : isGoogle ? <span className="font-pop__tag">{r.category}</span> : r.bundled ? <span className="font-pop__tag">Bundled</span> : null}
              <IconCheck className="font-pop__check" aria-hidden />
            </div>
          );
        })}
        <div style={{ height: (rows.length - range.end) * rowHeight }} aria-hidden />
        {!fonts.isPending && rows.length === 0 ? <div className="font-pop__note">No fonts match “{query}”</div> : null}
      </FittedList>
    </>
  );
}
