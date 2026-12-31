import type { ListKind, ParagraphStyle, TextData, TextRun, TextStyle } from "@vangogh/engine";
import constants from "../../../../../packages/engine/contracts/constants.json";
import {
  MAX_FONT_SIZE, isValidLink, normalize, paragraph, paragraphStarts, resolve, sameValue, setParagraphs, setRangeStyle, spans, styleForInsert,
  type ResolvedStyle,
} from "./richText";

/*
 * Formatting actions of the in-place text editor (⌘B, ⌘I, ⌘U, ⇧⌘X, lists, Tab indent) and the
 * selection summary the Type panel shows while editing. Pure: model in, model out.
 */

interface Range {
  start: number;
  end: number;
}

/** Resolved styles of the characters in [start, end) (the insertion style when collapsed). */
export function stylesIn(t: TextData, r: Range): ResolvedStyle[] {
  if (r.start === r.end) return [resolve(t, styleForInsert(t, r.start))];
  return spans(t)
    .filter((s) => s.end > r.start && s.start < r.end && s.end > s.start)
    .map((s) => resolve(t, s.style));
}

/** A property's value across a selection, or "mixed". */
export function common<K extends keyof ResolvedStyle>(styles: ResolvedStyle[], k: K): ResolvedStyle[K] | "mixed" {
  const first = styles[0]?.[k];
  const key = (v: unknown) => JSON.stringify(v);
  return styles.every((s) => key(s[k]) === key(first)) ? (first as ResolvedStyle[K]) : "mixed";
}

const BOLD = 600;

/** ⌘B: bold unless everything is already bold, then regular. */
export function toggleBold(t: TextData, r: Range): TextStyle {
  const all = stylesIn(t, r).every((s) => s.fontWeight >= BOLD);
  return { fontWeight: all ? 400 : 700 };
}

export function toggleItalic(t: TextData, r: Range): TextStyle {
  return { italic: !stylesIn(t, r).every((s) => s.italic) };
}

export function toggleDecoration(t: TextData, r: Range, d: "underline" | "strikethrough"): TextStyle {
  return { decoration: stylesIn(t, r).every((s) => s.decoration === d) ? "none" : d };
}

/** Apply a style patch to a non-empty range. */
export function styleRange(t: TextData, r: Range, patch: TextStyle): TextData {
  return r.start === r.end ? t : setRangeStyle(t, r.start, r.end, patch);
}

/** Indexes of the paragraphs a range touches. */
export function paragraphsIn(t: TextData, r: Range): number[] {
  const starts = paragraphStarts(t.characters);
  let first = 0;
  let last = 0;
  starts.forEach((s, i) => {
    if (s <= r.start) first = i;
    if (r.end > r.start ? s < r.end : s <= r.start) last = i;
  });
  return Array.from({ length: Math.max(0, last - first) + 1 }, (_, i) => first + i);
}

/** ⇧⌘8 / ⇧⌘7: make the touched paragraphs a list of `kind`, or plain if they all are already. */
export function toggleList(t: TextData, r: Range, kind: ListKind): TextData {
  const all = paragraphsIn(t, r).every((i) => paragraph(t, i).list === kind);
  return setParagraphs(t, r.start, r.end, (p) => (all ? {} : { list: kind, indent: p.indent }));
}

/** Tab / ⇧Tab in a list: one level in or out (out of level 0 leaves the list). */
export function indentList(t: TextData, r: Range, delta: 1 | -1): TextData {
  return setParagraphs(t, r.start, r.end, (p) => {
    if (!p.list) return p;
    const indent = (p.indent ?? 0) + delta;
    return indent < 0 ? {} : { list: p.list, indent: Math.min(indent, 8) };
  });
}

/** Whether every touched paragraph is a list item. */
export function inList(t: TextData, r: Range): boolean {
  return paragraphsIn(t, r).every((i) => !!paragraph(t, i).list);
}

/** The paragraph containing `i` and its [start, end) (end excludes the newline). */
export function paragraphAt(t: TextData, i: number): { index: number; start: number; end: number } {
  const starts = paragraphStarts(t.characters);
  let index = 0;
  starts.forEach((s, k) => {
    if (s <= i) index = k;
  });
  const start = starts[index]!;
  const end = index + 1 < starts.length ? starts[index + 1]! - 1 : t.characters.length;
  return { index, start, end };
}

/** A font size ⇧⌘> / ⇧⌘< may produce. */
export const clampFontSize = (v: number) => Math.min(MAX_FONT_SIZE, Math.max(1, v));

/** ⇧⌘> / ⇧⌘<: every size in the range one step up or down (mixed sizes keep their differences). */
export function adjustSize(t: TextData, r: Range, delta: number): TextData {
  let out = t;
  for (const s of spans(t)) {
    const a = Math.max(s.start, r.start);
    const b = Math.min(s.end, r.end);
    if (a >= b) continue;
    const size = clampFontSize(resolve(t, s.style).fontSize + delta);
    out = setRangeStyle(out, a, b, { fontSize: size });
  }
  return out;
}

/**
 * A link as typed (⌘K): "" removes the link; full https:/http:/mailto: URLs (scheme lowercased)
 * and `#<layer id>` stay; an email becomes mailto:, anything else https://. `null` when it can't
 * be a link the server accepts (spaces, other schemes, over 2048 UTF-8 bytes).
 */
