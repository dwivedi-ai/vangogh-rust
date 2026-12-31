# 18 — UI Theme (application chrome)

The look of vanGogh's own interface: dark, quiet neutrals in the style of pro tools, with saturated
**Adobe-style accents** for selection, focus, and state. This is the theme of the *app*. It is not
related to the designs users make, which have their own variables ([08](08-components-styles-variables.md)).

## Neutrals (surfaces & text)

| Token | Hex | Used for |
|-------|-----|----------|
| `--ui-canvas` | `#1E1E1E` | Workspace canvas background, app background, input wells |
| `--ui-panel` | `#262626` | Panels, floating toolbar, popovers, menus |
| `--ui-header` | `#2D2D2D` | Panel headers, tab bars, section headers, screen header chips |
| `--ui-border` | `#3E3E3E` | Panel borders, dividers, input outlines, separators |
| `--ui-text` | `#E1E1E1` | Primary text, active icons, values |
| `--ui-text-muted` | `#909090` | Secondary or inactive text, labels, placeholder, inactive icons |

## Accents (interaction & state)

| Token | Hex | Adobe origin | vanGogh usage |
|-------|-----|--------------|------------|
| `--ui-accent` | `#1473E6` | Selection / active focus | Canvas selection outline and handles, focus rings, primary buttons, active tool, active tab indicator |
| `--ui-accent-hover` | `#2680EB` | Accent hover | Hover on primary buttons, canvas **hover outline**, selected-row highlight in lists |
| `--ui-accent-live` | `#2680EB` | Playhead / CTI (cyan blue) | **Live AI activity**: the AI's cursor, the element it is working on, run progress line |
| `--ui-scope` | `#5298ED` | In/Out work-area bar (periwinkle) | **AI scope and suggestions**: scope region of a run, suggestion ghost outlines, reference chips, links and accent text |
| `--ui-warning` | `#F5A623` | Render warning / pending (amber) | Pending review, unsaved or syncing, usage warnings, missing fonts, "needs input" |
| `--ui-success` | `#2D9D78` | Rendered / realtime (emerald) | Applied, saved, connected, adapter healthy, lint pass |
| `--ui-danger` | `#D7373F` | Unrendered / dropped frames (ruby) | Errors, failed runs, destructive actions, rate-limit stop, **measurement and spacing redlines** (Figma convention) |

### Derived tokens (computed, not new colors)

| Token | Value | Purpose |
|-------|-------|---------|
| `--ui-hover` | `color-mix(in srgb, #E1E1E1 6%, var(--ui-panel))` | Row and button hover on panels |
| `--ui-pressed` | `color-mix(in srgb, #E1E1E1 10%, var(--ui-panel))` | Pressed and selected rows |
| `--ui-accent-subtle` | `color-mix(in srgb, #1473E6 18%, var(--ui-panel))` | Selected layer row, active toolbar button background |
| `--ui-scope-subtle` | `color-mix(in srgb, #5298ED 14%, transparent)` | Fill of AI scope region and suggestion highlight |
| `--ui-text-disabled` | `color-mix(in srgb, #909090 60%, var(--ui-panel))` | Disabled controls |
| `--ui-text-muted-header` | `#969696` | Muted text on header surfaces (tab bars, neutral badges): 4.66:1 on `#2D2D2D` (session 3 axe pass) |
| `--ui-scope-text` | `color-mix(in srgb, #5298ED 80%, #FFFFFF)` | Periwinkle **text** on `--ui-scope-subtle` fills (scope badges, `/skill` tags): 4.8:1 instead of 3.8 |
| `--ui-on-accent` | `#FFFFFF` | Text and icons on accent fills |

## Contrast check (WCAG 2.x)

| Pair | Ratio | Verdict |
|------|-------|---------|
| Text `#E1E1E1` on canvas / panel / header | 12.8 / 11.6 / 10.5 | ✅ AAA |
| Muted `#909090` on canvas / panel | 5.2 / 4.7 | ✅ AA |
| Muted `#909090` on header `#2D2D2D` | **4.31** | ⚠️ just under AA for small text → header labels use `--ui-text-muted-header` `#969696` (4.66 ✅) |
| White on accent `#1473E6` (primary button) | 4.54 | ✅ AA |
| White on accent hover `#2680EB` | 3.91 | ⚠️ OK for bold or ≥ 14px button labels (transient hover state) |
| Accent `#1473E6` as text on panel | 3.33 | ❌ for text. ✅ for outlines, handles, focus rings (≥ 3:1) |
| Periwinkle `#5298ED` as text on panel | 5.10 | ✅ Use this for links and accent text |
| Amber `#F5A623` on panel | 7.47 | ✅ Text OK. Use dark text (`#1E1E1E`, 8.2) on amber badges |
| Emerald `#2D9D78` on panel | 4.47 | ⚠️ Icons and badges. Pair with primary text for messages |
| Ruby `#D7373F` on panel | 3.25 | ❌ for small text. Use for icons, outlines, and fills. Error *messages* use primary text + ruby icon. White on ruby = 4.66 ✅ for buttons |

## Canvas overlay colors

| Overlay | Color |
|---------|-------|
| Selection outline, handles, marquee | `--ui-accent` (marquee fill 10% alpha) |
| Hover outline (Move and Select elements tools) | `--ui-accent-hover` |
| Smart guides and snapping lines | `--ui-danger` (Figma-like red guides) |
| Distance measurements (Alt) and redlines | `--ui-danger` with a white label on ruby |
| Auto layout padding and gap handles | `--ui-accent` striped at 20% |
| Component / instance indicators | Reserved: `#9747FF`-style purple is Figma's convention. **Open decision:** keep a purple for components, or use `--ui-scope`. Proposed: keep a separate component color, since users rely on it |
| AI working target + AI cursor | `--ui-accent-live` with a soft pulse |
| AI run scope region | `--ui-scope` dashed outline + `--ui-scope-subtle` fill |
| AI suggestion ghosts (changed / added / removed) | `--ui-scope` solid / dashed / struck-through |
| Comment pins | `--ui-panel` pin with avatar. Unresolved = `--ui-accent` ring |
| Screen header label | `--ui-text-muted`, active screen `--ui-text` |

## Typography & sizing (chrome)

- Font: **Geist Sans** (variable, self-hosted from the `geist` npm package) for all UI. **Geist
  Mono** for code, tool-call steps, IDs, and numeric readouts where alignment matters. Inputs use
  `font-variant-numeric: tabular-nums`. 11px for labels and tabs, 12px for values and lists, 13px
  for titles.
- Line height 16px for 11–12px text. Panel row height 32px. Compact density option 28px.
- Icons: 16px, 1.5px stroke (Lucide-style, a custom set later). Inactive `--ui-text-muted`,
  active `--ui-text`, selected `--ui-accent`.
- Radius: 4px for controls, 8px for panels and popovers, 12px for the floating toolbar.
- Elevation: popovers and the floating toolbar get `0 8px 24px rgb(0 0 0 / 0.45)` + 1px
  `--ui-border`.
- Focus: 2px `--ui-accent` ring, offset 1px, on every focusable control.

## Implementation

- Tokens live in `packages/ui/theme/tokens.css` as CSS custom properties. The engine overlay
  renderer reads the same values (passed to Rust at startup and on theme change), so canvas
  overlays and chrome always match.
- **Dark is the default and only theme in v1.** The token names are semantic, so a light theme
  can be added later by redefining the values.
- High-contrast mode: bumps `--ui-text-muted` to `#B0B0B0` and borders to `#5A5A5A`.
