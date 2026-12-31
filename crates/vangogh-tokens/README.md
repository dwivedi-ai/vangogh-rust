# vangogh-tokens

Design-token interchange for vanGogh ([docs/08 § Variables](../../docs/old-docs/08-components-styles-variables.md),
TODO P5.7, PLAN-P5-P6 5.B1). It has a neutral token model that mirrors docs/08 variables, W3C DTCG
JSON import and export, Figma REST variables JSON import, CSS custom properties and
Tailwind v4 `@theme` import, and exports to CSS custom properties, Tailwind (v4 and v3), SwiftUI and
Jetpack Compose. It depends only on serde, serde_json and thiserror, not on the document model. It
does no I/O, and its output is deterministic.

## API

```rust
use vangogh_tokens::*;

let set: TokenSet = from_dtcg(&json)?;                        // one file (vanGogh's or any DTCG file)
let set = from_dtcg_files(&[DtcgFile { collection: "Theme", mode: "Dark", json: &text }, …])?;
let json: String = to_dtcg(&set)?;                            // one file, modes in $extensions.mode
let set = from_css(&stylesheet)?;                             // custom properties + Tailwind v4 @theme
let set = from_figma_variables(&json)?;                       // GET /v1/files/:key/variables/local
set.validate()?;                                              // Err(Vec<Error>): every problem, one line each
let lit: Literal = set.resolver().resolve(&id, &modes)?;      // modes: collection id → mode id
to_css(&set)?; to_tailwind_v4(&set)?; to_tailwind_v3(&set)?;
to_swiftui(&set, &modes)?; to_compose(&set, &modes, "VanGoghTheme")?;
css_name(&var); swift_name(&var); kotlin_name(&var);          // platform names
```

All importers validate their result, and all exporters validate their input first. Errors come
back as `Vec<Error>`, and `join_errors` gives one line per error.

## Model

- `TokenSet { collections: [Collection { id, name, modes: [Mode { id, name }], default_mode, variables }] }`
- `Variable { id, name, kind, values_by_mode: {mode id → Value}, scopes, code_syntax, description }`
  - `name` is the slash path, for example `color/action/primary`. This is the same name that codegen's
    `Provider::token` returns.
  - Ids are unique across the set; names are unique per collection (Figma allows the same name in two
    collections). Where two collections share a name, the CSS, Swift and Kotlin names of those variables
    take the collection's name (`--site-color-bg`, `appColorBg`); every other name stays plain. One DTCG
    file names a token by its path, so exporting such a set to one DTCG file is an error naming them.
  - `scopes` are opaque strings: vanGogh defines the scope vocabulary. `None` = not said (every
    scope, Figma's default); `Some([])` = none (plumbing that pickers never offer).
  - `code_syntax` is a map from `Platform` (Web, Ios, Android) to a name.
- `Value` is either `Literal(..)` or `Alias(variable id)`. The fields of a shadow or typography
  composite are `Value`s too, so each field can alias another token.
- `Kind` is one of `Color`, `Number`, `String`, `Boolean`, which are vanGogh's variable kinds, or one of
  the DTCG kinds `Dimension`, `FontFamily`, `FontWeight`, `Duration`, `Shadow`, `Typography`.

### Rules

- **Colors** are sRGB with float channels from 0 to 1, as in `vangogh_schema::Color`, so you copy
  the four fields across.
  - Byte conversion: a channel's byte is `round(clamp(v) × 255)`, and a byte reads back as `byte / 255`.
  - Hex length is decided by the rounded alpha byte. If it is 255, hex has 6 digits; otherwise it has 8
    (`#RRGGBBAA`), in uppercase. So a = 0.999 gives `#000000` (finding D1).
- **Dimensions** have a unit of `px` or `rem`. SwiftUI and Compose have no rem, so 1 rem = 16 pt/dp.
  A px value is a point in SwiftUI and a dp in Compose.
- **Names** follow the DTCG rules. Each `/`-separated segment must be non-empty, must not contain
  `.`, `{` or `}`, and must not start with `$`.
- **Platform names** match vangogh-codegen's `css_var` and `member_name` exactly (for example
  `--color-action-primary` and `colorActionPrimary`), unless the variable's code syntax sets the name.
  If two variables would get the same platform name, that exporter returns an error.
