import { useLayoutEffect, type RefObject } from "react";

/**
 * Scroll a horizontally overflowing strip (project tabs, settings sections on a narrow window) so
 * its active item is fully visible, honouring the strip's scroll-padding. Only the strip scrolls:
 * unlike scrollIntoView, the page itself never moves.
 */
export function keepInView(strip: HTMLElement, item: HTMLElement) {
  if (strip.scrollWidth <= strip.clientWidth) return;
  const s = strip.getBoundingClientRect();
  const i = item.getBoundingClientRect();
  const pad = Number.parseFloat(getComputedStyle(strip).scrollPaddingInlineStart) || 0;
  if (i.left < s.left + pad) strip.scrollLeft -= s.left + pad - i.left;
  else if (i.right > s.right - pad) strip.scrollLeft += Math.min(i.right - (s.right - pad), i.left - (s.left + pad));
}

/** Keep the strip's `selector` item in view whenever `key` (the active destination) changes. */
export function useKeepActiveInView(ref: RefObject<HTMLElement | null>, selector: string, key: unknown) {
  useLayoutEffect(() => {
    const strip = ref.current;
    const item = strip?.querySelector<HTMLElement>(selector);
    if (strip && item) keepInView(strip, item);
  }, [ref, selector, key]);
}
