import type { Color } from "@vangogh/engine";
import { create } from "zustand";
import type { Point } from "../doc/geometry";
import { useEditor } from "../store";
import { readCanvasPixels } from "./SkiaCanvas";

/*
 * The eyedropper (I, Figma; UF2.22): samples the colour under the pointer, the canvas's pixel
 * (`readCanvasPixels`: exactly what's shown, blends and images included). A click applies it to
 * the selection's fill, or copies its hex when nothing is selected. The colour picker uses the
 * same path where the browser has no `EyeDropper`.
 */

/** The colour the canvas shows at client point `client` (null before the engine draws). */
export function sampleColor(client: Point): Color | null {
  const px = readCanvasPixels(client.x, client.y, 1, 1);
  return px && px.data.length >= 4 ? { r: px.data[0]! / 255, g: px.data[1]! / 255, b: px.data[2]! / 255, a: 1 } : null;
}

interface EyedropperState {
  /** Set by the colour picker: the next canvas sample goes to it instead of the selection. */
  onPick: ((c: Color) => void) | null;
  /** Where the pointer is sampling (client px) and what it sees, for the loupe. */
  hover: { x: number; y: number; color: Color } | null;
  setOnPick: (fn: ((c: Color) => void) | null) => void;
  setHover: (h: EyedropperState["hover"]) => void;
}

export const useEyedropper = create<EyedropperState>()((set) => ({
  onPick: null,
  hover: null,
  setOnPick: (onPick) => set({ onPick }),
  setHover: (hover) => set({ hover }),
}));

// Leaving the eyedropper (another tool, Esc) drops a picker's request and the loupe.
useEditor.subscribe((s, prev) => {
  if (prev.tool === "eyedropper" && s.tool !== "eyedropper") useEyedropper.setState({ onPick: null, hover: null });
});