- **Validation** checks:
  - names
  - duplicate ids and names
  - modes: missing, unknown, duplicate, and a default mode that isn't one of the collection's modes
  - type mismatches, including an alias to a variable of another kind and composite fields
  - value ranges and non-finite numbers
  - code syntax
  - alias cycles

  An alias resolves in its target collection's own mode (docs/08 § Resolution). So a cycle is
  reported only if some combination of active modes really loops. For example, `a(Light) → b` and
  `b(Dark) → a` inside one collection is not a cycle.

## Formats

| Format | Import | Export | Round trip |
|--------|--------|--------|------------|
| DTCG JSON (one file, or a file per mode) | `from_dtcg`, `from_dtcg_files` | `to_dtcg` | Lossless |
| Figma REST variables JSON | `from_figma_variables` | — (vanGogh serves its variables as this JSON, see 3. below) | Keeps ids, names, modes, values, aliases, scopes, code syntax |
| CSS custom properties | `from_css` | `to_css` | The same declarations come back (ids, collection names, scopes, descriptions and typography grouping are not in CSS) |
| Tailwind v4 `@theme` CSS | `from_css` | `to_tailwind_v4` | As CSS |
| Tailwind v3 `tailwind.config.js` | No (it is JavaScript; its values are the `var()`s of `to_css`) | `to_tailwind_v3` | — |
| SwiftUI, Jetpack Compose | No | `to_swiftui`, `to_compose` | — |

## DTCG

- **Format**: Design Tokens Format Module 2025.10.
- **Export** writes 2025.10 value objects, for example
  `{"colorSpace":"srgb","components":[…],"alpha":…,"hex":"#RRGGBB"}` and `{"value":16,"unit":"px"}`.
- **Import** also accepts the earlier string forms (`"#1473e6"`, `"16px"`, `"200ms"`) and font weight
  names (`"bold"`).
- **Types**: `string` and `boolean` are not DTCG types, but Figma and Tokens Studio write them, so they
  are read and written.
- **Inherited and inferred types**: a group's `$type` applies to the tokens inside it. A token with no
  type that is an alias takes its target's type.
- **Name that is also a group**: `color/bg` next to `color/bg/hover` is written as the group's `$root`
  token and aliased as `{color.bg.$root}`.
- **Modes (decision)**: export writes **one file**.
  - `$value` holds the default mode.
  - When a collection has more than one mode, `$extensions.mode` holds every mode by name (the
    Terrazzo/Cobalt convention).
  - `$extensions.vangogh` holds the collections with their mode ids and default mode (at the root), and
    each token's `id`, `collection`, `scopes` and `codeSyntax`.
- **Modes on import**: both forms are read.
  - One file: without `$extensions.vangogh`, the file becomes one collection named "Tokens". Its modes are
    the `mode` keys in order of first appearance, and the first one is the default. A token with no entry
    for a mode uses its `$value` for that mode.
  - A file per mode (`from_dtcg_files`, the form Figma exports). Ids are the names.
- **Round trip**: `from_dtcg(to_dtcg(set))` gives back exactly the same variables, collections, modes
  and ids. Two things are tested:
  - The golden file re-imports to the fixture.
  - A property test checks that random sets round-trip, that export is idempotent, and that every alias
    resolves to the same literal in every mode before and after.

  Variable order follows the groups, so variables that were interleaved across groups come back grouped.
- **Not supported**: other `$type`s (`cubicBezier`, `border`, `gradient`…), color spaces other than
  `srgb`, `$ref` aliases, and `$extends`. Using any of these gives an error that names it.
- **Ignored**: group `$description`, `$deprecated`, and other vendors' `$extensions`.
- **Strings**: a string value that is exactly `{…}` cannot be exported, because DTCG would read it as an
  alias and has no escape for it.
- **Float parsing**: the crate enables serde_json's `float_roundtrip` feature, so numbers round-trip
  bit for bit. This makes JSON float parsing correctly rounded across the workspace.

## CSS and Tailwind v4 import

