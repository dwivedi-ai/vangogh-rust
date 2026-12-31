# vangogh-codegen

Design → **UI IR** → code ([docs/12 F14](../../docs/old-docs/12-ai-native-foundations.md)). Depends on `vangogh-schema`, `vangogh-geometry`,
`vangogh-layout`, `vangogh-doc` (the layout pass's mapping) and `vangogh-tokens` (token names);
deterministic, no I/O.

```text
vangogh_schema::Document ──lower()──▶ IrDocument ──emit()──▶ HTML+CSS · Tailwind · React · SwiftUI · Compose · IR JSON
                         ▲
                    Provider: how layers are laid out and how text measures
     (the design system — variables, semantics, components, direction — comes from the document)
```

## API

```rust
use vangogh_codegen::{generate, generate_with, lower, emit, emit_files, Options, Target, DocProvider};

let code: String = generate(&doc, node_id, Target::React, &Options::default())?;   // lower + emit, no provider
let code = generate_with(&doc, node_id, Target::SwiftUi, &opts, &provider)?;      // with a Provider
let ir = lower(&doc, node_id, &provider)?;          // IrDocument (serde + ts-rs)
let text = emit(&ir, Target::Tailwind, &opts);      // one string (multi-file targets get `// file:` headers)
let files = emit_files(&ir, Target::React, &opts);  // Vec<GeneratedFile { path, contents }>: Login.tsx + Login.module.css
let target: Target = "compose".parse()?;            // html (alias css) | tailwind | react | swiftui | compose | ir
```

- **Roots:** any scene node (a screen, a frame, a single layer). The root is placed at (0, 0) and
  its canvas rotation is dropped. Pages and the document root are `CodegenError::NotRenderable`;
  unknown ids `NodeNotFound`; trees deeper than `MAX_DEPTH` (128) `TooDeep`.
- **Hidden layers** are skipped (a hidden root is still lowered).
- **`Options`** (serde, camelCase, all defaulted): `componentName`, `nodeIds` (web
  `data-node-id` attributes for inspector ↔ code mapping), `pinTextSize` (give hugging text its
  designed size, Figma Dev Mode style), `assetBase` (image URL prefix, default `assets/`),
  `composeTheme` (default `VanGoghTheme`).

### The design system (read from the document)

- **Tokens**: a property bound to a variable (`boundVariables`, or through a fill / stroke / text /
  effect style whose value is bound) lowers to `StyleValue::Token { name, fallback, codeSyntax? }`:
  `name` is the variable's name, `fallback` the stored value — the variable's value **in the
  layer's modes** (D29 stores it; tested equal to `Doc::resolve_variable`), `codeSyntax` the
  variable's own platform names. Emitters name tokens with `vangogh_tokens` (`css_name`,
  `swift_name`, `kotlin_name`: code syntax first, else derived), so code and a token export of the
  file agree: `var(--color-bg-surface, #FFFFFF)`, `Color.colorBgSurface`,
  `VanGoghTheme.colors.colorBgSurface`.
- **Semantics** (`node.semantics`): role, label (an image's alt), heading level → tags, ARIA, alt.
- **Components**: an instance lowers to `ComponentRef` with `IrComponent { name, import?, source?,
  props }`: `import` = the main's (or set's) code link (`semantics.codeLink`), referenced as is;
  else `source` = the main or set, whose **definition** (`IrDocument.components`: properties from
  its component properties, every variant lowered, a layer's text / visibility wired to a
  property in `IrNode.bind`) React and Tailwind generate as their own component
  (`Button.tsx` + `Button.module.css`: a props type with defaults, one branch per variant, the
  usage `<Button label="Pay now" showIcon variant="primary" />`). An instance with overrides its
  properties can't say (or instance-swap / slot values) is written out instead. HTML, SwiftUI and
  Compose write instances out (or reference code-linked ones).
- **Direction**: each layer's own `layoutDirection` or the inherited one lays the tree out
  (mirrored boxes); `IrLayout.direction` marks where it changes → `dir="rtl"` on the web,
  `.environment(\.layoutDirection, .rightToLeft)` in SwiftUI, a note in Compose.

### Provider (the integration seam)

```rust
pub trait Provider {
    fn layout(&self, node: &Node) -> Option<vangogh_layout::LayoutStyle>;   // None → stored_style(node)
    fn measure(&self, node: &Node) -> Option<vangogh_layout::Measure>;      // text intrinsic size
}
```

Every method defaults to "none" (`NoProvider`, `()`: stored geometry, no auto layout);
tests implement it to set layouts and measures per node. **`DocProvider`** is what vanGogh
uses (server, AI, CLI): the document's own auto layout, sizing, constraints, min/max, self
alignment and grid placement (`vangogh_doc::layout::layout_style`, the layout pass's mapping) over
`stored_style`'s position and size, and text measured like the layout pass measures it.
`Prop::path()` is the bound property's path (`fills.0.color`, `strokes.0.color`,
`effects.1.color`, `cornerRadius`, `opacity`, `strokeWeight`, `text.fontSize`, `text.lineHeight`,
`text.letterSpacing`, `autoLayout.gap`, `autoLayout.crossGap`, `autoLayout.padding.top`,
`autoLayout.grid.columnGap`, …).

## The IR (`ir.rs`, format `vangogh-ir/1`)

`IrDocument { format, root: IrNode }`, `IrNode { source, kind, name, layout, style, shape,
semantics?, text?, vector?, image?, component?, bind, mask?, notes, children }`. It carries what
the canvas draws, so every format can draw it too:

| Field | Content |
|---|---|
| `kind` | `stack` (H/V auto layout) · `grid` · `box` (frame/group without auto layout, rectangle, ellipse via `shape`) · `text` · `image` (top fill is an image) · `vector` (line, polygon, star, vector network, boolean group) · `componentRef` |
| `layout` | `bounds` (**computed** by `vangogh-layout`, parent-relative), `position` (`root`/`flow`/`absolute`), effective `sizing` per axis (`fixed`/`hug`/`fill`, normalized: Fill outside auto layout → Fixed, Hug on shapes → Fixed, main-axis Fill in a hugging parent → Hug), `min`/`max`, `constraints`, `alignSelf`/`justifySelf`, `grid` (designed placement + resolved cell), `rotation`, `flipX`, `autoLayout` (mode, wrap, gap fixed/auto, crossGap, padding, main/cross/wrap-content align, strokesInLayout, reverseZ, grid tracks) |
| `style` | `fills` (solid / gradient with pixel-space handles / image), `stroke` (paints, weight or per-side `weights`, align, dashes, join, cap; none on text, which the canvas doesn't stroke), `cornerRadius` (clamped), `opacity`, `blendMode`, `effects` (drop/inner shadow, layer/background blur), `clipsContent`, `text` (family, weight, italic, size, line height, letter spacing, align, vertical align, resize, decoration, case, OpenType features, variable axes, paragraph spacing and indent, max lines with "…") |
| `text` | the characters, `runs` (ranges with their own family, weight, italic, size, spacing, decoration, case, fills, link, features) and `paragraphs` (list markers and indents) |
| `mask` | the layer is a mask (alpha, vector or luminance) for the layers above it, up to the next mask |
| `StyleValue<T>` | `{"type":"raw","value":…}` or `{"type":"token","name":"color/action/primary","fallback":…}` |
| `vector` | SVG path data (`fillPath`, `strokePath`, `fillRule`) in the node's designed `width × height`, and end `caps` (arrowheads and other line ends) |
| `notes` | hints emitted as comments: `absoluteLayout` (the "use auto layout" hint), `approximation`, `placeholder` |

The IR is serde-serializable (round-trips) and derives `ts_rs::TS` **without** `#[ts(export)]`,
because exporting writes into `packages/engine/src/generated/` (lane A's). To publish the types,
add `IrDocument::export_all(&ts_rs::Config::from_env())` to `pnpm gen:contracts` (or add
`#[ts(export)]` to the IR types) — `tests/integration/api.rs` already exports them to a temp dir to prove it.

## Emitters

| Target | Output | Layout | Tokens |
|---|---|---|---|
| `html` | standalone page, `<style>` with one class per layer (kebab-case, unique) | docs/07 CSS mapping: `display:flex/grid`, gap/space-between, `align-items`, `flex: 1 1 0` + `min-width: 0` for Fill, `align-self: stretch`, `grid-template-*` (`minmax(0, Nfr)`, `max-content`, `repeat()`), `grid-column: s / span n`; `position:absolute` + insets per constraint (Min/Max/MinMax/Center/Scale, borders compensated) with the auto-layout hint as a comment | `var(--color-action-primary, #1473E6)` |
| `tailwind` | React TSX with Tailwind v3 utilities | the same declarations translated (`flex flex-col gap-4 items-start`); default scale when exact (`p-4`, `rounded-lg`, `w-max`), else arbitrary values (`w-[393px]`) | `bg-[var(--color-action-primary)]`, `text-[color:var(--…)]`, `text-[length:var(--…)]` |
| `react` | `Name.tsx` + `Name.module.css` (camelCase classes, `:where()` reset), plus `Component.tsx` + `.module.css` per component the instances show (root rules `:where()`-wrapped so a usage's placement wins) | as `html` | as `html` |
| `swiftui` | `NameView: View` + `#Preview`, `Shape` structs for vectors | `VStack`/`HStack`(alignment, spacing) with `Spacer(minLength:)` for space-between, `Grid`/`GridRow` (`gridCellColumns`, `gridCellAnchor`), `ZStack(alignment: .topLeading)` + `.offset` for absolute, `.frame` (fixed or `maxWidth: .infinity`), `.padding`, `.fixedSize` | `Color.colorActionPrimary` (the `vangogh_tokens::to_swiftui` theme's members); numbers keep the value with the token as a comment |
| `compose` | `@Composable fun Name(modifier)` + `@Preview`, imports computed | `Column`/`Row` (`Arrangement.spacedBy`, `SpaceBetween`, alignments, `weight(1f)`, `fillMaxWidth`), `FlowRow` for wrap, rows of weighted cells for grids, `Box` + `offset` for absolute, `IntrinsicSize.Max` for stretch | `VanGoghTheme.colors.colorActionPrimary` |
| `ir` | the IR as pretty JSON | — | — |

Text is escaped per language (HTML entities, JSX `{"…"}`, Swift `Text(verbatim:)` literals,
Kotlin `\$`), identifiers are sanitized (diacritics folded, keywords back-ticked, never empty or
digit-first; a root named like a JS global or a primitive the code calls — `NaN`, `Text`, `Box` — gets a `Screen` suffix). Code-linked components (`IrComponent.import`) are referenced (`<Switch checked
size="md" />`, `Switch(checked: true, size: .md)`) with only their placement styles (Tailwind:
`!important`, so they win over the component's own); React and Tailwind also reference the
components they generate; otherwise instances are expanded. Semantics map to tags/roles (`button`, `h1–h6`, `nav`, `img alt`,
`aria-label`), SwiftUI (`Button`, `.accessibilityAddTraits(.isHeader)`) and Compose
(`clickable(role = Role.Button)`, `semantics { heading() }`).

**Drawn like the canvas** in every format: strokes on chosen sides (the ring between the outer and
inner outline, CSS border corners), dashes (from the top-left corner's end, clockwise; ellipses from
the right), centred and outside strokes, styled runs (a run with no paint is not seen), lists
(markers without the run's underline or strikethrough), paragraph spacing, truncation (a cut text
box shows the lines the canvas draws: the canvas's own line count, `Provider::lines`; its "…"
right after the last word: spaces are kept as typed only where the text needs it, and line breaks
alone use `pre-line`), masks (in
paint order; the layers above a mask show through it as one picture, in a box holding them; in
auto layout, where such a box would break the layout, each is masked on its own and a comment says
where that shows; an outline mask fills the layer's shape; a luminance mask is as dark as it is
faint, over black), arrowheads, inner shadows over children, overlapping layers in auto layout in
their order, shadow spread, shadows shown behind a see-through layer, a vector's shadows (cast from
what it draws, spread and cut out under its filled outline: SVG filters), opacity, blending and
shadows on the layer as a whole, skew, variable font axes at the font's own optical size, and
rotated, skewed or mirrored layers: in auto layout they take their bounding box (CSS margins,
SwiftUI padding, Compose `room`), and on the web they keep their fraction of a pixel in their
transform (Chrome lays a transformed box at whole pixels: Blink's `PaintPropertyTreeBuilder`). On
the web a link inside a link or a button is written as text (HTML closes the outer link there),
each use of a generated component has its own SVG ids (React's `useId`), and React and Tailwind
name pictures with `new URL("./assets/…", import.meta.url)` (a bundler ships them from next to
the component; Tailwind puts a picture fill in `style`, since a class would look for it next to the
app's stylesheet). The web formats are checked against the canvas box by box in Chrome
(`vangogh-cli`'s export pixel test); SwiftUI and Compose are checked as text
(`tests/integration/canvas_rules.rs` has one small design per rule, written in every format).

**Approximations** (always announced in a comment, at the spot): CSS has no diamond gradient
(radial), rotated CSS radial gradients drop the rotation, only the top stroke paint is used; SwiftUI
has no wrap, first-line indent, OpenType features beyond tabular figures, or underline offset and
thickness, line height becomes `lineSpacing`, truncation may end inside a word, constraints become
offsets, and each shadow after the first is cast from the ones before it too (as are several
shadows on gradient text on the web, where they are filters); Compose has no background blur, one
shadow per text, no dotted or wavy lines, and grid spans ignore crossed gaps, and its shadow on a
see-through layer is cast from the shape; on the web shadow spread is dropped on text, a box's shadow
on a see-through layer is cast from its shape, a rounded box's spread shadow has rounder corners
(the canvas spreads with a square filter; 0.4% of a box at radius 12, spread 8), and an alpha or
luminance mask is its fill (not its blur, stroke or opacity), and in a cut text whose spaces are
kept as typed (runs of them, tabs, spaces starting or ending a paragraph) a cut line's "…" follows
the space at its end; inner shadows on text
are not exported; boolean subtract uses the even-odd rule and intersect is a placeholder. A font
file whose old kerning table holds more than 10,922 pairs in one part is set without kerning in
Chrome, which drops the table from a downloaded font: its `@font-face` says so.

## Tests

| Command | What |
|---|---|
| `cargo test -p vangogh-codegen` | unit tests (names, escaping, CSS math, Tailwind mapping), API tests (`tests/integration/api.rs`), design-system tests on command-built documents (`tests/integration/design_system.rs`: components → React components and usages, tokens named like the token export with the mode's value, semantics, RTL; `tests/integration/reference_ds.rs`: the reference DS), **golden snapshots** of 9 fixtures × 6 targets (`tests/golden/<fixture>/<target>/`), the property test (`tests/proptests.rs`: random documents through `vangogh_doc` transactions + random providers; lowering and every emitter never panic, boxes stay finite), doctest |
| `VANGOGH_UPDATE_GOLDEN=1 cargo test -p vangogh-codegen --test golden` | regenerate snapshots after an intended change (review the diff) |
| `crates/vangogh-codegen/tests/fidelity/run.sh` (= `cargo test -p vangogh-codegen --test fidelity -- --ignored --nocapture`) | **visual fidelity:** every fixture's HTML (pinned text, `data-node-id`) in headless Chrome; every `getBoundingClientRect()` must equal the IR's box (rotations/mirroring applied) within 0.5 px; the **line-boxes** fixture with text sizes *unpinned*, so one-line texts must be exactly vanGogh's line box tall from the emitted `line-height` alone; plus the constraints fixture resized twice in Chrome vs `vangogh_layout::apply_constraints`. `VANGOGH_CHROME` overrides the browser; pages in `target/tmp/vangogh-codegen-fidelity/` |
| `cargo test -p vangogh-codegen --test typecheck -- --ignored --nocapture` | all React/Tailwind TSX type-checks under `strict` with the web app's `tsc` and `@types/react` (needs `pnpm install`) |
| `VANGOGH_TAILWIND=… cargo test -p vangogh-cli --test integration export_pixels -- --ignored --nocapture` | **box by box:** a page of 48 boxes, one per feature the canvas draws (`vangogh-cli/tests/export_pixels/`), drawn by vanGogh and by Chrome from the HTML, React and Tailwind downloads with their fonts; every box must match (≤ 0.2% of pixels, listed exceptions explained). Needs Chrome, the web app's `node_modules` and Tailwind CSS 3 |
| `PROPTEST_CASES=20000 cargo test --release -p vangogh-codegen --test proptests` | longer property run |

**When to run the ignored suites.** The fidelity and typecheck suites are `#[ignore]`d (they need
Chrome, or the web app's `node_modules`) and CI does not run them, so run them by hand:

- **fidelity** (`tests/fidelity/run.sh`) after touching the web emitters (`src/emit/web.rs`,
  `html.rs`, `react.rs`, `tailwind.rs`, `markup.rs`), lowering or sizing (`src/lower.rs`,
  `src/provider.rs`), text rules (line boxes, `AUTO_LINE_HEIGHT`, pinning) or the fixtures, and
  whenever vanGogh's own text or layout rules change (`vangogh-render` text, `vangogh-layout`, docs/02 D14);
- **typecheck** after touching the React/Tailwind emitters or names/escaping.

Last fidelity run (2026-10-16, 5.B5): 9/9 fixtures (+ components), 88 boxes, max deviation
0.016 px (1/64 px text widths); line boxes 8/8 exact; constraints 7 children × 2 sizes, 0
failures. Typecheck: 20 TSX files (incl. the generated `Button.tsx`) clean under `strict`.

**Text rules the web targets follow.** Text always gets an explicit `line-height`: vanGogh's line box,
the line height or Auto = 1.2 × the font size, rounded to whole pixels (docs/02 D14; Geist 16 Auto
→ 19 px), never the browser's `normal`. Shadows match vanGogh's σ = blur / 2: `box-shadow` and
`text-shadow` take the blur radius (2σ) as is, `drop-shadow()` (text a gradient shows through,
which a text-shadow would cover; a shadow shown behind a see-through box), SVG `feGaussianBlur`
(vectors) and `blur()` take σ.

Fixtures (`tests/common/mod.rs`): the demo **login** screen (absolute, as documents are today), a
**card** with auto layout, **nested** stacks (fill / hug / gap / padding / space-between / wrap /
an absolute badge / min-max), a **grid** (fr / fixed / hug tracks, spans, explicit placement,
in-cell alignment), **text escapes** (quotes, `<script>`, `&`, emoji, newlines, `$`, `\`),
**tokens** (bound variables in the document + a code-linked component set), **components** (a
Button set with variants, a text and a boolean property, made through commands; instances that
set properties, switch variant, and one with an override), **shapes** (star, polygon with gradient + stroke, dashed line,
vector network with a hole, rotation, mirroring, blend, blur, glass, boolean union / subtract, image,
group with a hidden child) and **constraints**; plus **line boxes** (one-line texts, Auto and explicit
line heights; fidelity only, not in the goldens) and **canvas features** (what the canvas draws
beyond plain borders and text: sides, dashes, runs, lists, truncation, masks, arrows, shadows;
`tests/integration/features.rs` and the typecheck).

## Integration (lane A)

1. **CLI** — `vangogh codegen <file> <node> --target react [--out dir] [--options json]` in
   `crates/vangogh-cli`: load the document with `vangogh-io`, parse the node id
   (`NodeId::from_str`) and `Target::from_str`, then
   `emit_files(&lower(doc.document(), id, &provider)?, target, &opts)` and print the single file or
   write every `GeneratedFile` under `--out`. Map `CodegenError` to exit code 1 with its message.
2. **Inspect panel → Code tab** — expose `generate_with` from the server (`GET
   /api/files/:id/code?node=&target=`) or from `vangogh-wasm`; show `emit_files` with a target picker
   and copy buttons; pass `nodeIds: true` to link code lines to layers.
3. **AI tool `generate_code`** — a read-only tool in `vangogh-ai` (`{ node, target }` → the code, or
   `target: "ir"` for the IR JSON) so agents can read and refine the IR (docs/12 F14).
4. **Provider wiring** — ✓ `DocProvider` (session 10): `layout()` = `stored_style(node)` + the node's
   auto-layout / child-sizing / constraint properties (`vangogh_doc::layout::layout_style`), `measure()` =
   `vangogh_doc::layout::text_measure_of`. ✓ (5.B5) Tokens, semantics, components and direction are
   read from the document by lowering itself, so every caller gets them (no call-site change).
5. **Code tab for components** — `emit_files` now returns one pair of files per generated
   component (`Button.tsx`, `Button.module.css`) after the screen's; the Inspect ▸ Code tab should
   list them (file tabs). Not done: instance-swap and slot properties as React props (such
   instances are written out), Compose/SwiftUI component definitions.
