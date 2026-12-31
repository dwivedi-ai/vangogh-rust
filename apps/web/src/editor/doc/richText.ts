import { ROOT_ID, type DocMirror, type Paint, type ParagraphStyle, type TextData, type TextLength, type TextRun, type TextStyle } from "@vangogh/engine";
import constants from "../../../../../packages/engine/contracts/constants.json";

/*
 * Rich text editing rules — the TS mirror of `vangogh_schema::text` (crates/vangogh-schema/src/text.rs,
 * decision D13). Offsets are UTF-16 code units (JS string indices). Runs stay normalized: sorted,
 * non-overlapping, non-empty, no field equal to the base style, equal neighbours merged. Both sides
 * run crates/vangogh-schema/tests/fixtures/rich-text.json, so keep the rules in step.
 *
 * Every function is pure: it returns a new TextData and never mutates its input.
 */

export const BUNDLED_FONT_FAMILY = constants.bundledFontFamily;

/** Read when creating text, never when interpreting an existing layer. */
export function fontForNewText(doc: DocMirror | null | undefined): string {
  return doc?.get(ROOT_ID)?.document?.defaultFontFamily ?? BUNDLED_FONT_FAMILY;
}

const MAX_LIST_INDENT = constants.maxListIndent;

type Features = { [key in string]: number };

interface Span {
  start: number;
  end: number;
  /** `undefined` = the base style. */
  style: TextStyle | undefined;
}

/** The fully resolved style of a span. */
export interface ResolvedStyle {
  fontFamily: string;
  fontWeight: number;
  italic: boolean;
  fontSize: number;
  /** Letter spacing in px at this span's font size. */
  letterSpacing: number;
  /** Letter spacing as written (px or %). */
  letterSpacingLength: TextLength;
  decoration: NonNullable<TextData["decoration"]>;
  case: NonNullable<TextData["case"]>;
  fills: TextStyle["fills"];
  link: string | undefined;
  features: Features;
  decorationStyle: NonNullable<TextData["decorationStyle"]>;
  /** Underline offset below the baseline in px at this span's size (`undefined`: the font's). */
  decorationOffset: number | undefined;
  /** Decoration thickness in px at this span's size (`undefined`: the font's). */
  decorationThickness: number | undefined;
  /** Variable axes other than weight: the layer's with the span's on top. */
  variations: Record<string, number>;
}

// ---------------------------------------------------------------------------------------------
// Lengths (Rust `TextLength`): a plain number is px, `{ value, unit: "percent" }` a percentage of
// the font size (for letter spacing 1% = 0.01 em). Never read the number alone: resolve with
// `lengthPx` / `lineHeightPx` / `resolve`.

export const percent = (value: number): TextLength => ({ value, unit: "percent" });
export const isPercent = (l: TextLength): l is { value: number; unit: "percent" } => typeof l === "object";
/** The number as written (px or %). */
export const lengthValue = (l: TextLength): number => (isPercent(l) ? l.value : l);
/** The same unit with another number. */
export const withLengthValue = (l: TextLength, v: number): TextLength => (isPercent(l) ? percent(v) : v);
/** The length in px for text set at `fontSize` (same arithmetic as Rust, so results match bit for bit). */
export const lengthPx = (l: TextLength, fontSize: number): number => (isPercent(l) ? (l.value / 100) * fontSize : l);
export const lengthEq = (a: TextLength | undefined, b: TextLength | undefined): boolean =>
  a === undefined || b === undefined ? a === b : isPercent(a) === isPercent(b) && lengthValue(a) === lengthValue(b);
/** Scaled by `k` (the Scale tool): px scales, a percentage follows the font size by itself. */
export const scaledLength = (l: TextLength, k: number): TextLength => (isPercent(l) ? l : l * k);

/** Line height in px of a line set at `fontSize` (a percentage follows it); `undefined` = Auto. */
export function lineHeightPx(t: TextData, fontSize: number): number | undefined {
  return t.lineHeight === undefined ? undefined : lengthPx(t.lineHeight, fontSize);
}

// ---------------------------------------------------------------------------------------------
// Helpers

/** Whether `i` is a valid boundary of `s` (inside the string, not inside a surrogate pair). */
export function isBoundary(s: string, i: number): boolean {
  if (i < 0 || i > s.length) return false;
  if (i === 0 || i === s.length) return true;
  const c = s.charCodeAt(i);
  const p = s.charCodeAt(i - 1);
  return !(c >= 0xdc00 && c < 0xe000 && p >= 0xd800 && p < 0xdc00);
}

