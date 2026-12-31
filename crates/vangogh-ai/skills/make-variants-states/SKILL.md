---
name: make-variants-states
description: Turn the selected main component into a component set with State variants (default, hover, pressed, disabled — focus for controls), each styled from the design system.
scope: page
mode: suggest
---
## Steps
1. Read the selected component with get_outline (if it is a plain frame, make it a component first with component_create).
2. States make it a control: give it its role first (node_setProperties {ids: [id], properties: {semantics: {role: "button"}}}, or the control it is — checkbox, tab, link…), so every variant made from it has it.
3. Add the variant property: component_addProperty {id, name: "State", type: "variant", defaultValue: "default"} — a lone main becomes a set whose variant is State=default.
4. Add one variant per state with variant_add {id: the set}, then name each new value (variant_add calls it Variant2) with component_editProperty {id: set, key: "State", renameValue: {from: "Variant2", to}}: the states the request or the system names (commonly hover, pressed, disabled, and focus for anything that takes keyboard focus).
5. Style each variant from the system: use its variables for each state (for example color/bg/hover, color/text/disabled, color/border/focus). Bind by patching each variant's layers by id in one markup_apply (<Frame id="…" fill="{color/bg/hover}"/>, <Text id="…" fill="{color/text/disabled}"/>). Where the system has nothing for a state, choose values that fit the component and name them in the summary.

## Rules
- Keep the default variant exactly as it was, and every variant the same size and structure (instances switch between them keeping their overrides).
- Values are lowercase words; the default variant stays top-left.
