import type { Color, NodeId, Rect } from "@vangogh/engine";
import { Spinner, toast } from "@vangogh/ui";
import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { TOOLS, type ToolId } from "../../toolbar/tools";
import { beginUndoGroup, discardUndoGroup, endUndoGroup, exec, heldByInstance, heldBySuggestion, run, selectedIds } from "../doc/actions";
import { createFrameCommand, createShapeCommand, dragRect, newTextCommand, type Handle, type ShapeTool } from "../doc/commands";
import { enclosedLayers } from "../inspector/framePresets";
import { creationSlot } from "../doc/reorder";
import { assetDrop } from "../designSystem/assets";
import { ASSET_TYPE, assetDrag } from "../designSystem/AssetsSection";
import { dropLibraryAsset } from "../libraries/actions";
import { holdToPan, type HoldToPan } from "./holdToPan";
import { rectFromPoints, screenToWorld, toLocal, worldBounds, type Point } from "../doc/geometry";
import { snapAngle } from "../doc/lines";
import { containerAt, diveTarget, hitTest, marqueeHits, pickTarget, sectionHome, toggleInSelection, toggleMarquee } from "../doc/selection";
import { POINT_EDITABLE } from "../doc/vector";
import { docSnapshot, sameItems, useDoc } from "../doc/useFileSync";
import { colorToCss, colorToHex } from "../paint/color";
import { useEditor } from "../store";
import { usePreview } from "../doc/preview";
import { useDecidedDoc, useReview, useRunningRuns } from "../review/useReview";
import { StatusLine } from "./StatusLine";
import { placementDoc, showScene, shownDoc, useInSuggestion, useShown } from "../doc/scene";
import { ReviewBar } from "./ReviewBar";
import { VersionBanner } from "./VersionBanner";
import { useVersionPreview } from "../doc/versionPreview";
import { SuggestionOverlay } from "./SuggestionOverlay";
import { CommentLayer } from "./CommentLayer";
import { LiveFrame } from "./LiveFrame";
import { isCapturedScreen, resetLive, useLive } from "../lens/live";
import { anchorAt } from "../comments/threads";
import { importFiles } from "../clipboard/transfer";
import { useParams } from "../../navigation";
import { ElementPopover } from "./ElementPopover";
import { CanvasContextMenu, type ContextMenuState } from "./CanvasContextMenu";
import { beginGroupResize, beginGroupRotate, beginLineEnd, beginMove, beginResize, beginRotate, beginScale, type MoveGesture, type ResizeGesture, type RotateGesture } from "./gestures";
import { labelRooms, ScreenHeader, topLevelComponents } from "./ScreenHeader";
import { useScreenBadges } from "./screenBadges";
import { ReturnToInstance } from "../designSystem/ReturnToInstance";
import { AddVariantButton } from "../designSystem/AddVariantButton";
import { ArcHandles } from "./ArcHandles";
import { LayoutGrids } from "./LayoutGrids";
import { Rulers } from "./Rulers";
import { SectionLabels } from "./SectionLabels";
import { ImageCrop, imageFillIndex, useImageCrop } from "./ImageCrop";
import { GradientHandles } from "./GradientHandles";
import { SelectionOverlay, type CreationPreview } from "./SelectionOverlay";
import { SmartHandles } from "./SmartHandles";
import { GridHandles } from "./GridHandles";
import { SpacingHandles } from "./SpacingHandles";
import { asSystem } from "../doc/selectionSteps";
import { sampleColor, useEyedropper } from "./eyedropper";
import { canvasTheme, usePageBackground } from "./pageBackground";
import { EyedropperLoupe } from "./EyedropperLoupe";
import { ExistingTextEditor, NewTextEditor, type NewText } from "./TextEditor";
import { VisualEditsInspector } from "./VisualEditsInspector";
import { VectorEditor } from "./VectorEditor";
import { EngineUnavailable, preloadCanvasModule, SkiaCanvas } from "./SkiaCanvas";
import { PixelGrid } from "./PixelGrid";
import { useApp } from "../../state/app";
import { useCanvasKeys, useCanvasNavigation } from "./useCanvasNavigation";
import { zoomStep, zoomToArea } from "./viewport";

/**
 * <CanvasViewport> is the seam between the shell and the canvas engine: the Rust/Skia engine
 * (`SkiaCanvas`, WebGL 2) draws the synced document, and the overlay layer above it draws
 * outlines, handles, screen headers and popovers. Skia is the only renderer (D20).
 */

const DRAG_THRESHOLD = 3;
const DEFAULT_SHAPE = 100;
const SHAPE_TOOLS = new Set<ToolId>(["rect", "ellipse", "polygon", "star", "frame", "section", "slice"]);
const PICK_TOOLS = new Set<ToolId>(["move", "select-elements", "visual-edits", "scale"]);
/** Tools that select, move and marquee like Move (Scale only differs on the handles). */
const MOVE_LIKE = new Set<ToolId>(["move", "scale"]);
const NONE: readonly NodeId[] = [];
const NO_ROOMS: ReadonlyMap<NodeId, number> = new Map();
const sameRooms = (a: ReadonlyMap<NodeId, number>, b: ReadonlyMap<NodeId, number>) =>
  a === b || (a.size === b.size && [...a].every(([k, v]) => b.get(k) === v));

type Gesture =
  | { kind: "pan"; x: number; y: number; panX: number; panY: number }
  | {
      kind: "press";
      client: Point;
      world: Point;
      /** Layer the press would move, if any. */
      target: NodeId | null;
      /** Click without drag selects just the target (it was part of a multi-selection). */
      collapse: boolean;
      /** Dragging starts a marquee instead of moving (empty canvas, or a screen's background). */
      marquee: boolean;
      /** Screen whose empty background was pressed: a click (no drag) selects it. */
      frameClick: NodeId | null;
      additive: boolean;
      /** Empty canvas: held still, the hand arms and dragging pans (S4.0). */
      hold: HoldToPan | null;
      /** Empty canvas without Shift: a click deselects (on release, so a hold-to-pan keeps the selection). */
      deselect: boolean;
      /** Interact: a click on empty canvas leaves the live app (a hold-to-pan doesn't). */
      leaveLive?: boolean;
    }
  | { kind: "move"; client: Point; gesture: MoveGesture }
  | { kind: "marquee"; world: Point; base: readonly NodeId[] }
  | { kind: "resize"; client: Point; gesture: ResizeGesture }
  | { kind: "rotate"; gesture: RotateGesture }
  /** `last`: the pointer at the previous move (page space); Space held moves `world` with it. */
  | { kind: "create"; tool: ShapeTool; world: Point; client: Point; parent: NodeId; position: number | null; dragging: boolean; last?: Point }
  | { kind: "text"; world: Point; client: Point; parent: NodeId; position: number | null; dragging: boolean; last?: Point }
  | { kind: "line"; tool: "line" | "arrow"; world: Point; client: Point; parent: NodeId; dragging: boolean; end: Point }
  | { kind: "lineEnd"; gesture: NonNullable<ReturnType<typeof beginLineEnd>> }
  | { kind: "zoom"; world: Point; client: Point; dragging: boolean };