/** UTF-16 offsets where each paragraph starts (the first is always 0). */
export function paragraphStarts(s: string): number[] {
  const out = [0];
  for (let i = 0; i < s.length; i++) if (s.charCodeAt(i) === 10) out.push(i + 1);
  return out;
}

const paragraphCount = (t: TextData) => paragraphStarts(t.characters).length;

const isPlain = (p: ParagraphStyle) => !p.list && !p.indent;

/** Canonical JSON (sorted keys, undefined dropped) for comparing values. */
function canon(v: unknown): string {
  if (Array.isArray(v)) return `[${v.map(canon).join(",")}]`;
  if (v && typeof v === "object") {
    const o = v as Record<string, unknown>;
    return `{${Object.keys(o)
      .filter((k) => o[k] !== undefined)
      .sort()
      .map((k) => `${JSON.stringify(k)}:${canon(o[k])}`)
      .join(",")}}`;
  }
  return JSON.stringify(v);
}

/** Deep equality of JSON values, ignoring key order and undefined fields. */
export const sameValue = (a: unknown, b: unknown) => canon(a) === canon(b);
/** Run styles are equal as Rust's are: paint colours, stops, opacity and scale at f32 precision (W22b). */
const styleEq = (a: TextStyle | undefined, b: TextStyle | undefined) =>
  canon({ ...a, fills: f32(a?.fills) }) === canon({ ...b, fills: f32(b?.fills) });

/** The paint fields Rust keeps as f32 (`Color`, stop `position`, `opacity`, image `scale`); handles and crops are f64. */
const F32_FIELDS = new Set(["r", "g", "b", "a", "position", "opacity", "scale"]);

/** `v` with its f32 paint fields rounded to f32. */
function f32<T>(v: T): T {
  if (Array.isArray(v)) return v.map(f32) as T;
  if (!v || typeof v !== "object") return v;
  return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, typeof x === "number" && F32_FIELDS.has(k) ? Math.fround(x) : f32(x)])) as T;
}
const isEmptyStyle = (s: TextStyle | undefined) => canon(s ?? {}) === "{}";

/** Drop undefined keys (so objects compare and serialize like the server's). */
function compact<T extends object>(o: T): T {
  const out: Record<string, unknown> = {};
  for (const [k, v] of Object.entries(o)) if (v !== undefined) out[k] = v;
  return out as T;
}

function withLists(t: TextData, runs: TextRun[], paragraphs: ParagraphStyle[] | undefined): TextData {
  const out: TextData = { ...t };
  if (runs.length) out.runs = runs;
  else delete out.runs;
  if (paragraphs && paragraphs.length) out.paragraphs = paragraphs;
  else delete out.paragraphs;
  return out;
}

// ---------------------------------------------------------------------------------------------
// Styles

/** `s` with every field set in `patch` replaced (features and axes merge per tag). */
export function merged(s: TextStyle, patch: TextStyle): TextStyle {
  const features =
    s.features && patch.features ? { ...s.features, ...patch.features } : (patch.features ?? s.features);
  const variations =
    s.variations && patch.variations ? { ...s.variations, ...patch.variations } : (patch.variations ?? s.variations);
  return compact({
    fontFamily: patch.fontFamily ?? s.fontFamily,
    fontWeight: patch.fontWeight ?? s.fontWeight,
    italic: patch.italic ?? s.italic,
    fontSize: patch.fontSize ?? s.fontSize,
    letterSpacing: patch.letterSpacing ?? s.letterSpacing,
    decoration: patch.decoration ?? s.decoration,
    case: patch.case ?? s.case,
    fills: patch.fills ?? s.fills,
    link: patch.link ?? s.link,
    features,
    decorationStyle: patch.decorationStyle ?? s.decorationStyle,
    decorationOffset: patch.decorationOffset ?? s.decorationOffset,
    decorationThickness: patch.decorationThickness ?? s.decorationThickness,
    variations,
  });
}

/** After a merge: `fills: []` and `link: ""` in the patch mean "remove the override". */
function cleared(s: TextStyle, patch: TextStyle): TextStyle {
  const out = { ...s };
  if (patch.fills && patch.fills.length === 0) delete out.fills;
  if (patch.link === "") delete out.link;
  return out;
}

