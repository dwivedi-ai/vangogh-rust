# Maintaining the Atelier theme

The application uses Geist and Geist Mono from the UI package. Its appearance is independent of the active document’s own variables, including any Payment preview modes. The root element receives the saved theme and density before the workspace gates mount, so menus and dialogs inherit them too. A saved high-contrast preference migrates to Dark high contrast. The system preference for increased contrast upgrades Dark automatically.

## Update the source

1. Edit the **Theme** or **Density** collection or the Geist styles in Atelier. Keep application definitions separate from sample artwork.
2. With the local design instance running, use `pnpm --filter @vangogh/web theme:export` to regenerate [design-system.css](../packages/ui/src/theme/design-system.css). Use `pnpm --filter @vangogh/web theme:export --check` to compare without writing. The export reads only Atelier’s token endpoint. Ordinary builds and tests use the committed CSS without the server.
3. Review the diff and export warnings. The native exporter substitutes a line height of 1.2 for Auto. It omits case, so only the labels needing it should apply text-transform. The converter turns CSS pixel typography values into rem and preserves unitless density values.
4. Map public roles in [tokens.css](../packages/ui/src/theme/tokens.css). Bind a control to `--ui-control`, a row to `--ui-row`, an icon to `--ui-icon` and ordinary gaps to `--ui-inline`, `--ui-stack`, `--ui-inset` or `--ui-panel-gap`. These follow density. Use `--ui-focus-color` for a colour and `--ui-focus` for the focus shadow.
5. For dimensions without a density binding choose an existing primitive in [scale.css](../packages/ui/src/theme/scale.css). The common unit tracks root text size. Keep hairlines in CSS pixels. A repeated constraint belongs in a semantic alias, as with the inner menu radius. Use the shared row measurement hook for a virtual list.

## Sizes, states and fields

These rules come from the DS-05, DS-06 and DS-07 studies on Atelier page `76:44`. Follow them in new work instead of choosing local values.

**Control sizes.** Every size follows density.
- **Workspace pages:** inline actions and fields use `--ui-control` (32 px, compact 24). Page actions use the control size plus `--ui-space-4` (36 px, compact 28). Navigation rows are 40 px, and coarse pointers get 44 px.
- **Editor:** controls stay at 32 px and dense actions at 24 px. Toolbar tools are 56 px.

**States.** Each state has one visual job, and a component never invents its own pairing.
- **Current location** in a navigation list: a filled pill on `--ui-pressed` with primary text at weight 600 and the icon in the accent. It stays distinct from hover (`--ui-hover`) and from selection.
- **Selected:** `--ui-accent-subtle` with primary text. The surface alone marks it: no leading bars, side stripes or inset edges. Canvas objects keep their selection outline and handles.
- **Active tool:** `--ui-selection-fill` with `--ui-on-accent`. The tile, or the whole split tool, owns the fill, and every label, icon and companion inside it inherits the foreground.
- **Highlighted** menu or command row: accent fill with `--ui-on-accent`, which everything inside inherits.
- **Keyboard focus:** an opaque 2 px `--ui-focus-color` outline with a 2 px offset. It is never the same treatment as selection.
- **Disabled:** full-opacity `--ui-text-disabled`. Never use the disabled colour for secondary information.

**Semantic colour.**
- Violet means AI, cyan means scope and nothing else, the review colour means pending suggestions, and green means applied.
- For readable semantic text, use the text roles `--ui-ai-text`, `--ui-scope-text`, `--ui-selection-text`, `--ui-review-text`, `--ui-success-text`, `--ui-danger-text` and `--ui-component-text`. Each is 55% semantic colour mixed with primary text.
- Keep the raw roles for marks, icons and artwork.

**Text fields.** Inputs, number fields, field selects, search launchers, the composer and multi-line editors share the `--ui-field-*` roles.
- **At rest:** a soft fill and a quiet edge.
- **On hover:** a slightly stronger fill and edge.
- **On focus:** a crisp `--ui-field-focus` edge and a 3 px zero-blur halo (`--ui-field-ring`). High contrast uses 4 px plus an inset 2 px edge.
- **Caret and selection:** blue.
- **Invalid:** shows its danger edge only when the field is not focused.
- Add a new field to the shared block rather than giving it its own background, border or focus colour.

**Verification.** The contrast scanner measures every route and state in all three themes. AA failures must stay at zero. A strict 7:1 pass is advisory: placeholder and shortcut text on field fills is intentionally lighter.

## Layout and overlays

[metrics.ts](../packages/ui/src/theme/metrics.ts) holds the editor layout and numeric offsets consumed by Radix. Vite emits editor measurements as rem variables and resolves query conditions during PostCSS processing, including imports. For instance, write `@media (max-width: --workspace-narrow)` or `@container (max-width: --panel-narrow)`. Add keys to the typed map to extend that vocabulary.

Use flex, grid and wrapping to accommodate the actual content before adding a breakpoint. Position overlays relative to their trigger, using measured bounds for native canvas coordinates. Keep user-defined colours, document sizes, zoom, paths and pointer calculations in their original units.

## Checks

- `pnpm --filter @vangogh/web typecheck` includes [the style guard](../apps/web/scripts/check-styles.mjs). It scans application and UI stylesheets, JSX overlay dimensions, inline style literals and token references. Theme sources, generated assets, document data, measured expressions and canvas positioning are separate. Review computed values manually where static checking cannot follow an expression.
- Inspect the six combinations on a normal and narrow window. Test keyboard focus, long names, actual popovers, variable-height text, disabled actions and virtualized lists. Compare representative colours against Atelier before changing a reference screenshot.
