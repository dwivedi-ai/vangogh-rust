import type { DocMirror, NodeId, Rect } from "@vangogh/engine";
import type { CommentThread } from "../../api";
import { DEVICE_LABEL, displayDevice, type DeviceType } from "../../editor/inspector/devices";
import { worldBounds } from "../../editor/doc/geometry";

/*
 * Screens overview (docs/15 § 4): every screen of a file, grouped by page, device or section, with
 * its size and open comment count. Pure data; the page renders it. A screen is a top-level frame:
 * on the page, or directly in a section (Figma: sections hold top-level frames; P1.7.4b).
 */

export interface ScreenCard {
  id: NodeId;
  pageId: NodeId;
  pageName: string;
  name: string;
  device: DeviceType;
  /** Page-space bounds (the thumbnail's viewBox). */
  bounds: Rect;
  w: number;
  h: number;
  openComments: number;
  /** The section it's in (the innermost), if any. */
  sectionId: NodeId | null;
  sectionName: string | null;
}

export type ScreenGroupBy = "page" | "device" | "section";

interface ScreenGroup {
  key: string;
  label: string;
  cards: ScreenCard[];
}

const inside = (r: Rect, p: { x: number; y: number }) => p.x >= r.x && p.y >= r.y && p.x <= r.x + r.w && p.y <= r.y + r.h;

/** Every screen in page order (then canvas order), with its unresolved comment count. */
export function collectScreens(doc: DocMirror, threads: readonly CommentThread[] = []): ScreenCard[] {
  const out: ScreenCard[] = [];
  for (const pageId of doc.pages()) {
    const page = doc.get(pageId)!;
    for (const id of doc.screens(pageId)) {
      const n = doc.get(id)!;
      // Hidden, or in a hidden section: not shown.
      if (!n.visible || doc.ancestors(id).some((a) => a !== pageId && !doc.get(a)?.visible)) continue;
      const parent = n.parent ? doc.get(n.parent) : undefined;
      const section = parent?.kind === "section" ? parent.id : null;
      const bounds = worldBounds(doc, id);
      const openComments = threads.filter((t) => {
        if (t.resolved || t.anchor.pageId !== pageId) return false;
        const on = t.anchor.nodeId && doc.get(t.anchor.nodeId) ? t.anchor.nodeId : null;
        return on ? on === id || doc.ancestors(on).includes(id) : inside(bounds, t.anchor.point);
      }).length;
      out.push({ id, pageId, pageName: page.name, name: n.name, device: displayDevice(n), bounds, w: n.size.w, h: n.size.h, openComments, sectionId: section, sectionName: section ? doc.get(section)!.name : null });
    }
  }
  return out;
}

const DEVICE_ORDER: DeviceType[] = ["desktop", "tablet", "phone", "custom"];

/** Screens outside any section, in "Group by section". */
export const NO_SECTION = "Not in a section";

export function groupScreens(cards: readonly ScreenCard[], by: ScreenGroupBy): ScreenGroup[] {
  const groups = new Map<string, ScreenGroup>();
  for (const c of cards) {
    const key = by === "page" ? c.pageId : by === "device" ? c.device : (c.sectionId ?? `${c.pageId}:none`);
    const label = by === "page" ? c.pageName : by === "device" ? DEVICE_LABEL[c.device] : (c.sectionName ?? NO_SECTION);
    if (!groups.has(key)) groups.set(key, { key, label, cards: [] });
    groups.get(key)!.cards.push(c);
  }
  const list = [...groups.values()];
  if (by === "device") list.sort((a, b) => DEVICE_ORDER.indexOf(a.key as DeviceType) - DEVICE_ORDER.indexOf(b.key as DeviceType));
  return list;
}

/** Screens whose name, page or section contains every word of `query` (any case). */
export function filterScreens(cards: readonly ScreenCard[], query: string): ScreenCard[] {
  const words = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return [...cards];
  return cards.filter((c) => {
    const text = `${c.name} ${c.pageName} ${c.sectionName ?? ""}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });
}
