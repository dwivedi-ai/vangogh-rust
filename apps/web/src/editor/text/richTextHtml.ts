// Rich text as HTML: the in-place text editor (over the Skia canvas) and the SVG export's
// <foreignObject>. It follows the Rust text layout's rules (crates/vangogh-render/src/text.rs,
// decision D14) so the editor lines up with the text the engine draws:
// - line boxes: px line height (one for every run), a percentage of each run's size — both exact,
//   like the browser — or Auto = round(1.2 × each run's size), whole pixels like Figma; the layer's
//   own line box is the minimum (CSS's root inline box = Skia's strut); letter spacing in % is
//   em/100 of each run's size;
// - one block per paragraph, `paragraphSpacing` between them, first-line `paragraphIndent`;
// - list content indented (indent + 1) × 1.5 em of the base size, the marker right-aligned 0.5 em
//   before it in the style of the paragraph's first character;
// - truncation clamps to `maxLines` (or the lines that fit a fixed box) with an ellipsis.
//
// One description (`textEls`) renders to React (the in-place editor) and to an HTML string
// (export). Text spans carry `data-s` (their UTF-16 start) so the editor maps DOM positions back
// to offsets; paragraphs carry `data-p`.

import type { Paint, TextData, TextStyle } from "@vangogh/engine";
import type { CSSProperties } from "react";
import { paintToCss, visiblePaints } from "../paint/color";
import { BUNDLED_FONT_FAMILY, isPercent, lengthPx, lineHeightPx, LIST_GAP_EM, LIST_INDENT_EM, listMarkers, paragraph, paragraphStarts, resolve, runAt, spans, styleForInsert } from "../doc/richText";

/** Default line height when the text has none ("Auto"); matches the server's size estimate. */
const AUTO_LINE_HEIGHT = 1.2;

/** CSSOM string serialization. XML attribute escaping happens separately on export. */
function cssFamily(name: string): string {
  const escaped = name.replace(/[\x00-\x1f"\\\x7f]/g, (c) => {
    if (c === "\0") return "\ufffd";
    if (c === '"' || c === "\\") return "\\" + c;
    return "\\" + c.charCodeAt(0).toString(16) + " ";
  });
  return '"' + escaped + '"';
}

const fallback = cssFamily(BUNDLED_FONT_FAMILY) + ", system-ui, sans-serif";
export function fontStack(family: string): string {
  return family === BUNDLED_FONT_FAMILY ? fallback : cssFamily(family) + ", " + fallback;
}

export interface El {
  tag: "div" | "span" | "br";
  style?: CSSProperties;
  attrs?: Record<string, string>;
  children?: (El | string)[];
}

/** Line box height of a run of `size` px: a set line height exactly, Auto in whole pixels (as vangogh-render lays them out). */
export function lineBox(t: TextData, size: number): number {
  return lineHeightPx(t, size) ?? Math.round(size * AUTO_LINE_HEIGHT);
}

/** Whether each run's line box follows its own size (Auto or a percentage; px is one height for all). */
const perRunLineBox = (t: TextData) => t.lineHeight === undefined || isPercent(t.lineHeight);

function featureCss(f: Record<string, number>): string | undefined {
  const parts = Object.entries(f).map(([k, v]) => `"${k}" ${v}`);
  return parts.length ? parts.join(", ") : undefined;
}

/** Variable axes other than weight (CSS sets the weight axis from `font-weight`). */
function variationCss(v: Record<string, number>): string | undefined {
  const parts = Object.entries(v).map(([k, n]) => `"${k}" ${n}`);
  return parts.length ? parts.join(", ") : undefined;
}

const DECORATION = { none: undefined, underline: "underline", strikethrough: "line-through" } as const;

