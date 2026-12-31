/**
 * `items` with each folder's contents together, as a tree lists them: folders (and the items
 * directly in one) keep the order in which they first appear, items keep theirs within a folder.
 * `path` is an item's folder path (`[]` = top level). A folder interleaved with others in
 * document order (`Brand/a`, `Other`, `Brand/b`) is listed once (Figma's style folders).
 */
export function inFolders<T>(items: readonly T[], path: (item: T) => readonly string[]): T[] {
  // Every item ends in a "direct" step, so the items directly in a folder rank among its subfolders.
  const keys = items.map((item) => {
    const p = path(item);
    return [...p.map((_, i) => p.slice(0, i + 1).join("\u0001")), [...p, ""].join("\u0001") + "\u0002"];
  });
  const rank = new Map<string, number>();
  for (const ks of keys) for (const k of ks) if (!rank.has(k)) rank.set(k, rank.size);
  const order = items.map((_, i) => i);
  order.sort((a, b) => {
    const ka = keys[a]!;
    const kb = keys[b]!;
    for (let d = 0; d < Math.min(ka.length, kb.length); d++) {
      const diff = rank.get(ka[d]!)! - rank.get(kb[d]!)!;
      if (diff) return diff;
    }
    return a - b;
  });
  return order.map((i) => items[i]!);
}