`from_css` reads a whole stylesheet (for example the app's `globals.css`) and keeps only its theme
variables. The other rules, `@import`, `@source`, `@keyframes` and so on are skipped.

- **Default values** are custom properties on `:root`, `html` or `:host`, and in Tailwind v4
  `@theme` blocks (also `@theme inline`). `@layer` blocks are read through.
- **Modes** override the defaults. Each of these is a mode:
  - `[data-theme~="dark"]` or `[data-theme="dark"]`, optionally after `:root` or `html`
  - a class: `.dark`, `:root.dark` or `html.dark`. A lone `.x` rule is a mode only when it
    redeclares a default variable, so component rules like `.card { --pad: 12px }` are not tokens.
  - `@media (prefers-color-scheme: dark) { :root { … } }`

  A rule that lists the root and a mode (`:root, [data-theme~="light"]`, as `to_css` writes the
  default mode) makes that mode the default.
- **Collections.** Variables set in no mode go to the collection "Tokens", with the single mode
  "Default". Variables with the same modes and the same default mode go to "Theme" ("Theme 2", …).
  - The default mode is the one declared together with the root. Otherwise it is the first mode
    whose value equals the root value. Otherwise a mode "Default" is added that holds the root value.
    For example, `:root { --bg: #fff } .dark { --bg: #000 }` gives the modes Default and dark.
  - Ids are the names. Mode names are as written in the selector.
- **Kinds** come from the value:
  - colors: hex, `rgb()`, `rgba()`, `hsl()`, `hsla()`, `oklch()` and `transparent`. They are
    converted to sRGB and clipped to its gamut.
  - `px` and `rem` lengths are dimensions; `ms` and `s` are durations.
  - Plain numbers are numbers. Under `--font-weight-*` they are font weights.
  - `true` and `false` are booleans.
  - A quoted string is a string. Under `--font-*` or `*-font-family`, or where a font family list
    is used for the same variable or an alias of it, it is a one-family font family.
  - Font family lists, `box-shadow` layers (they need a color; a unitless `0` is `0px`), and
    `var(--x)` as an alias.
- **Names.** A property in a Tailwind namespace whose kind fits that namespace becomes a group:
  `--color-blue-500` becomes `color/blue-500` and `--font-sans` becomes `font/sans`. Any other
  property keeps its name, so `--paper` becomes `paper`. If `css_name` of the name would not give
  the property back (for example `--Brand_X`), the property is kept as Web code syntax, so export
  writes the property exactly as it was.
- **Descriptions.** A comment on the same line, after a declaration's `;`, becomes its description.
- **Errors** (`Error::Css`, `--a (line 12): …`). Each of these is an error, never silently dropped:
  - a value of an unsupported kind: `calc()`, `em`, `var()` with a fallback, `color-mix()`,
    named colors
  - a mode variable without a default value
  - a selector list that mixes theme and other selectors
  - theme variables inside other at-rules (`@media (min-width)`, `@supports`)
  - unbalanced braces
  - an alias to an undefined property
  - kinds that differ between modes

  Tailwind namespace resets (`--color-*: initial`) are not tokens and are skipped.
- **Round trip.** A property test exports random sets with `to_css` and `to_tailwind_v4`, imports
  them, and checks that every declaration (property × mode, with aliases as `var()`) comes back.
  It also checks that export after import is a fixed point.

  What is lost:
  - colors to 8 bits per channel (CSS hex)
  - ids, collection names and mode names (modes come back with the kebab-case names of the
    selectors)
  - scopes, and code syntax other than Web
  - descriptions
  - typography (it comes back as its five properties)
  - font weights outside `--font-weight-*` (they come back as numbers)

**The user's site** (`~/Documents/dwivedi-ai/ankit-site`, `src/styles/global.css`, copied to
`tests/fixtures/ankit-site.css`). The site uses Tailwind v4, but defines its theme on `:root` and
has no `@theme`. It imports to one collection, "Tokens", with one mode, "Default", and 19
variables:
- 4 font families: `font/serif`, `font/sans`, `font/body`, `font/mono`
- 15 colors: `paper`, `dust`, `ink`, `ink-2`, `muted`, `faint`, `rule`, `rule-strong`,
  `link-rule`, `accent`, `accent-weak`, `tertiary`, `tertiary-ink`, `code-bg`, `code-fg`. Two of
  them have alpha.

The 13 colors that have a comment on the same line get it as their description. Golden: `tests/golden/ankit-site.tokens.json`.

## Figma REST variables

- **Shape.** The response of `GET /v1/files/:key/variables/local`:
  `{"status", "error", "meta": {"variableCollections", "variables"}}`. Import also accepts the
  `meta` object on its own.
- **Types.** Figma's four types map to vanGogh's: `COLOR` (`{r, g, b, a}`, 0–1), `FLOAT` (number),
  `STRING` and `BOOLEAN`. An alias is `{"type": "VARIABLE_ALIAS", "id": …}`.
- **Kept exactly:** collection, mode and variable ids, names, the default mode, values and
  aliases, scopes, code syntax (`WEB`, `iOS` and `ANDROID`) and descriptions.
