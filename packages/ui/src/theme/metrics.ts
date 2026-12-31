/** Atelier 419:1. Keep resize constraints and CSS in the same design units. */
export const editorMetrics = {
  rail: 64, layers: 280, inspector: 328, topbar: 56, footer: 48,
  min: 240, max: 520, step: 16, narrow: 1024, small: 720, short: 640,
} as const;

export const breakpoints = {
  "editor-narrow": editorMetrics.narrow,
  "editor-small": editorMetrics.small,
  "editor-short": editorMetrics.short,
  "workspace-narrow": 900,
  "workspace-small": 600,
  "screen-tile": 420,
  "workspace-short": 600,
  "panel-narrow": 250,
  "toolbar-narrow": 1100,
} as const;

/** Floating UI and Radix offsets are distances from measured DOM rectangles, in CSS pixels. */
export const overlayMetrics = {
  tight: 2, menu: 4, float: 6, edge: 8, toolbar: 10, library: 12, inspector: 20, component: 44,
  tooltipDelay: 450, tooltipSkip: 250,
} as const;

/** M-01 §6 menus: the rows a menu shows before it scrolls, its 4 px inset, and when a data list gains search. */
export const menuMetrics = {
  /** Actionable rows an ordinary menu shows before it scrolls (labels and separators are extra). */
  rows: 8,
  /** Two-line suggestion rows the suggestion picker shows before it scrolls. */
  richRows: 6,
  /** The surface's padding around its rows (a submenu's first row lines up with its parent row through it). */
  inset: 4,
  /** A data-driven picker (suggestions, pages, models) gains a pinned search at this many items. */
  searchAt: 12,
} as const;

/** C-01 789:158: the floating Local variables window, 960 × 560 (the float-bar maximum × ten 56 px tool rows). */
export const variableWindow = { width: 960, height: 560, minWidth: 520, minHeight: 280 } as const;

/** Media queries resolve rem against the browser's initial font size. */
export const designRem = (value: number) => `${value / 16}rem`;
export const maxWidthQuery = (width: number) => window.matchMedia(`(max-width: ${designRem(width)})`);