type PressGesture = Extract<Gesture, { kind: "press" }>;

function canvasPoint(el: HTMLElement, e: { clientX: number; clientY: number }): Point {
  const r = el.getBoundingClientRect();
  return { x: e.clientX - r.left, y: e.clientY - r.top };
}

const isDeep = (e: { metaKey: boolean; ctrlKey: boolean }) => e.metaKey || e.ctrlKey;

/**
 * After creating, return to Move right away (Figma does it on mouse-up), not when the server
 * answers: a tool picked in between (R pressed again quickly) must not be reset by a late reply.
 * Preferences ▸ Keep tool selected after use keeps the tool instead.
 */
function backToMove(creator: ToolId) {
  if (useApp.getState().keepToolSelected) return;
  const s = useEditor.getState();
  if (s.tool === creator) s.setTool("move");
}

/**
 * An eyedropper click (UF2.22): the colour goes to the picker that asked for it, else to the
 * selection's fill, else (nothing selected) to the clipboard as hex, as in Figma.
 */
function pickColor(color: Color) {
  const eye = useEyedropper.getState();
  eye.setHover(null);
  const onPick = eye.onPick;
  if (onPick) {
    eye.setOnPick(null);
    onPick(color);
  } else {
    const ids = selectedIds();
    if (ids.length) void run({ command: "node.setPaints", args: { ids, list: "fills", paints: [{ type: "solid", color, opacity: 1, visible: true }] } });
    else {
      const hex = colorToHex(color);
      void navigator.clipboard?.writeText(hex).catch(() => {});
      toast({ title: `Copied ${hex}`, tone: "success" });
    }
  }
  backToMove("eyedropper");
}

/** React bubbles events from portaled menus/popovers through the tree: only handle real canvas DOM. */
const fromCanvas = (e: { currentTarget: Element; target: EventTarget }) => e.target instanceof Element && e.currentTarget.contains(e.target);

/** Creation tools: they draw on press (and show where an auto-layout flow would take the new layer). */
const CREATE_TOOLS = new Set<ToolId>([...SHAPE_TOOLS, "text"]);

/** A new text layer being typed (it exists from the click; see NewTextEditor). */
interface NewTextState {
  spec: NewText;
  parent: NodeId;
  position: number | null;
  /** The undo group that makes creating + typing one step. */
  group: string;
  /** The layer, once the server created it. */
  id: NodeId | null;
}

/** Parent-local origin of a page-space rect (creation inside frames). */
function localRect(parent: NodeId, r: Rect): Rect {
  const doc = docSnapshot().doc;
  const n = doc?.get(parent);
  if (!doc || !n || n.kind === "page") return r;
  const p = toLocal(doc, parent, { x: r.x, y: r.y });
  return p ? { ...r, x: p.x, y: p.y } : r;
}