/** A span's decoration: line, style, offset, thickness (CAT.4; every span carries its own). */
function decorationCss(t: TextData, s: TextStyle | undefined): CSSProperties | undefined {
  const r = resolve(t, s);
  const line = DECORATION[r.decoration];
  if (!line) return undefined;
  const css: CSSProperties = { textDecorationLine: line };
  if (r.decorationStyle !== "solid") css.textDecorationStyle = r.decorationStyle;
  if (r.decorationOffset !== undefined) css.textUnderlineOffset = `${r.decorationOffset}px`;
  if (r.decorationThickness !== undefined) css.textDecorationThickness = `${r.decorationThickness}px`;
  return css;
}
const CASE = { original: undefined, upper: "uppercase", lower: "lowercase", title: "capitalize", smallCaps: undefined } as const;

type Size = { w: number; h: number };

/** Glyph paint: a color, or a gradient (laid out on the layer's box, like Skia) showing through the glyphs. */
function paintCss(fills: readonly Paint[] | undefined, size: Size): CSSProperties {
  const paint = visiblePaints(fills ?? []).at(-1);
  if (!paint) return { color: "transparent" };
  if (paint.type === "gradient") return { backgroundImage: paintToCss(paint, size), WebkitBackgroundClip: "text", backgroundClip: "text", color: "transparent" };
  return { color: paintToCss(paint) };
}

/**
 * CSS of a run's overrides (only what differs from the layer), plus its decoration: CSS
 * decorations propagate to descendants and can't be switched off there, so every span carries its
 * own (as Skia draws them per run).
 */
function runCss(t: TextData, s: TextStyle | undefined, size: Size): CSSProperties | undefined {
  const deco = decorationCss(t, s);
  if (!s) return deco;
  const r = resolve(t, s);
  const css: CSSProperties = { ...deco };
  if (s.fontFamily !== undefined) css.fontFamily = fontStack(r.fontFamily);
  if (s.fontSize !== undefined) {
    css.fontSize = r.fontSize;
    if (perRunLineBox(t)) css.lineHeight = `${lineBox(t, r.fontSize)}px`;
  }
  if (s.fontWeight !== undefined) css.fontWeight = r.fontWeight;
  if (s.italic !== undefined) css.fontStyle = r.italic ? "italic" : "normal";
  // Resolved px: a percentage of this run's size (a run that only changes the size re-resolves below).
  if (s.letterSpacing !== undefined || (s.fontSize !== undefined && isPercent(t.letterSpacing))) css.letterSpacing = `${r.letterSpacing}px`;
  if (s.case !== undefined) {
    css.textTransform = CASE[r.case] ?? "none";
    css.fontVariantCaps = r.case === "smallCaps" ? "small-caps" : "normal";
  }
  if (s.features !== undefined) css.fontFeatureSettings = featureCss(r.features);
  if (s.variations !== undefined) css.fontVariationSettings = variationCss(r.variations);
  if (s.fills !== undefined) Object.assign(css, paintCss(s.fills, size));
  return css;
}

/** The layer's own (base) text style. */
function baseCss(t: TextData, fills: readonly Paint[], size: Size): CSSProperties {
  return {
    fontFamily: fontStack(t.fontFamily),
    fontSize: t.fontSize,
    fontWeight: t.fontWeight,
    fontStyle: t.italic ? "italic" : undefined,
    lineHeight: `${lineBox(t, t.fontSize)}px`,
    letterSpacing: lengthPx(t.letterSpacing, t.fontSize) ? `${lengthPx(t.letterSpacing, t.fontSize)}px` : undefined,
    textTransform: CASE[t.case ?? "original"],
    fontVariantCaps: t.case === "smallCaps" ? "small-caps" : undefined,
    fontFeatureSettings: t.features ? featureCss(t.features) : undefined,
    fontVariationSettings: t.variations ? variationCss(t.variations) : undefined,
    // The canvas keeps a variable font's default optical size (only the design's axes change);
    // browsers would set `opsz` to the font size.
    fontOpticalSizing: "none",
    // Vertical trim (P3.6d): from the first line's cap height to the last line's baseline.
    ...(t.verticalTrim === "capHeight" ? ({ textBox: "trim-both cap alphabetic" } as CSSProperties) : {}),
    ...paintCss(fills, size),
  };
}

