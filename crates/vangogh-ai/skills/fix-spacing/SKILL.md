---
name: fix-spacing
description: Align related layers and make the selection’s spacing consistent.
scope: selection
mode: suggest
---
Compare the gaps, padding and edges of equivalent groups. Use the requested relationships, applicable tokens and comparable local layouts. Preserve purposeful indents, optical adjustments and changes of density.

In existing auto layout, adjust gap and padding with autoLayout_set. For free layers, change their positions. A regular stack can use autoLayout_add if the layers should flow together. Keep content, order, styling and sizes. Flag a fit conflict that would require changing the container.

Check the final edges, gaps and fit, including after wrapping. Report the relationships you corrected and any intentional exceptions.