- **Order.** Variables follow their collection's `variableIds`, then file order.
- **Scopes.** `["ALL_SCOPES"]`, Figma's default (or no `scopes`), reads as unsaid; an empty list
  stays empty (offered nowhere).
- **Not kept:** `key`, `remote`, and `hiddenFromPublishing`. Variables with `deletedButReferenced`
  are imported like the others, so aliases to them still resolve.
- **Validation.** Import validates the set like every importer. So a Figma `WEB` code syntax that
  is not a custom property (for example `theme.colors.bg`) is an error. So is an alias to a
  library variable that is not in the file.

## Code exports

| Export | Output |
|--------|--------|
| `to_css` | A `:root` block per collection's default mode. With more than one mode, it also writes a `[data-theme~="<mode>"]` block for each mode, including the default, so that a subtree can switch back. Aliases become `var(--…)`. `~=` lets one element choose a mode in each collection, for example `data-theme="brand-b dark"`. Set every collection's mode on the same element: a custom property's `var()` is resolved where it is declared. |
| `to_tailwind_v4` | Variables whose name falls in a Tailwind namespace go in `@theme`: `color-`, `spacing-`, `radius-`, `text-`, `font-weight-`, `font-`, `leading-`, `tracking-`, `shadow-` and `breakpoint-`, each with a matching kind. The other variables go on `:root`. The mode blocks are as in `to_css`. |
| `to_tailwind_v3` | `tailwind.config.js` with a `theme.extend` entry for each namespaced variable, as `var(--…)`. For example `--color-action-primary` becomes `colors["action-primary"]`. Use it together with `to_css`. |
| `to_swiftui` | `extension Color` (`Color(.sRGB, …)`) and `extension CGFloat`, for one mode selection, with aliases resolved. |
| `to_compose` | `object VanGoghTheme { object colors / dimens / numbers }`, for one mode selection, with aliases resolved. Codegen's Compose output references `VanGoghTheme.colors.<member>`. |

Composite and text values in CSS:
- A shadow uses `box-shadow` syntax.
- A typography token becomes five properties: `--x-font-family`, `-font-size`, `-font-weight`,
  `-letter-spacing` and `-line-height`.

The native exports include only colors, dimensions and numbers.

Golden files: `tests/golden/`. To regenerate them, run
`VANGOGH_UPDATE_GOLDEN=1 cargo test -p vangogh-tokens --test golden`.

## Integration (lane A)

1. **Variables ↔ TokenSet.**
   - The two map field for field. vanGogh's `Number` variables can become `Dimension` (px) when their
     scopes are sizes.
   - Import applies through registered commands (`variable.*`) in one transaction. New ids come from
     the session id generator, and aliases are remapped.
2. **Import/export UI and endpoints.**
   - Server endpoints take or return DTCG text, Figma variables JSON and the CSS, Tailwind, Swift
     and Kotlin strings. A CSS import (`from_css`) covers both plain custom properties and
     Tailwind v4 `@theme`.
   - Errors are shown as `join_errors`.
   - Imported ids are names (CSS) or Figma ids, so import remaps them to fresh ids, as in 1.
3. **Figma variables ↔ vanGogh's variables (D30).**
   - vanGogh's variables are Figma-shaped, so the server serves `/variables/local` straight from
     the document (`vangogh_commands::token_export::figma_variables_local`).
   - `hiddenFromPublishing` is not in `TokenSet`. Carry it beside the set when the round trip
     goes through this crate.
4. **Reference design system (D34, 5.B3).** Brand "Site" is `from_css` of the site's
   `global.css`: 19 variables, 15 colors and 4 font families, in one mode. The site has no
   `@theme` and no dark mode. For Brand × Theme, the site's values fill the Site brand, and its
   Theme modes alias them.
5. **Codegen tokens provider.**
   - `Provider::token(node, prop)` = `set.variable(binding id).name`. `StyleValue::Token.fallback` =
     `set.resolver().resolve(id, &modes)`, where `modes` is the node's nearest explicit mode for each
     collection.
   - Codegen derives `--kebab(name)` and `member_name(name)`, which matches this crate unless a
     variable has code syntax. To honor code syntax, codegen should take the platform names from
     `css_name`, `swift_name` and `kotlin_name`. Codegen's names module can then call this crate
     instead of duplicating it.
   - Codegen's SwiftUI output uses asset-catalog colors (`Color("name")`). Switch it to
     `Color.<swift_name>` to use `to_swiftui`.
