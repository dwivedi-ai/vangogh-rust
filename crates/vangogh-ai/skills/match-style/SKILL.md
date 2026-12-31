---
name: match-style
description: Make the selection follow the style of the rest of the screen (colors, type, radius, spacing).
scope: selection
mode: suggest
---
## Steps
1. Read the whole screen around the selection with get_outline to learn its style: palette, font sizes and weights, corner radii, spacing.
2. Read the selection and compare.
3. Restyle the selection so it uses the same values as similar elements elsewhere on the screen.

## Rules
- Only change the selection. Reuse existing values exactly instead of inventing new ones.
- Summarise which properties you aligned with which existing elements.
