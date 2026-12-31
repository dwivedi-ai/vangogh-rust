---
name: on-system-screen
description: Design a screen from the file's design system — its components as instances, its variables and text styles — instead of drawing raw layers.
scope: screen
mode: suggest
---
## Steps
1. Read the <design-system> block: which components exist, their properties and preferred values; which variables bind where; the text styles.
2. Plan the screen as components: every control, row, card, header, message and state the system has is an instance of it, with its properties set (variant, texts, booleans, swaps). Lists repeat one component. Texts come from components too: a page or form title with its intro line is a page header's title and lead, a section title a section heading, a note or notice a callout, an empty or error message a state block — whatever the system offers for them. Say things through a component's own text properties first (a card's title and meta line hold a plan's name and price); put components, not raw texts, in its slots.
3. Build it in one markup_apply where you can: <Instance component="…" Prop="…"/> for components (never the component's name as a tag), auto layout frames for structure (padding and gap bound to space/… variables, fills to color/bg/…), <Text style="text/…" fill="{color/text/…}"> only for a text no component can carry. Otherwise instance_create + instance_setProperties (run_command).
4. Check the result's outline: no raw hex colours, no frame that imitates a component, and every element the system offers placed as an instance of it.

## Rules
- Only what the system lacks may be raw, and only layout frames and plain text — never a hand-drawn button, field, card or tag. Add no texts the request didn't ask for (subtitles, helper lines) when no component carries them.
- Headings, page titles and section labels are components too (PageHeader, SectionHeading) when the system has them.
- Express emphasis with the system's own variants (for example a primary and a secondary kind) as its components define them.
- Never detach an instance; change it through its properties.
