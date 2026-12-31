# Reference design system — "vanGogh × Site"

The Phase 5 reference design system (docs/PLAN-P5-P6.md 5.B3, decision D34): two brands × two themes, 34 components
and the 20 screens that use them. Brand **Site** is the user's website (`ankit-site`, read-only) as it really is;
brand **vanGogh** is vanGogh's own app palette (docs/18). The P5 exit builds this system in vanGogh, so the exit doubles as the
user's own system.

- `tokens/*.tokens.json` — W3C DTCG 2025.10, one file per mode (the form Figma exports; `vangogh_tokens::from_dtcg_files`).
- `contrast-pairs.json` — every foreground/background pair the system promises, with its minimum. A wash (a
  translucent background) is checked over every `backdrops` surface it can be placed on — the page, cards and panels,
  menus and dialogs — not just one: a callout sits on the page in prose and on a card in the app.
- `crates/vangogh-tokens/tests/reference_ds.rs` — loads, validates and resolves everything in all four Brand × Theme
  combinations, checks the pairs, the type floor and the reading measure, and checks that this file names only real
  tokens and that every component is used by a screen.

Token names below are exact (the test checks every backticked name).

---

## 1. Token model

### Four collections, three layers

```
 Primitives (1 mode: Value)     raw values: palettes, font families, weights, space and radius scales
      ▲  aliases
 Brand (modes: vanGogh | Site)     per-brand choices: light/* and dark/* colours, font roles, type roles,
      ▲  aliases                 spacing, sizes, radii, strokes
 Theme (modes: Light | Dark)    the semantic colours components bind: color/* → light/* or dark/*
      ▲
 Styles (1 mode: Value)         text styles (typography) and effect styles (shadow) whose fields alias
                                Brand and Theme variables
```

| Collection | File(s) | Variables | Bound by designs? |
|---|---|---|---|
| Primitives | `primitives.tokens.json` | 117 | No (no scopes, so pickers never offer them) |
| Brand | `brand.vangogh.tokens.json`, `brand.site.tokens.json` | 175 (2 × 43 colours + 89) | Non-colour ones only: fonts, type roles, spacing, sizes, radii, strokes |
| Theme | `theme.light.tokens.json`, `theme.dark.tokens.json` | 43 | Yes: every colour a component uses |
| Styles | `styles.tokens.json` | 17 (15 text, 2 effect) | Yes, as text and effect styles |

**Two mode axes = two collections (docs/08 "Multi-brand × theme"; D30).** A variable has values per mode of *its own*
collection only, so Brand × Theme cannot live in one collection without four modes and duplicated values. Instead:

1. **Brand** holds, for each semantic colour, a light and a dark value: `light/bg/canvas`, `dark/bg/canvas`, … Each
   aliases a primitive (`{palette.site.paper}`).
2. **Theme** holds the semantic colour once: `color/bg/canvas` = Light → `{light.bg.canvas}`, Dark → `{dark.bg.canvas}`.
3. Resolution (docs/08 § Resolution): a node bound to `color/bg/canvas` takes Theme's mode from the nearest frame with
   an explicit Theme mode; the alias lands in Brand and is resolved in Brand's own active mode, then in Primitives.

Example, a frame with `explicitModes {Brand: Site, Theme: Dark}`:
`color/bg/canvas` → (Theme = Dark) `dark/bg/canvas` → (Brand = Site) `palette/site/night-900` → `#17181D`.

**Why Theme aliases Brand (and not the other way round).** Components bind one stable vocabulary (`color/*`). Theme is
the axis people flip per frame (a dark section, a dark preview of one screen); Brand is usually set once per page. A
new brand is one new mode column in Brand; a new theme (high contrast) is one new Theme mode plus an `hc/*` group in
Brand. Figma's own answer to multi-brand is extended collections (Enterprise); D30 chose several collections in core,
which every plan can express.

**Styles carry the composites.** Figma keeps typography and shadows in styles, not variables; vanGogh's D30 does the same
(styles bound to variables). `text/body` = { fontFamily `font/body`, fontSize `type/body/size`, weight, tracking, line
height }. Switching Brand switches every text style; switching Theme recolours every shadow (`color/shadow/key`).
Font *style* (italic for `text/lead` and `text/quote` in Site, uppercase for `text/label`) is a text-style property
with no variable, as in Figma.

