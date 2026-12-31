// SVG export helpers: schema values as SVG attributes.

import type { Affine } from "@vangogh/engine";

/** SVG transform attribute; plain translations stay readable in devtools. */
export function transformAttr(t: Affine): string | undefined {
  if (t.a === 1 && t.b === 0 && t.c === 0 && t.d === 1) return t.e === 0 && t.f === 0 ? undefined : `translate(${t.e} ${t.f})`;
  return `matrix(${t.a} ${t.b} ${t.c} ${t.d} ${t.e} ${t.f})`;
}

/** SVG ids can't contain ":" safely inside url(#…) references. */
export const svgId = (prefix: string, nodeId: string) => `${prefix}-${nodeId.replace(/[^a-zA-Z0-9_-]/g, "_")}`;
