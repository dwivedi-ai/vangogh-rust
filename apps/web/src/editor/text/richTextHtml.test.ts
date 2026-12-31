import type { Paint, TextData } from "@vangogh/engine";
import { describe, expect, it } from "vitest";
import { cssText } from "../export";
import { setParagraphs, setRangeStyle } from "../doc/richText";
import { domToOffset, offsetToDom } from "../canvas/textDom";
import { clampLines, elsToHtml, lineBox, textEls, type El } from "./richTextHtml";

const solid = (r: number, g: number, b: number): Paint => ({ type: "solid", color: { r, g, b, a: 1 }, opacity: 1, visible: true });
const t = (characters: string, extra: Partial<TextData> = {}): TextData => ({ characters, fontFamily: "Inter", fontWeight: 600, fontSize: 20, letterSpacing: 0.5, align: "center", resize: "autoWidth", ...extra });

const spansOf = (el: El): El[] => (el.children ?? []).flatMap((c) => (typeof c === "string" ? [] : c.attrs?.["data-s"] !== undefined ? [c] : spansOf(c)));
const paragraphsOf = (el: El): El[] => (el.children ?? []).flatMap((c) => (typeof c === "string" ? [] : c.attrs?.["data-p"] !== undefined ? [c] : paragraphsOf(c)));

