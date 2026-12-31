import type { FontFamilyInfo, GoogleFontFamily } from "../../api/types";

/*
 * The font picker's rows (CAT.1): the families text can use now, then a "Google Fonts" section with
 * the catalog's families that aren't downloaded yet (picking one downloads it). One flat list, so
 * it virtualizes as one; the header and the offline note aren't selectable.
 */

export type FontRow =
  | { kind: "font"; family: string; bundled: boolean }
  | { kind: "google"; family: string; category: string }
  | { kind: "header"; label: string }
  | { kind: "note"; text: string };

const CATEGORIES: Record<string, string> = { "sans-serif": "Sans serif", serif: "Serif", display: "Display", handwriting: "Handwriting", monospace: "Monospace" };

/** "sans-serif" → "Sans serif" (the catalog's categories). */
export const categoryLabel = (c: string) => CATEGORIES[c] ?? c.charAt(0).toUpperCase() + c.slice(1);

export function fontRows(installed: readonly FontFamilyInfo[], google: readonly GoogleFontFamily[] | null, query: string, offline: boolean): FontRow[] {
  const q = query.trim().toLowerCase();
  const match = (family: string) => !q || family.toLowerCase().includes(q);
  const rows: FontRow[] = installed.filter((f) => match(f.family)).map((f) => ({ kind: "font", family: f.family, bundled: f.bundled }));
  if (!google) return rows;
  // A family installed under a slightly different name ("LobsterTwo") is the same one to a person.
  const key = (family: string) => family.toLowerCase().replace(/[\s_-]/g, "");
  const have = new Set(installed.map((f) => key(f.family)));
  const more = google.filter((g) => !g.installed && !have.has(key(g.family)) && match(g.family));
  if (!more.length) return rows;
  rows.push({ kind: "header", label: "Google Fonts" });
  if (offline) rows.push({ kind: "note", text: "Downloads need an internet connection." });
  for (const g of more) rows.push({ kind: "google", family: g.family, category: categoryLabel(g.category) });
  return rows;
}

export const selectable = (r: FontRow | undefined) => r?.kind === "font" || r?.kind === "google";

/** The selectable row `delta` steps from `from` (clamped to the first/last selectable row). */
export function stepRow(rows: readonly FontRow[], from: number, delta: number): number {
  const dir = Math.sign(delta) || 1;
  let at = from;
  let left = Math.abs(delta);
  for (let i = from + dir; i >= 0 && i < rows.length && left > 0; i += dir) {
    if (selectable(rows[i])) {
      at = i;
      left--;
    }
  }
  return selectable(rows[at]) ? at : firstSelectable(rows);
}

export const firstSelectable = (rows: readonly FontRow[]) => Math.max(0, rows.findIndex(selectable));
