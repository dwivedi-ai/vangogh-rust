---
name: adapt-device
description: Create a device variant of the selected screen (e.g. phone from desktop) and adapt its layout.
scope: page
mode: suggest
---
## Steps
1. Read the selected screen with get_outline.
2. Create the variant the prompt asks for (default: phone) with screen_duplicateAsDevice.
3. Adapt the copy's layout to its new size: reflow, resize and re-space the content so it fits the device and stays readable.
4. Check the result with get_outline.

## Rules
- Don't change the original screen.
