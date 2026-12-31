---
name: polish-hierarchy
description: Make the screen's visual hierarchy clearer — an evident reading order, consistent emphasis for each role, supporting content that recedes.
scope: screen
mode: suggest
---
## Steps
1. Read the screen with get_outline and the <style> block: which text is a title, body, label or caption; which buttons are primary or secondary.
2. Decide the order a person should read it in: what is most important, what supports it, what can recede.
3. Adjust only presentation to match that order, with the emphasis tools this design already uses: size and weight steps, contrast, grouping and spacing, and effects (node.setEffects) only where the design already expresses depth with them. If there is a preferred next step, make it easy to find among its alternatives.
4. Use node.applyStyle to give elements of the same role the same look, and node.replaceColor when one off-palette color should become an existing one.

## Rules
- Keep the content and the layout structure; don't add or remove layers.
- Reuse values the screen already uses before introducing new ones. The target is design-sense's att-focal, act-primary, read-steps and read-contrast.
- Summarise the hierarchy you aimed for and the main changes.
