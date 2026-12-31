# vangogh-lint

Machine-checkable design rules ([docs/12 F11](../../docs/old-docs/12-ai-native-foundations.md), TODO P5.8):
structured findings pinned to layers, each with a message a designer (or a model) can act on,
rule-specific `data`, and usually a **suggested fix that is a real `vangogh-commands` command** with
valid arguments. "Fix all findings" is a loop of `Registry::exec` calls. Standalone (depends on
`vangogh-schema`, `vangogh-geometry`, `vangogh-doc`, `vangogh-layout`), deterministic, no I/O.

## API

```rust
use vangogh_lint::{lint, lint_report, ds_metrics, Linter, Config, DsMetrics, Provider};

let findings: Vec<Finding> = lint(&doc, None, &Config::default(), &());          // whole file, built-in font table
let report: Report = lint_report(&doc, Some(&[screen]), &config, &provider);    // findings + summary
let (was, now) = Linter::standard().compare(&before, &after, &changed_ids, &config, &provider, None); // a change (below)
let rules: Vec<RuleInfo> = Linter::standard().rules(&config);                   // id, title, description, severity, options
let m: DsMetrics = ds_metrics(&doc, Some(&[screen]));                           // component / library share, bound colors, detached
let config = Config::from_json(&text)?;                                          // lint.json, validated (unknown rule ids are errors)

let mut linter = Linter::standard();                                             // custom rules: impl Rule { meta, options, check }
linter.register(Box::new(MyRule));
```

- **Scope** limits *reporting* to the subtrees of the given ids (pages, screens, any layer; the
  root `0:0` = everything; unknown ids are ignored). Rules still see the whole document, so a
  screen linted alone reports exactly what a whole-file run reports for it (tested).
- **Draft comparison.** `Linter::compare` checks the same affected screens in
  both revisions, plus page connectors that can be obscured by a screen. A change
  outside a screen includes its page. Match reports by rule, layer and measured
  part. A disappearing finding alone does not establish a repair.
- **Order**: by layer in paint order, then rule (registration order), then report order.
- **Severity**: a config override applies to a rule's findings; notes a rule marks with a fixed
  severity (contrast "can't verify", "too many font sizes") stay info.
- Types derive serde (camelCase), `JsonSchema` (`Config`, `Finding`, `Report`, `RuleInfo`) and `ts-rs`
  `TS` (not auto-exported: the integration picks where they go).

```jsonc
// Finding
{ "rule": "contrast/text", "severity": "error", "category": "accessibility",
  "nodeId": "1:7", "pageId": "0:1", "screenId": "1:1",
  "message": "“you@example.com” has 1.47:1 contrast on #FFFFFF; body text needs 4.5:1. Use #73767C (4.55:1) or darker.",
  "data": { "ratio": 1.47, "required": 4.5, "background": "#FFFFFF", "backgroundLayers": ["1:6"], "suggestedColor": "#73767C", … },
  "fix": { "label": "Use #73767C (4.55:1)", "command": "node.setFill",
           "args": { "ids": ["1:7"], "color": "#73767C" }, "available": true } }
```

Every fix is a registered command that dry-runs against the document (tested for every rule).
`fix.available` is `false` (with a `reason`) only when no value resolves the finding (text too
transparent for any color to pass).

## Rules

