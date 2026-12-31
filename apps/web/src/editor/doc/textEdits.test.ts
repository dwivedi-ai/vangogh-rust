import type { TextData } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import nameCases from "../../../../../crates/vangogh-commands/tests/fixtures/text-layer-name.json";
import validateCases from "../../../../../crates/vangogh-schema/tests/fixtures/text-validate.json";
import { isValidLink, lengthValue, percent, resolve, runAt, setRangeStyle, spans, validateText, withLengthValue } from "./richText";
import {
  adjustSize, clampFontSize, normalizeLink, common, indentList, inList, paragraphAt, paragraphsIn, sessionCommit, stylesIn, toggleBold, toggleDecoration, toggleItalic, toggleList, textLayerName,
  mapRangeStyle, relativeTextCommands, type CharNumber,
} from "./textEdits";

const t = (characters: string): TextData => ({ characters, fontFamily: "Geist", fontWeight: 400, fontSize: 16, letterSpacing: 0, align: "left", resize: "autoWidth" });

describe("text editing actions", () => {
  it("toggles bold, italic and decorations like a word processor", () => {
    const d = setRangeStyle(t("Hello world"), 0, 5, { fontWeight: 700 });
    expect(toggleBold(d, { start: 0, end: 5 })).toEqual({ fontWeight: 400 });
    expect(toggleBold(d, { start: 0, end: 8 })).toEqual({ fontWeight: 700 }); // partly bold → bold
    expect(toggleBold(d, { start: 3, end: 3 })).toEqual({ fontWeight: 400 }); // the caret's typing style
    expect(toggleItalic(d, { start: 0, end: 2 })).toEqual({ italic: true });
    expect(toggleDecoration(setRangeStyle(d, 0, 2, { decoration: "underline" }), { start: 0, end: 2 }, "underline")).toEqual({ decoration: "none" });
  });

  it("summarizes a selection's styles (mixed when they differ)", () => {
    const d = setRangeStyle(t("Hello world"), 0, 5, { fontSize: 24 });
    expect(common(stylesIn(d, { start: 0, end: 5 }), "fontSize")).toBe(24);
    expect(common(stylesIn(d, { start: 0, end: 8 }), "fontSize")).toBe("mixed");
    expect(common(stylesIn(d, { start: 8, end: 8 }), "fontSize")).toBe(16);
  });

  it("makes lists and indents them", () => {
    let d = t("a\nb\nc");
    expect(paragraphsIn(d, { start: 0, end: 3 })).toEqual([0, 1]);
    expect(paragraphsIn(d, { start: 2, end: 2 })).toEqual([1]);
    d = toggleList(d, { start: 0, end: 5 }, "bullet");
    expect(inList(d, { start: 0, end: 5 })).toBe(true);
    d = indentList(d, { start: 2, end: 2 }, 1);
    expect(d.paragraphs?.[1]).toEqual({ list: "bullet", indent: 1 });
    d = indentList(d, { start: 0, end: 0 }, -1);
    expect(d.paragraphs?.[0]).toEqual({});
    d = toggleList(d, { start: 2, end: 5 }, "bullet");
    expect(d.paragraphs).toBeUndefined();
    expect(paragraphAt(t("ab\ncd"), 4)).toEqual({ index: 1, start: 3, end: 5 });
  });

  it("steps sizes keeping mixed sizes apart", () => {
    const d = adjustSize(setRangeStyle(t("abcd"), 0, 2, { fontSize: 30 }), { start: 0, end: 4 }, 1);
    expect(d.runs).toEqual([
      { start: 0, end: 2, style: { fontSize: 31 } },
      { start: 2, end: 4, style: { fontSize: 17 } },
    ]);
  });

  it("normalizes typed links", () => {
    expect(normalizeLink(" vangogh.design/docs ")).toBe("https://vangogh.design/docs");
    expect(normalizeLink("http://x.dev")).toBe("http://x.dev");
    expect(normalizeLink("hi@vangogh.design")).toBe("mailto:hi@vangogh.design");
    expect(normalizeLink("#12:4")).toBe("#12:4");
    expect(normalizeLink("")).toBe("");
    expect(normalizeLink("javascript:alert(1)")).toBeNull();
    expect(normalizeLink("two words")).toBeNull();
  });

  it("only makes links the server accepts (H1 W2)", () => {
    // Rust's scheme check is case-sensitive: the scheme is lowercased, the rest kept.
    expect(normalizeLink("HTTPS://vanGogh.design/A")).toBe("https://vanGogh.design/A");
    expect(normalizeLink("MailTo:hi@vangogh.design")).toBe("mailto:hi@vangogh.design");
    // At most 2048 UTF-8 bytes, counted after normalizing (é is 2 bytes).
    expect(normalizeLink(`https://x.dev/${"a".repeat(2048 - 14)}`)).not.toBeNull();
    expect(normalizeLink(`https://x.dev/${"a".repeat(2049 - 14)}`)).toBeNull();
    expect(normalizeLink(`x.dev/${"é".repeat(1100)}`)).toBeNull();
    for (const l of ["HTTPS://a.b", "x.dev", "hi@x.dev", "#1:2"]) expect(isValidLink(normalizeLink(l)!)).toBe(true);
  });

  it("keeps stepped font sizes inside the server's limits", () => {
    const d = setRangeStyle(t("ab"), 0, 1, { fontSize: 4096 });
    expect(adjustSize(d, { start: 0, end: 2 }, 1).runs).toEqual([{ start: 0, end: 1, style: { fontSize: 4096 } }, { start: 1, end: 2, style: { fontSize: 17 } }]);
    expect(clampFontSize(0)).toBe(1);
  });
});