/** `s` without fields equal to the base style (they override nothing). */
function withoutBaseValues(t: TextData, s: TextStyle): TextStyle {
  const base = t.features ?? {};
  let features: Features | undefined;
  if (s.features) {
    const f = Object.fromEntries(Object.entries(s.features).filter(([k, v]) => base[k] !== v));
    features = Object.keys(f).length ? f : undefined;
  }
  const baseAxes = t.variations ?? {};
  let variations: Record<string, number> | undefined;
  if (s.variations) {
    const v = Object.fromEntries(Object.entries(s.variations).filter(([k, n]) => baseAxes[k] !== n));
    variations = Object.keys(v).length ? v : undefined;
  }
  return compact({
    fontFamily: s.fontFamily !== t.fontFamily ? s.fontFamily : undefined,
    fontWeight: s.fontWeight !== t.fontWeight ? s.fontWeight : undefined,
    italic: s.italic !== (t.italic ?? false) ? s.italic : undefined,
    fontSize: s.fontSize !== t.fontSize ? s.fontSize : undefined,
    letterSpacing: s.letterSpacing !== undefined && !lengthEq(s.letterSpacing, t.letterSpacing) ? s.letterSpacing : undefined,
    decoration: s.decoration !== (t.decoration ?? "none") ? s.decoration : undefined,
    case: s.case !== (t.case ?? "original") ? s.case : undefined,
    fills: s.fills,
    link: s.link,
    features,
    decorationStyle: s.decorationStyle !== (t.decorationStyle ?? "solid") ? s.decorationStyle : undefined,
    decorationOffset: s.decorationOffset !== undefined && !lengthEq(s.decorationOffset, t.decorationOffset) ? s.decorationOffset : undefined,
    decorationThickness:
      s.decorationThickness !== undefined && !lengthEq(s.decorationThickness, t.decorationThickness) ? s.decorationThickness : undefined,
    variations,
  });
}

// ---------------------------------------------------------------------------------------------
// Normalization and queries

function paintRuns(input: TextRun[]): TextRun[] {
  let out: TextRun[] = [];
  for (const r of input) {
    if (r.start >= r.end) continue;
    const next: TextRun[] = [];
    for (const o of out) {
      if (o.end <= r.start || o.start >= r.end) {
        next.push(o);
        continue;
      }
      if (o.start < r.start) next.push({ start: o.start, end: r.start, style: o.style });
      if (o.end > r.end) next.push({ start: r.end, end: o.end, style: o.style });
    }
    next.push(r);
    next.sort((a, b) => a.start - b.start);
    out = next;
  }
  return out;
}

/** Restore the run invariants (see `TextData::normalize` in Rust). */
export function normalize(t: TextData): TextData {
  const s = t.characters;
  const len = s.length;
  const input = t.runs ?? [];
  const ordered = input.every((r, i) => i === 0 || input[i - 1]!.end <= r.start);
  const runs = ordered ? input : paintRuns(input);
  const snap = (i: number) => {
    let j = Math.min(i, len);
    while (j < len && !isBoundary(s, j)) j++;
    return j;
  };
  const out: TextRun[] = [];
  for (const r of runs) {
    let start = snap(r.start);
    const end = snap(r.end);
    const last = out.at(-1);
    if (last) start = Math.max(start, last.end);
    if (start >= end) continue;
    const style = withoutBaseValues(t, r.style);
    if (isEmptyStyle(style)) continue;
    if (last && last.end === start && styleEq(last.style, style)) last.end = end;
    else out.push({ start, end, style });
  }
  let paragraphs = t.paragraphs;
  if (paragraphs && (paragraphs.length !== paragraphCount(t) || paragraphs.every(isPlain))) paragraphs = undefined;
  return withLists(t, out, paragraphs);
}

/** Spans covering the whole text: runs and the gaps between them (base style). */
export function spans(t: TextData): Span[] {
  const len = t.characters.length;
  const out: Span[] = [];
  let at = 0;
  for (const r of t.runs ?? []) {
    if (r.start > at) out.push({ start: at, end: r.start, style: undefined });
    out.push({ start: r.start, end: r.end, style: r.style });
    at = r.end;
  }
  if (at < len || out.length === 0) out.push({ start: at, end: len, style: undefined });
  return out;
}