/**
 * How many lines show when truncating (`undefined` = no clamp): at most `maxLines`, and in a fixed
 * box the lines the canvas draws there (`shown`, the engine's layout: wrapped lines included,
 * a line fits when its letters do). Without the engine, the lines whose line box fits the height,
 * paragraph spacing included, each paragraph one line; at least one.
 */
export function clampLines(t: TextData, size: { h: number }, shown?: number): number | undefined {
  if (!t.truncate) return undefined;
  const max = t.maxLines ?? Infinity;
  if (t.resize !== "fixed") return Number.isFinite(max) ? max : undefined;
  if (shown !== undefined) return Math.max(1, shown);
  const line = lineBox(t, t.fontSize);
  const breaks = paragraphStarts(t.characters).length - 1;
  let fit = 0;
  let y = 0;
  while (fit < max) {
    const bottom = y + (fit > 0 && fit <= breaks ? (t.paragraphSpacing ?? 0) : 0) + line;
    if (bottom > size.h + 0.5) break;
    y = bottom;
    fit += 1;
  }
  return Math.max(1, fit);
}

/** A line separator (U+2028, ⇧Enter): a line break inside the paragraph (same list item, same paragraph spacing). */
export const LINE_SEPARATOR = "\u2028";

/**
 * A span's characters with each line separator drawn as `<br data-ls>` (Chrome doesn't break a
 * line there, Skia does). A separator ending the paragraph gets a filler `<br data-fill>` so its
 * empty line shows, as Skia draws it. The editor maps a `data-ls` break to one character.
 */
function separatedLines(text: string, endsParagraph: boolean): (El | string)[] {
  if (!text.includes(LINE_SEPARATOR)) return [text];
  const out: (El | string)[] = [];
  text.split(LINE_SEPARATOR).forEach((part, i) => {
    if (i) out.push({ tag: "br", attrs: { "data-ls": "" } });
    if (part) out.push(part);
  });
  if (endsParagraph && text.endsWith(LINE_SEPARATOR)) out.push({ tag: "br", attrs: { "data-fill": "" } });
  return out;
}

/**
 * Whether text needs its spaces kept as typed (the canvas draws them so): runs of them, tabs, or
 * spaces starting or ending a paragraph. Paragraphs and line separators are elements here.
 */
function keepsSpaces(s: string): boolean {
  return s.includes("  ") || s.includes("\t") || s.split(/[\n\u2028]/).some((p) => p.startsWith(" ") || p.endsWith(" "));
}

/**
 * The element tree of a text layer (root = the layer's box). `exported`: written for an export,
 * where `lines` is how many lines the canvas draws of it when the engine is there to say
 * (`clampLines`). An export keeps spaces as typed only where the text needs it: a kept space at the
 * end of a wrapped line stays there, and a cut line's "…" follows it. The editor keeps them all,
 * for the caret.
 */