describe("validateText (shared with TextData::validate)", () => {
  // The same cases as crates/vangogh-schema/tests/integration/text_validate.rs (H1.MIRR); `error` is part of the message.
  for (const c of validateCases as { name: string; text: TextData; error: string | null }[]) {
    it(c.name, () => {
      const problem = validateText(c.text);
      if (c.error === null) expect(problem).toBeNull();
      else expect(problem).toContain(c.error);
    });
  }
});


describe("sessionCommit: an editing session commits only its own changes (H1 W1)", () => {
  const start = setRangeStyle(t("Hello world"), 0, 5, { fontWeight: 700 });

  it("commits nothing when the session changed nothing, even if the layer changed meanwhile", () => {
    expect(sessionCommit(start, start, start)).toBeNull();
    // An AI run restyled the layer while the editor was open: closing it must not revert that.
    const remote = { ...start, align: "center" as const, fontSize: 24 };
    expect(sessionCommit(start, start, remote)).toBeNull();
  });

  it("sends only the content when that is all the session changed (the server keeps its base fields)", () => {
    const remote = { ...start, align: "center" as const };
    const typed = { ...start, characters: "Hello world!" };
    const c = sessionCommit(start, typed, remote)!;
    expect(c.text).toEqual({ ...remote, characters: "Hello world!" });
    expect(c.args).toEqual({ characters: "Hello world!", runs: start.runs, paragraphs: [] });
  });

  it("applies only the base fields the session changed", () => {
    const remote = { ...start, letterSpacing: 2 };
    const model = { ...start, align: "right" as const, lineHeight: 30 };
    const c = sessionCommit(start, model, remote)!;
    expect(c.text).toEqual({ ...remote, align: "right", lineHeight: 30 });
    expect(c.args).toEqual({ text: c.text });
    // Clearing an optional field (Auto line height) is a change too.
    const tall = { ...start, lineHeight: 30 };
    expect(sessionCommit(tall, { ...start }, { ...tall, letterSpacing: 2 })!.text).toEqual({ ...start, letterSpacing: 2 });
  });

  it("drops runs the new base makes redundant", () => {
    // The session typed; meanwhile the whole layer became bold, so the run overrides nothing.
    const remote = { ...start, fontWeight: 700 };
    const { text } = sessionCommit(start, { ...start, characters: "Hello world." }, remote)!;
    expect(text.runs).toBeUndefined();
    expect(text.fontWeight).toBe(700);
  });
});

describe("textLayerName (shared with text_layer_name)", () => {
  // The same cases as crates/vangogh-commands/src/tests/shared.rs (H1.MIRR).
  for (const c of nameCases) {
    it(c.name, () => expect(textLayerName(c.characters)).toBe(c.expect));
  }
});


describe("relative edits of Mixed character values (UF2.7b)", () => {
  const base: TextData = { characters: "small BIG", fontFamily: "Geist", fontWeight: 400, fontSize: 12, letterSpacing: 0, align: "left", resize: "autoWidth" };
  const SIZE: CharNumber = { read: (r) => r.fontSize, patch: (_r, v) => ({ fontSize: v }) };
  const SPACING: CharNumber = { read: (r) => lengthValue(r.letterSpacingLength), patch: (r, v) => ({ letterSpacing: withLengthValue(r.letterSpacingLength, v) }) };
  const t = setRangeStyle(setRangeStyle(base, 6, 9, { fontSize: 20, letterSpacing: percent(2) }), 0, 5, { letterSpacing: 1 });

  it("changes each span from its own value, keeping units", () => {
    const up = mapRangeStyle(t, { start: 0, end: 9 }, SIZE, (v) => v + 1);
    expect(spans(up).map((s) => resolve(up, s.style).fontSize)).toEqual([13, 13, 21]);
    const wider = mapRangeStyle(t, { start: 0, end: 9 }, SPACING, (v) => v + 1);
    expect(spans(wider).map((s) => resolve(wider, s.style).letterSpacingLength)).toEqual([2, 1, percent(3)]);
    // Only inside the range.
    const part = mapRangeStyle(t, { start: 6, end: 9 }, SIZE, (v) => v * 2);
    expect([resolve(part, runAt(part, 0)).fontSize, resolve(part, runAt(part, 7)).fontSize]).toEqual([12, 40]);
  });

  it("sends the layer's base, then each overriding run, as server commands", () => {
    expect(relativeTextCommands("1:2", t, "fontSize", SIZE, (v) => v + 1)).toEqual([
      { command: "text.setStyle", args: { ids: ["1:2"], fontSize: 13 } },
      { command: "text.setRangeStyle", args: { id: "1:2", start: 6, end: 9, fontSize: 21 } },
    ]);
    expect(relativeTextCommands("1:2", t, "letterSpacing", SPACING, (v) => v + 1)).toEqual([
      { command: "text.setStyle", args: { ids: ["1:2"], letterSpacing: 1 } },
      { command: "text.setRangeStyle", args: { id: "1:2", start: 0, end: 5, letterSpacing: 2 } },
      { command: "text.setRangeStyle", args: { id: "1:2", start: 6, end: 9, letterSpacing: percent(3) } },
    ]);
  });
});
