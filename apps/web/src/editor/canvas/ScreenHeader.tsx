import type { NodeId, Rect } from "@vangogh/engine";
import { Menu, MenuContent, MenuItem, MenuLabel, MenuRadioGroup, MenuRadioItem, MenuSeparator, MenuSub, MenuSubContent, MenuSubTrigger, MenuTrigger } from "@vangogh/ui";
import { IconChevronDown, IconComment, IconCompanion, IconComponent, IconComponentSet, IconDesktop, IconDuplicate, IconFrame, IconHidden, IconInstance, IconLink, IconMore, IconPhone, IconPlus, IconTablet, IconZoomIn } from "@vangogh/ui/icons";
import { memo, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { RenameField } from "../../components/RenameField";
import { askAiAbout } from "../ai/runs";
import { DEVICE_LABEL, DEVICE_PRESETS, SCREEN_DEVICES, defaultPreset, displayDevice, type DeviceType, type ScreenDeviceType } from "../inspector/devices";
import { duplicateAsDevice, duplicateSelection, heldBySuggestion, renameNode, setDevice, setVisible } from "../doc/actions";
import { worldBounds, type Viewport } from "../doc/geometry";
import { usePreview } from "../doc/preview";
import { toggleInSelection } from "../doc/selection";
import { activeSession } from "../doc/useFileSync";
import { useInSuggestion, useShown } from "../doc/scene";
import { copyElementLink } from "../clipboard/links";
import { useEditor } from "../store";
import { beginMove, type MoveGesture } from "./gestures";
import { canvasSize, fitSelection } from "./viewport";
import { addNeighbourFrame } from "../inspector/FramePresetPicker";

const ICON: Record<ScreenDeviceType, React.ReactNode> = { desktop: <IconDesktop />, tablet: <IconTablet />, phone: <IconPhone /> };
/** The screen's object icon before its name: the same silhouette as its row in Layers. */
const deviceIcon = (d: DeviceType) => (d === "custom" ? <IconFrame /> : ICON[d]);
/** Projected widths (Atelier E-01b): below 160 px no comment metadata; below 120 px no device group. */
const META_MIN_WIDTH = 160;
const DEVICE_MIN_WIDTH = 120;

/** What a screen header shows besides its name at this projected width; an open menu keeps its group. */
export function headerParts(width: number, menuOpen = false): { device: boolean; comments: boolean } {
  return { device: width >= DEVICE_MIN_WIDTH || menuOpen, comments: width >= META_MIN_WIDTH };
}
const DRAG_THRESHOLD = 3;

/** A frame's name label shows from this many screen px of frame width (Figma: hidden below 10). */
export const LABEL_MIN_WIDTH = 10;

/** Whether a top-level frame this wide on screen shows its name label (UF2.38a). */
export const showsFrameLabel = (screenWidth: number) => screenWidth >= LABEL_MIN_WIDTH;

/** How far above its frame a label sits: a screen's header, or a plain frame's name. */
const labelLift = (plain: boolean) => (plain ? 24 : 28);

/**
 * Page-space room above each labelled frame: the gap to the nearest labelled frame above it that
 * shares some of its columns (0 when they overlap; Infinity when nothing is above). A label needs
 * that room on screen, or it would cover the frame above: zoomed out on a stack of screens every
 * label piled onto its neighbour and none could be read (creator, 2026-12-15). Figma draws no
 * label where it doesn't fit, too.
 */
export function labelRooms(boxes: ReadonlyMap<NodeId, Rect>): Map<NodeId, number> {
  const all = [...boxes];
  const rooms = new Map<NodeId, number>();
  for (const [id, b] of all) {
    let room = Number.POSITIVE_INFINITY;
    for (const [other, o] of all) {
      if (other === id || o.x >= b.x + b.w || o.x + o.w <= b.x || o.y >= b.y) continue;
      room = Math.min(room, Math.max(0, b.y - (o.y + o.h)));
    }
    rooms.set(id, room);
  }
  return rooms;
}

/** Whether a label has the room above its frame at this zoom. */
export const fitsLabel = (room: number, zoom: number, plain: boolean) => room * zoom >= labelLift(plain);

/** Labels sit up to 28px above their frame. Include a little overscan as the camera moves. */
export function headerInView(b: Rect, v: Viewport, size: { width: number; height: number }): boolean {
  const width = b.w * v.zoom;
  if (!showsFrameLabel(width)) return false;
  const x = v.panX + b.x * v.zoom;
  const y = v.panY + b.y * v.zoom;
  return x + width >= -32 && x <= size.width + 32 && y >= -32 && y <= size.height + 60;
}

/** Mains, component sets and instances directly on `page` or in its sections: they carry name labels like frames. */
export function topLevelComponents(doc: { children(id: NodeId): readonly NodeId[]; get(id: NodeId): { kind: string } | undefined }, page: NodeId): NodeId[] {
  const out: NodeId[] = [];
  for (const c of doc.children(page)) {
    const kind = doc.get(c)?.kind;
    if (kind === "component" || kind === "componentSet" || kind === "instance") out.push(c);
    else if (kind === "section") out.push(...topLevelComponents(doc, c));
  }
  return out;
}

const DS_ICON: Record<string, React.ReactNode> = { component: <IconComponent />, componentSet: <IconComponentSet />, instance: <IconInstance /> };

/**
 * Above a screen (a top-level frame), zoom-independent: its device icon and full name, a quiet
 * device menu, then open comments and pending review only when there are some (Atelier 419:1).
 */
export const ScreenHeader = memo(function ScreenHeader({ id, comments = 0, pending = 0, room = Number.POSITIVE_INFINITY }: { id: NodeId; comments?: number; pending?: number; room?: number }) {
  // The screen as drawn: a suggestion's After view while it is shown.
  const node = useShown((doc) => doc?.get(id));
  const override = usePreview((s) => s.overrides[id]);
  // Cache page-space bounds across camera moves, including frames inside sections.
  const b = useShown(
    (doc) => doc?.get(id)?.visible ? worldBounds(doc, id, override ? { [id]: override } : undefined) : null,
    (a, b) => a === b || (!!a && !!b && a.x === b.x && a.y === b.y && a.w === b.w && a.h === b.h),
  );
  // A screen the suggestion in view holds keeps its label; the controls that change it wait.
  const held = useInSuggestion([id]);
  const selected = useEditor((s) => s.selection.includes(id));
  const lone = useEditor((s) => s.selection.length === 1 && s.selection[0] === id);
  const [renaming, setRenaming] = useState(false);
  const [active, setActive] = useState<"pointer" | "menu" | null>(null);
  const drag = useRef<{ x: number; y: number; gesture: MoveGesture | null } | null>(null);

  // Hidden labels stay subscribed but do no React or DOM work while moving.
  // Keep the active editor, pointer capture, menu and selected frame's + button.
  const retain = active !== null || renaming;
  const viewport = useEditor(({ viewport: v }) => b && (retain || lone || headerInView(b, v, canvasSize)) ? v : null);
  if (!node || !b || !viewport) return null;
  const width = b.w * viewport.zoom;
  if (!retain && !showsFrameLabel(width)) return null;
  const left = viewport.panX + b.x * viewport.zoom;
  const top = viewport.panY + b.y * viewport.zoom;
  const device = displayDevice(node);
  // A plain top-level frame (Frame tool) shows only its name, like Figma; screens add the device.
  const plain = !node.screen;
  // No room above (the frame above is too close at this zoom): no label, unless it is selected.
  if (!retain && !selected && !fitsLabel(room, viewport.zoom, plain)) return null;
  const parts = headerParts(width, active === "menu");
  const showDevice = !plain && parts.device;
  const showMeta = parts.comments;
  const onMenuChange = (open: boolean) => setActive(open ? "menu" : null);
  const others = SCREEN_DEVICES.filter((d) => d !== device);
  const { select } = useEditor.getState();

  const onPointerDown = (e: ReactPointerEvent) => {
    if (e.button !== 0 || renaming) return;
    e.stopPropagation();
    // Like clicking the canvas itself, leave the previous field or menu trigger.
    // Otherwise it receives selection shortcuts (including the quick prompt).
    e.preventDefault();
    if (document.activeElement instanceof HTMLElement && document.activeElement !== document.body) document.activeElement.blur();
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    const sel = useEditor.getState().selection;
    if (e.shiftKey) select(toggleInSelection(sel, id));
    else if (!sel.includes(id)) select([id]);
    drag.current = { x: e.clientX, y: e.clientY, gesture: null };
    setActive("pointer");
    // Esc cancels the drag (its preview goes, nothing is committed), like every canvas gesture.
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape" || !drag.current) return;
      ev.preventDefault();
      ev.stopImmediatePropagation();
      drag.current.gesture?.cancel();
      drag.current = null;
      setActive(null);
    };
    window.addEventListener("keydown", onKey, true);
    const off = () => {
      window.removeEventListener("keydown", onKey, true);
      window.removeEventListener("pointerup", off, true);
      window.removeEventListener("pointercancel", off, true);
    };
    window.addEventListener("pointerup", off, true);
    window.addEventListener("pointercancel", off, true);
  };
  const onPointerMove = (e: ReactPointerEvent) => {
    const d = drag.current;
    if (!d) return;
    if (!d.gesture) {
      if (Math.hypot(e.clientX - d.x, e.clientY - d.y) < DRAG_THRESHOLD) return;
      const sel = useEditor.getState().selection;
      d.gesture = beginMove(sel.includes(id) ? sel : [id]);
      // Nothing it can move (locked, or held by the suggestion in view): the press ends here.
      if (!d.gesture) {
        drag.current = null;
        return;
      }
    }
    const z = useEditor.getState().viewport.zoom;
    // Screens snap to each other and can be Alt-dragged to duplicate; they never nest.
    d.gesture?.update((e.clientX - d.x) / z, (e.clientY - d.y) / z, { constrain: e.shiftKey, duplicate: e.altKey, pointer: null, zoom: z });
  };
  const onPointerUp = (e: ReactPointerEvent) => {
    const d = drag.current;
    drag.current = null;
    setActive(null);
    if (d?.gesture) d.gesture.commit();
    else if (d && !e.shiftKey) select([id]);
  };

  // The "+" beside a selected top-level frame (Figma): hover just right of it, click for a neighbour.
  const height = b.h * viewport.zoom;
  const ds = DS_ICON[node.kind];
  const add =
    lone && height >= 24 && !ds && !held ? (
      <div className="frame-add" data-overlay style={{ transform: `translate(${left + width}px, ${top}px)`, height }}>
        <button type="button" className="frame-add__btn" aria-label={plain ? "Add a frame next to it" : "Add a screen next to it"} title={plain ? "Add frame" : "Add screen"} onPointerDown={(e) => e.stopPropagation()} onClick={() => void addNeighbourFrame(id)}>
          <IconPlus />
        </button>
      </div>
    ) : null;
  // The name and the free space after it both select, drag and rename the screen, as the whole bar did.
  const grab = {
    onPointerDown,
    onPointerMove,
    onPointerUp,
    onPointerCancel: () => {
      drag.current?.gesture?.cancel();
      drag.current = null;
      setActive(null);
    },
    onDoubleClick: () => !heldBySuggestion([id]) && setRenaming(true),
  };
  return (
    <>
    {add}
    <div className="screen-header" data-overlay data-plain={plain || undefined} data-ds={ds ? true : undefined} data-selected={selected || undefined} style={{ transform: `translate(${left}px, ${top - labelLift(plain)}px)`, width }}>
      {renaming ? (
        <RenameField
          className="screen-header__rename"
          value={node.name}
          ariaLabel={plain ? "Frame name" : "Screen name"}
          onCommit={(name) => {
            renameNode(id, name);
            setRenaming(false);
          }}
          onCancel={() => setRenaming(false)}
        />
      ) : (
        <button
          type="button"
          className="screen-header__name u-truncate"
          {...grab}
          title={`${node.name} · click to select, drag to move, double-click to rename`}
        >
          {ds ? <span className="screen-header__ds">{ds}</span> : plain ? null : <span className="screen-header__icon">{deviceIcon(device)}</span>}
          <span className="u-truncate">{node.name}</span>
        </button>
      )}
      {showDevice ? (
        <>
          <Menu modal={false} onOpenChange={onMenuChange}>
            <MenuTrigger asChild>
              <button type="button" className="screen-header__device" disabled={held} aria-label={`Device: ${DEVICE_LABEL[device]}`} title={`Device: ${DEVICE_LABEL[device]}`}>
                <IconChevronDown />
              </button>
            </MenuTrigger>
            <MenuContent align="start" className="device-menu">
              <MenuLabel>Device</MenuLabel>
              <MenuRadioGroup value={device} onValueChange={(v) => v !== device && setDevice(id, v as DeviceType)}>
                {SCREEN_DEVICES.map((d) => {
                  const p = defaultPreset(d);
                  return (
                    <MenuRadioItem key={d} value={d} hint={`${p.w} × ${p.h}`}>
                      {DEVICE_LABEL[d]}
                    </MenuRadioItem>
                  );
                })}
                <MenuRadioItem value="custom" hint={`${Math.round(node.size.w)} × ${Math.round(node.size.h)}`}>
                  Custom
                </MenuRadioItem>
              </MenuRadioGroup>
              {device !== "custom" ? (
                <MenuSub>
                  <MenuSubTrigger icon={ICON[device]}>{DEVICE_LABEL[device]} sizes</MenuSubTrigger>
                  <MenuSubContent>
                    <MenuRadioGroup value={node.screen?.presetId ?? ""} onValueChange={(v) => setDevice(id, device, v)}>
                      {DEVICE_PRESETS.filter((p) => p.device === device).map((p) => (
                        <MenuRadioItem key={p.id} value={p.id} hint={`${p.w} × ${p.h}`}>
                          {p.name}
                        </MenuRadioItem>
                      ))}
                    </MenuRadioGroup>
                  </MenuSubContent>
                </MenuSub>
              ) : null}
              <MenuSeparator />
              {others.map((d) => (
                <MenuItem key={d} icon={<IconDuplicate />} onSelect={() => void duplicateAsDevice(id, d, node.name)}>
                  Duplicate as {DEVICE_LABEL[d]}
                </MenuItem>
              ))}
              <MenuSeparator />
              {others.map((d) => (
                <MenuItem key={`ai-${d}`} icon={<IconCompanion />} tone="ai" onSelect={() => askAiAbout(id, `Adapt screen ${id} for ${DEVICE_LABEL[d]}. Add a new screen next to it on the page, reflowing the content to fit.`, node.parent ? [node.parent] : [id])}>
                  Ask AI to adapt for {DEVICE_LABEL[d]}…
                </MenuItem>
              ))}
            </MenuContent>
          </Menu>
          {pending > 0 ? <span className="screen-header__pending" role="img" aria-label={`${pending} ${pending === 1 ? "change" : "changes"} to review`} title={`${pending} ${pending === 1 ? "change" : "changes"} to review`} /> : null}
          <span className="screen-header__spacer" aria-hidden {...grab} />
          {comments > 0 && showMeta ? (
            <span className="screen-header__comments" title={`${comments} open ${comments === 1 ? "comment" : "comments"}`}>
              <IconComment aria-hidden />
              {comments}
            </span>
          ) : null}
          <Menu modal={false} onOpenChange={onMenuChange}>
            <MenuTrigger asChild>
              <button type="button" className="screen-header__more" disabled={held} aria-label={`${node.name} actions`}>
                <IconMore />
              </button>
            </MenuTrigger>
            <MenuContent align="end">
              <MenuItem
                icon={<IconZoomIn />}
                shortcut="Shift+2"
                onSelect={() => {
                  select([id]);
                  requestAnimationFrame(fitSelection);
                }}
              >
                Zoom to screen
              </MenuItem>
              <MenuItem
                icon={<IconDuplicate />}
                shortcut="Mod+D"
                onSelect={() => {
                  select([id]);
                  void duplicateSelection();
                }}
              >
                Duplicate
              </MenuItem>
              <MenuItem icon={<IconCompanion />} tone="ai" shortcut="Mod+Enter" onSelect={() => askAiAbout(id)}>
                Ask AI about this screen…
              </MenuItem>
              <MenuItem
                icon={<IconLink />}
                onSelect={() => {
                  const fileId = activeSession()?.fileId;
                  if (fileId) copyElementLink(fileId, id, "screen");
                }}
              >
                Copy link
              </MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconHidden />} onSelect={() => setVisible([id], false)}>
                Hide screen
              </MenuItem>
            </MenuContent>
          </Menu>
        </>
      ) : null}
    </div>
    </>
  );
});
