---
name: insert-instance
description: Place a component of the file's design system in the selection and set its properties (variant, texts, icons).
scope: selection
mode: suggest
---
## Steps
1. Find the component in the <design-system> block (its id, its properties and their values). If none fits the request, say so in the summary instead of drawing one.
2. Read the selected frame with get_outline to see where it goes (its auto layout, what is next to it).
3. Place it: markup_apply with <Instance component="Name" Prop="value"/> inside the frame, or run_command instance_create {component: id, parent, position} then instance_setProperties with the property names.
4. Set every property the request implies: the variant (Kind, Size, State…), its texts (Label…), booleans that show icons or parts, and instance swaps (an icon from the component's preferred values).

## Rules
- An instance, never a copy of the main's layers or a look-alike frame: it follows the system when it changes.
- Change an instance through its properties; override a layer inside it only when no property does it, and never detach it.
- Keep the frame's layout: in auto layout, set the position (slot) instead of x/y; a full-width instance gets w="fill".