export function normalizeLink(input: string): string | null {
  const v = input.trim();
  if (!v) return "";
  if (/\s/.test(v)) return null;
  const scheme = constants.linkPrefixes.find((prefix) => v.slice(0, prefix.length).toLowerCase() === prefix);
  let url: string;
  if (scheme) url = scheme + v.slice(scheme.length);
  else if (v.startsWith("#")) url = v;
  else if (/^[^@/]+@[^@/]+\.[^@/]+$/.test(v)) url = `mailto:${v}`;
  else if (/^[a-z][a-z0-9+.-]*:/i.test(v)) return null; // other schemes (javascript:, data:…) aren't allowed
  else url = `https://${v}`;
  return isValidLink(url) ? url : null;
}

/** The content of a text; every other field is a layer-wide base setting. */
const CONTENT = ["characters", "runs", "paragraphs"];

/** What an editing session commits: the text it should produce, and the `text.setContent` args. */
export interface TextCommit {
  text: TextData;
  args: { text: TextData } | { characters: string; runs: TextRun[]; paragraphs: ParagraphStyle[] };
}

/**
 * What an in-place editing session commits: only its own changes, on top of the layer's latest
 * text — the content if it changed, and each base field that changed since `start` — so concurrent
 * AI or remote edits to anything else survive. A session that only changed the content (typing,
 * range styles, lists) sends just the content, which the server applies over its own current base
 * fields, so even an edit still on its way here isn't reverted. `null` when nothing would change.
 */
export function sessionCommit(start: TextData, model: TextData, latest: TextData): TextCommit | null {
  const from = start as Record<string, unknown>;
  const to = model as Record<string, unknown>;
  const out: Record<string, unknown> = { ...latest };
  const changed = (k: string) => !sameValue(from[k], to[k]);
  const take = (k: string) => {
    if (to[k] === undefined) delete out[k];
    else out[k] = to[k];
  };
  if (CONTENT.some(changed)) CONTENT.forEach(take);
  const base = [...new Set([...Object.keys(from), ...Object.keys(to)])].filter((k) => !CONTENT.includes(k) && changed(k));
  base.forEach(take);
  const text = normalize(out as unknown as TextData);
  if (sameValue(text, latest)) return null;
  const args = base.length ? { text } : { characters: text.characters, runs: text.runs ?? [], paragraphs: text.paragraphs ?? [] };
  return { text, args };
}

/**
 * The name a text layer gets from its content (mirror of the server's `text_layer_name`): its
 * first line, trimmed, at most 40 characters; "Text" when that is empty. Layers whose name is
 * still this follow their content.
 */
export function textLayerName(characters: string): string {
  // The first line: up to a paragraph break or a line separator (⇧Enter), like Rust's.
  const first = (characters.split(/[\n\u2028]/)[0] ?? "").replace(/\r$/, "").trim();
  return first ? Array.from(first).slice(0, 40).join("") : "Text";
}

/* ---------- Relative edits of Mixed character values (Figma: ↑/↓, scrub, `+N` on "Mixed") ---------- */

/** A character property the Type panel edits relatively: its number, and the patch setting a new one. */
export interface CharNumber {
  read: (r: ResolvedStyle) => number;
  /** The override for value `v`, given the span's current resolved style (keeps e.g. the unit). */
  patch: (r: ResolvedStyle, v: number) => TextStyle;
}

/**
 * `t` with the property changed by `f` from each span's own value in `[start, end)` (UTF-16):
 * a 12 px and a 20 px word nudged by +1 become 13 and 21. Pure.
 */
export function mapRangeStyle(t: TextData, r: Range, prop: CharNumber, f: (v: number) => number): TextData {
  let out = t;
  for (const s of spans(t)) {
    const a = Math.max(s.start, r.start);
    const b = Math.min(s.end, r.end);
    if (a >= b) continue;
    const rs = resolve(t, s.style);
    out = setRangeStyle(out, a, b, prop.patch(rs, f(prop.read(rs))));
  }
  return out;
}

/**
 * The commands that change a whole text layer's property by `f` from each character's own value,
 * on the server's copy (concurrent edits elsewhere in the text survive): `text.setStyle` sets the
 * layer's base (which drops the runs' overrides of that property), then `text.setRangeStyle`
 * puts each overriding run back at its own new value. Run them in one undo group.
 */
export function relativeTextCommands(
  id: string,
  t: TextData,
  key: "fontSize" | "letterSpacing",
  prop: CharNumber,
  f: (v: number) => number,
): { command: string; args: Record<string, unknown> }[] {
  const base = resolve(t, undefined);
  const out: { command: string; args: Record<string, unknown> }[] = [
    { command: "text.setStyle", args: { ids: [id], ...prop.patch(base, f(prop.read(base))) } },
  ];
  for (const s of spans(t)) {
    if (!s.style || s.style[key] === undefined) continue;
    const rs = resolve(t, s.style);
    out.push({ command: "text.setRangeStyle", args: { id, start: s.start, end: s.end, ...prop.patch(rs, f(prop.read(rs))) } });
  }
  return out;
}
