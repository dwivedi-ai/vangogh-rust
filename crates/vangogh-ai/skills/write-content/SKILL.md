---
name: write-content
description: Replace placeholder text in the selection with realistic, concise copy.
scope: selection
mode: suggest
tools: [text.setContent]
---
## Steps
1. Read the selection with get_outline and work out what each text layer is for (heading, label, button, helper text…).
2. Replace placeholder or lorem-ipsum text with realistic copy that fits the product and the role of each layer, with text_setContent.

## Rules
- Keep text about as long as the original so it still fits its box.
- Buttons: a verb ("Continue", "Save changes"). Labels: a noun. Headings: short and specific.
- Change text only.
