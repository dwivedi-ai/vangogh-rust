/** "1 screen", "3 screens", "0 screens". */
export function plural(n: number, singular: string, pluralForm = `${singular}s`): string {
  return `${n} ${n === 1 ? singular : pluralForm}`;
}

/**
 * A truncated label's full text as its tooltip, only while it is cut off (on pointer enter): a
 * long variant name in a narrow panel stays readable without a tooltip on every row.
 */
export function titleIfTruncated(e: { currentTarget: HTMLElement }): void {
  const el = e.currentTarget;
  const cut = el.scrollWidth > el.clientWidth + 1;
  if (cut) el.title = el.textContent ?? "";
  else el.removeAttribute("title");
}
