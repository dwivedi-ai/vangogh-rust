---
name: bind-tokens
description: Tokenize the selection — bind its raw colours, sizes and radii to the design system's variables and give its text the text styles, without changing how it looks.
scope: selection
mode: suggest
tools: [markup.apply, variable.bind, style.apply]
---
## Steps
1. Read the selection with get_outline: raw values show as hex colours and numbers; bound ones show as {variable/name}.
2. run_lint the selection: for each raw colour, gap, padding or corner radius that a variable has exactly, it names the variable (the fix binds it) or, when several have that value, lists them.
3. Choose each colour's variable among those, by its description in the <design-system> block (a card's background is color/bg/surface, not color/bg/raised, even when both are white); a colour lint names nothing for stays raw.
4. Give a text layer the text style whose size and weight it already has.
5. Write it all in one markup_apply that patches the layers by id: <Frame id="…" fill="{color/bg/surface}" stroke="{color/border/subtle}" radius="{radius/container}"/>, <Text id="…" style="text/body" fill="{color/text/primary}"/> (only the attributes you bind or style).

## Rules
- Nothing may look different afterwards: bind only where the variable's value equals the raw value. Where nothing in the system matches, leave the raw value and name it in the summary (layer, property, value) so the designer can decide.
- Where the system has semantic variables (color/…) for a value, bind those rather than primitives.
- Don't move, resize or restyle anything else.