export function resolve(t: TextData, s: TextStyle | undefined): ResolvedStyle {
  const fontSize = s?.fontSize ?? t.fontSize;
  const letterSpacing = s?.letterSpacing ?? t.letterSpacing;
  return {
    fontFamily: s?.fontFamily ?? t.fontFamily,
    fontWeight: s?.fontWeight ?? t.fontWeight,
    italic: s?.italic ?? t.italic ?? false,
    fontSize,
    letterSpacing: lengthPx(letterSpacing, fontSize),
    letterSpacingLength: letterSpacing,
    decoration: s?.decoration ?? t.decoration ?? "none",
    case: s?.case ?? t.case ?? "original",
    fills: s?.fills,
    link: s?.link,
    features: { ...(t.features ?? {}), ...(s?.features ?? {}) },
    decorationStyle: s?.decorationStyle ?? t.decorationStyle ?? "solid",
    decorationOffset: mapLength(s?.decorationOffset ?? t.decorationOffset, fontSize),
    decorationThickness: mapLength(s?.decorationThickness ?? t.decorationThickness, fontSize),
    variations: { ...(t.variations ?? {}), ...(s?.variations ?? {}) },
  };
}

const mapLength = (l: TextLength | undefined, fontSize: number) => (l === undefined ? undefined : lengthPx(l, fontSize));

/** The overrides of the character at `i` (`undefined` = base style). */
export function runAt(t: TextData, i: number): TextStyle | undefined {
  return (t.runs ?? []).find((r) => r.start <= i && i < r.end)?.style;
}

/** The style typing at `i` continues: the character before `i`, or the first one at 0. */
export function styleForInsert(t: TextData, i: number): TextStyle | undefined {
  return i === 0 ? runAt(t, 0) : runAt(t, i - 1);
}

export function paragraph(t: TextData, p: number): ParagraphStyle {
  return t.paragraphs?.[p] ?? {};
}

// ---------------------------------------------------------------------------------------------
// Edits

function checkRange(t: TextData, start: number, end: number) {
  const len = t.characters.length;
  if (start > end || end > len || start < 0) throw new Error(`range ${start}–${end} is outside the text (0–${len})`);
  if (!isBoundary(t.characters, start) || !isBoundary(t.characters, end)) throw new Error(`range ${start}–${end} splits a character`);
}

const newlines = (s: string) => {
  let n = 0;
  for (let i = 0; i < s.length; i++) if (s.charCodeAt(i) === 10) n++;
  return n;
};

/**
 * Replace [start, end) with `insert`. Inserted characters take `style` when given, else the style
 * of the first replaced character, or (pure insertion) of the character before `start`.
 */
export function replace(t: TextData, start: number, end: number, insert: string, style?: TextStyle): TextData {
  checkRange(t, start, end);
  const ins = insert.length;
  const insStyle = style ?? (end > start ? runAt(t, start) : styleForInsert(t, start));
  let paragraphs = t.paragraphs;
  if (paragraphs && paragraphs.length) {
    const removed = newlines(t.characters.slice(start, end));
    const added = newlines(insert);
    const p = newlines(t.characters.slice(0, start));
    const keep = paragraphs[p]!;
    paragraphs = [...paragraphs.slice(0, p + 1), ...Array.from({ length: added }, () => keep), ...paragraphs.slice(p + 1 + removed)];
  }
  const delta = ins - (end - start);
  const runs: TextRun[] = [];
  for (const r of t.runs ?? []) {
    if (r.end <= start) runs.push(r);
    else if (r.start >= end) runs.push({ start: r.start + delta, end: r.end + delta, style: r.style });
    else {
      if (r.start < start) runs.push({ start: r.start, end: start, style: r.style });
      if (r.end > end) runs.push({ start: end + delta, end: r.end + delta, style: r.style });
    }
  }
  if (ins > 0 && insStyle) runs.push({ start, end: start + ins, style: insStyle });
  const characters = t.characters.slice(0, start) + insert + t.characters.slice(end);
  return normalize(withLists({ ...t, characters }, runs, paragraphs));
}