**Defaults.** Brand vanGogh, Theme Light (each collection's first mode, as Figma). The vanGogh app's chrome is dark; its
screens below set `Theme: Dark` on the screen frame.

**Scopes** use Figma's `VariableScope` names. Semantic colours: `bg/*` → FRAME_FILL, SHAPE_FILL; `text/*` → TEXT_FILL;
`border/*` → STROKE_COLOR; `icon/*` → SHAPE_FILL, STROKE_COLOR; `shadow/*` → EFFECT_COLOR. Brand: FONT_FAMILY,
FONT_SIZE, LINE_HEIGHT, FONT_WEIGHT, LETTER_SPACING, GAP (spacing), WIDTH_HEIGHT (sizes), CORNER_RADIUS, STROKE_FLOAT.
Primitives, Brand colours and Styles have none (plumbing; never offered in pickers). Every Theme token has a
description — it is what the AI reads when choosing.

### Semantic colours (Theme)

| Group | Tokens |
|---|---|
| Backgrounds | `color/bg/canvas` page · `color/bg/surface` panels, cards, inputs · `color/bg/raised` menus, dialogs · `color/bg/sunken` wells, inline code · `color/bg/code` code blocks · `color/bg/inverse` tooltips, companies band · `color/bg/hover` · `color/bg/pressed` · `color/bg/accent` · `color/bg/accent-hover` · `color/bg/accent-subtle` selection, callouts · `color/bg/danger` · `color/bg/danger-hover` · `color/bg/danger-subtle` · `color/bg/success-subtle` · `color/bg/warning-subtle` · `color/bg/scrim` |
| Text | `color/text/primary` · `color/text/secondary` · `color/text/disabled` · `color/text/on-accent` · `color/text/on-danger` · `color/text/on-inverse` · `color/text/code` · `color/text/link` · `color/text/accent` · `color/text/tag` · `color/text/danger` · `color/text/success` · `color/text/warning` |
| Borders | `color/border/subtle` separators · `color/border/control` input boundaries · `color/border/focus` · `color/border/accent` · `color/border/danger` · `color/border/link` resting underline |
| Icons | `color/icon/primary` · `color/icon/secondary` · `color/icon/faint` ticks and dots · `color/icon/success` · `color/icon/warning` · `color/icon/danger` |
| Effects | `color/shadow/key` |

Rules: washes (`color/bg/hover`, `color/bg/pressed`, `color/bg/accent-subtle`, the status washes) are translucent and
may sit on `color/bg/canvas`, `color/bg/surface` or `color/bg/raised`; every pair on them holds over all three. They carry
`color/text/primary`; `color/text/secondary` sits only on opaque surfaces, wells and hover. `color/text/disabled` is
only for disabled controls (WCAG exempts them). `color/icon/faint` is never text.

### Brand (non-colour)

| Group | Tokens (vanGogh / Site) |
|---|---|
| Font roles | `font/display` Geist / Instrument Serif · `font/heading` Geist / Merriweather · `font/body` Geist / Merriweather · `font/ui` Geist / JetBrains Mono · `font/mono` Geist Mono / JetBrains Mono · `font/diagram` Geist / Instrument Sans |
| Type roles | `type/<role>/size`, `/line-height`, `/weight`, `/tracking` for display, heading-1…4, title, lead, body, body-small, quote, ui, label, code, caption, diagram (table below) |
| Spacing | `space/hairline` 2/2 (optical offsets: a link's underline, chip and inline-code vertical padding, a segmented track's inset) · `space/control-x` 12/16 · `space/control-gap` 6/8 · `space/inset/sm` 8/12 · `space/inset/md` 12/16 · `space/inset/lg` 16/24 · `space/stack/xs` 4/4 · `space/stack/sm` 8/8 · `space/stack/md` 12/16 · `space/stack/lg` 24/32 · `space/stack/xl` 32/56 · `space/gutter` 16/24 |
| Sizes | `size/control/sm` 24/28 · `size/control/md` 28/36 · `size/control/lg` 36/44 · `size/icon` 16 · `size/measure` 576 px / 38 rem · `size/page` 1152 px / 72 rem |
| Radii, strokes | `radius/control` 4/3 · `radius/container` 8/6 · `radius/full` · `stroke/default` 1 · `stroke/focus` 2 |

Group gaps are ≥ 1.5× item gaps (`space/stack/lg` vs `space/stack/md`), the design-sense grouping rule.

### Text styles (Styles)

| Style | vanGogh | Site (from the site's CSS) |
|---|---|---|
| `text/display` | Geist 48 / 1.1 / 600 | Instrument Serif 4 rem / 1.05, −0.03 em (index titles, 404) |
| `text/heading-1` | Geist 32 / 1.2 / 600 | Instrument Serif 3.4 rem / 1.06 (post titles) |
| `text/heading-2` | Geist 24 / 1.25 / 600 | Instrument Serif 1.9 rem / 1.25 (numbered section headings) |
| `text/heading-3` | Geist 20 / 1.3 / 600 | Merriweather 1.6 rem / 1.25 / 700 (prose h2) |
| `text/heading-4` | Geist 17 / 1.35 / 600 | Merriweather 1.25 rem / 1.35 / 700 (prose h3) |
| `text/title` | Geist 16 / 1.4 / 600 | Merriweather 1.125 rem / 1.4 / 700 (`.item-title`) |
| `text/lead` | Geist 18 / 1.45 | Instrument Serif italic 1.5 rem (role line, post deck) |
| `text/body` | Geist 16 / 1.6 | Merriweather 1.0625 rem / 1.75 (prose) |
| `text/body-small` | Geist 14 / 1.55 | Merriweather 1 rem / 1.6 (item descriptions) |
| `text/quote` | Geist 18 / 1.5 | Instrument Serif italic 1.25 rem / 1.5 (blockquote, notes) |
| `text/ui` | Geist 13 / 1.4 / 500 | JetBrains Mono 0.85 rem, 0.06 em (nav, footer, buttons) |
| `text/label` | Geist 12 / 1.35 / 500 | JetBrains Mono 0.75 rem / 500, 0.09 em, uppercase (eyebrows, meta) |
| `text/code` | Geist Mono 13 / 1.6 | JetBrains Mono 0.85 rem / 1.6 |
| `text/caption` | Geist 12 / 1.4 | JetBrains Mono 0.75 rem, 0.04 em (figcaptions) |
| `text/diagram` | Geist 13 / 1.35 | Instrument Sans 0.875 rem (mermaid labels) |

Effect styles: `effect/raised` (0 1 3, cards on hover, toasts) and `effect/overlay` (0 8 24, menus, popovers, dialogs;
docs/18's popover elevation), both coloured by `color/shadow/key`.

### Design-sense floor (measured by the test)

| Rule (design-skill-and-research-mode.md) | Result, all four Brand × Theme combinations |
|---|---|
| read-contrast: text ≥ 4.5:1 | 44 text pairs pass (washes over each of the 3 backdrops); lowest 4.54:1 (vanGogh: white on `color/bg/accent` #1473E6), 4.60:1 (Site: white on `color/bg/danger`) |
| non-text ≥ 3:1 (controls, focus, icons, checked fills) | 35 pairs pass; lowest 3.13:1 (Site Dark `color/border/control` on a well in a dialog), 3.14:1 (Site Light `color/icon/faint` = the site's --faint) |
| grp-rule: separators ≥ 1.15:1 | 5 pairs pass; lowest 1.16:1 (Site Light `color/border/subtle` = --rule-strong) |
| read-small: nothing under 12 px | every text style ≥ 12 px in both brands |
| reading text ≥ 16 px, line height 1.4–1.8 | `text/body` 16 px / 1.6 (vanGogh), 17 px / 1.75 (Site) |
| read-measure: 45–75 characters per line | `size/measure` ≈ 72 cpl in both brands (Merriweather's advance measured on the site; Geist's estimated) |
| act-primary: one primary action per view | the screens below each have at most one `Kind=primary` Button |

### Where the system departs from the site (and why)

The site is the source; these are the places the system is deliberately not a copy, each for a floor rule:

1. **`--faint` (#919195, 3.1:1) is never text.** The site sets the rail subtitle, email, footer, section numbers and
   pagination labels in it. Here those use `color/text/secondary`; --faint survives as `color/icon/faint` (ticks,
   middle dots, list markers — 3:1 is enough for non-text) and `color/text/disabled`.
2. **Secondary text is --muted deepened one step**, #737479 → #6B6C72 (5.2:1 on paper), so it still holds 4.5:1 on a
   hover wash or a well. --muted itself is 4.66:1 on bare paper only. The site already did this once (`--tertiary-ink`).
3. **`--rule` (#F8F8FB, 1.06:1) is not a separator.** `color/border/subtle` is --rule-strong (1.16:1).
4. **Control boundaries** get their own colour, #808187 (3.5:1 on a well): the site's search field underline is
   --rule-strong at 1.16:1 (WCAG 1.4.11 wants 3:1 for a field's boundary).
5. **Meta and eyebrow labels are 12 px**, not 0.68 rem (10.9 px): text under 12 px gets full contrast or isn't used.
6. **The reading column is 38 rem**, not 43 rem: ≈ 72 characters per line instead of ≈ 82 (45–75). The site's 43 rem
   aligns posts with the home page — an owner choice the AI should offer, not force (the skill's "note once" rule).
7. **Danger text is coral deepened** (#B83636); category tags keep --tertiary-ink (#CF4444, 4.6:1), so a tag never
   reads as an error.
8. **Dark theme.** The site has none; it is derived, not invented: the page is a deeper step of the ink family
   (#17181D), surfaces are the site's own code background (#1F2025), primary text is its own code foreground
   (#E1E1F0), links and accents are a lighter step of its purple (#A89AF7, 6.7:1), and the primary fill brightens to
   #7259F0 so a checked control still stands 3:1 off the surface. The site's palette is cool (Happy Hues #6: blue-grey
   ink, lavender dust); its one warm surface, the companies band #272722, is `color/bg/inverse` in Light.
9. **Moving content gets a pause control** (Marquee *Paused*/pause button): the site's band pauses on hover only.

vanGogh departs from docs/18 the same way, for the same floors: secondary text #A4A4A4 (#909090 is 4.31:1 on headers;
it holds 4.6:1 on a hovered menu row), accent text #75ADF1 (docs/18's `--ui-scope-text`, which holds on accent washes),
primary hover #0A5FC4 (white on docs/18's #2680EB is 3.91:1), which is also light accent text and links, and light
danger text #BE1F27 (both a step darker than Spectrum's #0D66D0 / #C9252D, so a callout or banner title holds 4.5:1 on
its wash over the #F7F7F7 canvas), control boundaries #808080 (the app's #3E3E3E outline is 1.4:1), success text #4CC296.
vanGogh's light theme is new (the app is dark-only in v1).

---

## 2. Components

Conventions. Property types are Figma's (`BOOLEAN`, `TEXT`, `INSTANCE_SWAP`, `VARIANT`) plus vanGogh's `SLOT` (docs/08:
a free-form children area inside an instance). A BOOLEAN binds a layer's visibility; an INSTANCE_SWAP lists its
preferred values. **Semantics** is D30's `semantics` (`role`, `label` source) and is what codegen and lint read.
Every interactive component has a `State` variant with a `focus` value that draws a `stroke/focus` ring in
`color/border/focus`, offset 2 px. Controls are at least `size/control/sm` (24 px) tall, `size/control/lg` on touch.
Unless stated, text is `color/text/primary` and secondary text `color/text/secondary`.

### C01 · Icon
16 px glyphs (Lucide-style, 1.5 px stroke). Semantics: decorative (hidden) unless the parent names it.
- `Glyph` VARIANT search · arrow-left · arrow-right · arrow-up · arrow-up-right · chevron-down · check · close · plus ·
  more · menu · info · warning · error · success · copy · pause · play · sun · moon · external · trash · sparkle
- Binds: size `size/icon`; stroke `color/icon/primary` (instances override to `color/icon/secondary`,
  `color/icon/success`, `color/icon/warning`, `color/icon/danger`, `color/text/on-accent`).

### C02 · Button
Semantics: role `button`, label = *Label*.
- `Kind` VARIANT primary · secondary · ghost · danger (default secondary); `Size` VARIANT sm · md · lg (md);
  `State` VARIANT default · hover · pressed · focus · disabled
- `Label` TEXT "Save"; `Leading icon` BOOLEAN false → `Leading icon ▸` INSTANCE_SWAP Icon (preferred: plus, check,
  sparkle, trash); `Trailing icon` BOOLEAN false → `Trailing icon ▸` INSTANCE_SWAP Icon (arrow-right, chevron-down,
  external)
- `Hold to confirm` BOOLEAN false (danger only; Decision Kit: destructive actions are held, never one click) — shows a
  progress fill in `color/bg/danger-hover` while held.
- Binds: height `size/control/sm`/`size/control/md`/`size/control/lg`; padding `space/control-x`; gap
  `space/control-gap`; radius `radius/control`; label `text/ui`.
  primary: `color/bg/accent` → hover/pressed `color/bg/accent-hover`, label `color/text/on-accent`.
  secondary: `color/bg/surface`, `stroke/default` `color/border/control`, hover `color/bg/hover`.
  ghost: no fill, hover `color/bg/hover`, pressed `color/bg/pressed`. danger: `color/bg/danger` →
  `color/bg/danger-hover`, label `color/text/on-danger`. disabled: label `color/text/disabled`, no fill change.
- One `Kind=primary` per view (act-primary).

### C03 · IconButton
An icon-only button. Semantics: role `button`, label = *Accessible label* (required).
- `Kind` VARIANT ghost · secondary; `Size` VARIANT sm · md · lg; `State` VARIANT default · hover · pressed · focus ·
  disabled; `Icon` INSTANCE_SWAP Icon (preferred: more, close, copy, pause, play, sun, moon); `Accessible label` TEXT
  "More actions"
- Binds: square `size/control/sm`/`size/control/md`/`size/control/lg`; radius `radius/control`; icon
  `color/icon/secondary` → hover `color/icon/primary`; fills as Button ghost/secondary.
- Shows a Tooltip with the label on hover and focus.

### C04 · Link
Semantics: role `link`, label = *Label*.
- `Kind` VARIANT inline · nav · back · forward · external · skip; `State` VARIANT rest · hover · focus · visited
- `Label` TEXT "Read the writing"; `Arrow` BOOLEAN (on for back/forward/external: ← → ↗)
- Binds Site: text `color/text/link` with a 1 px underline in `color/border/link`, offset `space/hairline` (the site's 3 px); hover text and
  underline `color/text/accent`. vanGogh: `color/text/link`, underline on hover. inline = the surrounding style; nav, back,
  forward = `text/ui`. skip: hidden until focused, then `color/bg/surface` with `color/border/subtle`, `text/ui`.
- The underline is the cue that marks a link inside prose (WCAG 1.4.1), not colour.

### C05 · TextField
Semantics: role `textbox` (`searchbox` when *Leading icon* is search), label = *Label* (or *Placeholder* when the
label is hidden, plus an accessible name).
- `Style` VARIANT boxed · underline (the site's `.field`); `State` VARIANT default · hover · focus · invalid · disabled
- `Label` TEXT "Email"; `Show label` BOOLEAN true; `Placeholder` TEXT "Search by title, description or tag";
  `Value` TEXT, shown instead of the placeholder by `Show value` BOOLEAN false / `Show placeholder` BOOLEAN true;
  `Help` TEXT ""; `Show help` BOOLEAN false; `Leading icon` BOOLEAN false → `Leading icon ▸`
  INSTANCE_SWAP Icon (search)
- Binds: height `size/control/md`; padding `space/control-x`; label `text/label` `color/text/secondary`, gap
  `space/stack/xs`; value `text/ui`; placeholder `color/text/secondary`; boxed: `color/bg/surface`, `stroke/default`
  `color/border/control`, radius `radius/control`; underline: bottom stroke only; focus `color/border/focus`; invalid
  `color/border/danger` with help in `color/text/danger` and an error Icon in `color/icon/danger`; icon
  `color/icon/secondary`.

### C06 · Select
Semantics: role `combobox`, label = *Label*.
- `Style` VARIANT boxed · underline; `State` VARIANT default · hover · focus · open · disabled
- `Label` TEXT "Topic"; `Value` TEXT "All topics"; `Inline label` BOOLEAN (the site's "TOPIC ▾" pair) ; `Options`
  SLOT (Menu items, shown when open)
- Binds: as TextField; chevron Icon `color/icon/secondary`; open list = Menu.

### C07 · Checkbox
Semantics: role `checkbox`, label = *Label*.
- `Checked` VARIANT false · true · mixed; `State` VARIANT default · hover · focus · disabled; `Label` TEXT; `Show
  label` BOOLEAN true; `Description` TEXT ""; `Show description` BOOLEAN false
- Binds: box 16 px, radius `radius/control`, `stroke/default` `color/border/control`, fill `color/bg/surface`;
  checked fill `color/bg/accent` with a check in `color/text/on-accent`; target ≥ `size/control/sm`; label `text/ui`,
  description `text/body-small` `color/text/secondary`.

### C08 · Radio
Semantics: role `radio` inside a `radiogroup`.
- `Selected` VARIANT false · true; `State` VARIANT default · hover · focus · disabled; `Label` TEXT; `Description` TEXT;
  `Show description` BOOLEAN false
- Binds: as Checkbox with `radius/full`; selected dot `color/bg/accent`.

### C09 · Switch
Semantics: role `switch`, label = *Label*.
- `On` VARIANT false · true; `State` VARIANT default · hover · focus · disabled; `Label` TEXT "Reduce motion"
- Binds: track 32 × 18, `radius/full`; off track `color/bg/sunken` with `stroke/default` `color/border/control`; on
  track `color/bg/accent`; thumb `color/bg/surface`.

### C10 · Tabs
Semantics: role `tablist`; each Tab role `tab`, selected = *Selected*.
- Tabs: `Style` VARIANT underline · segmented; `Tabs` SLOT (Tab instances)
- Tab: `Selected` VARIANT false · true; `State` VARIANT default · hover · focus · disabled; `Label` TEXT; `Count`
  BOOLEAN false → `Count ▸` INSTANCE_SWAP Tag
- Binds: label `text/ui`, rest `color/text/secondary`, selected `color/text/primary`; underline: 2 px indicator
  `color/border/accent`, bar `color/border/subtle`; segmented: track `color/bg/sunken`, `radius/control`, selected
  segment `color/bg/surface` with `effect/raised`.

### C11 · Tag
Category tags, filter chips, counts and statuses. Semantics: text; a removable filter chip is a `button`.
- `Kind` VARIANT category · filter · count · status; `Tone` VARIANT neutral · accent · success · warning · danger;
  `Label` TEXT "ML"; `Removable` BOOLEAN false; `Leading icon` BOOLEAN false → `Leading icon ▸` INSTANCE_SWAP Icon
- Binds: category (the site's `.tag`): no fill, `text/label`, `color/text/tag`, weight `type/label/weight`. filter:
  `color/bg/sunken`, `radius/full`, padding `space/inset/sm`. count/status: `radius/full`, tone fills
  `color/bg/accent-subtle`, `color/bg/success-subtle`, `color/bg/warning-subtle`, `color/bg/danger-subtle` with
  `color/text/primary`; neutral `color/bg/sunken`.

### C12 · Avatar
Semantics: image with alt = *Name*.
- `Size` VARIANT sm · md · lg (20 · 28 · 40); `Kind` VARIANT image · initials · ai; `Name` TEXT "Ankit Dwivedi";
  `Initials` TEXT "AD"; `Presence` BOOLEAN false
- Binds: `radius/full`; initials `text/label` on `color/bg/accent-subtle`; ai kind shows the sparkle Icon in
  `color/text/accent`; presence dot `color/icon/success` ringed in `color/bg/surface`.

### C13 · Tooltip
Semantics: role `tooltip`, describes its trigger.
- `Placement` VARIANT top · bottom · left · right; `Text` TEXT "Pause the band"; `Shortcut` BOOLEAN false →
  `Shortcut text` TEXT "⌘K"
- Binds: `color/bg/inverse`, `color/text/on-inverse`, `text/label`, padding `space/inset/sm`, radius
  `radius/control`.

### C14 · Divider
Semantics: role `separator` (decorative when only spacing groups).
- `Orientation` VARIANT horizontal · vertical; `Label` BOOLEAN false → `Label text` TEXT "or"
- Binds: `stroke/default` `color/border/subtle` (1.16:1 or more: a separator is seen or it isn't there); label
  `text/label` `color/text/secondary`.

### C15 · Progress
Semantics: role `progressbar` with value, or `status` when indeterminate.
- `Kind` VARIANT bar · spinner; `Determinate` VARIANT true · false; `Label` TEXT "Publishing 12 of 30"; `Show label`
  BOOLEAN true
- Binds: track `color/bg/sunken`, fill `color/bg/accent`, `radius/full`, height 4; label `text/label`
  `color/text/secondary`. Indeterminate motion has a reduced-motion version (a static half bar).

### C16 · Menu
Menus, select lists, the command menu. Semantics: role `menu` (`listbox` inside Select); items `menuitem`.
- Menu: `Items` SLOT (Menu item, Divider); `Search` BOOLEAN false → `Search ▸` INSTANCE_SWAP TextField
- Menu item: `State` VARIANT default · hover · selected · disabled; `Kind` VARIANT default · danger; `Label` TEXT;
  `Icon` BOOLEAN false → `Icon ▸` INSTANCE_SWAP Icon; `Shortcut` BOOLEAN false → `Shortcut text` TEXT "⌘D";
  `Description` BOOLEAN false → `Description text` TEXT
- Binds: `color/bg/raised`, `effect/overlay`, `radius/container`, padding `space/inset/sm`; item height
  `size/control/md`, padding `space/control-x`, label `text/ui`; hover `color/bg/hover`; selected
  `color/bg/accent-subtle` with a check Icon in `color/text/accent`; shortcut and description
  `color/text/secondary`; danger label `color/text/danger`.

### C17 · Dialog
Semantics: role `dialog` (`alertdialog` for destructive), label = *Title*.
- `Kind` VARIANT default · destructive; `Title` TEXT; `Body` TEXT; `Content` SLOT; `Actions` SLOT (Buttons: the yes
  and the no at equal weight, nothing pre-selected); `Close button` BOOLEAN true
- Binds: scrim `color/bg/scrim`; panel `color/bg/raised`, `effect/overlay`, `radius/container`, padding
  `space/inset/lg`, gap `space/stack/md`; title `text/heading-4`; body `text/body-small`.
- Destructive: the action names verb + noun and the consequence in real units ("Delete 'Poster' and its 14
  versions"); its Button is `Kind=danger` with `Hold to confirm`.

### C18 · Toast
One calm status line (Decision Kit). Semantics: role `status` (`alert` for errors).
- `Tone` VARIANT neutral · success · danger; `Message` TEXT "Deleted 'Poster'"; `Action` BOOLEAN false → `Action
  label` TEXT "Undo"; `Dismissible` BOOLEAN true
- Binds: `color/bg/raised`, `effect/raised`, `radius/container`, padding `space/inset/md`, `text/ui`; tone icon
  `color/icon/success` / `color/icon/danger`; action = Button ghost.

### C19 · Callout
The site's MDX callout and the app's banner. Semantics: role `note` (`alert` for danger, `status` for success).
- `Style` VARIANT editorial · banner; `Tone` VARIANT note · success · warning · danger; `Title` TEXT "Note"; `Show
  title` BOOLEAN true; `Body` SLOT; `Action` BOOLEAN false → `Action ▸` INSTANCE_SWAP Button; `Dismissible` BOOLEAN
  false
- Binds: note `color/bg/accent-subtle` (the site's --accent-weak), success `color/bg/success-subtle`, warning
  `color/bg/warning-subtle`, danger `color/bg/danger-subtle`; body `color/text/primary`. editorial: 2 px left rule
  in `color/border/accent`, title `text/label` in `color/text/accent`, body `text/body-small`, padding
  `space/inset/lg`. banner: tone Icon (`color/icon/success`, `color/icon/warning`, `color/icon/danger`), title
  `text/ui`, `radius/container`, padding `space/inset/md`.

### C20 · StateBlock
Empty, loading, no-results and error states (load-states: design them all).
- `State` VARIANT empty · loading · no-results · error; `Title` TEXT "Nothing matches that"; `Body` TEXT "Try a
  different word, or clear the filters."; `Icon` BOOLEAN true → `Icon ▸` INSTANCE_SWAP Icon; `Action` BOOLEAN true →
  `Action ▸` INSTANCE_SWAP Button
- Binds: title `text/title`, body `text/body-small` `color/text/secondary`, gap `space/stack/sm`, padding
  `space/stack/lg`; loading shows skeleton lines in `color/bg/sunken`, `radius/control`. Error says what happened and
  the next step, never "Oops".

### C21 · Card
Semantics: `article` when it links somewhere, with its title as label.
- `Kind` VARIANT plain · interactive; `State` VARIANT rest · hover · focus · selected; `Media` BOOLEAN true; `Content`
  SLOT; `Title` TEXT; `Meta` TEXT
- Binds: `color/bg/surface`, `stroke/default` `color/border/subtle`, `radius/container`, padding `space/inset/md`;
  hover `effect/raised`; selected `color/border/accent`; title `text/title`; meta `text/label` `color/text/secondary`.

### C22 · RailNav
The site's sticky rail (sections on home, contents on posts). Semantics: `navigation`, label "Page sections" /
"Post contents"; the current item has `aria-current`.
- RailNav: `Kind` VARIANT sections · contents; `Identity` BOOLEAN true (name + subtitle); `Name` TEXT "Ankit Dwivedi";
  `Subtitle` TEXT "AI researcher · writer"; `Items` SLOT (Rail items); `Email` BOOLEAN true → `Email text` TEXT
- Rail item: `State` VARIANT rest · hover · current · focus; `Number` TEXT "01"; `Label` TEXT "About"
- Binds: name `text/heading-4` in `font/display`; subtitle `text/label` `color/text/secondary` (the site uses --faint
  here); item: tick `color/icon/faint` 8 px → current 22 px `color/border/accent`, number `text/label`
  `color/text/secondary` → current `color/text/accent`, label `text/ui` `color/text/secondary` → hover/current
  `color/text/primary`; current is marked by tick length *and* colour, never colour alone. Email block above a
  Divider.

### C23 · Pagination
Semantics: `navigation` labelled "Pages".
- `Has previous` BOOLEAN true; `Has next` BOOLEAN true; `Page label` TEXT "Page 2 of 3"; `State` VARIANT default ·
  focus
- Binds: Links (back/forward) `text/ui`; label `text/label` `color/text/secondary`; gap `space/stack/md`.

### C24 · PageHeader
The top of every page. Semantics: `banner` region; the title is the page's `h1`.
- `Kind` VARIANT hero · index · article · error; `Back link` BOOLEAN true → `Back link ▸` INSTANCE_SWAP Link; `Title`
  TEXT; `Lead` BOOLEAN true → `Lead text` TEXT; `Intro` BOOLEAN false → `Intro text` TEXT; `Meta` BOOLEAN false →
  `Meta ▸` INSTANCE_SWAP MetaLine; `Links` SLOT (hero section links, project repo/live links)
- Binds: hero title `text/display` (the Devanagari name; `lang=hi`), index and error `text/display`, article
  `text/heading-1`; lead `text/lead` (`color/text/primary` in hero, `color/text/secondary` in article); intro
  `text/body` `color/text/secondary`; article header ends with `color/border/subtle`, padding-bottom
  `space/stack/lg`; top padding `space/stack/xl`.

### C25 · PageFooter
Semantics: `contentinfo`.
- `Kind` VARIANT site · post; `Copyright` TEXT "© 2026 Ankit Dwivedi"; `Links` SLOT (Links: "Back to top ↑", "←
  Writing", "Home")
- Binds: top `stroke/default` `color/border/subtle`; `text/ui` `color/text/secondary` (the site uses --faint);
  padding `space/stack/lg`.

### C26 · SectionHeading
Semantics: heading level 2 (eyebrow: level 2 or a label).
- `Kind` VARIANT numbered · eyebrow; `Number` TEXT "03"; `Title` TEXT "Writing"; `Show number` BOOLEAN true
- Binds: numbered: number `text/label` `color/text/secondary`, title `text/heading-2`, gap `space/stack/sm`, margin
  below `space/stack/lg`, section top `stroke/default` `color/border/subtle` and padding `space/stack/xl`. eyebrow
  (the site's `.eyebrow`): `text/label` `color/text/secondary`.

### C27 · EntryRow
A row in a list of writing, projects, focus terms, notes or contact lines. Semantics: `listitem`; the title is a
heading (h2/h3) with the link.
- `Kind` VARIANT post · project · focus · note · contact; `Density` VARIANT default · spacious; `State` VARIANT rest ·
  hover · focus; `Title` TEXT; `Description` BOOLEAN true → `Description text` TEXT; `Meta` BOOLEAN true → `Meta ▸`
  INSTANCE_SWAP MetaLine; `Stack` BOOLEAN false → `Stack text` TEXT "RUST · TYPESCRIPT"; `Linked` BOOLEAN true
- Binds: title `text/title` (posts on /blog: `type/heading-4/size`), underlined like Link (`color/border/link`, hover
  `color/text/accent`, 2 px); description `text/body-small` `color/text/secondary`; stack `text/label`
  `color/text/accent`; project and focus: two columns (9 rem / 12 rem + rest) with gap `space/stack/lg`; note: title in
  `text/quote` and a right-aligned date `text/label`; contact: a label column `text/label` `color/text/secondary` and a
  Link; separators `stroke/default` `color/border/subtle`; padding `space/stack/md` (spacious `space/stack/lg`).

### C28 · MetaLine
"July 2026 · 9 min read · ML". Semantics: text; the date is a `time`.
- `Date` TEXT "July 2026"; `Duration` BOOLEAN true → `Duration text` TEXT "9 min read"; `Tags` SLOT (Tag
  `Kind=category`), `Show tags` BOOLEAN true; `Link` BOOLEAN false → `Link ▸` INSTANCE_SWAP Link (GitHub ↗)
- Binds: `text/label` `color/text/secondary`; middle dots `color/icon/faint`; gap `space/stack/sm`.

### C29 · Code
Semantics: `code`; a block is a `figure` with its language as label.
- `Kind` VARIANT inline · block; `Code` TEXT; `Language` TEXT "python"; `Show language` BOOLEAN false; `Copy button`
  BOOLEAN true → IconButton (copy)
- Binds: inline: `text/code` at 0.86 em, `color/bg/sunken`, `radius/control`, padding `space/hairline` × `space/control-gap`. block: `color/bg/code`,
  `color/text/code`, `text/code`, `radius/container`, padding `space/inset/lg`; scrolls horizontally, never wraps.

### C30 · Figure
Images, diagrams (mermaid) and display math. Semantics: `figure` with *Caption* as its caption; images need *Alt*;
math is `math` with its TeX as the accessible text.
- `Kind` VARIANT image · diagram · math; `Media` SLOT; `Alt` TEXT; `Caption` BOOLEAN true → `Caption text` TEXT;
  `TeX` TEXT "\mathrm{Attention}(Q,K,V)=\mathrm{softmax}(QK^\top/\sqrt{d_k})V"
- Binds: caption `text/caption` `color/text/secondary` (the site uses --faint), gap `space/stack/sm`; diagram:
  `color/bg/surface` card with `stroke/default` `color/border/subtle`, `radius/container`, padding `space/inset/lg`,
  labels `text/diagram` in `font/diagram`; math: centred, scrolls horizontally on narrow screens; images
  `radius/control` and a fixed aspect ratio (nothing shifts as it loads). Inline math sits in running text at
  `type/body/size`.

### C31 · Blockquote
Semantics: `blockquote`, optional `cite`.
- `Quote` TEXT; `Cite` BOOLEAN false → `Cite text` TEXT
- Binds: 2 px left rule `color/border/subtle` (the site's --rule-strong), padding-left `space/inset/md`, `text/quote`
  in `color/text/secondary`; cite `text/label`.

### C32 · Table
Semantics: `table` with header cells (`columnheader`).
- Table: `Rows` SLOT (Table rows); `Caption` BOOLEAN false → `Caption text` TEXT
- Table row: `Kind` VARIANT header · body · last; `State` VARIANT rest · hover · selected; `Cells` SLOT
- Binds: header `text/ui` weight `type/title/weight`, bottom 2 px `color/border/subtle`; body `text/body-small`,
  rows separated by `stroke/default` `color/border/subtle` (none after the last); cell padding `space/inset/sm`;
  hover `color/bg/hover`; selected `color/bg/accent-subtle`; scrolls horizontally on narrow screens.

### C33 · Marquee
The companies band. Semantics: `region` labelled by its eyebrow; the duplicated half is hidden from assistive tech.
- `Paused` VARIANT false · true; `Label` TEXT "Companies I've worked with"; `Items` SLOT (Marquee items); `Pause
  button` BOOLEAN true
- Marquee item: `Logo` INSTANCE_SWAP (logo components); `Name` TEXT; `Show name` BOOLEAN false
- Binds: eyebrow = SectionHeading eyebrow; band `color/bg/inverse`, `radius/control`, padding `space/inset/sm`;
  names `text/ui` `color/text/on-inverse`; pause IconButton (pause/play) at the band's end, so touch and keyboard users
  can stop it (WCAG 2.2.2); reduced motion = static row.

### C34 · FilterBar
The listing toolbar on /blog and /projects. Semantics: `search` region.
- `Search` INSTANCE_SWAP TextField (underline, search icon); `Filters` SLOT (Selects: Topic, Sort); `Count` BOOLEAN
  true → `Count text` TEXT "9 essays"
- Binds: gap `space/stack/md` between rows and `space/stack/lg` between filters; count `text/label`
  `color/text/secondary` (the site uses --faint).

---

## 3. Screens

Twenty frames, built by `app-20.vangogh-script` into `app-20.vangogh` on this system as a library. Eleven are the user's
site as it is — its real pages, content and states, from `ankit-site/src` and its build — and nine are vanGogh app
screens chosen so every component is exercised. Their running text, headings and cells are text layers in the system's text styles with bound colours
(Figma's way; `ds_metrics` counts them as on the system). Each frame sets its modes (`explicitModes`); widths are vanGogh's
device presets, Desktop 1440 and Phone 393. On a phone, standalone links and selects are `size/control/lg` tall
(controls on touch, § 2).

**On no screen:** Pagination — the site has one page of posts (/blog lists all nine), so no screen of it shows a pager.

### S01 · Home
Site · Light · Desktop. `/`: rail (sections 01–06, email), hero (Devanagari name, role, intro; "Read the writing →"),
the companies band, About (six paragraphs), Current focus (term | gloss rows), Writing (the four newest posts with
date · reading time · tag, "All writing →"), Projects (the three selected, with tags, GitHub ↗ and stack, "All
projects →"), Notes (dated fragments), Contact (label | link rows), footer with "Back to top ↑".
**Components:** RailNav, PageHeader, Link, Marquee, SectionHeading, EntryRow, MetaLine, Tag, PageFooter.

### S02 · Home (phone, dark)
Site · Dark · Phone. The same page without the rail: the section links wrap under the intro; focus and project rows
stack (title over description).
**Components:** PageHeader, Link, Marquee, SectionHeading, EntryRow, MetaLine, Tag, PageFooter.

### S03 · Writing
Site · Light · Desktop. `/blog`: "← Ankit Dwivedi", "Writing", intro, the filter bar (search, Topic, Sort, "9 posts"),
all nine posts on its one page, footer.
**Components:** PageHeader, Link, FilterBar, TextField, Select, Icon, EntryRow, MetaLine, Tag, PageFooter.

### S04 · Writing — no results
Site · Light · Desktop. `/blog` with "kubernetes" typed and Topic = ML: "Nothing matches that. Try a different word,
or clear the filters." in place of the list; the count reads "0 of 9" (the site's own wording).
**Components:** PageHeader, Link, FilterBar, TextField, Select, Icon, StateBlock, PageFooter.

### S05 · Writing (phone, dark)
Site · Dark · Phone. `/blog` on a phone: the back link, header, the wrapping filter bar and the nine posts.
**Components:** Link, PageHeader, FilterBar, TextField, Select, Icon, EntryRow, MetaLine, Tag, PageFooter.

### S06 · Post — How Transformers Work
Site · Light · Desktop. `/blog/how-transformers-work`: contents rail, "← Writing · Home", meta (July 24, 2026 · 7 min
· ML), title, deck, the whole post: prose with h2s, three display formulas, two Python blocks, three diagrams (the
mermaid flows, drawn), the attention-weights figure (the site's SVG; here the figure's media placeholder) and the
ordered list; the post footer.
**Components:** RailNav, Link, PageHeader, MetaLine, Tag, Figure, Code, PageFooter.

### S07 · Post — What Agents Forget (phone, dark)
Site · Dark · Phone. `/blog/what-agents-forget`: no rail; header, the editorial callout ("Working definition"),
prose with a bulleted list, the post footer.
**Components:** Link, PageHeader, MetaLine, Tag, Callout, PageFooter.

### S08 · Projects
Site · Light · Desktop. `/projects`: header, filter bar ("9 projects"), "Selected" and "Everything else" eyebrow
groups of two-column project rows (title | description, date · tags · GitHub ↗, the stack in accent).
**Components:** PageHeader, Link, FilterBar, TextField, Select, Icon, SectionHeading, EntryRow, MetaLine, Tag, PageFooter.

### S09 · Project — Atlas
Site · Light · Desktop. `/projects/atlas`: contents rail, "← Projects · Home", meta with tags, title, deck, GitHub ↗
and the stack, the prose with the rung table, the footer.
**Components:** RailNav, Link, PageHeader, MetaLine, Tag, Table, PageFooter.

### S10 · Not found
Site · Light · Desktop. `/404`: "404", "This one got away.", two paragraphs, recovery links "Read the writing · Home ·
Contact", footer.
**Components:** PageHeader, Link, PageFooter.

### S11 · Home — keyboard and reduced motion
Site · Light · Desktop. The first screen of `/` for a keyboard user with reduced motion: the skip link shown and
focused, the rail's "02 Current focus" focused, the companies band static (the site stops it under reduced motion;
it has no pause button).
**Components:** Link, RailNav, PageHeader, SectionHeading, Marquee.

### S12 · vanGogh — Files
vanGogh · Dark · Desktop. Files: tabs Recent / Shared / Trash with counts, search, "New file" (the one primary), a grid
of file cards (thumbnail, name, edited time, collaborators), a card's ⋯ menu open (Open, Duplicate, Move to
project…, Delete), a tooltip on the grid/list toggle.
**Components:** Tabs, Tag, TextField, Button, IconButton, Card, Avatar, Menu, Divider, Tooltip, Icon.

### S13 · vanGogh — Files, first run
vanGogh · Dark · Desktop. No files yet: what vanGogh is, "New file" and "Open a folder", a link to the reference design
system.
**Components:** Tabs, TextField, Button, IconButton, StateBlock, Link, Icon.

### S14 · vanGogh — Sign in
vanGogh · Light · Desktop. Hosted mode: email, "Send magic link" (primary), "or", "Continue with GitHub", then the sent
state as a success banner.
**Components:** TextField, Button, Link, Divider, Callout, Icon.

### S15 · vanGogh — Settings ▸ Appearance
vanGogh · Dark · Desktop. Settings tabs; Theme radios (Dark · Light · System); Density as a segmented control; switches
for Reduce motion and High contrast (with a tooltip); UI font size; "Show measurement labels"; Reset / Save.
**Components:** Tabs, Radio, Switch, IconButton, Select, Checkbox, Divider, Button, Tooltip.

### S16 · vanGogh — Variables
vanGogh · Light · Desktop. Local variables of this system: collection tabs, a mode select, search, a table with the
modes as columns (each value shown in its own theme with its alias chip), a row's ⋯ menu, a tooltip on a scope icon.
**Components:** Tabs, Select, TextField, Table, Tag, IconButton, Menu, Tooltip, Icon.

### S17 · vanGogh — Publish library
vanGogh · Light · Desktop. The publish dialog: a warning banner (contrast failures in Site · Dark), the changed items
with checkboxes, change tags and use counts, a progress bar while publishing, Cancel / Publish (primary).
**Components:** Dialog, Checkbox, Table, Tag, Callout, Progress, Button.

### S18 · vanGogh — AI run review
vanGogh · Dark · Desktop. A finished AI run: the AI and when, the request quoted, progress, the verification record
(D32) with honest numbers (2 new lint findings, 0 contrast failures, 1 unbound colour), the changed markup, Accept /
Reject at equal weight (with its shortcut), the toast after accepting with Undo.
**Components:** Avatar, MetaLine, Blockquote, Progress, Tag, Callout, Code, Button, Toast, Tooltip.

### S19 · vanGogh — Delete file
vanGogh · Dark · Desktop. "Delete ‘Poster’ and its 14 versions": a danger banner with the consequence, the name typed
to confirm, Cancel and Delete held to confirm (danger) at equal weight; the toast after it, with Undo.
**Components:** Dialog, Callout, TextField, Button, Toast.

### S20 · vanGogh — Command menu
vanGogh · Dark · Desktop. ⌘K over the editor: search, grouped results (Commands with shortcuts and a "Recent" tag,
Components, Files) with the highlighted item on the hover wash, and the loading state while files are searched.
**Components:** Menu, TextField, Tag, Icon, Divider, StateBlock.
