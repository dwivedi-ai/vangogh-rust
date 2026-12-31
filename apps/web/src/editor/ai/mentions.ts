import type { DocMirror, NodeId } from "@vangogh/engine";

/*
 * `@` mentions in the session composer (docs/15 § Sessions section): typing `@name` offers the
 * file's layers; choosing one attaches it as a context chip (which also scopes the run).
 */

interface MentionQuery {
  /** Index of the `@`. */
  start: number;
  query: string;
}

/** The `@query` being typed at `caret`, if any (an `@` at the start or after whitespace). */
export function mentionQuery(text: string, caret: number): MentionQuery | null {
  if (caret < 0) return null; // closed (Esc / blur)
  const before = text.slice(0, caret);
  const at = before.lastIndexOf("@");
  if (at < 0 || (at > 0 && !/\s/.test(before[at - 1]!))) return null;
  const query = before.slice(at + 1);
  if (/\s/.test(query) || query.length > 60) return null;
  return { start: at, query };
}

/** Remove the `@query` (and the space after it, if any) once a layer was picked. */
export function removeMention(text: string, m: MentionQuery, caret: number): { text: string; caret: number } {
  const end = text[caret] === " " ? caret + 1 : caret;
  const next = text.slice(0, m.start) + text.slice(end);
  return { text: next, caret: m.start };
}

/** Mention results by what the document says the node is, in display order. */
export const MENTION_GROUPS = ["Screens", "Components", "Layers"] as const;
type MentionGroup = (typeof MENTION_GROUPS)[number];

export interface LayerMatch {
  id: NodeId;
  name: string;
  isScreen: boolean;
  group: MentionGroup;
  /** Where it is: its screen, or its page. */
  where: string;
}

/**
 * Layers whose name contains `query` (case-insensitive), grouped as screens, component
 * definitions and other layers; within a group prefix matches and the current page first.
 */
export function searchLayers(doc: DocMirror, query: string, currentPage: NodeId | null, limit = 8): LayerMatch[] {
  const q = query.trim().toLowerCase();
  const pages = doc.pages();
  const ordered = currentPage && pages.includes(currentPage) ? [currentPage, ...pages.filter((p) => p !== currentPage)] : pages;
  const found: (LayerMatch & { rank: number })[] = [];
  for (const [pi, page] of ordered.entries()) {
    const pageName = doc.get(page)?.name ?? "";
    const walk = (id: NodeId, screen: string | null, depth: number) => {
      for (const c of doc.children(id)) {
        const n = doc.get(c);
        if (!n) continue;
        const isScreen = depth === 0 && doc.isScreen(c);
        const name = n.name.toLowerCase();
        const hit = !q || name.includes(q);
        if (hit) {
          const group: MentionGroup = isScreen ? "Screens" : n.kind === "component" || n.kind === "componentSet" ? "Components" : "Layers";
          const rank = pi * 10 + (isScreen ? 0 : 2) + (q && name.startsWith(q) ? 0 : 1);
          found.push({ id: c, name: n.name, isScreen, group, where: screen ?? pageName, rank });
        }
        walk(c, isScreen ? n.name : screen, depth + 1);
      }
    };
    walk(page, null, 0);
    if (found.length > limit * 20) break; // plenty to rank from
  }
  const order = (m: LayerMatch) => MENTION_GROUPS.indexOf(m.group);
  return found
    .sort((a, b) => a.rank - b.rank || a.name.localeCompare(b.name))
    .slice(0, limit)
    .sort((a, b) => order(a) - order(b))
    .map(({ rank: _rank, ...m }) => m);
}