/** Apply `patch` to [start, end). `fills: []` / `link: ""` remove those overrides. */
export function setRangeStyle(t: TextData, start: number, end: number, patch: TextStyle): TextData {
  checkRange(t, start, end);
  if (start === end) return t;
  const runs: TextRun[] = [];
  const piece = (a: number, b: number, style: TextStyle) => {
    if (a < b) runs.push({ start: a, end: b, style });
  };
  for (const sp of spans(t)) {
    const style = sp.style ?? {};
    const { start: s, end: e } = sp;
    if (e <= start || s >= end) {
      piece(s, e, style);
      continue;
    }
    piece(s, Math.max(start, s), style);
    piece(Math.max(start, s), Math.min(end, e), cleared(merged(style, patch), patch));
    piece(Math.min(end, e), e, style);
  }
  return normalize(withLists(t, runs, t.paragraphs));
}

/** Change the settings of every paragraph touched by [start, end). */
export function setParagraphs(t: TextData, start: number, end: number, f: (p: ParagraphStyle) => ParagraphStyle): TextData {
  const len = t.characters.length;
  if (start > end || end > len) throw new Error(`range ${start}–${end} is outside the text (0–${len})`);
  const starts = paragraphStarts(t.characters);
  const paragraphs = t.paragraphs && t.paragraphs.length ? [...t.paragraphs] : starts.map(() => ({}));
  let first = 0;
  for (let i = 0; i < starts.length; i++) if (starts[i]! <= start) first = i;
  let last = first;
  if (end > start) for (let i = 0; i < starts.length; i++) if (starts[i]! < end) last = i;
  for (let i = first; i <= Math.max(first, last); i++) {
    const p = f({ ...paragraphs[i]! });
    paragraphs[i] = compact({ list: p.list ?? undefined, indent: p.indent ? Math.min(p.indent, MAX_LIST_INDENT) : undefined });
  }
  return normalize(withLists(t, t.runs ?? [], paragraphs));
}

// ---------------------------------------------------------------------------------------------
// Rich copy and paste (P3.6a, docs/09: "rich paste from our own clipboard keeps runs")

/**
 * A copied piece of text. Every run's style is complete (the source's base style and layer fills
 * filled in), so it looks the same wherever it's pasted. `paragraphs` (one per line) only when the
 * source has lists.
 */
interface TextFragment {
  characters: string;
  runs: TextRun[];
  paragraphs?: ParagraphStyle[];
}

/** The clipboard type of a `TextFragment` (JSON), next to its characters as text/plain. */
export const FRAGMENT_MIME = "application/x-vangogh-text";

/** [start, end) of `t` as a fragment; `fills` = the layer's fills (the color of unstyled text). */
export function sliceText(t: TextData, start: number, end: number, fills?: readonly Paint[]): TextFragment {
  checkRange(t, start, end);
  const base = compact<TextStyle>({
    fontFamily: t.fontFamily,
    fontWeight: t.fontWeight,
    italic: t.italic ?? false,
    fontSize: t.fontSize,
    letterSpacing: t.letterSpacing,
    decoration: t.decoration,
    case: t.case,
    fills: fills?.length ? [...fills] : undefined,
    features: t.features && Object.keys(t.features).length ? t.features : undefined,
    decorationStyle: t.decorationStyle,
    decorationOffset: t.decorationOffset,
    decorationThickness: t.decorationThickness,
    variations: t.variations && Object.keys(t.variations).length ? t.variations : undefined,
  });
  const runs: TextRun[] = [];
  for (const sp of spans(t)) {
    const a = Math.max(sp.start, start);
    const b = Math.min(sp.end, end);
    if (a < b) runs.push({ start: a - start, end: b - start, style: merged(base, sp.style ?? {}) });
  }
  const characters = t.characters.slice(start, end);
  if (!t.paragraphs?.length) return { characters, runs };
  const first = newlines(t.characters.slice(0, start));
  const paragraphs = t.paragraphs.slice(first, first + newlines(characters) + 1);
  // Part of a paragraph isn't a list item of its own.
  if (start > 0 && t.characters.charCodeAt(start - 1) !== 10) paragraphs[0] = {};
  return { characters, runs, paragraphs };
}

/** A fragment read back from the clipboard, or null when it isn't one. */
export function parseFragment(json: string): TextFragment | null {
  try {
    const f = JSON.parse(json) as TextFragment;
    if (typeof f?.characters !== "string" || !Array.isArray(f.runs)) return null;
    const len = f.characters.length;
    if (!f.runs.every((r) => Number.isInteger(r.start) && Number.isInteger(r.end) && r.start >= 0 && r.start < r.end && r.end <= len && r.style && typeof r.style === "object")) return null;
    if (f.paragraphs !== undefined && (!Array.isArray(f.paragraphs) || f.paragraphs.length !== newlines(f.characters) + 1)) return null;
    return f;
  } catch {
    return null;
  }
}

