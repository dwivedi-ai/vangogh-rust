import type { DraftPreview, NodeId } from "@vangogh/engine";
import type { CommentThread } from "../../api";
import { useMemo } from "react";
import { useComments } from "../../api/queries";
import { worldBounds, type SceneDoc } from "../doc/geometry";
import { useDoc } from "../doc/useFileSync";

/*
 * What a canvas screen header shows beside its name, and only when there is something to show
 * (Atelier 419:1): open comments on the screen and changes waiting for review inside it.
 */

interface ScreenBadge {
  comments: number;
  pending: number;
}

type ScreenDoc = SceneDoc & { isScreen(id: NodeId): boolean };

/** The nearest screen that is `id` or contains it. */
export function screenOf(doc: ScreenDoc, id: NodeId): NodeId | null {
  for (let at: NodeId | null | undefined = id; at; at = doc.get(at)?.parent) if (doc.isScreen(at)) return at;
  return null;
}

const inside = (r: { x: number; y: number; w: number; h: number }, p: { x: number; y: number }) => p.x >= r.x && p.y >= r.y && p.x <= r.x + r.w && p.y <= r.y + r.h;

export function screenBadges(
  doc: ScreenDoc,
  page: NodeId,
  screens: readonly NodeId[],
  threads: readonly CommentThread[],
  changes: Iterable<NodeId>,
): Map<NodeId, ScreenBadge> {
  const out = new Map<NodeId, ScreenBadge>();
  const badge = (id: NodeId) => {
    let b = out.get(id);
    if (!b) out.set(id, (b = { comments: 0, pending: 0 }));
    return b;
  };
  const shown = new Set(screens);
  for (const id of changes) {
    const s = screenOf(doc, id);
    if (s && shown.has(s)) badge(s).pending += 1;
  }
  // Comments pinned to a layer count on its screen; free pins count on the screen under them.
  let bounds: Map<NodeId, ReturnType<typeof worldBounds>> | null = null;
  for (const t of threads) {
    if (t.resolved || t.anchor.pageId !== page) continue;
    const on = t.anchor.nodeId && doc.get(t.anchor.nodeId) ? t.anchor.nodeId : null;
    let s: NodeId | null | undefined = on ? screenOf(doc, on) : null;
    if (!on) {
      bounds ??= new Map(screens.map((id) => [id, worldBounds(doc, id)]));
      s = screens.find((id) => inside(bounds!.get(id)!, t.anchor.point));
    }
    if (s && shown.has(s)) badge(s).comments += 1;
  }
  return out;
}

const NO_BADGES = new Map<NodeId, ScreenBadge>();

export function useScreenBadges(fileId: string, pageId: NodeId | null, screens: readonly NodeId[], preview: DraftPreview | null): Map<NodeId, ScreenBadge> {
  const threads = useComments(fileId).data;
  const doc = useDoc((s) => s.doc);
  const version = useDoc((s) => s.version);
  return useMemo(() => {
    if (!doc || !pageId || !screens.length || (!threads?.length && !preview)) return NO_BADGES;
    const changes = preview ? [...preview.changed, ...preview.removed] : [];
    return screenBadges(doc, pageId, screens, threads ?? [], changes);
    // The mirror updates in place: `version` follows it.
  }, [doc, version, pageId, screens, threads, preview]);
}
