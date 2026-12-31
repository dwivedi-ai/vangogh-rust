# 09 — Text & Typography

Crate: `vangogh-text`. Text is one of the hardest parts of a design tool: shaping, fonts, rich
styling, editing, IME, and exact metric parity between canvas, export, and code.

## Text node model

```rust
pub struct TextData {
    pub characters: String,                         // UTF-8 source of truth
    pub runs: Vec<StyleRun>,                        // non-overlapping ranges (byte offsets) → TextStyleProps
    pub paragraphs: Vec<ParagraphProps>,            // list type/level, indent, spacing, alignment per paragraph
    pub resize: AutoWidth | AutoHeight | Fixed | Truncate { max_lines: Option<u32> },
    pub align_h: Left | Center | Right | Justified,
    pub align_v: Top | Middle | Bottom,
    pub vertical_trim: Standard | CapHeight,        // "leading trim"
    pub text_style_ref: Option<StyleId>,
}
pub struct TextStyleProps {
    family, style /* "Semibold Italic" */, weight, italic, size,
    line_height: Auto | Px(f32) | Percent(f32),
    letter_spacing: Px(f32) | Percent(f32),
    paragraph_spacing, paragraph_indent,
    case: Original | Upper | Lower | Title | SmallCaps | SmallCapsForced,
    decoration: None | Underline | Strikethrough  (+ style, thickness, offset, color, skip-ink),
    fills: Vec<Paint>,                              // per-range fills incl. gradients
    opentype: Map<Tag, u32>,                        // liga, calt, tnum, ss01…
    variable_axes: Map<Tag, f32>,                   // wght, wdth, opsz, slnt, custom
    link: Option<Url>,
    bound_variables: …,
}
```

## Shaping & layout

- **Primary:** Skia `textlayout` (SkParagraph) through `skia-safe`. It provides HarfBuzz shaping,
  ICU bidi, line breaking, script itemization, font fallback, decorations, placeholders, and
  ellipsis. It runs identically in WASM and natively.
- **Our layer on top:**
  - Figma-style line-height semantics (line height distributes evenly above and below glyphs,
    with first-line handling and vertical trim).
  - Paragraph spacing, list markers and indentation, and truncation by max lines.
  - Hit-testing APIs: point → caret index, range → selection rects, caret rect, word and line
    boundaries.
  - Layout cache keyed by `(text content version, style version, width constraint, font set version)`.
- **Alternative (tracked):** Parley + swash (pure Rust) if Skia's paragraph API blocks a needed
  feature or bundle size becomes critical.

## Fonts

| Source | Notes |
|--------|-------|
| Bundled defaults | Inter (variable) and a small fallback set (Noto Sans subsets, Noto Color Emoji) |
| Google Fonts | Catalog metadata bundled. Files fetched on demand, cached (Cache Storage / IndexedDB) |
| Local fonts | Local Font Access API on Chromium (permission prompt). Native desktop app reads system fonts |
| Team / uploaded fonts | Phase 6: uploaded to the org, served to members, licensing respected |
| Embedded in file | Optional for portability (licensing-dependent) |

- **Font registry** (`vangogh-text::FontRegistry`): family → styles → `(blob hash, face index,
  axes)`. Parsing happens in a worker (`ttf-parser` / `skrifa`) and faces are registered with
  Skia's font manager.
- **Fallback chain:** user font → document fallback list → Noto by script → emoji font.
- **Missing fonts:** render with a placeholder (fallback) and a warning badge. The "Missing fonts"
  dialog bulk-replaces with mapping. Original font names are preserved, so opening on a machine
  with the font restores rendering.
- **Font loading is async.** Text nodes re-layout when their fonts arrive (dirty by font set
  version). Export waits for fonts.

## Text editing

Text editing runs on the canvas, with a hidden DOM element for OS integration.

- A hidden, positioned `<textarea>` (or `contenteditable`) receives keyboard input, **IME
  composition** (CJK, Indic), dictation, emoji picker, autocorrect, and spellcheck. It mirrors
  the caret position so IME candidate windows appear in the right place.
- Edits are translated into **text ops** on the text node: replace range (with style
  inheritance from the left neighbor) and set style on range.
- Caret navigation: grapheme-aware arrows, word (Alt/Ctrl), line (Cmd/Home/End), paragraph,
  Shift-extend, double-click word, triple-click paragraph, drag selection, and auto-scroll.
- Rich formatting shortcuts (bold, italic, underline, size ±, alignment, lists `Cmd+Shift+7/8`).
- Paste: plain text by default. Rich paste from our own clipboard keeps runs.
- Typing coalesces into one undo step per word or pause.
- **Multiplayer:** in Phase 6 the whole `characters` + `runs` value is LWW per text node. Since
  concurrent editing of the *same* text node is rare in design tools, this is acceptable
  initially. Per-character CRDT text (e.g. Loro/Yjs-style text sequences) is a P2 upgrade path.

## Text and auto layout

- Auto width: no wrapping, and width hugs content.
- Auto height: fixed width with wrapping, and height hugs. In auto layout with Fill width, the
  width comes from the parent and the height hugs.
- Truncate: fixed size or max lines with an ellipsis.
- Baseline alignment exposes first and last baseline from layout to `vangogh-layout`.

## Typography panel features

Font family picker (search, preview in font, recents, document fonts first) · style/weight ·
variable axis sliders · size · line height (auto, px, %) · letter spacing (px, %) · paragraph
spacing and indent · horizontal/vertical alignment · resizing mode · decoration and case ·
list style · OpenType feature toggles (only those the font supports) · truncation · text style
apply/detach/create · variable bindings for numeric and string properties.

## Parity with code

- Letter spacing % ↔ CSS `em`. Line height % ↔ unitless or %.
- Vertical trim maps to CSS `text-box-trim` / `text-box-edge` where supported, otherwise to
  padding compensation in generated code.
- A conformance test set compares our line breaks against Chromium for common fonts (Latin,
  CJK, Arabic) and flags differences.