/**
 * Paste `f` over [start, end) of `t`, keeping its styles: fields equal to `t`'s base style (and
 * fills equal to the layer's `fills`) become plain text. Its lists apply to the paragraphs it starts:
 * every line after the first, and a whole copied list item pasted at the start of a paragraph.
 */
export function insertFragment(t: TextData, start: number, end: number, f: TextFragment, fills?: readonly Paint[]): TextData {
  const plain = replace(t, start, end, f.characters, {});
  const at = (r: TextRun): TextRun => {
    const style = { ...r.style };
    if (style.fills && fills && sameValue(style.fills, fills)) delete style.fills;
    return { start: r.start + start, end: r.end + start, style };
  };
  const runs = [...(plain.runs ?? []), ...f.runs.map(at)].sort((a, b) => a.start - b.start);
  let paragraphs = plain.paragraphs;
  if (f.paragraphs) {
    const p = newlines(t.characters.slice(0, start));
    const atStart = start === 0 || t.characters.charCodeAt(start - 1) === 10;
    paragraphs = paragraphs ? [...paragraphs] : paragraphStarts(plain.characters).map(() => ({}));
    f.paragraphs.forEach((s, i) => {
      if (i > 0 || (atStart && !isPlain(s))) paragraphs![p + i] = s;
    });
  }
  return normalize(withLists(plain, runs, paragraphs));
}

// ---------------------------------------------------------------------------------------------
// Validation: `TextData::validate` (crates/vangogh-schema/src/text.rs). The editor keeps values inside
// these limits and checks a session before committing it, so the server never rejects the commit.

export const {
  maxTextLen: MAX_TEXT_LEN,
  maxTextRuns: MAX_TEXT_RUNS,
  maxFontSize: MAX_FONT_SIZE,
  maxLetterSpacing: MAX_LETTER_SPACING,
  maxTextSpacing: MAX_TEXT_SPACING,
  maxLines: MAX_LINES,
  maxLinkBytes: MAX_LINK_BYTES,
} = constants;
const { maxFeatures, maxFeatureValue, maxFontWeight, maxFontFamilyBytes, maxPaints, linkPrefixes } = constants;

const utf8Length = (s: string) => new TextEncoder().encode(s).length;

/** Rust's `check_link`: case-sensitive schemes, length in UTF-8 bytes. */
export const isValidLink = (l: string) =>
  utf8Length(l) <= MAX_LINK_BYTES && (linkPrefixes.some((prefix) => l.startsWith(prefix)) || (l.startsWith("#") && l.length > 1));

function checkFeatures(f: Features | undefined): string | null {
  const tags = Object.entries(f ?? {});
  if (tags.length > maxFeatures) return `at most ${maxFeatures} OpenType features`;
  for (const [tag, v] of tags) {
    if (!/^[A-Za-z0-9]{4}$/.test(tag)) return `OpenType feature tag "${tag}" must be 4 letters or digits (like "tnum")`;
    if (!Number.isInteger(v) || v < 0 || v > maxFeatureValue) return `OpenType feature ${tag} value must be 0–${maxFeatureValue}`;
  }
  return null;
}

/** The character properties a base style and a run share. */
function checkStyle(s: TextStyle): string | null {
  const { fontFamily: family, fontWeight: weight, fontSize: size, letterSpacing: spacing } = s;
  if (size !== undefined && !(Number.isFinite(size) && size > 0 && size <= MAX_FONT_SIZE)) return `fontSize must be between 0 and ${MAX_FONT_SIZE}`;
  if (weight !== undefined && !(Number.isInteger(weight) && weight >= 1 && weight <= maxFontWeight)) return `fontWeight must be between 1 and ${maxFontWeight}`;
  if (family !== undefined && (!family.trim() || utf8Length(family) > maxFontFamilyBytes)) return `fontFamily must be 1–${maxFontFamilyBytes} characters`;
  if (spacing !== undefined && !(Number.isFinite(lengthValue(spacing)) && Math.abs(lengthValue(spacing)) <= MAX_LETTER_SPACING)) {
    return isPercent(spacing)
      ? `letterSpacing must be between -${MAX_LETTER_SPACING}% and ${MAX_LETTER_SPACING}%`
      : `letterSpacing must be between -${MAX_LETTER_SPACING} and ${MAX_LETTER_SPACING} px`;
  }
  if (s.fills && s.fills.length > maxPaints) return `text run fills must be valid paints (at most ${maxPaints})`;
  if (s.link !== undefined && !isValidLink(s.link)) return `link must be an https:, http: or mailto: URL, or #<layer id> (at most ${MAX_LINK_BYTES} bytes)`;
  return checkFeatures(s.features);
}

