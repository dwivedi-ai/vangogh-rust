---
name: rename-layers
description: Give layers clear, semantic names (e.g. "Email field", "Primary button") instead of "Rectangle 12".
scope: selection
mode: suggest
tools: [node.rename]
---
## Steps
1. Read the selection with get_outline.
2. For every layer with a generic name (Rectangle 3, Frame 12, Ellipse, Text 4…), choose a short, semantic name based on its role, its text, and its position in the hierarchy.
3. Rename with node_rename. Keep names that are already meaningful.

## Rules
- Use Title case words, no numbers unless they mean something ("Step 2").
- Text layers can simply use their text, shortened to a few words.
- Change names only; never move or restyle anything.
