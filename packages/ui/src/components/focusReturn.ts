/*
 * A closing menu, popover or dialog gives focus back to the control that opened it. Nobody moved
 * there, so that control's tooltip stays closed: it would cover the fields beside it.
 */
let returning = false;

/** Call as a surface is about to give focus back (Radix's `onCloseAutoFocus`, which focuses at once). */
export function givingFocusBack(): void {
  returning = true;
  queueMicrotask(() => { returning = false; });
}

export const focusIsGivenBack = (): boolean => returning;
