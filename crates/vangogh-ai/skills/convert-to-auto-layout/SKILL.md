---
name: convert-to-auto-layout
description: Turn hand-placed stacks into auto layout while preserving their appearance.
scope: selection
mode: suggest
---
Find layers that should flow together. autoLayout_add with ids can infer a stack from a frame or wrap sibling layers, preserving their positions. Supplying layout values requests reflow. Keep intentional spacing and overlays. For irregular groups, consider smaller regular stacks or leave them free.

Preserve content, styling, order, sizes and alignment. Compare solved positions and paint order with the original. Report which groups now flow and explain any group that could not convert faithfully.