export function CanvasViewport() {
  const rootRef = useRef<HTMLDivElement>(null);
  const fileId = useParams("fileId");
  // A version from the history is shown read-only: no AI suggestion is drawn over it.
  const versionShown = useVersionPreview((s) => !!s.preview);
  const liveReview = useReview();
  const review = versionShown ? null : liveReview;
  const running = useRunningRuns();
  const reviewView = useEditor((s) => s.reviewView);
  // The engine draws a drag's preview document or the "After" view itself.
  const dragDoc = usePreview((s) => s.doc);
  // A decision in its commit window shows at once: what it accepts is drawn as applied.
  const decidedDoc = useDecidedDoc();
  // The suggestion in view, as its After view: presses hit what it draws, and what it holds waits
  // for acceptance (doc/scene.ts).
  const suggested = !versionShown && reviewView === "after" ? (review?.preview ?? null) : null;
  const suggestedRun = suggested ? review!.run.info.runId : null;
  const afterDoc = versionShown ? null : (suggested?.doc ?? decidedDoc);
  useLayoutEffect(() => {
    showScene(afterDoc, suggested && suggestedRun ? { runId: suggestedRun, preview: suggested } : null);
  }, [afterDoc, suggested, suggestedRun]);
  useEffect(() => () => showScene(null, null), []);
  const sceneDoc = dragDoc ?? afterDoc;
  const tool = useEditor((s) => s.tool);
  const pageId = useEditor((s) => s.pageId);
  const selection = useEditor((s) => s.selection);
  // Layers the suggestion in view holds show no editing controls (doc/scene.ts).
  const held = useInSuggestion(selection);
  const editingText = useEditor((s) => s.editingText);
  const editingTextNew = useEditor((s) => s.editingTextNew);
  const editingVector = useEditor((s) => s.editingVector);
  const popoverFor = useEditor((s) => s.popoverFor);
  const status = useDoc((s) => s.status);
  const hasDoc = useDoc((s) => !!s.doc);
  // Fetch and compile the canvas engine while the socket loads the document.
  useEffect(() => {
    void preloadCanvasModule().catch(() => {}); // SkiaCanvas retries and displays a load error.
  }, []);
  const pageExists = useDoc((s) => !!(pageId && s.doc?.get(pageId)));
  const screens = useShown((doc) => (pageId && doc ? doc.screens(pageId) : NONE), sameItems);
  // Top-level mains, sets and instances get a name label too (purple, with their glyph).
  const labelled = useShown((doc) => (pageId && doc ? topLevelComponents(doc, pageId) : NONE), sameItems);
  const badges = useScreenBadges(fileId, pageId, screens, review?.preview ?? null);
  // The room above each labelled frame, so labels never pile onto the frame above (ScreenHeader).
  const rooms = useShown((doc) => {
    if (!doc) return NO_ROOMS;
    const boxes = new Map<NodeId, Rect>();
    for (const id of [...screens, ...labelled]) if (doc.get(id)?.visible) boxes.set(id, worldBounds(doc, id));
    return labelRooms(boxes);
  }, sameRooms);
  const isEmpty = useDoc((s) => !!pageId && !!s.doc && s.doc.children(pageId).length === 0);
  // Why the engine can't draw (no WebGL 2, or it stopped): the canvas area says so instead.
  const [engineError, setEngineError] = useState<string | null>(null);
  const background = usePageBackground(pageId);
  const island = useApp((s) => canvasTheme(background, s.theme, s.density));
  const { select, setHover, openPopover, setViewport, setEditingText } = useEditor.getState();

  const altHeld = useEditor((s) => s.measuring);
  const [panning, setPanning] = useState(false);
  // A press on empty canvas held still long enough to pan (grab cursor until it drags or ends).
  const [holdArmed, setHoldArmed] = useState(false);
  const [marquee, setMarquee] = useState<Rect | null>(null);
  const [rotateReadout, setRotateReadout] = useState<{ x: number; y: number; deg: number } | null>(null);
  const [creation, setCreation] = useState<CreationPreview | null>(null);
  const [newText, setNewText] = useState<NewTextState | null>(null);
  const [dragging, setDragging] = useState(false);
  const [contextMenu, setContextMenu] = useState<ContextMenuState | null>(null);
  // Files dragged over the canvas (SVG import).
  const [fileDrag, setFileDrag] = useState(false);
  const gesture = useRef<Gesture | null>(null);
  const { spaceHeld, zoomHeld, dragKeys, noSnap } = useCanvasKeys(gesture);
  const warned = useRef(false);

  // Space held inside a live app's frame is the same temporary hand (its script tells us).
  const liveSpace = useLive((s) => s.space);
  const handMode = tool === "hand" || spaceHeld || liveSpace;

  // Interact: the live app goes with the tool and with the file.
  useEffect(() => {
    // The Comment tool keeps the live app (comments are left on any state of it).
    if (tool !== "interact" && tool !== "comment" && useLive.getState().screenId) useLive.getState().leave();
  }, [tool]);
  useEffect(() => () => resetLive(), [fileId]);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && useEditor.getState().tool === "interact" && useLive.getState().screenId) useLive.getState().leave();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // The text being edited when a press began. An editor ends its edit on that same press (its
  // capture listener) and React re-renders before the canvas sees it, so read it first: this
  // listener is registered before any editor's.
  const newTextRef = useRef<NewTextState | null>(null);
  newTextRef.current = newText;
  const editingAtPress = useRef<NodeId | "new" | null>(null);
  useEffect(() => {
    const note = () => {
      const s = useEditor.getState();
      editingAtPress.current = s.editingText ?? (newTextRef.current ? (newTextRef.current.id ?? "new") : null);
    };
    document.addEventListener("pointerdown", note, true);
    return () => document.removeEventListener("pointerdown", note, true);
  }, []);

  // The creation tools' insertion line goes with the tool (and when the pointer leaves the canvas).
  useEffect(() => {
    if (!CREATE_TOOLS.has(tool)) return;
    const el = rootRef.current;
    const clear = () => !gesture.current && usePreview.setState({ insertion: null });
    el?.addEventListener("pointerleave", clear);
    return () => {
      el?.removeEventListener("pointerleave", clear);
      usePreview.setState({ insertion: null });
    };
  }, [tool]);

  useCanvasNavigation(rootRef, fileId, pageId, pageExists);

  // Esc cancels an in-progress drag (before the editor-wide Esc handler deselects): every
  // gesture's preview and readout goes, and nothing is committed.
  /** Drop the gesture in progress: its preview and readout go, nothing is committed. */
  const abortGesture = () => {
    const g = gesture.current;
    if (g && "gesture" in g) g.gesture.cancel();
    if (g?.kind === "press") g.hold?.end();
    gesture.current = null;
    setHoldArmed(false);
    setMarquee(null);
    setCreation(null);
    setRotateReadout(null);
    setDragging(false);
    setPanning(false);
  };
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      const g = gesture.current;
      if (!g || g.kind === "pan" || g.kind === "press") return;
      e.preventDefault();
      e.stopImmediatePropagation();
      abortGesture();
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, []);

  const worldAt = (e: { clientX: number; clientY: number }): Point => screenToWorld(useEditor.getState().viewport, canvasPoint(rootRef.current!, e));

  const onPointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!fromCanvas(e)) return;
    const el = e.target as Element;
    const handle = el.closest?.("[data-handle]")?.getAttribute("data-handle") as Handle | null;
    const rotateZone = !handle && !!el.closest?.("[data-rotate]");
    const lineEnd = el.closest?.("[data-line-end]")?.getAttribute("data-line-end") as "start" | "end" | null;
    if (!handle && !rotateZone && !lineEnd && el.closest?.("[data-overlay]")) return;
    // What is drawn is what is hit: a suggestion's After view while it is shown.
    const doc = shownDoc();
    const place = placementDoc();
    if (!doc || !place || !pageId) return;
    // A second pointer (another finger, a pen) while a gesture is in progress cancels it rather than
    // replacing it half-done (H1 W24).
    if (gesture.current && !e.isPrimary) {
      abortGesture();
      return;
    }
    // Read the selection at event time: a quick second click can land before React re-renders.
    const selection = useEditor.getState().selection;

    if (e.button === 1 || (e.button === 0 && handMode)) {
      e.preventDefault();
      e.currentTarget.setPointerCapture(e.pointerId);
      const { viewport } = useEditor.getState();
      gesture.current = { kind: "pan", x: e.clientX, y: e.clientY, panX: viewport.panX, panY: viewport.panY };
      setPanning(true);
      return;
    }
    if (e.button !== 0) return;
    if (zoomHeld) {
      e.preventDefault();
      e.currentTarget.setPointerCapture(e.pointerId);
      gesture.current = { kind: "zoom", world: worldAt(e), client: { x: e.clientX, y: e.clientY }, dragging: false };
      return;
    }
    if (tool === "eyedropper") {
      e.preventDefault();
      const color = sampleColor({ x: e.clientX, y: e.clientY });
      if (color) pickColor(color);
      return;
    }
    if (tool === "interact") {
      e.preventDefault();
      const world = worldAt(e);
      const path = hitTest(doc, pageId, world, undefined, 4 / useEditor.getState().viewport.zoom);
      const top = path ? path[0]! : null;
      const node = top ? doc.get(top) : undefined;
      if (top && node && doc.isScreen(top)) {
        if (isCapturedScreen(node)) useLive.getState().enter(fileId, top);
        else toast({ title: "Nothing live here", description: "Interact shows the app on screens opened from a codebase (Open a codebase…)." });
        return;
      }
      // Empty canvas: a click leaves the live app; held still first, a drag pans.
      e.currentTarget.setPointerCapture(e.pointerId);
      const client = { x: e.clientX, y: e.clientY };
      const press: PressGesture = { kind: "press", client, world, target: null, collapse: false, marquee: false, frameClick: null, additive: false, hold: null, deselect: false, leaveLive: true };
      press.hold = holdToPan(client, DRAG_THRESHOLD, () => gesture.current === press && setHoldArmed(true));
      gesture.current = press;
      return;
    }
    const current = editingAtPress.current;
    editingAtPress.current = null;
    if (current || editingText || newText) {
      // The press ends the edit (the editor listens first). Figma: a press on another text layer
      // edits it right away (T18); elsewhere it is an ordinary click (T19).
      e.preventDefault();
      const path = hitTest(doc, pageId, worldAt(e), undefined, 4 / useEditor.getState().viewport.zoom);
      const deepest = path ? path[path.length - 1]! : null;
      const n = deepest ? doc.get(deepest) : undefined;
      if (n && n.kind === "text" && !n.locked && deepest !== current && !heldBySuggestion([deepest!])) {
        select([deepest!]);
        setEditingText(deepest, false, { x: e.clientX, y: e.clientY });
        return;
      }
      if (deepest === current) return;
      select(path ? [pickTarget(doc, path, NONE, isDeep(e))] : []);
      return;
    }
    // Canvas presses never move focus (so in-place editors opened by this press keep it), but
    // a focused panel field still commits, as if focus had left it.
    e.preventDefault();
    if (document.activeElement instanceof HTMLElement && document.activeElement !== document.body) document.activeElement.blur();
    e.currentTarget.setPointerCapture(e.pointerId);
    const world = worldAt(e);
    const client = { x: e.clientX, y: e.clientY };

    if (lineEnd && selection.length === 1) {
      const g = beginLineEnd(selection[0]!, lineEnd);
      if (g) gesture.current = { kind: "lineEnd", gesture: g };
      return;
    }
    if (tool === "line" || tool === "arrow") {
      gesture.current = { kind: "line", tool, world, client, parent: containerAt(place, pageId, world), dragging: false, end: world };
      return;
    }
    if (handle && selection.length >= 1) {
      const g = tool === "scale" ? beginScale(selection, handle) : selection.length === 1 ? beginResize(selection[0]!, handle) : beginGroupResize(selection, handle);
      if (g) gesture.current = { kind: "resize", client, gesture: g };
      return;
    }
    if (rotateZone && selection.length >= 1) {
      const g = selection.length === 1 ? beginRotate(selection[0]!, world) : beginGroupRotate(selection, world);
      if (g) gesture.current = { kind: "rotate", gesture: g };
      return;
    }

    if (tool === "text") {
      // A Text-tool click on a text layer edits it, with the caret at the click (G16, Figma).
      const path = hitTest(doc, pageId, world, undefined, 4 / useEditor.getState().viewport.zoom);
      const deepest = path ? path[path.length - 1]! : null;
      const n = deepest ? doc.get(deepest) : undefined;
      if (n && n.kind === "text" && !n.locked && !heldBySuggestion([deepest!])) {
        e.currentTarget.releasePointerCapture?.(e.pointerId);
        select([deepest!]);
        setEditingText(deepest, false, client);
        return;
      }
    }
    if (CREATE_TOOLS.has(tool)) {
      const parent = containerAt(place, pageId, world);
      // Inside auto layout the new layer takes the place in the flow under the pointer (C6).
      const position = creationSlot(place, parent, world)?.position ?? null;
      gesture.current = tool === "text"
        ? { kind: "text", world, client, parent, position, dragging: false }
        : { kind: "create", tool: tool as ShapeTool, world, client, parent, position, dragging: false };
      return;
    }
    if (tool === "comment") {
      // First click closes an open thread or draft (like Figma); the next one pins a comment.
      const s = useEditor.getState();
      if (s.openThread || s.draftPin) {
        s.setOpenThread(null);
        s.setDraftPin(null);
      } else {
        // A comment pins to the layer drawn there, or the nearest one around it the document has as drawn.
        const path = hitTest(doc, pageId, world, undefined, 4 / useEditor.getState().viewport.zoom)?.filter((id) => place.get(id));
        s.setDraftPin(anchorAt(place, pageId, world, path ?? null));
      }
      return;
    }
    if (!PICK_TOOLS.has(tool)) {
      if (!warned.current) {
        warned.current = true;
        toast({ title: `${TOOLS[tool].label} isn't available yet`, description: "It arrives with the canvas engine. Move, Screen, Rectangle, Ellipse and Text work today." });
      }
      return;
    }

    const path = hitTest(doc, pageId, world, undefined, 4 / useEditor.getState().viewport.zoom);
    if (!MOVE_LIKE.has(tool)) {
      // Select elements / Visual edits pick the deepest element.
      const id = path ? path[path.length - 1]! : null;
      if (!id) {
        select([]);
        openPopover(null);
        return;
      }
      if (e.shiftKey) select(toggleInSelection(selection, id));
      else select([id]);
      if (tool === "select-elements") openPopover(id, world);
      else if (doc.get(id)?.kind === "text" && !e.shiftKey && !heldBySuggestion([id])) setEditingText(id);
      return;
    }

    const additive = e.shiftKey;
    if (!path) {
      // Empty canvas: a drag draws a marquee, a click deselects; held still first, a drag pans.
      const press: PressGesture = { kind: "press", client, world, target: null, collapse: false, marquee: true, frameClick: null, additive, hold: null, deselect: !additive };
      press.hold = holdToPan(client, DRAG_THRESHOLD, () => gesture.current === press && setHoldArmed(true));
      gesture.current = press;
      return;
    }
    const target = pickTarget(doc, path, selection, isDeep(e));
    // Pressing a screen's own background: click selects it, drag draws a marquee inside it.
    const frameBackground = path.length === 1 && doc.isScreen(target) && !selection.includes(target) && doc.children(target).length > 0;
    if (frameBackground) {
      gesture.current = { kind: "press", client, world, target: null, collapse: false, marquee: true, frameClick: target, additive, hold: null, deselect: false };
      return;
    }
    if (additive) {
      const next = toggleInSelection(selection, target);
      select(next);
      gesture.current = { kind: "press", client, world, target: next.includes(target) ? target : null, collapse: false, marquee: false, frameClick: null, additive, hold: null, deselect: false };
      return;
    }
    const inSelection = selection.includes(target);
    if (!inSelection) select([target]);
    gesture.current = { kind: "press", client, world, target, collapse: inSelection && selection.length > 1, marquee: false, frameClick: null, additive, hold: null, deselect: false };
  };

  const onPointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    const g = gesture.current;
    const doc = shownDoc();
    if (!g) {
      // Hover feedback.
      if (!fromCanvas(e)) return;
      if (tool === "eyedropper") {
        const c = sampleColor({ x: e.clientX, y: e.clientY });
        const at = canvasPoint(e.currentTarget, e);
        useEyedropper.getState().setHover(c ? { x: at.x, y: at.y, color: c } : null);
        return;
      }
      if (CREATE_TOOLS.has(tool)) {
        if (useEditor.getState().hover) setHover(null);
        // Over auto layout, the blue line shows where a click would put the new layer (C6).
        const place = placementDoc();
        const parent = !handMode && !editingText && !newText && place && pageId ? containerAt(place, pageId, worldAt(e)) : null;
        const line = parent ? (creationSlot(place!, parent, worldAt(e))?.line ?? null) : null;
        const cur = usePreview.getState().insertion;
        if (cur?.x1 !== line?.x1 || cur?.y1 !== line?.y1 || cur?.x2 !== line?.x2 || cur?.y2 !== line?.y2) usePreview.setState({ insertion: line });
        return;
      }
      if (tool === "interact" && doc && pageId && !handMode) {
        const path = hitTest(doc, pageId, worldAt(e), undefined, 4 / useEditor.getState().viewport.zoom);
        const top = path ? path[0]! : null;
        const id = top && doc.isScreen(top) && top !== useLive.getState().screenId ? top : null;
        if (useEditor.getState().hover !== id) setHover(id);
        return;
      }
      if (handMode || editingText || newText || !doc || !pageId || !PICK_TOOLS.has(tool)) return;
      if ((e.target as Element).closest?.("[data-overlay], [data-handle]")) return setHover(null);
      const path = hitTest(doc, pageId, worldAt(e), undefined, 4 / useEditor.getState().viewport.zoom);
      const id = !path ? null : MOVE_LIKE.has(tool) ? pickTarget(doc, path, useEditor.getState().selection, isDeep(e)) : path[path.length - 1]!;
      setHover(id);
      return;
    }
    const z = useEditor.getState().viewport.zoom;
    switch (g.kind) {
      case "pan":
        setViewport({ panX: g.panX + (e.clientX - g.x), panY: g.panY + (e.clientY - g.y) });
        return;
      case "press": {
        const p = { x: e.clientX, y: e.clientY };
        if (g.hold) {
          const step = g.hold.move(p);
          if (step === "wait") return;
          if (step === "pan") {
            // The hand took the press: the page follows the pointer from the press point, and the
            // selection stays (like Space-drag).
            const v = useEditor.getState().viewport;
            gesture.current = { kind: "pan", x: g.client.x, y: g.client.y, panX: v.panX, panY: v.panY };
            setHoldArmed(false);
            setPanning(true);
            onPointerMove(e);
            return;
          }
        } else if (Math.hypot(p.x - g.client.x, p.y - g.client.y) < DRAG_THRESHOLD) return;
        setHover(null);
        if (g.marquee) {
          gesture.current = { kind: "marquee", world: g.world, base: g.additive ? useEditor.getState().selection : NONE };
        } else if (g.target) {
          if (heldByInstance(useEditor.getState().selection)) {
            gesture.current = null;
            return;
          }
          const moving = beginMove(useEditor.getState().selection, pageId);
          if (!moving) {
            gesture.current = null;
            return;
          }
          gesture.current = { kind: "move", client: g.client, gesture: moving };
          setDragging(true);
        } else {
          gesture.current = null;
          return;
        }
        onPointerMove(e);
        return;
      }
      case "move":
        g.gesture.update((e.clientX - g.client.x) / z, (e.clientY - g.client.y) / z, {
          constrain: e.shiftKey,
          duplicate: e.altKey,
          pointer: worldAt(e),
          zoom: z,
          noSnap: noSnap(e),
          noNest: dragKeys.current.noNest,
        });
        return;
      case "lineEnd":
        setDragging(true);
        g.gesture.update(worldAt(e), e.shiftKey);
        return;
      case "line": {
        if (!g.dragging && Math.hypot(e.clientX - g.client.x, e.clientY - g.client.y) < DRAG_THRESHOLD) return;
        g.dragging = true;
        const raw = worldAt(e);
        g.end = e.shiftKey ? snapAngle(g.world, raw) : raw;
        setCreation({ kind: "line", rect: { x: g.world.x, y: g.world.y, w: 0, h: 0 }, line: { x1: g.world.x, y1: g.world.y, x2: g.end.x, y2: g.end.y } });
        return;
      }
      case "rotate": {
        setDragging(true);
        const deg = g.gesture.update(worldAt(e), e.shiftKey);
        const p = canvasPoint(rootRef.current!, e);
        setRotateReadout({ x: p.x, y: p.y, deg });
        return;
      }
      case "resize":
        setDragging(true);
        g.gesture.update((e.clientX - g.client.x) / z, (e.clientY - g.client.y) / z, { shift: e.shiftKey, alt: e.altKey, ignoreConstraints: e.metaKey || e.ctrlKey, zoom: z });
        return;
      case "zoom": {
        if (!g.dragging && Math.hypot(e.clientX - g.client.x, e.clientY - g.client.y) < DRAG_THRESHOLD) return;
        g.dragging = true;
        const rect = rectFromPoints(g.world, worldAt(e));
        const v = useEditor.getState().viewport;
        setMarquee({ x: rect.x * v.zoom + v.panX, y: rect.y * v.zoom + v.panY, w: rect.w * v.zoom, h: rect.h * v.zoom });
        return;
      }
      case "marquee": {
        if (!doc || !pageId) return;
        const rect = rectFromPoints(g.world, worldAt(e));
        const hits = marqueeHits(doc, pageId, rect, undefined, e.altKey);
        const next = toggleMarquee(g.base, hits);
        if (!sameItems(next, useEditor.getState().selection)) select(next);
        const v = useEditor.getState().viewport;
        setMarquee({ x: rect.x * v.zoom + v.panX, y: rect.y * v.zoom + v.panY, w: rect.w * v.zoom, h: rect.h * v.zoom });
        return;
      }
      case "create":
      case "text": {
        if (!g.dragging && Math.hypot(e.clientX - g.client.x, e.clientY - g.client.y) < DRAG_THRESHOLD) return;
        g.dragging = true;
        const p = worldAt(e);
        // Space held while drawing moves the shape being drawn (Figma): its start follows the pointer.
        if (dragKeys.current.noNest && g.last) g.world = { x: g.world.x + p.x - g.last.x, y: g.world.y + p.y - g.last.y };
        g.last = p;
        setCreation({ kind: g.kind === "text" ? "text" : g.tool, rect: dragRect(g.world, p, { shift: e.shiftKey, alt: e.altKey }) });
        return;
      }
    }
  };

  const endGesture = (e: ReactPointerEvent<HTMLDivElement>) => {
    const g = gesture.current;
    gesture.current = null;
    setDragging(false);
    if (!g) return;
    switch (g.kind) {
      case "pan":
        setPanning(false);
        return;
      case "press":
        g.hold?.end();
        setHoldArmed(false);
        if (g.leaveLive) {
          if (e.type !== "pointercancel") useLive.getState().leave();
        } else if (g.deselect) {
          if (e.type !== "pointercancel") select([]);
        }
        else if (g.frameClick) select(g.additive ? toggleInSelection(useEditor.getState().selection, g.frameClick) : [g.frameClick]);
        else if (g.collapse && g.target) select([g.target]);
        return;
      case "lineEnd":
        if (e.type === "pointercancel") g.gesture.cancel();
        else g.gesture.commit();
        return;
      case "line": {
        setCreation(null);
        if (e.type === "pointercancel") return;
        // A click without dragging makes a 100 px horizontal line.
        const end = g.dragging ? g.end : { x: g.world.x + DEFAULT_SHAPE, y: g.world.y };
        if (Math.hypot(end.x - g.world.x, end.y - g.world.y) < 1) return;
        const a = localRect(g.parent, { x: Math.round(g.world.x), y: Math.round(g.world.y), w: 0, h: 0 });
        const b = localRect(g.parent, { x: Math.round(end.x), y: Math.round(end.y), w: 0, h: 0 });
        const args = { parent: g.parent, x1: a.x, y1: a.y, x2: b.x, y2: b.y, ...(g.tool === "arrow" ? { endCap: "arrow" } : {}) };
        backToMove(g.tool);
        void run({ command: "shape.createLine", args }, { select: true });
        return;
      }
      case "move":
      case "resize":
      case "rotate":
        setRotateReadout(null);
        if (e.type === "pointercancel") g.gesture.cancel();
        else g.gesture.commit();
        return;
      case "marquee":
        setMarquee(null);
        return;
      case "zoom": {
        setMarquee(null);
        if (e.type === "pointercancel") return;
        const end = worldAt(e);
        const rect = rectFromPoints(g.world, end);
        const z = useEditor.getState().viewport.zoom;
        if (g.dragging && rect.w * z > 4 && rect.h * z > 4) zoomToArea(rect);
        else {
          const p = canvasPoint(rootRef.current!, e);
          zoomStep(e.altKey ? -1 : 1, p.x, p.y);
        }
        return;
      }
      case "create": {
        setCreation(null);
        if (e.type === "pointercancel" || !pageId) return;
        const end = worldAt(e);
        let cmd;
        let r: Rect;
        if (g.dragging) {
          r = dragRect(g.world, end, { shift: e.shiftKey, alt: e.altKey });
          if (r.w < 1 || r.h < 1) return;
          // A drawn layer goes into the frame under its start only if it is smaller than that frame
          // (Figma's nesting rule, as for moves); the start may have moved with Space.
          const doc = placementDoc();
          const parent = doc ? containerAt(doc, pageId, g.world, undefined, undefined, { w: r.w, h: r.h }) : g.parent;
          if (parent !== g.parent) {
            g.parent = parent;
            g.position = doc ? (creationSlot(doc, parent, g.world)?.position ?? null) : null;
          }
        } else {
          // A click: 100 × 100 centred on it; a top-level frame takes the size of the last one the
          // Frame tool made (Figma).
          const topFrame = g.tool === "frame" && g.parent === pageId;
          const size = (topFrame ? useEditor.getState().lastFrameSize : null) ?? { w: DEFAULT_SHAPE, h: DEFAULT_SHAPE };
          r = { x: Math.round(g.world.x - size.w / 2), y: Math.round(g.world.y - size.h / 2), w: size.w, h: size.h };
        }
        if (g.tool === "frame") {
          const topLevel = g.parent === pageId;
          // Drawing a frame around layers nests them (Figma); not inside auto layout, where the
          // new frame takes a slot in the flow instead.
          const doc = placementDoc();
          const wrap = g.dragging && doc && g.position === null ? enclosedLayers(doc, g.parent, r) : [];
          cmd = createFrameCommand(g.parent, localRect(g.parent, r), { topLevel, wrap, position: g.position });
          if (topLevel) useEditor.getState().setLastFrameSize({ w: Math.round(r.w), h: Math.round(r.h) });
        } else if (g.tool === "section") {
          // Sections go on the page or in the section under them, taking in what they're drawn around (P4.5c).
          const doc = placementDoc();
          const home = doc ? sectionHome(doc, g.parent, true) : g.parent;
          const wrap = g.dragging && doc ? enclosedLayers(doc, home, r) : [];
          cmd = createShapeCommand("section", home, localRect(home, r), null, wrap);
        } else {
          cmd = createShapeCommand(g.tool, g.parent, localRect(g.parent, r), g.position);
        }
        usePreview.setState({ insertion: null });
        backToMove(g.tool);
        void run(cmd, { select: true });
        return;
      }
      case "text": {
        setCreation(null);
        usePreview.setState({ insertion: null });
        if (e.type === "pointercancel" || !pageId) return;
        // A click: auto width, top-left at the click (T7). A drag: a fixed box (Figma T2/T3).
        const r = g.dragging ? dragRect(g.world, worldAt(e), { shift: e.shiftKey, alt: e.altKey }) : null;
        const box = r && r.w >= 1 && r.h >= 1 ? r : null;
        // A drawn box nests like a drawn shape: only into a frame bigger than it.
        const doc = placementDoc();
        const parent = box && doc ? containerAt(doc, pageId, g.world, undefined, undefined, { w: box.w, h: box.h }) : g.parent;
        const position = parent === g.parent ? g.position : doc ? (creationSlot(doc, parent, g.world)?.position ?? null) : null;
        setNewText({ spec: { at: g.world, box }, parent, position, group: beginUndoGroup("text"), id: null });
        return;
      }
    }
  };

  const lastDown = useRef<{ x: number; y: number } | null>(null);
  const onDoubleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    if (!fromCanvas(e)) return;
    // A click then a quick drag from the same spot is a move, not a double-click.
    const down = lastDown.current;
    if (down && Math.hypot(e.clientX - down.x, e.clientY - down.y) > 3) return;
    if (tool !== "move" || (e.target as Element).closest?.("[data-overlay], [data-handle]")) return;
    const doc = shownDoc();
    if (!doc || !pageId) return;
    const path = hitTest(doc, pageId, worldAt(e), undefined, 4 / useEditor.getState().viewport.zoom);
    if (!path) return;
    const sel = useEditor.getState().selection;
    const deepest = path[path.length - 1]!;
    const kind = doc.get(deepest)?.kind;
    // Editing text, a crop or points changes the layer: not one the suggestion in view holds.
    if (sel.length === 1 && sel[0] === deepest && kind === "text") {
      if (!heldBySuggestion([deepest])) setEditingText(deepest);
      return;
    }
    // Double-clicking an image layer crops it (Figma; P3.4a).
    const fills = doc.get(deepest)?.fills ?? [];
    if (sel.length === 1 && sel[0] === deepest && (kind === "rectangle" || kind === "frame") && imageFillIndex(fills) >= 0) {
      if (!heldBySuggestion([deepest])) useImageCrop.getState().set({ id: deepest, index: imageFillIndex(fills) });
      return;
    }
    // Double-clicking a vector or shape edits its points and handles (Figma; shapes convert on the first edit).
    if (sel.length === 1 && sel[0] === deepest && kind && POINT_EDITABLE.has(kind)) {
      if (!heldBySuggestion([deepest])) useEditor.getState().setEditingVector(deepest);
      return;
    }
    const next = diveTarget(path, sel);
    if (next) {
      select([next]);
      if (next === deepest && (kind === "text" || kind === "vector") && heldBySuggestion([next])) return;
      if (next === deepest && kind === "text") setEditingText(next);
      else if (next === deepest && kind === "vector") useEditor.getState().setEditingVector(next);
    }
  };

  const cursor = panning ? "grabbing" : handMode || holdArmed ? "grab" : zoomHeld ? (altHeld ? "zoom-out" : "zoom-in") : SHAPE_TOOLS.has(tool) || tool === "line" || tool === "arrow" || tool === "pen" || tool === "pencil" ? "crosshair" : tool === "text" ? "text" : tool === "select-elements" || tool === "visual-edits" ? "crosshair" : tool === "comment" ? "cell" : tool === "eyedropper" ? "crosshair" : tool === "interact" ? "pointer" : "default";
  const showOverlays = hasDoc && pageExists && !engineError;

  return (
    <div
      ref={rootRef}
      className="canvas"
      data-canvas-root
      data-tool={tool}
      data-dragging={dragging || undefined}
      data-theme={island}
      style={{ cursor, background: background ? colorToCss(background) : undefined }}
      onPointerDown={onPointerDown}
      onPointerDownCapture={(e) => (lastDown.current = { x: e.clientX, y: e.clientY })}
      onPointerMove={onPointerMove}
      onPointerUp={endGesture}
      onPointerCancel={endGesture}
      onPointerLeave={() => {
        if (!gesture.current) setHover(null);
        useEyedropper.getState().setHover(null);
      }}
      onDoubleClick={onDoubleClick}
      onContextMenu={(e) => {
        if (!fromCanvas(e)) return;
        const el = e.target as Element;
        // Text fields keep the browser's menu (spelling, copy/paste of text).
        if (el.closest?.(".cv-text-editor, input, textarea, [contenteditable]")) return;
        e.preventDefault();
        if (gesture.current) return;
        const doc = shownDoc();
        if (!doc || !pageId) return;
        const world = worldAt(e);
        // Right-clicking a layer selects it first, unless it is already part of the selection;
        // empty canvas clears the selection and shows the canvas actions (Figma).
        const path = hitTest(doc, pageId, world, undefined, 4 / useEditor.getState().viewport.zoom);
        if (path) {
          const sel = useEditor.getState().selection;
          const target = MOVE_LIKE.has(tool) ? pickTarget(doc, path, sel, isDeep(e)) : path[path.length - 1]!;
          if (!sel.includes(target)) select([target]);
        } else select([]);
        const p = canvasPoint(rootRef.current!, e);
        setContextMenu({ x: p.x, y: p.y, world });
      }}
      onDragOver={(e) => {
        if (e.dataTransfer.types.includes(ASSET_TYPE) && assetDrag.current) {
          // An asset from the Assets panel: where it would go (outline, the flow's line).
          e.preventDefault();
          e.dataTransfer.dropEffect = "copy";
          const doc = placementDoc();
          const drawn = shownDoc();
          const a = assetDrag.current;
          const drop = doc && drawn && pageId ? assetDrop(doc, pageId, a.id, a, worldAt(e), e.altKey, drawn) : null;
          usePreview.getState().setDrag({ guides: [], dropTarget: drop?.target ?? null, doc: null, insertion: drop?.line ?? null });
          return;
        }
        if (!e.dataTransfer.types.includes("Files")) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "copy";
        if (!fileDrag) setFileDrag(true);
      }}
      onDragLeave={(e) => {
        if (e.currentTarget.contains(e.relatedTarget as Node | null)) return;
        setFileDrag(false);
        if (assetDrag.current) usePreview.getState().endDrag();
      }}
      onDrop={(e) => {
        if (e.dataTransfer.types.includes(ASSET_TYPE) && assetDrag.current) {
          e.preventDefault();
          usePreview.getState().endDrag();
          const doc = placementDoc();
          const drawn = shownDoc();
          const a = assetDrag.current;
          assetDrag.current = null;
          let drop = doc && drawn && pageId ? assetDrop(doc, pageId, a.id, a, worldAt(e), e.altKey, drawn) : null;
          // A swap changes the instance: not one the suggestion in view holds.
          if (drop?.command.command === "instance.swap" && heldBySuggestion([drop.target!])) drop = null;
          if (drop && a.library) void dropLibraryAsset(drop.command, a.library);
          else if (drop) void run(drop.command, { select: true });
          rootRef.current?.focus();
          return;
        }
        if (!e.dataTransfer.files.length) return;
        e.preventDefault();
        setFileDrag(false);
        void importFiles([...e.dataTransfer.files], worldAt(e));
      }}
      data-file-drag={fileDrag || undefined}
      role="application"
      aria-label="Canvas"
      aria-roledescription="design canvas"
      aria-busy={!hasDoc || undefined}
    >
      {showOverlays && pageId ? <SkiaCanvas pageId={pageId} onUnavailable={setEngineError} /> : null}
      {engineError ? <EngineUnavailable reason={engineError} /> : null}

      {!hasDoc ? (
        <div className="canvas__loading">
          <Spinner label={status === "reconnecting" ? "Reconnecting to the local server" : "Opening file"} />
        </div>
      ) : isEmpty && !(pageId && sceneDoc && sceneDoc.children(pageId).length > 0) && running.length === 0 && !newText && !creation && tool !== "pen" && tool !== "pencil" ? (
        <div className="canvas__empty">
          <p>This page is empty.</p>
          <p className="u-muted">
            Press <kbd>F</kbd> to add a frame or a device screen, or <kbd>R</kbd> to draw a rectangle.
          </p>
        </div>
      ) : null}

      {showOverlays ? <PixelGrid /> : null}
      {showOverlays ? (
        <div className="canvas__overlay">
          {versionShown ? null : <SuggestionOverlay review={review} running={running} />}
          <SelectionOverlay marquee={marquee} creation={creation} hideHandles={!!editingText || !!editingVector || dragging} />
          <GridHandles hidden={!!editingText || !!editingVector || dragging || !!marquee || held} />
          <SpacingHandles hidden={!!editingText || !!editingVector || dragging || !!marquee || held} />
          <SmartHandles hidden={!!editingText || !!editingVector || dragging || !!marquee || held} />
          {dragging || held ? null : <GradientHandles />}
          <ArcHandles hidden={!!editingText || !!editingVector || dragging || !!marquee || held} />
          {pageId ? <LayoutGrids pageId={pageId} /> : null}
          {pageId ? <SectionLabels pageId={pageId} /> : null}
          {pageId ? <Rulers pageId={pageId} /> : null}
          {held ? null : <ImageCrop />}
          {screens.map((sid) => (
            <ScreenHeader key={sid} id={sid} room={rooms.get(sid)} comments={badges.get(sid)?.comments ?? 0} pending={badges.get(sid)?.pending ?? 0} />
          ))}
          {labelled.map((sid) => (
            <ScreenHeader key={sid} id={sid} room={rooms.get(sid)} />
          ))}
          {versionShown ? <VersionBanner fileId={fileId} /> : <ReviewBar review={review} />}
          <StatusLine fileId={fileId} />
          <ReturnToInstance />
          {dragging || held ? null : <AddVariantButton />}
          {rotateReadout ? (
            <span className="cv-size u-num" style={{ transform: `translate(${rotateReadout.x + 14}px, ${rotateReadout.y + 14}px)` }}>
              {Math.round(rotateReadout.deg * 10) / 10}°
            </span>
          ) : null}
          {tool === "eyedropper" ? <EyedropperLoupe /> : null}
          {tool === "interact" || tool === "comment" ? <LiveFrame passThrough={handMode} mode={tool === "comment" ? "comment" : "use"} /> : null}
          {tool === "comment" ? <CommentLayer fileId={fileId} rootRef={rootRef} /> : null}
          {tool === "select-elements" && popoverFor ? <ElementPopover id={popoverFor} /> : null}
          {pageId ? <VectorEditor rootRef={rootRef} pageId={pageId} passThrough={handMode || zoomHeld} /> : null}
          {contextMenu ? <CanvasContextMenu menu={contextMenu} onClose={() => setContextMenu(null)} /> : null}
          {tool === "visual-edits" && selection.length === 1 && !editingText && !dragging && !held ? <VisualEditsInspector id={selection[0]!} rootRef={rootRef} /> : null}
          {editingText && !editingTextNew ? (
            <ExistingTextEditor
              key={editingText}
              id={editingText}
              onCommit={async (id, args) => (await (args ? exec("text.setContent", { id, ...args }) : exec("node.delete", { ids: [id] }))) !== null}
              onDone={() => setEditingText(null)}
            />
          ) : null}
          {newText ? (
            <NewTextEditor
              key={newText.group}
              spec={newText.spec}
              create={async (topLeft) => {
                const { parent, position, group, spec } = newText;
                const at = localRect(parent, { ...topLeft, w: 0, h: 0 });
                const r = await run(newTextCommand(parent, at, { box: spec.box, position }), { select: true, undoGroup: group });
                const id = r?.select?.[0] ?? null;
                if (!id) {
                  endUndoGroup(group);
                  return null;
                }
                // Selected and being edited: the panels show it while you type (UF1.5). Unless the
                // person already moved on (clicked another text while this one was being created), or
                // the session already ended (Esc before the server answered: a gesture may be under way).
                const s = useEditor.getState();
                if (newTextRef.current?.group === group && (!s.editingText || s.editingTextNew)) asSystem(() => setEditingText(id, true));
                setNewText((cur) => (cur?.group === group ? { ...cur, id } : cur));
                return id;
              }}
              commit={async (id, args) => (await run({ command: "text.setContent", args: { id, ...args } }, { undoGroup: newText.group })) !== null}
              discard={async (id) => {
                if (!(await discardUndoGroup(newText.group))) await exec("node.delete", { ids: [id] });
              }}
              onDone={(id) => {
                const group = newText.group;
                endUndoGroup(group);
                setNewText((cur) => (cur?.group === group ? null : cur));
                const s = useEditor.getState();
                if (s.editingTextNew && (id === null || s.editingText === id)) s.setEditingText(null);
                backToMove("text");
              }}
            />
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