describe("rich text rendering", () => {
  it("maps the layer's typography to the box, with whole-pixel Auto line boxes", () => {
    const root = textEls(t("Hi"), [solid(1, 0, 0)], { w: 50, h: 24 });
    expect(root.style).toMatchObject({ fontSize: 20, fontWeight: 600, letterSpacing: "0.5px", textAlign: "center", color: "rgb(255 0 0)", whiteSpace: "pre", width: "max-content", lineHeight: "24px" });
    expect(root.style!.fontFamily).toBe('"Inter", "Geist", system-ui, sans-serif');
    expect(lineBox(t("x", { fontSize: 16 }), 16)).toBe(19); // round(19.2), like SkParagraph and Figma
    const fixed = textEls(t("Hi", { resize: "fixed", lineHeight: 30 }), [], { w: 120, h: 60 });
    expect(fixed.style).toMatchObject({ whiteSpace: "pre-wrap", width: 120, minHeight: 60, lineHeight: "30px", color: "transparent" });
  });

  it("resolves % line height and letter spacing per run's size, px line height once (UF2.8)", () => {
    const pct = { value: 150, unit: "percent" } as const;
    expect(lineBox(t("x", { fontSize: 15, lineHeight: pct }), 15)).toBe(22.5); // a set line height is exact, like the browser and Skia
    expect(lineBox(t("x", { fontSize: 15, lineHeight: 30.6 }), 15)).toBe(30.6);
    let d = t("Hello world", { lineHeight: pct, letterSpacing: { value: -2, unit: "percent" } });
    const root = textEls(d, [], { w: 0, h: 0 });
    expect(root.style).toMatchObject({ lineHeight: "30px", letterSpacing: "-0.4px" });
    // A bigger run gets its own line box and spacing (CSS would inherit the parent's px).
    d = setRangeStyle(d, 6, 11, { fontSize: 40 });
    const big = spansOf(textEls(d, [], { w: 0, h: 0 }))[1]!;
    expect(big.style).toMatchObject({ fontSize: 40, lineHeight: "60px", letterSpacing: "-0.8px" });
    // Px line height: one height for every run (no per-run line box).
    const px = spansOf(textEls({ ...d, lineHeight: 24 }, [], { w: 0, h: 0 }))[1]!;
    expect(px.style!.lineHeight).toBeUndefined();
  });

  it("splits runs into spans that carry their offsets and overrides", () => {
    let d = setRangeStyle(t("Hello world"), 6, 11, { fontWeight: 800, fontSize: 30, decoration: "underline", fills: [solid(0, 0, 1)] });
    d = setRangeStyle(d, 0, 1, { case: "upper", features: { tnum: 1 } });
    const spans = spansOf(textEls(d, [solid(0, 0, 0)], { w: 0, h: 0 }));
    expect(spans.map((s) => [s.attrs!["data-s"], s.children![0]])).toEqual([["0", "H"], ["1", "ello "], ["6", "world"]]);
    expect(spans[2]!.style).toMatchObject({ fontWeight: 800, fontSize: 30, lineHeight: "36px", textDecorationLine: "underline", color: "rgb(0 0 255)" });
    expect(spans[0]!.style).toMatchObject({ textTransform: "uppercase", fontFeatureSettings: '"tnum" 1' });
    expect(spans[1]!.style).toBeUndefined();
  });

  it("draws decoration style, offset, thickness, variable axes and vertical trim (CAT.4, CAT.5, P3.6d)", () => {
    let d = t("Hello world", { decoration: "underline", decorationStyle: "wavy", decorationThickness: { value: 10, unit: "percent" }, fontSize: 20 });
    d = setRangeStyle(d, 6, 11, { decorationOffset: 4, variations: { wdth: 80 } });
    const root = textEls({ ...d, variations: { opsz: 14 }, verticalTrim: "capHeight" }, [], { w: 0, h: 0 });
    expect(root.style).toMatchObject({ fontVariationSettings: '"opsz" 14', textBox: "trim-both cap alphabetic" });
    // Like the canvas, the optical size changes only when the design sets it.
    expect(textEls(t("Hi"), [], { w: 0, h: 0 }).style).toMatchObject({ fontOpticalSizing: "none" });
    const spans = spansOf(root);
    // Every span carries its decoration (CSS decorations can't be switched off in descendants).
    expect(spans[0]!.style).toEqual({ textDecorationLine: "underline", textDecorationStyle: "wavy", textDecorationThickness: "2px" });
    expect(spans[1]!.style).toMatchObject({ textUnderlineOffset: "4px", textDecorationThickness: "2px", fontVariationSettings: '"opsz" 14, "wdth" 80' });
  });

  it("draws lists with markers, spacing and empty paragraphs", () => {
    let d = t("Intro\nMilk\n\nEggs", { paragraphSpacing: 8, fontSize: 16 });
    d = setParagraphs(d, 6, 16, () => ({ list: "ordered" }));
    const paras = paragraphsOf(textEls(d, [], { w: 0, h: 0 }));
    expect(paras).toHaveLength(4);
    expect(paras[0]!.style).toMatchObject({ marginBottom: 8 });
    expect(paras[3]!.style!.marginBottom).toBeUndefined();
    expect(paras[1]!.style).toMatchObject({ paddingLeft: 24, position: "relative" });
    const marker = paras[1]!.children![0] as El;
    expect(marker.attrs).toMatchObject({ "data-marker": "", contenteditable: "false" });
    expect(marker.children).toEqual(["1."]);
    expect(marker.style).toMatchObject({ width: 16, textAlign: "right" });
    // The empty list item is a line of its own (a <br>), numbered too.
    expect(((paras[2]!.children![1] as El).children![0] as El).tag).toBe("br");
    expect((paras[3]!.children![0] as El).children).toEqual(["3."]);
  });

  it("clamps truncated text and aligns fixed boxes vertically", () => {
    expect(clampLines(t("a", { truncate: true, maxLines: 2 }), { h: 0 })).toBe(2);
    expect(clampLines(t("a", { truncate: true, resize: "fixed", fontSize: 10 }), { h: 40 })).toBe(3);
    expect(clampLines(t("a", { resize: "fixed" }), { h: 40 })).toBeUndefined();
    const root = textEls(t("a", { truncate: true, maxLines: 2, resize: "fixed", alignV: "middle" }), [], { w: 100, h: 80 });
    expect(root.style).toMatchObject({ display: "flex", justifyContent: "center", height: 80 });
    expect((root.children![0] as El).style).toMatchObject({ WebkitLineClamp: "2", overflow: "hidden" });
  });

  it("truncates like Rust: the box height and paragraph spacing limit maxLines; markers keep their case (H1 W19)", () => {
    // Rust's case (text.rs `truncates_by_max_lines_and_box_height`): a 45 px box holds 2 lines of 19 px.
    const words = t("one two three four five six seven eight nine ten", { fontSize: 16, truncate: true, resize: "fixed" });
    expect(clampLines({ ...words, maxLines: 10 }, { h: 45 })).toBe(2); // was 10 (5 drawn)
    expect(clampLines(words, { h: 45 })).toBe(2);
    expect(clampLines({ ...words, maxLines: 1 }, { h: 45 })).toBe(1);
    // Paragraph spacing pushes the next paragraph's line down: 19 + 8 + 19 = 46 > 45.5.
    expect(clampLines(t("one\ntwo\nthree", { fontSize: 16, truncate: true, resize: "fixed", paragraphSpacing: 8 }), { h: 45 })).toBe(1);
    expect(clampLines(t("one\ntwo\nthree", { fontSize: 16, truncate: true, resize: "fixed" }), { h: 45 })).toBe(2);
    // At least one line, as Rust shows the first paragraph's first line.
    expect(clampLines(words, { h: 5 })).toBe(1);
    // The lines the canvas draws, when the engine says: wrapped lines and letters that fit count.
    expect(clampLines(words, { h: 45 }, 3)).toBe(3);
    expect(clampLines({ ...words, resize: "autoHeight", maxLines: 2 }, { h: 45 }, 3)).toBe(2);
    expect(clampLines(words, { h: 5 }, 0)).toBe(1);
    expect((textEls(words, [], { w: 60, h: 45 }, { lines: 3 }).children![0] as El).style).toMatchObject({ WebkitLineClamp: "3" });
    expect((textEls(words, [], { w: 60, h: 45 }).children![0] as El).style).toMatchObject({ maxHeight: 45.5 });
    // Base case "upper": Chrome would show "A." / "I."; Rust draws the marker as is.
    let d = t("Milk\nEggs", { case: "upper" });
    d = setParagraphs(d, 0, 9, () => ({ list: "ordered" }));
    const marker = paragraphsOf(textEls(d, [], { w: 0, h: 0 }))[0]!.children![0] as El;
    expect(marker.style).toMatchObject({ textTransform: "none", fontVariantCaps: "normal" });
  });

  it("keeps spaces as typed in an export only where the text needs it", () => {
    // A kept space at the end of a wrapped line stays there, and a cut line's "…" follows it
    // (Chrome: "eleven …"; the canvas: "eleven…"). The editor keeps them all, for the caret.
    const cut = t("one two three\nfour", { truncate: true, resize: "fixed" });
    expect(textEls(cut, [], { w: 60, h: 45 }, {}).style?.whiteSpace).toBeUndefined();
    expect(textEls(cut, [], { w: 60, h: 45 }).style?.whiteSpace).toBe("pre-wrap");
    for (const kept of ["one  two", "\tone", " one", "one \ntwo", "one\u2028 two"]) {
      expect(textEls(t(kept, { resize: "fixed" }), [], { w: 60, h: 45 }, {}).style?.whiteSpace, JSON.stringify(kept)).toBe("pre-wrap");
    }
    expect(textEls(t("one two", { resize: "autoWidth" }), [], { w: 0, h: 0 }, {}).style?.whiteSpace).toBe("pre");
  });

  it("exports XHTML without the editor's attributes", () => {
    const d = setParagraphs(t("a < b\nc"), 0, 0, () => ({ list: "bullet" }));
    const html = elsToHtml(textEls(d, [], { w: 0, h: 0 }), cssText);
    expect(html.startsWith('<div xmlns="http://www.w3.org/1999/xhtml" class="rich-text" style="')).toBe(true);
    expect(html).toContain("a &lt; b");
    expect(html).toContain("line-height:24px");
    expect(html).not.toContain("data-s");
    expect(html).not.toContain("contenteditable");
  });
});

