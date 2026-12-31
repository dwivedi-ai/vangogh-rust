---
name: make-responsive
description: Make a screen adapt to the widths it needs to support.
scope: screen
mode: suggest
---
Identify what should flow, wrap, stretch, stay fixed or follow an edge. Use the brief, project breakpoints, device variants and actual content to decide where to check.

Use auto layout for related items that move together. autoLayout_add can infer a regular stack from current positions. Use node_setLayout to control sizing, bounds and absolute children. Use node_setConstraints for pinned or scaling free layers and overlays.

Preserve content, appearance and order at the current size. Check wrapping, margins, alignment and fit at relevant widths. Distinguish measured behavior from assumptions and leave the screen at its intended size. For additional device copies use adapt-device.
