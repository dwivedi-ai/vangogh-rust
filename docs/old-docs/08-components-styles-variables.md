# 08 — Components, Styles & Variables

The design-system layer. This is what separates a drawing tool from a product design tool, and
it gives AI the vocabulary to make *on-system* designs.

## Components

### Concepts

| Concept | Definition |
|---------|------------|
| **Main component** | A `Component` node whose subtree is the source of truth |
| **Instance** | An `Instance` node referencing a component, plus **overrides** and **property values** |
| **Component set** | A `ComponentSet` holding variant components. Each variant has property values like `size=lg, state=hover` |
| **Component property** | A typed knob declared on a component (set): `Boolean`, `Text`, `InstanceSwap`, `Variant`, `Slot` |
| **Override** | A per-instance change to a property of a node inside the instance |

### Storage: materialized instances (D28)

The shapes are Figma's REST ones (D30; `crates/vangogh-schema/src/component.rs`):

```rust
pub struct InstanceData {                          // on Instance nodes
    pub component_id: NodeId,                      // a Component (a library main lives in Definitions)
    pub component_properties: Map<PropKey, Value>, // "Label#12:3" → "Buy now", "Size" → "lg"
    pub overrides: Map<OverrideKey, Vec<PropPath>>,// "2:5;3:7" → ["fills", "text.characters"]
    pub is_exposed_instance: bool,
}
// every layer inside an instance: instance_source: Vec<NodeId>  (source ids from the outermost
// instance's main down through nested instances — Figma's `I<inst>;2:5;3:7`)
```

- An instance's layers are **real nodes** copied from its main, so every consumer sees plain
  layers. The values live on them; `overrides` records which properties the instance changed,
  keyed by the source path (stable when the copies are re-made with new ids).
- `Doc::apply` keeps instances in step with their mains in the same transaction (5.4), after
  variables and styles and before layout.
- Instances hold only materialized layers; a **slot** frame (`componentPropertyReferences.slot`)
  holds the instance's own. A deleted main leaves its instances as they are, shown as missing
  their main (derived, `Doc::main_component`).

Implementation (5.4): the instance pass is `vangogh-doc/src/instances.rs`; edits inside instances are
recorded by `vangogh-commands/src/overrides.rs` (every command's ops pass through it, like raw edits
that unbind variables); commands `component.create` (⌥⌘K: a frame or group becomes the component
in place, anything else is wrapped), `component.createMultiple`, `instance.create`,
`component.restore`.

