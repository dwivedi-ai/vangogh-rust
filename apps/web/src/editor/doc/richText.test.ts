import type { ListKind, Paint, TextData, TextStyle } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import fixtures from "../../../../../crates/vangogh-schema/tests/fixtures/rich-text.json";
import {
  insertFragment,
  isBoundary,
  lineHeightPx,
  normalize,
  parseFragment,
  replace,
  resolve,
  runAt,
  setParagraphs,
  setRangeStyle,
  sliceText,
  spans,
} from "./richText";

type Op =
  | { op: "replace"; start: number; end: number; insert: string; style?: TextStyle }
  | { op: "style"; start: number; end: number; style: TextStyle }
  | { op: "list"; start: number; end: number; list: ListKind | null; indent?: number };

function apply(t: TextData, o: Op): TextData {
  switch (o.op) {
    case "replace":
      return replace(t, o.start, o.end, o.insert, o.style);
    case "style":
      return setRangeStyle(t, o.start, o.end, o.style);
    case "list":
      return setParagraphs(t, o.start, o.end, () => ({ list: o.list ?? undefined, indent: o.indent ?? 0 }));
  }
}

describe("rich text (shared fixtures with vangogh-schema)", () => {
  type Resolved = { at: number; letterSpacing: number; lineHeight: number | null };
  // setCharacters / clearFields cases run only in Rust: the server applies those edits, the web has no copy.
  const ops = new Set<string>(["replace", "style", "list"]);
  const cases = fixtures as unknown as { name: string; text: TextData; ops: Op[]; expect: TextData; resolved?: Resolved[] }[];
  for (const c of cases.filter((c) => c.ops.every((o) => ops.has(o.op)))) {
    it(c.name, () => {
      let t = c.text;
      for (const o of c.ops) t = apply(t, o);
      expect(t).toEqual(c.expect);
      // What the renderers see: the same px as Rust's resolvers, bit for bit.
      const got = (c.resolved ?? []).map(({ at }) => {
        const r = resolve(t, runAt(t, at));
        return { at, letterSpacing: r.letterSpacing, lineHeight: lineHeightPx(t, r.fontSize) ?? null };
      });
      expect(got).toEqual(c.resolved ?? []);
    });
  }
});

describe("rich text helpers", () => {
  const t = (characters: string): TextData => ({ characters, fontFamily: "Geist", fontWeight: 400, fontSize: 16, letterSpacing: 0, align: "left", resize: "autoWidth" });

  it("rejects ranges that split a surrogate pair or leave the text", () => {
    expect(isBoundary("a😀b", 2)).toBe(false);
    expect(isBoundary("a😀b", 3)).toBe(true);
    expect(() => replace(t("a😀b"), 2, 2, "x")).toThrow(/splits/);
    expect(() => setRangeStyle(t("ab"), 0, 5, { italic: true })).toThrow(/outside/);
  });

  it("is pure and normalizes overlapping runs (later wins)", () => {
    const base = t("abcdefgh");
    const before = JSON.stringify(base);
    const bold = { fontWeight: 700 };
    const out = normalize({ ...base, runs: [{ start: 0, end: 6, style: bold }, { start: 2, end: 4, style: { italic: true } }] });
    expect(out.runs).toEqual([
      { start: 0, end: 2, style: bold },
      { start: 2, end: 4, style: { italic: true } },
      { start: 4, end: 6, style: bold },
    ]);
    expect(JSON.stringify(base)).toBe(before);
    expect(spans(out).map((s) => [s.start, s.end])).toEqual([[0, 2], [2, 4], [4, 6], [6, 8]]);
  });
});