| Rule | Category · default | Checks | Fix |
|------|-------------------|--------|-----|
| `contrast/text` | accessibility · error | WCAG ratio of each text range against the **real composited background**: page background, then every filled frame, section, rectangle and ellipse painted below the text, stacked and blended by fill and layer opacity, until opaque. **Group opacity** composites the group as a whole, as the renderer does (a backdrop is stacked at the deepest ancestor it shares with the text; a faded card and its text fade together over what is outside it), and fixes search with that same model. Filled vectors, boolean groups, polygons and stars under the text aren't hit-tested → info "can't verify" (`reason: shape`), never a guessed 1:1 error. When every such layer covers the whole text box (shape-exact: rounded corners, ellipses, rotation, clipping) the background is one exact color. When the box straddles layers or sits on a gradient, the background is **sampled** on a ≤ 16×16 grid (12 px steps) inside the box, gradients evaluated as the renderer draws them (linear, radial, angular, diamond; stops unpremultiplied): failing at every sample → error (fix offered only if it passes on every sample); failing at some → **hint** (info, `data.backgroundVaries`, `failingShare`, `maxRatio`, `backgrounds`), since the glyphs may not reach that part; `contrast.mixedBackgrounds: false` silences these hints. Large text (≥ 24 px, or ≥ 18.66 px bold) needs 3:1, else 4.5:1. Images (also under part of the box) and blend modes → info "can't verify", never guessed. **Inside a main component** (a variant too) the backdrop is the main's own fills and layers, never the canvas or a frame under it (that is not where it is used); where the main is see-through (no fill, a 12 % hover wash) → info "can't verify" (`reason: seeThroughMain`, `backgroundNode` = the main), and each **instance** is checked against what is really under it. **Disabled controls are exempt** (WCAG 1.4.3 exempts inactive components): text in (an instance of) a set's variant whose values say so — a value `disabled`/`inactive` (`State=Disabled`) or `Disabled`/`Inactive` = true/yes/on. A layer's name or the variable its color is bound to (`color/text/disabled`) is a look, not a state, and exempts nothing | `node.setFill` (or `text.setRangeStyle` for a run) with the nearest passing color of the same hue (OKLCH lightness search) |
| `accessibility/tap-target` | accessibility · warning | On phone/tablet screens (custom screens ≤ 480 px wide count as phones), interactive elements below 44×44: semantics role, else name/component words (button, btn, link, tab, toggle, switch, checkbox, radio, field, input; "Icon button" yes, "Button icon"/"Tab bar" no), else button shape (filled/outlined box ≥ 24 px around one short label; badges/tags excluded). Outermost target only | `node.setGeometry`: grow around the center, children stay put (frames, rects, ellipses) |
| `accessibility/missing-semantics` | accessibility · warning | Only when the file has semantics (any layer): interactive-looking layers without a role (an instance of a local main is reported on the main); announced roles (controls, image, dialog) without label (alt for images) or text inside | `node.setProperties {semantics}`: the role (+ label: its text, or a real layer name), or the label / alt |
| `accessibility/missing-alt` | accessibility · warning | Only when the file has semantics: images (a shape, or a frame with nothing on it, filled with a picture) with no role, alt or label; image-buttons are left to missing-semantics; instances of local mains are reported on the main | `node.setProperties {semantics: {role: image, alt}}` from a real layer name, else none |
| `consistency/off-scale-spacing` | consistency · warning | Auto-layout gap / line gap / padding / grid gaps not bound to a variable; sibling gaps in clear stacks (≥ 3 visible siblings, non-overlapping, aligned on an edge or center, gap ≤ 96 px). Scale: the gap-scoped number variables **in the layer's modes**, else the configured base and values; nothing is checked without a declared scale. Not inside instances (the main's) | stacks: `node.translate` of the following siblings; auto layout: `autoLayout.set` |
| `consistency/type-scale` | consistency · warning | Font sizes (per range) not in the type scale (the font-size-scoped variables in the layer's modes, else the configured sizes; nothing is checked without a declared scale) and not bound / text-styled; more distinct sizes on a screen than a configured limit → info | `text.setStyle {fontSize}` or `text.setRangeStyle` |
| `consistency/unbound-color` | consistency · warning | With color variables: unbound, unstyled solid fills/strokes/run colors equal to a variable **offered there** (its scopes allow the property: `variable.bind`'s own check) **in the layer's modes** (bind), or within ΔE 2.5 of one (likely typo). Several variables with the value (e.g. `bg/surface` and `bg/raised` both white in Light) are listed, not guessed; the most specific scopes win (`frameFill` over `allFills` over all scopes). Range colors can't be bound (said, no fix). Not inside instances (bind the main) | exact, one variable: `variable.bind {ids, path, variable}`; near: `node.setPaints` / `text.setRangeStyle` snapping to the value |
| `consistency/unbound-spacing` | consistency · warning | With number variables: unbound auto-layout gaps, line gaps, padding, grid gaps and corner radii (non-zero) equal to a number variable offered there, in the layer's modes; several → listed | one variable: `variable.bind` |
| `consistency/detached-instance` | consistency · warning | A plain frame named as instances of a component are, holding that main's layer tree (kinds and names in order; nested instances match any instance, text by kind, slot content free): what `instance.detach` leaves. `data.component` | none (replace with an instance: a judgment call) |
| `consistency/duplicate-component` | consistency · warning | A local component (or set) with the name of a library copy (`library` on it or its set): its instances won't get the library's updates | none |
| `typography/missing-font` | consistency · warning | An authored family cannot be resolved by the active font provider | choose or install a family |
| `typography/missing-glyphs` | accessibility · warning | Missing glyphs reported by the text renderer | check the script and available fallback fonts |
| `structure/hidden-arrowhead` | structure · warning, author feedback | A line or vector head outside a clip or mask, under opaque paint or matching its backdrop (geometry), or whose pixels do not clearly change the rendered design (hidden or too faint). Only the author of a change sees it (`AUTHOR_FEEDBACK`): it never holds a submission or reaches a person's review | none (leave a head hidden on purpose) |
| `structure/text-overflow` | layout · warning | Text sticking out of its nearest clipping frame's content box (bounds minus auto-layout padding), or entirely outside it | none (wrap/shorten is a judgment call) |
| `structure/rtl-alignment` | layout · warning | Text whose box is wider than its lines (fixed / auto height, or several lines) aligned **left** in a right-to-left layer (its own `layoutDirection` or inherited); and, as an info note, mostly right-to-left script (Arabic, Hebrew…) aligned left in a left-to-right layout | `text.setStyle {align: right}` |
| `structure/off-pixel` | layout · info | In screens: fractional local position or size (skips rotated layers, lines, auto-sized text, groups, vectors, a screen's canvas position) | `node.setPosition` / `node.resize` / `node.setGeometry` |
| `structure/empty-or-hidden` | structure · info | In screens: hidden or 0%-opacity layers, empty frames/groups, shapes with no visible paint, empty text (skips spacers/hit areas by name, control-like empty frames, layers inside instances) | `node.delete` |
| `reading/measure` *(hint)* | layout · info | Wrapping text (auto height / fixed) that fills ≥ 2 lines at more than 75 characters per line (Bringhurst 45–75; Dyson & Haselgrove 2001: 55 balanced speed and comprehension; results vary by task, so a hint). cpl = width ÷ (size × average advance + letter spacing); advance from `Provider::average_advance` (real font) else the measured table (`fonts.rs`) else 0.48 em, with East Asian wide characters (CJK, kana, hangul, fullwidth) counted at 1 em by their share of the text. Evidence: `charsPerLine`, `averageAdvance`, `advanceSource`, `fullLines`, `suggestedWidth` (66 cpl) | none (column width is the owner's call) |
| `structure/invisible-separator` *(hint)* | structure · info | Line layers, thin filled rectangles (≤ 2 px, ≥ 16 px long) and box borders whose solid color has < 1.1:1 contrast with the **uniform** solid background really under them; a border only when it also can't be told from the box's own fill, never with a shadow, never on a fill-less frame with children. Gradient/image/mixed backgrounds aren't judged. Evidence: `ratio`, `insideRatio`, `color`, `background`, `backgroundLayers`, `kind` | none (make visible or remove: taste) |
| `hierarchy/primary-count` *(hint)* | layout · info | ≥ 2 primary buttons with different labels in one group (the buttons' parent, through single-child wrappers). Primary = detected as a button (role, name/component word, or button shape) with an opaque solid fill (its own or a background shape under ≥ 90 % of it) at ≥ 3:1 against the uniform background behind it (WCAG 1.4.11's bar). Quiet for repeated actions (same label) and a pair whose other choice dismisses (Cancel, No, Not now, Back, Skip…: design-sense *act-equal*). Pinned to the group; evidence `buttons[{id, label, fill, background, ratio}]` | none |
| `naming/default-names` | naming · info | "Frame 3", "Rectangle 12", "Text"… (skips parts of icons ≤ 48 px and boolean shapes, layers inside instances) | `node.rename` with a name from content ("Sign in button", "Divider", "Background", "Avatar", "Icon", a heading) when clear |

### Hints (design-sense)

The four design-sense checks (docs/research/design-skill-and-research-mode.md §A3, decision 3 in
HANDOFF "Design skill + research mode") are **hints**: they reuse `info`, the lowest severity
(no new `Severity` variant, so the score, the AI's `run_lint` rendering and the web panel need no
change), carry their evidence numbers in `data`, and name the skill rule they implement in
`data.skillRule` (`read-measure`, `grp-rule`, `act-primary`, `read-contrast`) so the agent can cite
it in its one-line note. None offers a fix: they are taste the owner may keep. Each switches off per
project like any rule (`"rules": {"reading/measure": "off"}`), and the mixed-background contrast
hint with `contrast.mixedBackgrounds: false` (the contrast floor stays on). Calibration and noise:
`tests/integration/hints.rs` (each rule's positives with exact evidence; a well-designed page, the login fixture
and the 10k inbox scene produce zero hints).

**Reading measure, honestly.** vangogh-lint has no fonts, so cpl is an estimate. The table's values
are the mean advance over an English sample paragraph read from each font's `hmtx` (weight 400, no
kerning): Geist 0.465, Inter 0.474, Merriweather 0.477, Noto Sans 0.471, Noto Serif 0.475, Open Sans
0.466, IBM Plex Sans 0.447, Source Serif 4 0.444, Roboto 0.442, Arial/Helvetica 0.443, Lato 0.429,
Times 0.398, Poppins 0.499, Instrument Serif 0.335 (em); weights ≥ 600 +5 % (measured +3–7 %).
Unknown families use 0.48 (the wide end of text faces, so it errs toward silence). Check: ankit-site's
Merriweather 17 px in 688 px → 85 here vs ≈ 82 measured in Chrome (§A5), within 4 %. The server can
make it exact with `Provider::average_advance` from the renderer's fonts.

**Separator threshold.** The research doc's judgement value was 1.15:1; at 1.15 the benchmark inbox's
Tailwind gray-200 dividers on gray-100 cards (1.14:1, a common deliberate subtle line) fired 9 times per
screen. The default is 1.1:1: it still catches ankit-site's `--rule` (1.06:1) and gray-100 on white
(1.0999:1).

## Config (`<project>/.vangogh/config/lint.json`)

All fields optional (`Config::default()` = the values below).

```jsonc
{
  "rules": { "naming/default-names": "off", "structure/off-pixel": "warning", "contrast/text": { "severity": "warning" } },
  "spacing": { "base": 0, "values": [], "useTokens": true, "maxStackGap": 96 },      // e.g. "base": 4 declares a 4 px grid
  "typeScale": { "sizes": [], "useTokens": true, "maxSizesPerScreen": null },     // e.g. "sizes": [12, 14, 16, 20, 24, 32]
  "tapTarget": { "minSize": 44, "devices": ["phone", "tablet"], "phoneMaxWidth": 480 },
  "contrast": { "normal": 4.5, "large": 3, "largeSize": 24, "largeBoldSize": 18.66, "boldWeight": 700, "mixedBackgrounds": true },
  "colors": { "nearDeltaE": 2.5 },
  "reading": { "maxCharsPerLine": 75, "minFullLines": 2 },
  "separators": { "minContrast": 1.1 },
  "primaryActions": { "minFillContrast": 3 }
}
```

## Design system (read from the document)

The rules read the design itself from the document (`ds.rs`, D27–D31): auto layout as the layout
pass maps it (`vangogh_doc::layout::layout_style`), content direction (own `layoutDirection` or
inherited), **variables with their values in each layer's modes** (`Doc::resolve_variable`,
resolved once per mode context — the layers under the same explicit mode choices (deduplicated: a
thousand cards each set to Dark are one context) — not per layer),
what a property is bound to (`boundVariables`, or a fill / stroke / text style link), semantics,
components and instances (`instanceSource` marks a main's layer inside an instance: findings
about what the main decides are reported on the main once, not in every instance), library copies.
A variable is a candidate for a property only when its type fits and its scopes offer it
(`bindable_field(kind, path).offers(scopes)`), so every bind fix is one `variable.bind` accepts.

```rust
let m: DsMetrics = ds_metrics(&doc, Some(&screens));   // the Phase 5 exit / D32 measures
m.component_share(); m.library_share(); m.bound_color_share(); m.detached; m.unbound_paints;
```

**`ds_metrics`** (for the eval harness, `vangogh ds-check` and the verification record): layers =
visible **leaf** layers below the scope roots (a boolean group counts once); component layers =
those copied from a main inside an instance (`instanceSource`; slot content is the instance's own);
library layers = those whose outermost instance's main is a library copy; solid paints = visible
solid fills and drawn strokes in the scope (roots included) and text range colors; bound = bound to
a variable or set by a fill style (range colors can't be bound); detached = frames that are copies of
a main's tree (`consistency/detached-instance`). Shares are 1 when there is nothing to count.

## Provider (the integration seam)

What the document can't hold: the machine's fonts. `&()` supplies nothing (tests implement
the trait for what they need); vanGogh's `vangogh_ai::lint::LintProvider` measures with the renderer.

```rust
pub trait Provider {
    fn average_advance(&self, family: &str, weight: u16, italic: bool) -> Option<f64>; // em, real font metrics (reading/measure)
}
```

## Design health score

`score = round(100 · exp(−penalty / tolerance))`, `penalty = 8·errors + 3·warnings + 0.5·infos`,
`tolerance = 25 + layersChecked / 4`. 100 = no findings; monotonic; bigger scopes tolerate
proportionally more. Guide: 90+ polished, 70–89 minor issues, 40–69 needs a pass, < 40 broken basics.
`Summary` also has counts by severity, category and rule, `nodesChecked` and `fixable`.

## Performance

One O(n) scene index per run (pre-order entries with world transforms, effective visibility/opacity,
clip rects, screen/page, scope ranges), interactive heuristics cached per layer, and one 128 px
spatial grid of backdrop candidates (only around in-scope layers) shared by contrast, separators and
primary buttons (`backdrop.rs`). A background is resolved in one step when the layers under a box
cover it; only boxes straddling layers or on gradients are sampled (≤ 256 points). Stacks are
sorted per parent. No O(n²) paths.

`cargo bench -p vangogh-lint` (10 953 layers: 47 phone screens, 1 090 findings, release build, a busy
8-core machine): **12.8 ms** without a provider, **15.6 ms** with tokens + bindings + semantics,
**5.4 ms** for one screen in scope. Budget: < 50 ms.

With the four hints (2026-10-15, S4.6b) the machine was too loaded (load average 9–20 on 8 cores)
for wall-clock benches, so before/after was measured as process CPU time, best of 40, interleaved
with a build of the previous commit: whole file 15–19 → 18–19 ms without a provider, 20–28 →
23 ms with tokens + semantics, one screen 7–10 → 7–7.5 ms (within the noise; at most ≈ +15 %).
New bench case: the worst case **every card background a gradient** (every text sampled) 34 ms vs
23 ms solid. Budget kept.

With the document's design system (5.B4, 2026-10-16; load average 8–20, so wall clock is noise):
the bench scene's variables, bindings and semantics are now real document data
(`scene::with_system`). Interleaved runs of the previous and new binaries at the same load:
whole file 46–52 → 50–62 ms, with variables 70–77 → 53–74 ms, one screen 15–21 → 17–23 ms
(within the noise of each other). Per rule in release (5 runs each, alone after the index): the
five new rules cost 0.0–0.9 ms each on 10k layers (`detached-instance` 0.9, `duplicate-component`
0.6; the variable rules return at once without variables); values are resolved once per mode
context, not per layer. The < 16 ms whole-file target needs a quiet machine to confirm.

## Tests

`cargo test -p vangogh-lint`: color math and config units; per-rule positive/negative tests
(`tests/integration/rules.rs`); the login-screen fixture (`tests/fixtures/login-screen.json`: exact findings,
all fixes applied → clean); fix validity across every rule (`tests/integration/fixes.rs`: every available fix
dry-runs through `Registry::standard()`, applying it resolves the finding); a property test over
random documents, providers and scopes (never panics, findings reference existing in-scope layers on
the right page, deterministic, sorted, fixes dry-run); the 10k-layer scene (`tests/integration/scale.rs`: exact
counts, scoped run = whole-file run filtered, no hints); the hints (`tests/integration/hints.rs`: evidence numbers,
negatives, config switches, `Linter::compare` on the screens a change touches, a well-designed page
with zero hints).
Design system: `tests/integration/rules.rs` (scopes, modes, ambiguity, styles, instances, detached copies,
library duplicates, RTL), `tests/integration/metrics.rs` (`ds_metrics` counts) and `tests/integration/reference_ds.rs`: the
reference DS (`fixtures/ds`, Brand × Theme) imported with `variable.import`, a screen per mode
combination taking its values raw — each raw value is found as the variable it came from in that
combination; which variables share a value where is the golden `tests/golden/reference_ds.json`
(`VANGOGH_UPDATE_GOLDEN=1` to regenerate); binding them makes every screen 100 % bound.

## Integration (lane A)

1. **AI tool `run_lint`** (`vangogh-ai`): args `{ scope?: NodeId[], rules?: string[] }` → `Report` JSON
   (cap findings for the model, e.g. 100, with the summary). Read-only, respects the run's read scope.
   Models fix findings with the regular command tools using `fix.command` / `fix.args`.
2. **review-screen skill**: run lint on the screen, add AI critique, post each finding as an **AI
   comment** pinned to `nodeId` (message + Fix button). Fix = a scoped run in a review session
   that executes `fix` (or asks the model when `fix` is missing/unavailable).
3. **Lint panel** (P8.4): findings grouped by category/severity, score, click → select + zoom,
   Fix / Fix all (one transaction per fix, or `node.setGeometry`-style batches), rule toggles
   writing `lint.json`. Server: `GET /api/files/:id/lint?scope=` → `Report`.
4. **`.vangogh/config/lint.json`**: load with `Config::from_json` (show `ConfigError` text); serve the
   schema (`schemars::schema_for!(Config)`) to the settings UI.
5. ✓ (5.B4) **The document's design system**: auto layout, variables (in each layer's modes),
   bindings, styles, semantics, components and instances are read from the document by the
   engine itself, so every caller (`LintProvider`, `()`) gets them; `DocProvider`/`NoProvider` and
   the provider's layout/token/semantics/component hooks are gone (the call sites in
   `vangogh-ai/src/lint.rs` and `vangogh-cli` were updated). The former planned fixes are real:
   `variable.bind` (exact unbound colors, spacing, radii) and `node.setProperties {semantics}`
   (roles, labels, alt text).
6. Optional: `vangogh lint <file> [--scope id] [--json]` in `vangogh-cli`, and lint as an eval check.
7. ✓ (s4/lint-wire: `vangogh_ai::verify`, `RunInfo.verification`, the review card's line) **Hints on what the run changed (S4.6b → lane A):** at an AI run's conclusion the server compares
   the screens the run touched before and after it (`Linter::compare`, with every layer the run
   created or modified) and shows the difference as the review card's lint delta. Hints are
   `severity: "info"` with `data.skillRule`; the agent's finish summary may cite one in one factual
   line (`data` carries the numbers: `charsPerLine`, `ratio`, `failingShare`, `buttons`…). Never a
   toast, badge or counter. Pre-existing findings appear only in the Lint panel or review-screen.
8. ✓ (s4/lint-wire: muted, labelled "Hint", no Fix, sorted after notes; design-sense's off switch silences them) **Design check panel:** hints already sort last (info) in their category (reading/measure and
   hierarchy/primary-count under Layout, structure/invisible-separator under Structure, the
   mixed-background contrast hint under Accessibility); show them at the lowest weight, without a
   Fix button (none has a fix). The rule switches already write `"rules": {"<id>": "off"}`; the
   mixed-background hint's own switch is `contrast.mixedBackgrounds`. A "Reading & hierarchy"
   category would need the `Category` enum and the web's `CATEGORIES` changed together.
9. ✓ (s4/lint-wire: `vangogh_ai::lint::LintProvider` lays a sample paragraph out with the renderer —
   Geist 0.454, Roboto 0.440, Noto Sans 0.468, Open Sans 0.464, Lato 0.427, Liberation Sans 0.443,
   Liberation Serif 0.397, Noto Serif 0.472 em at 400: within 0.1–2.4 % of the table, kerning
   included; `None` for families the machine doesn't have) **Real font metrics:** implement `Provider::average_advance` in the server's provider from the
   renderer's fonts (mean advance over a sample paragraph) to make `reading/measure` exact for any
   family; the table covers common fonts only.
10. **Design-system measures (5.12 / 5.13 / 5.15)**: `ds_metrics(&doc, Some(&scope))` is the exact
    measure for the eval checks `LibraryShare` (`library_share()`, or `component_share()` for any
    component), `BoundColors` (`bound_color_share()`, with `unbound_paints` to show which),
    `NoDetached` (`detached`, `detached_layers`), for `vangogh ds-check`, and for the verification
    record of a draft (D32: compare the draft's measures with the base's on the changed screens).