describe("editor DOM mapping", () => {
  function mount(d: TextData) {
    const root = document.createElement("div");
    root.innerHTML = (textEls(d, [], { w: 0, h: 0 }).children ?? []).map((c) => elsToHtml(c, cssText, { root: false, keepData: true })).join("");
    document.body.append(root);
    return root;
  }

  it("draws a line separator (U+2028, ⇧Enter) as a counted <br>, with a filler after a trailing one (UF1.9)", () => {
    const d = setRangeStyle(t("ab\u2028cd\nef\u2028"), 0, 2, { fontWeight: 800 });
    const paras = paragraphsOf(textEls(d, [], { w: 0, h: 0 }));
    expect(paras).toHaveLength(2);
    expect(spansOf(paras[0]!)[1]!.children).toEqual([{ tag: "br", attrs: { "data-ls": "" } }, "cd"]);
    expect(spansOf(paras[1]!)[0]!.children).toEqual(["ef", { tag: "br", attrs: { "data-ls": "" } }, { tag: "br", attrs: { "data-fill": "" } }]);
    const root = mount(d);
    for (let i = 0; i <= d.characters.length; i++) {
      const p = offsetToDom(root, i);
      expect(domToOffset(root, p.node, p.offset), `offset ${i}`).toBe(i);
    }
    root.remove();
  });

  it("maps offsets to DOM positions and back across runs, paragraphs and markers", () => {
    let d = setRangeStyle(t("Hello world\n\nList"), 6, 11, { fontWeight: 800 });
    d = setParagraphs(d, 13, 17, () => ({ list: "bullet" }));
    const root = mount(d);
    for (let i = 0; i <= d.characters.length; i++) {
      const p = offsetToDom(root, i);
      expect(domToOffset(root, p.node, p.offset)).toBe(i);
    }
    // Element positions: the start of a paragraph and the empty paragraph's <br> span.
    const paras = root.querySelectorAll("[data-p]");
    expect(domToOffset(root, paras[2]!, 0)).toBe(13);
    expect(domToOffset(root, paras[1]!, 1)).toBe(12);
    expect(domToOffset(root, root, 0)).toBe(0);
    expect(domToOffset(root, root, root.childNodes.length)).toBe(d.characters.length);
    root.remove();
  });

  it("handles surrogate pairs as single characters", () => {
    const d = setRangeStyle(t("a😀b"), 1, 3, { italic: true });
    const root = mount(d);
    const p = offsetToDom(root, 3);
    expect(domToOffset(root, p.node, p.offset)).toBe(3);
    root.remove();
  });
});
