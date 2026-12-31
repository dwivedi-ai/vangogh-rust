import type { Node, NodeId, Rect } from "@vangogh/engine";
import { DEVICE_PRESETS } from "./devices";
import type { SceneDoc } from "../doc/geometry";
import { worldBounds } from "../doc/geometry";
import { DRAWN_FRAME_FILL } from "../doc/commands";

/*
 * The Frame tool's presets (Figma: with the Frame tool active, the right sidebar lists them by
 * category; docs/research/figma-canvas-parity.md § Frames). Phone, Tablet and Desktop are vanGogh's
 * device presets (`vangogh_schema::DEVICE_PRESETS`) and create *screens*, with the device header;
 * the other categories create plain top-level frames.
 */

export interface FramePreset {
  name: string;
  w: number;
  h: number;
  /** A device preset id: the frame is a screen of that device. */
  presetId?: string;
}

interface FramePresetCategory {
  id: string;
  label: string;
  presets: readonly FramePreset[];
}

const devices = (device: "phone" | "tablet" | "desktop"): FramePreset[] =>
  DEVICE_PRESETS.filter((p) => p.device === device).map((p) => ({ name: p.name, w: p.w, h: p.h, presetId: p.id }));

export const FRAME_PRESETS: readonly FramePresetCategory[] = [
  { id: "phone", label: "Phone", presets: devices("phone") },
  { id: "tablet", label: "Tablet", presets: devices("tablet") },
  { id: "desktop", label: "Desktop", presets: devices("desktop") },
  {
    id: "presentation",
    label: "Presentation",
    presets: [
      { name: "Slide 16:9", w: 1920, h: 1080 },
      { name: "Slide 4:3", w: 1024, h: 768 },
    ],
  },
  {
    id: "watch",
    label: "Watch",
    presets: [
      { name: "Apple Watch 41mm", w: 176, h: 215 },
      { name: "Apple Watch 45mm", w: 198, h: 242 },
      { name: "Apple Watch Ultra 49mm", w: 205, h: 251 },
      { name: "Wear OS small round", w: 192, h: 192 },
      { name: "Wear OS large round", w: 227, h: 227 },
    ],
  },
  {
    id: "paper",
    label: "Paper",
    presets: [
      { name: "A4", w: 595, h: 842 },
      { name: "A5", w: 420, h: 595 },
      { name: "A6", w: 297, h: 420 },
      { name: "Letter", w: 612, h: 792 },
      { name: "Tabloid", w: 792, h: 1224 },
    ],
  },
  {
    id: "social",
    label: "Social media",
    presets: [
      { name: "Instagram post", w: 1080, h: 1350 },
      { name: "Instagram story", w: 1080, h: 1920 },
      { name: "X post", w: 1200, h: 675 },
      { name: "X header", w: 1500, h: 500 },
      { name: "Facebook post", w: 1200, h: 630 },
      { name: "Facebook cover", w: 820, h: 312 },
      { name: "LinkedIn post", w: 1200, h: 627 },
      { name: "LinkedIn cover", w: 1584, h: 396 },
      { name: "YouTube thumbnail", w: 1280, h: 720 },
      { name: "Dribbble shot", w: 400, h: 300 },
      { name: "Dribbble shot HD", w: 800, h: 600 },
    ],
  },
];

/**
 * The size preset (not a device: screens keep theirs in `screen.presetId`) a plain frame was made
 * from, read from its "<preset> - N" name (UF2.27), so its "+" neighbour continues the numbering.
 */
export function sizePresetOf(name: string): string | undefined {
  const m = /^(.+) - \d+$/.exec(name);
  return m && FRAME_PRESETS.some((c) => c.presets.some((p) => !p.presetId && p.name === m[1])) ? m[1] : undefined;
}

/** Empty-selection presets follow all visible page content, including overflow. */
export function presetFrameCommand(page: NodeId, preset: FramePreset) {
  const args = preset.presetId
    ? { beside: page, presetId: preset.presetId }
    : { beside: page, w: preset.w, h: preset.h, screen: false, presetName: preset.name, fill: DRAWN_FRAME_FILL };
  return { command: "frame.create", args };
}

/**
 * Layers a frame drawn as `rect` (page space) wraps (Figma: drawing a frame around layers nests
 * them): the parent's visible, unlocked children lying entirely inside it.
 */
export function enclosedLayers(doc: SceneDoc, parent: NodeId, rect: Rect): NodeId[] {
  const inside = (b: Rect) => b.x >= rect.x && b.y >= rect.y && b.x + b.w <= rect.x + rect.w && b.y + b.h <= rect.y + rect.h;
  return doc.children(parent).filter((id) => {
    const n = doc.get(id);
    return !!n && n.visible && !n.locked && inside(worldBounds(doc, id));
  });
}

/** The editor supplies the desired frame. The server knows the occupied space when the command lands. */
export function neighbourFrameCommand(n: Node) {
  const args = { beside: n.id, w: n.size.w, h: n.size.h };
  const preset = n.screen
    ? { device: n.screen.device, presetId: n.screen.presetId ?? undefined }
    : { screen: false, presetName: sizePresetOf(n.name), fill: DRAWN_FRAME_FILL };
  return { command: "frame.create", args: { ...args, ...preset } };
}
