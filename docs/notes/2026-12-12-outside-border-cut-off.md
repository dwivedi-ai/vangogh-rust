# Outside border cut off on the canvas (2026-12-12)

Status: **open, cause not confirmed.**

A headless Chrome check using software rendering on 2026-12-12 drew all four outside edges
of a clipped 120 × 36 frame with an 8 px radius and a 2 px outside stroke. Pixel probes
passed at 75%, 100% and 200% zoom. This simplified case does not rule out an issue with
the original layout, variable bindings, GPU backend or repaint sequence.

## What was seen

In `.dev-workspace/test/t1.vangogh`, the "Keep file" button (layers `132:216` and `132:510`, inside
"Cue" › "Card Focus") showed its focus border only on the left and right sides in the editor. The
top and bottom edges were missing.

## What the layer was

As the in-app AI first made it:

- a frame with auto layout, height 36, corner radius 8;
- a 2 px border, aligned **outside**;
- **clip content on** (the default for a frame; the markup didn't set it);
- its parent "Cue" is 140 tall and clips, but the button sits well inside it, so the parent
  can't be what cut the border.

## Not hardcoded

The button's values are bound to variables: border colour `color/state/focus`, fill
`color/bg/surface`, radius `size/radius`, height `size/control`, side padding `space/inset`.
Only the border width (2) is typed.

## What was checked

- Rebuilt the original button (outside border, clip on, same parent) in a scratch file and
  rendered it with `vangogh render` (the Skia renderer). **The border is complete on all four
  sides.** So the document data is right and the command-line renderer draws it right.
- The fault is therefore in how the editor's canvas in the browser draws or repaints it.
  This was not investigated in the canvas code.

## Guess (unconfirmed)

The browser canvas treats the layer as only as large as its frame (for clipping, culling or
repainting), so the part of an outside border beyond the frame's top and bottom is cut or not
repainted. If so, any layer with an outside border can show this, not just this button.

## What happened since

The in-app AI was asked the same question and changed the button: the border is now drawn inside
and the frame no longer clips. That hides the problem on this layer; it doesn't fix the canvas.

## To do

1. Reproduce in the editor: a frame with clip on and a 2 px outside border.
2. Find where the canvas computes a layer's drawn bounds and whether the border's outside part
   is included.
3. Fix, and add a render test comparing the canvas output with `vangogh render`.