export function textEls(t: TextData, fills: readonly Paint[], size: { w: number; h: number }, exported?: { lines?: number }): El {
  const autoWidth = t.resize === "autoWidth";
  const fixed = t.resize === "fixed";
  const s = t.characters;
  const starts = paragraphStarts(s);
  const markers = listMarkers(t);
  const step = t.fontSize * LIST_INDENT_EM;
  const all = spans(t);
  const paragraphs: El[] = starts.map((ps, i) => {
    const pe = i + 1 < starts.length ? starts[i + 1]! - 1 : s.length;
    const children: (El | string)[] = [];
    for (const sp of all) {
      const a = Math.max(sp.start, ps);
      const b = Math.min(sp.end, pe);
      if (a >= b) continue;
      children.push({ tag: "span", style: runCss(t, sp.style, size), attrs: { "data-s": String(a) }, children: separatedLines(s.slice(a, b), b === pe) });
    }
    // An empty paragraph is one line in the style typing there would use.
    if (children.length === 0) children.push({ tag: "span", style: runCss(t, styleForInsert(t, ps), size), attrs: { "data-s": String(ps) }, children: [{ tag: "br" }] });
    const marker = markers[i];
    const style: CSSProperties = {};
    if (i + 1 < starts.length && t.paragraphSpacing) style.marginBottom = t.paragraphSpacing;
    if (marker) {
      const left = ((paragraph(t, i).indent ?? 0) + 1) * step;
      style.paddingLeft = left;
      style.position = "relative";
      const first = runAt(t, ps);
      children.unshift({
        tag: "span",
        style: {
          ...runCss(t, first, size),
          position: "absolute",
          left: 0,
          top: 0,
          width: Math.max(1, left - t.fontSize * LIST_GAP_EM),
          textAlign: "right",
          textDecorationLine: "none",
          // Markers keep their own case ("a.", "iv."), as Rust draws them.
          textTransform: "none",
          fontVariantCaps: "normal",
          userSelect: "none",
          whiteSpace: "pre",
        },
        attrs: { "data-marker": "", contenteditable: "false", "aria-hidden": "true" },
        children: [marker],
      });
    } else if (t.paragraphIndent) {
      style.textIndent = t.paragraphIndent;
    }
    return { tag: "div", style, attrs: { "data-p": String(i) }, children };
  });
  const lines = clampLines(t, size, exported?.lines);
  const body: El[] = lines
    ? [
        {
          tag: "div",
          // A fixed box also clips: lines that wrap past it don't show (Rust draws only whole lines that fit).
          style: { display: "-webkit-box", WebkitBoxOrient: "vertical", WebkitLineClamp: String(lines), overflow: "hidden", maxHeight: fixed ? size.h + 0.5 : undefined },
          children: paragraphs,
        },
      ]
    : paragraphs;
  const alignV = fixed && t.alignV && t.alignV !== "top";
  return {
    tag: "div",
    attrs: { class: "rich-text" },
    style: {
      ...baseCss(t, fills, size),
      textAlign: t.align,
      whiteSpace: autoWidth ? "pre" : exported && !keepsSpaces(s) ? undefined : "pre-wrap",
      overflowWrap: autoWidth ? undefined : "break-word",
      width: autoWidth ? "max-content" : size.w,
      minHeight: fixed && !alignV ? size.h : undefined,
      height: alignV ? size.h : undefined,
      display: alignV ? "flex" : undefined,
      flexDirection: alignV ? "column" : undefined,
      justifyContent: alignV ? (t.alignV === "middle" ? "center" : "flex-end") : undefined,
      margin: 0,
    },
    children: body,
  };
}

const escHtml = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const escAttr = (s: string) => escHtml(s).replace(/"/g, "&quot;");

/**
 * Render an element tree as XHTML; `css` turns a style object into CSS text. Export drops the
 * editor's data attributes; the in-place editor keeps them (`keepData`) and renders the root's
 * children itself (`root: false`).
 */
export function elsToHtml(el: El | string, css: (s: CSSProperties) => string, opts: { root?: boolean; keepData?: boolean } = {}): string {
  if (typeof el === "string") return escHtml(el);
  const root = opts.root ?? true;
  const attrs = Object.entries(el.attrs ?? {})
    .filter(([k]) => opts.keepData || (!k.startsWith("data-") && k !== "contenteditable"))
    .map(([k, v]) => ` ${k}="${escAttr(v)}"`)
    .join("");
  if (el.tag === "br") return `<br${attrs}/>`;
  const style = el.style ? css(el.style) : "";
  const ns = root ? ' xmlns="http://www.w3.org/1999/xhtml"' : "";
  const kids = (el.children ?? []).map((c) => elsToHtml(c, css, { keepData: opts.keepData, root: false })).join("");
  return `<${el.tag}${ns}${attrs}${style ? ` style="${escAttr(style)}"` : ""}>${kids}</${el.tag}>`;
}