- **Override units.** `overrides` lists units, not raw paths (`vangogh_schema::override_path`): a
  node property (`fills`, `size`, `visible`, `name`, `boundVariables` …), except text, auto layout
  and nested instances, overridden field by field (`text.fontSize`, `autoLayout.gap`,
  `instance.componentId` = a nested swap, `instance.componentProperties`). A text's characters,
  style ranges and paragraphs are one unit, `text.characters` (custom text keeps its styling).
  The instance itself is the empty key `""` (Figma lists it under the instance's id).
- **What comes from where** (`vangogh_doc::inherit`): the instance's own place — position,
  resizing in its parent, constraints, visibility, lock, its component and property values;
  everything else from its main, overridable. Inside: positions are placed by the pass (the
  source's, or by the source's constraints when the instance or a parent is resized — Figma);
  constraints, vector paths and property wiring come from the source and can't be overridden.
  Sizes that auto layout or text sizing own are left to the layout pass. Bound and styled values
  are resolved in the instance's modes (a Card in a Dark frame shows Dark).
- **Order.** The pass runs on the instances whose main (or nested mains) changed or that changed
  themselves, instances inside a main before the instances of that main, then layout; again
  while layout changes a main (a hugging main grew). Materialized layers get ids derived from
  the instance and their path (sessions ≥ 2³¹, `DERIVED_SESSIONS`), Figma-like: every replica
  running the pass mints the same ids. A raw edit of an instance's layer that no command
  recorded as an override is put back by the pass.
- **Component properties.** Values set on an instance apply to its main's own layers (text →
  characters, boolean → visibility, instance swap → the nested instance's component), then
  overrides. Unset properties show the main's layer as it is (its value is the default). Editing
  a wired text or visibility inside an instance sets the property instead of overriding (Figma).
- **Restore** (`component.restore`) rebuilds the main from the chosen instance under the old ids
  (its layers' too, so every instance links up again), beside the instance: Figma restores it
  where it was, but vanGogh doesn't keep deleted layers. Overridden values of that instance become
  the main's; restore from the instance with the fewest overrides.
- **Lifecycle** (5.5, `vangogh-commands/src/instances.rs`): `instance.resetOverrides` (an instance:
  every override, orphaned ones included, and its property values — Figma's Reset all changes,
  which reverts nested swaps too; a layer inside: that layer's, a nested instance's with its
  layers'; `units` = Reset ▸ property), `instance.pushToMain` (overrides written into the main —
  into its nested instances as their overrides — then cleared; not from an instance inside a
  component, as in Figma), `instance.detach` (⌥⌘B: a frame with the same layers, looks and
  places; nested instances stay instances, placed by hand, taking the overrides that reach into
  them; detaching a nested instance detaches the ones around it, Figma). Detached layers get new
  ids and lose their property wiring. `Doc::go_to_main` answers Go to main component (an
  instance's main; a layer's source in the innermost main) — a query, not a command.
- **Variants and properties** (5.6, `vangogh-commands/src/variants.rs`):
  `componentSet.combineAsVariants` (names `Size=Sm, State=Hover` keep their properties;
  `Button/Primary/Large` gives a set "Button" with Variant, Property 2, …; other names
  Property 1; the components stay where they are inside a set with Figma's dashed purple border,
  20 px around them — Figma's default padding is unconfirmed, U13), `variant.add` (a lone main
  becomes a set with Property 1 = Default; the copy goes below with Variant2, Variant3, …),
  `component.addProperty` (variant on a lone main makes a set) / `editProperty` (rename keeps
  the `#id`; default; variant value rename and reorder; preferred values; slot settings) /
  `removeProperty` / `bindProperty` (Figma's apply-property icon; the layer takes the default)
  / `setDescription` / `setExposed`, and `instance.setProperties` (by name or key; on a nested
  instance it is an override of the outer one). **A property's default is what the main's wired
  layer shows**: editing one edits the other, and an instance that doesn't set a property shows
  the main as it is. Variant values aren't stored on instances (the component is the variant).
  A variant switch is a swap with Figma's carry rule: overrides go to the layer with the same
  name path (else the one layer of that name); a non-text one only if that property was equal in
  the old and new variant. Deviation: removing a set's last variant property is refused (Figma
  deletes the set; vanGogh asks for that explicitly).
- **Swap and slots** (5.7): `instance.swap` (Figma's swap: overrides go to same-named layers —
  all of them for a swap, text only with `carry: "textOnly"`, which is what a drop from the assets
  panel does; a nested instance's swap is an override of the outer one). The new layers are
  built by the command (as the pass would) so carried values sit on them in the same step.
  `component.convertToSlot` (⇧⌘S; non-frames are wrapped in a new frame first, Figma's Wrap in
  new slot). An instance's slot content is its own; it moves to the new main's slot of the same
  name on a swap or variant switch (Figma's behaviour there is unconfirmed, U10: vanGogh keeps it).
- A main may not end up inside a main or instance; the store checks that once per transaction,
  not per op, so restoring a version can move a frame into a main before moving a main out of it.

### Propagation rules

1. Editing a main component updates every instance, except properties that the instance overrides.
2. Overrides survive component edits if their target still exists. Orphaned overrides are kept
   (hidden) for undo safety and purged on "reset".
3. **Swap preservation:** when swapping an instance to another component (or variant), overrides
   transfer to nodes with the same **name path** (else the only layer of that name: Figma says the
   name matters more than the structure). This is what makes variant switching keep your custom
   label text.
4. Position of instance children is **not** overridable (it comes from the main, through
   constraints when the instance is resized), nor are layer order, constraints and adding or
   removing layers (slots excepted). Sizes are: the instance's and its fixed-size layers' (Figma,
   research § 4 [H-compfund]; this rule said otherwise before 5.4).
5. Detaching converts the expanded instance into plain nodes. Nested instances stay instances.
6. Cycles (a component containing an instance of itself, directly or through other components)
   and mains inside mains or instances are rejected by `Doc::apply`.
7. Swap preservation is narrower in Figma than rule 3 says (research `figma-design-system-parity.md`
   §4): layer names must match, and a non-text override survives a variant switch only if that
   property had the same value in the old and the new variant (5.7 follows Figma).

### Component properties

| Type | Binds to | Example |
|------|----------|---------|
| Boolean | `visible` of a layer | "Show icon" |
| Text | `characters` of a text layer | "Label" |
| Instance swap | `component_id` of a nested instance (with preferred values) | "Icon" |
| Variant | Selects which variant of the set | `size: sm/md/lg` |
| Slot (P1) | Free-form children area inside an instance | "Content" |

Nested instances can **expose** their properties on the parent instance's panel.

### Editor UX

- Create component (`Cmd+Alt+K`), create multiple, combine as variants, add a variant (duplicates
  with an auto-incremented property).
- Instance panel: variant dropdowns, property controls, "Reset all overrides", "Go to main",
  "Detach", "Swap instance" (searchable, preview).
- Main component canvas badge. Variant grid layout helper for component sets.
- Warnings: instance of a deleted or missing component shows a placeholder plus "restore component".

## Styles

Named, reusable bundles of properties. Nodes reference them by ID.

| Style type | Contents |
|------------|----------|
| Color / paint | `Vec<Paint>` (solids, gradients, images) |
| Text | Font family/style/size, line height, letter/paragraph spacing, case, decoration, OpenType features |
| Effect | `Vec<Effect>` |
| Grid | `Vec<LayoutGrid>` |

- Styles can reference **variables** (e.g. a text style whose size is `type/body/size`).
- Applying a style replaces the property and keeps a link. Editing the local property detaches
  the link (UI shows it).
- Styles are organized with `/` groups (`Brand/Primary/500`), and have descriptions and ordering.

Implementation (5.3): commands `style.create` (from a layer's fills/strokes/text/effects/grids —
the layer becomes linked and its variables on that property move onto the style — or from values),
`style.update`, `style.apply` (fill styles to fills or strokes; text styles only on text, grid
styles only on frames; the layer's own variables on that property give way), `style.detach`,
`style.rename`, `style.reorder` (within its type), `style.delete`. The derive pass
(`vangogh-doc/src/resolve.rs`) writes a linked layer's property from its style with the style's
variables resolved **in the layer's modes** (a text style bound to `type/body/size` follows the
frame's Brand), then the layer's own bindings. A text style sets the base style (characters,
alignment, ranges stay the layer's). Token import turns typography tokens into text styles and
shadow tokens into effect styles with their aliases bound (`variable.import`).

- **Raw edits detach** the link of the property they change (`vangogh-commands/src/bindings.rs`; for
  text, only a change of the text-style fields detaches — typing new characters doesn't).
- **Detaching or deleting** keeps the values exactly, and the style's variables stay bound on the
  layer (`style.paints.0.color` → `fills.0.color`). Binding a variable to a styled property detaches
  that style. Figma detaches the same way; whether it keeps the style's variables on the layer is
  unconfirmed (research U16), vanGogh keeps them so a detached layer stays on the system.
- A number bound to a line height set in **percent** reads as a multiple of the font size (1.5 =
  150 %, as unitless CSS and DTCG line heights are); in px it is px. Unconfirmed in Figma.

## Variables (design tokens)

Collections and variables are nodes in the `Definitions` subtree (D27), in Figma's
`/variables/local` shapes (`crates/vangogh-schema/src/variables.rs`):

```rust
// VariableCollection node: name = node.name; its variables are its children
pub struct CollectionData { modes: Vec<{modeId, name}>, default_mode_id, hidden_from_publishing }
// Variable node: name = node.name ("color/bg/surface"; slash = groups; no . { }), unique in its collection
pub struct VariableData {
    resolved_type: Boolean | Float | String | Color,
    values_by_mode: Map<ModeId, Literal | {type: "variableAlias", id}>,  // one per collection mode
    scopes: Vec<Scope>,            // Figma's 24; absent = [allScopes]; allScopes/allFills exclusive
    code_syntax: {web?, android?, ios?},
    description, hidden_from_publishing,
}
```

Mode ids are minted from the session counter like node ids (they name no node). Limits follow
Figma: 40 modes per collection (names ≤ 40 characters), 5000 variables per collection.

### Resolution

Order inside `Doc::apply` (D29): **variables → styles → instances → layout**; each pass stores
its results on the nodes in the same transaction.

1. A node property with a binding (`boundVariables {propPath → variable}`) looks up the variable.
2. The **active mode** for that variable's collection is the nearest ancestor (frame, section,
   page) with an explicit mode for the collection. Otherwise it is the collection default.
3. Aliases are followed (with cycle detection at write time) and resolved in the alias target's
   own collection mode context.
4. The resolved value is **stored** on the bound property. Changing a mode on a frame re-resolves
   only that subtree; changing a variable re-resolves its users (`Ref::Variable` index).
5. Styles may bind variables to their own values (`style.text.fontSize`); style values then flow
   to the style's users, then into instances.

Implementation (5.2): `vangogh-doc/src/resolve.rs` (`Doc::active_mode`, `Doc::resolve_variable`, the
pass), checked against `vangogh_tokens::Resolver` as an oracle (`vangogh-doc/tests/variables.rs`). The
pass re-resolves what a transaction can reach: layers whose bindings changed, the users of changed
variables through every variable aliasing them, all users of a collection whose modes or default
changed, the bound layers under a changed mode choice, and layers moved into another mode context.
Numbers are clamped to the property's range (opacity 0–1, sizes ≥ 0, font weight 1–1000; Figma
clamps too); line height and letter spacing take px.

### Editing (5.2 commands)

`variable.createCollection` / `renameCollection` / `deleteCollection`, `variable.addMode` (copies
the first column, or `copyFrom`: Figma's Duplicate mode) / `renameMode` / `removeMode` /
`setDefaultMode` (the default is the left-most column), `variable.create` (the first variable of a
file creates "Collection" with "Mode 1") / `rename` / `setValue` (one mode or all; literal or
alias) / `setScopes` / `setCodeSyntax` / `setDescription` / `setHidden` / `delete`,
`variable.bind` / `unbind`, `node.setMode` (`null` = Auto), `variable.import` (DTCG, DTCG file per
mode, Figma REST JSON, CSS / Tailwind v4: new collections in one transaction, fresh ids, aliases
remapped; `vangogh_commands::tokens`).

- **Raw edits unbind** (Figma, research § 8): every command's ops pass through
  `vangogh-commands/src/bindings.rs` — a bound property the command changes loses its binding, one it
  leaves as it was keeps it. Bindings on list items (`fills.2.color`) follow their paint, effect or
  grid when the list is reordered, inserted into or shortened (matched by value; two identical
  paints are interchangeable). Pasted layers keep bindings and mode choices that exist in the file.
- **Binding a width or height** makes that axis fixed (hug/fill and text auto-size give way), as
  in Figma.

**Deviations from Figma** (deliberate, 5.2):
- `variable.bind` refuses a variable whose scopes don't offer it for the field. Figma's scopes only
  filter its pickers (a plugin can bind anywhere); vanGogh's pickers filter the same way, so the
  manual flow is identical, and the command keeps agents on the system. Files from elsewhere with
  out-of-scope bindings still load.
- Deleting a variable that is in use unbinds its layers (they keep their values) and turns aliases
  to it into the literal they resolved to (the target's mode where it shares the alias's
  collection, else its default). Figma keeps such a variable as `deletedButReferenced`; vanGogh has
  undo and version history instead of hidden half-deleted variables.
- Mode count is capped at 40 per collection (Figma's REST limit; Figma's plans allow 10/20).
- Unconfirmed defaults (research U17): a new collection's mode "Mode 1", new variables named by
  type ("Color", "Color 2") with white / 0 / "" / true.

### Common setups this must support

- **Primitives → semantic tokens:** `blue/500` (primitives) ← `color/action/primary`
  (semantic, modes: light/dark).
- **Multi-brand × theme:** a brand collection (Brand A/B) plus a theme collection (light/dark).
- **Density / responsive:** a spacing collection with modes compact/comfortable, or
  mobile/tablet/desktop.
- **Content:** string variables for localization previews (EN/DE/JA modes).

### Bindable properties (foundation)

Fills, stroke colors, stroke weight, corner radii, width/height, min/max, gap, padding, opacity,
visibility (boolean), text characters (string), font family/style/size, line height, letter
spacing, paragraph spacing, effect color/offset/radius/spread, layout grid values, and component
property values.

### Import / export

- **W3C Design Tokens (DTCG) JSON** import/export with mode mapping.
- CSS custom properties export (`:root` + `[data-theme=dark]`) and Tailwind theme export
  (also used by code generation).

## Libraries

- D31 (local, Phase 5): publishing snapshots definitions and components (key = the item's node
  id) into `<project>/.vangogh/libraries/<fileId>/<version>.json`; consumers **copy** used items into
  their `Definitions`, tagged `library {fileKey, key, version}`, so files stay self-contained.
- Any file can **publish** its components, styles, and variables as a library version (Phase 6).
- Consumers reference library items by stable keys. Expansion uses the cached published version.
- Updates show as "Library updates available" with a per-item diff. Accepting is a transaction
  (undoable).
- Phase 5 (local only): the same mechanism works within a file and across files opened locally,
  using file-level keys, so Phase 6 only adds the publish/subscribe service.

## Why this matters for AI later

- Components with **descriptions and typed properties** become tools an agent can "call"
  ("insert Button, variant=primary, label='Save'") instead of drawing rectangles.
- **Variables with scopes** constrain an agent to valid tokens ("only `space/*` for gap").
- **Reverse indexes** (where is this token or component used?) enable safe system-wide refactors.