/** Why the server would reject `t` (the first problem, worded like Rust's), or null. Runs are assumed normalized. */
export function validateText(t: TextData): string | null {
  const base = checkStyle({ fontFamily: t.fontFamily, fontWeight: t.fontWeight, fontSize: t.fontSize, letterSpacing: t.letterSpacing, features: t.features });
  if (base) return base;
  if (t.lineHeight !== undefined) {
    const v = lengthValue(t.lineHeight);
    if (!(Number.isFinite(v) && v > 0 && v <= MAX_TEXT_SPACING)) {
      return `lineHeight must be positive (at most ${MAX_TEXT_SPACING}${isPercent(t.lineHeight) ? "%" : " px"}), or Auto`;
    }
  }
  for (const k of ["paragraphSpacing", "paragraphIndent"] as const) {
    const v = t[k] ?? 0;
    if (!(Number.isFinite(v) && v >= 0 && v <= MAX_TEXT_SPACING)) return `${k} must be between 0 and ${MAX_TEXT_SPACING} px`;
  }
  if (t.maxLines !== undefined && !(Number.isInteger(t.maxLines) && t.maxLines >= 1 && t.maxLines <= MAX_LINES)) return `maxLines must be between 1 and ${MAX_LINES}`;
  if (t.characters.length > MAX_TEXT_LEN) return `text is longer than ${MAX_TEXT_LEN} characters`;
  const runs = t.runs ?? [];
  if (runs.length > MAX_TEXT_RUNS) return `at most ${MAX_TEXT_RUNS} style runs`;
  for (const r of runs) {
    const e = checkStyle(r.style);
    if (e) return e;
  }
  if ((t.paragraphs ?? []).some((p) => (p.indent ?? 0) > MAX_LIST_INDENT)) return `list indent is deeper than ${MAX_LIST_INDENT}`;
  return null;
}

// ---------------------------------------------------------------------------------------------
// Lists and case (rendering helpers shared with the canvas)

/** Indentation per list level, em of the layer's base size (Rust: `LIST_INDENT_EM`, generated). */
export const LIST_INDENT_EM = constants.listIndentEm;
/** Space between a list marker and the content, em (Rust: `LIST_GAP_EM`, generated). */
export const LIST_GAP_EM = constants.listGapEm;

// JSON imports infer a mixed array for each [value, glyph] pair.
const romanMarkers = constants.romanMarkers as [number, string][];
const bullets = constants.listBullets;

function roman(n: number): string {
  let s = "";
  for (const [value, glyph] of romanMarkers) {
    while (n >= value) {
      s += glyph;
      n -= value;
    }
  }
  return s;
}

function alpha(n: number): string {
  let s = "";
  while (n > 0) {
    n -= 1;
    s = String.fromCharCode(97 + (n % 26)) + s;
    n = Math.floor(n / 26);
  }
  return s;
}

/** List markers per paragraph (`undefined` outside lists): • – by level; 1. a. i. numbering. */
export function listMarkers(t: TextData): (string | undefined)[] {
  const n = paragraphCount(t);
  const counters = new Array<number>(MAX_LIST_INDENT + 1).fill(0);
  const out: (string | undefined)[] = [];
  for (let i = 0; i < n; i++) {
    const p = paragraph(t, i);
    if (!p.list) {
      counters.fill(0);
      out.push(undefined);
      continue;
    }
    const level = p.indent ?? 0;
    counters.fill(0, level + 1);
    // Glyphs Geist has, so every renderer (incl. the browser engine) draws the same.
    if (p.list === "bullet") out.push(bullets[level % bullets.length]);
    else {
      const k = ++counters[level]!;
      out.push(level % 3 === 0 ? `${k}.` : level % 3 === 1 ? `${alpha(k)}.` : `${roman(k)}.`);
    }
  }
  return out;
}
