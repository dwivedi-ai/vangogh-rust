import type { DocMirror, NodeId } from "@vangogh/engine";
import { create } from "zustand";

/*
 * Find & replace in text layers (⌘F). Matching mirrors `text.findReplace` in Rust
 * (crates/vangogh-commands/src/text.rs `occurrences`): case-insensitive unless asked, optional whole
 * words, non-overlapping, layers in document order (pre-order), locked layers skipped — so the
 * n-th match here is the n-th match the command replaces.
 */

interface FindOptions {
  matchCase: boolean;
  wholeWord: boolean;
}

export interface Match {
  id: NodeId;
  start: number;
  end: number;
}

const isWord = (c: string | undefined) => !!c && /[\p{L}\p{N}_]/u.test(c);

/** UTF-16 ranges of `needle` in `hay`. */
export function occurrences(hay: string, needle: string, o: FindOptions): [number, number][] {
  if (!needle) return [];
  const fold = (c: string) => (o.matchCase ? c : c.toLowerCase());
  const n = Array.from(needle, fold).join("");
  // The folded text, and for each of its offsets the original one (where a character's fold
  // starts): lowercasing can change lengths ("İ" → "i̇"), so offsets map back through this.
  let h = "";
  const orig: (number | undefined)[] = [];
  let at = 0;
  for (const c of hay) {
    const start = h.length;
    h += fold(c);
    orig.length = h.length;
    orig[start] = at;
    at += c.length;
  }
  orig.push(hay.length);
  const out: [number, number][] = [];
  let from = 0;
  for (;;) {
    const fb = h.indexOf(n, from);
    if (fb < 0) break;
    const fe = fb + n.length;
    const b = orig[fb];
    const e = orig[fe];
    const whole = b !== undefined && e !== undefined && (!o.wholeWord || (!isWord(Array.from(hay.slice(0, b)).at(-1)) && !isWord(Array.from(hay.slice(e))[0])));
    if (whole) {
      out.push([b, e]);
      from = fe;
    } else {
      // Not on character boundaries of the original (half of a fold), or not a whole word.
      from = fb + (h.codePointAt(fb)! > 0xffff ? 2 : 1);
    }
  }
  return out;
}

/** Every match inside `root` (a page), in the order the command counts them. */
export function findMatches(doc: DocMirror, root: NodeId, query: string, o: FindOptions): Match[] {
  if (!query) return [];
  const out: Match[] = [];
  for (const id of doc.subtree(root)) {
    const n = doc.get(id);
    if (n?.kind !== "text" || !n.text || n.locked) continue;
    for (const [start, end] of occurrences(n.text.characters, query, o)) out.push({ id, start, end });
  }
  return out;
}

interface FindState {
  open: boolean;
  /** Bumped to refocus the field when ⌘F is pressed while it's already open. */
  focusTick: number;
  show: () => void;
  close: () => void;
}

export const useFind = create<FindState>()((set) => ({
  open: false,
  focusTick: 0,
  show: () => set((s) => ({ open: true, focusTick: s.focusTick + 1 })),
  close: () => set({ open: false }),
}));
