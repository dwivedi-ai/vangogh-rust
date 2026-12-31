import { colorToCss, colorToHex } from "../paint/color";
import { useEyedropper } from "./eyedropper";

/** The eyedropper's loupe (Figma): the colour under the pointer and its hex, beside the pointer. */
export function EyedropperLoupe() {
  const hover = useEyedropper((s) => s.hover);
  if (!hover) return null;
  return (
    <span className="cv-loupe u-num" style={{ transform: `translate(${hover.x + 16}px, ${hover.y + 16}px)` }} aria-live="off">
      <span className="cv-loupe__swatch" style={{ background: colorToCss(hover.color) }} />
      {colorToHex(hover.color).slice(1)}
    </span>
  );
}