describe("rich copy and paste (P3.6a)", () => {
  const t = (characters: string, base: Partial<TextData> = {}): TextData => ({ characters, fontFamily: "Geist", fontWeight: 400, fontSize: 16, letterSpacing: 0, align: "left", resize: "autoWidth", ...base });
  const red: Paint[] = [{ type: "solid", color: { r: 1, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }];
  const black: Paint[] = [{ type: "solid", color: { r: 0, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }];

  it("copies complete styles, so a paste looks like the source", () => {
    const src = setRangeStyle(t("Hello world", { fontFamily: "Inter", fontSize: 20 }), 6, 11, { fontWeight: 700 });
    const f = sliceText(src, 4, 9, red);
    expect(f.characters).toBe("o wor");
    expect(f.paragraphs).toBeUndefined();
    expect(f.runs).toEqual([
      { start: 0, end: 2, style: { fontFamily: "Inter", fontWeight: 400, italic: false, fontSize: 20, letterSpacing: 0, fills: red } },
      { start: 2, end: 5, style: { fontFamily: "Inter", fontWeight: 700, italic: false, fontSize: 20, letterSpacing: 0, fills: red } },
    ]);
    // Into a Geist 16 text with black fills: the Inter 20 red look is kept as runs.
    const out = insertFragment(t("[]"), 1, 1, f, black);
    expect(out.characters).toBe("[o wor]");
    expect(out.runs).toEqual([
      { start: 1, end: 3, style: { fontFamily: "Inter", fontSize: 20, fills: red } },
      { start: 3, end: 6, style: { fontFamily: "Inter", fontWeight: 700, fontSize: 20, fills: red } },
    ]);
  });

  it("drops what equals the target's base style and layer fills", () => {
    const f = sliceText(setRangeStyle(t("ab"), 1, 2, { italic: true }), 0, 2, black);
    const out = insertFragment(t("xy"), 2, 2, f, black);
    expect(out.characters).toBe("xyab");
    expect(out.runs).toEqual([{ start: 3, end: 4, style: { italic: true } }]);
  });

  it("replaces the selection and keeps the target's runs around it", () => {
    const target = setRangeStyle(t("abcdef"), 0, 6, { fontWeight: 700 });
    const out = insertFragment(target, 2, 4, sliceText(t("XY"), 0, 2, black), black);
    expect(out.characters).toBe("abXYef");
    expect(out.runs).toEqual([
      { start: 0, end: 2, style: { fontWeight: 700 } },
      { start: 4, end: 6, style: { fontWeight: 700 } },
    ]);
  });

  it("carries lists: whole items keep them, part of an item doesn't start one", () => {
    let src = t("one\ntwo\nthree");
    src = setParagraphs(src, 0, 13, () => ({ list: "bullet" }));
    src = setParagraphs(src, 4, 7, (p) => ({ ...p, indent: 1 }));
    const whole = sliceText(src, 0, 7, black);
    expect(whole.paragraphs).toEqual([{ list: "bullet" }, { list: "bullet", indent: 1 }]);
    const pasted = insertFragment(t("x\n"), 2, 2, whole, black);
    expect(pasted.characters).toBe("x\none\ntwo");
    expect(pasted.paragraphs).toEqual([{}, { list: "bullet" }, { list: "bullet", indent: 1 }]);
    // "ne\ntw": the first line is part of an item, so pasting it mid-text leaves that paragraph alone.
    const part = sliceText(src, 1, 6, black);
    expect(part.paragraphs).toEqual([{}, { list: "bullet", indent: 1 }]);
    const mid = insertFragment(t("ab"), 1, 1, part, black);
    expect(mid.characters).toBe("ane\ntwb");
    expect(mid.paragraphs).toEqual([{}, { list: "bullet", indent: 1 }]);
    // A fragment without lists pasted into a list item: new lines continue the list (like typing).
    const listed = setParagraphs(t("a"), 0, 1, () => ({ list: "ordered" }));
    expect(insertFragment(listed, 1, 1, sliceText(t("b\nc"), 0, 3, black), black).paragraphs).toEqual([{ list: "ordered" }, { list: "ordered" }]);
  });

  it("reads back only well-formed fragments", () => {
    const f = sliceText(setParagraphs(t("a\nb"), 0, 3, () => ({ list: "bullet" })), 0, 3, black);
    expect(parseFragment(JSON.stringify(f))).toEqual(f);
    expect(parseFragment("")).toBeNull();
    expect(parseFragment("hello")).toBeNull();
    expect(parseFragment(JSON.stringify({ characters: "ab", runs: [{ start: 0, end: 5, style: {} }] }))).toBeNull();
    expect(parseFragment(JSON.stringify({ characters: "a\nb", runs: [], paragraphs: [{}] }))).toBeNull();
  });
});
