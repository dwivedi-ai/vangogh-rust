import { invert, multiply, type Affine, type NodeId, type VectorNetwork } from "@vangogh/engine";
import { Button, Kbd, Tooltip } from "@vangogh/ui";
import { IconLasso, IconMove, IconPaint, IconPen } from "@vangogh/ui/icons";
import { useEffect, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent, type RefObject } from "react";
import { isTyping } from "../../lib/hotkeys";
import { useApp } from "../../state/app";
import { run } from "../doc/actions";
import { screenToWorld, worldTransform, type Point } from "../doc/geometry";
import { snapAngle } from "../doc/lines";
import { usePreview } from "../doc/preview";
import { containerAt } from "../doc/selection";
import { SNAP_SCREEN_PX } from "../doc/snapping";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { placementDoc } from "../doc/scene";
import { adjacency, EMPTY_NETWORK, networkOverride, POINT_EDITABLE, sameNetwork, segmentCubic, shapeNetwork, strokeD, transformNetwork } from "../doc/vector";
import {
  bendSegment, bucketToggle, bucketWouldFill, deleteVertices, faceAt, lassoVertices, moveVertices, nearestOnNetwork, networkFaces, penAdd, penConnect, penDragClose,
  penDragHandle, penStart, penUndo, segmentCrossings, setHandle, snapHandleAngle, snapToGeometry, splitSegment, toggleSmooth, vertexAtPoint, vertexHandles,
  fitFreehand, type Face, type PenState, type SegEnd,
} from "../doc/vectorEdit";
import { useEditor } from "../store";
import { useVectorEdit } from "./vectorEditState";
import { useView } from "../viewState";

/*
 * Pen (P), pencil (⇧P) and vector edit mode (P3.1), as one overlay above the canvas. Everything
 * is computed in screen pixels (the network mapped by viewport ∘ layer transform), so hit sizes
 * are constant at any zoom; changes are mapped back to the layer's local pixels and committed as
 * one command per gesture (`shape.createVector` / `vector.setNetwork`), previewed locally first.
 */

const VERTEX_HIT = 7;
const SEGMENT_HIT = 5;
const CLOSE_HIT = 8;
const DRAG_THRESHOLD = 3;

type Gesture =
  // `screen`: the network on screen at the start, and where its fixed segments cross (snap targets).
  | { kind: "vertices"; start: Point; base: VectorNetwork; ids: number[]; grab: number; moved: boolean; collapseTo: number | null; screen: VectorNetwork; crossings: Point[]; net?: VectorNetwork }
  | { kind: "handle"; seg: number; end: SegEnd; base: VectorNetwork; net?: VectorNetwork }
  | { kind: "bend"; seg: number; t: number; start: Point; base: VectorNetwork; net?: VectorNetwork }
  | { kind: "marquee"; start: Point; base: number[]; before: number[]; moved: boolean }
  | { kind: "lasso"; pts: Point[]; base: number[]; before: number[] }
  // `from`: the pen right after the click, before any handle drag (what Esc mid-drag goes back to).
  | { kind: "pen"; at: Point; dragging: boolean; from: PenState }
  | { kind: "penClose"; v: number; at: Point; from: PenState }
  | { kind: "pencil"; pts: Point[] };

const linear = (m: Affine): Affine => ({ ...m, e: 0, f: 0 });
const applyM = (m: Affine, p: Point): Point => ({ x: m.a * p.x + m.c * p.y + m.e, y: m.b * p.x + m.d * p.y + m.f });
const viewMatrix = (v: { zoom: number; panX: number; panY: number }): Affine => ({ a: v.zoom, b: 0, c: 0, d: v.zoom, e: v.panX, f: v.panY });

function canvasPoint(el: HTMLElement, e: { clientX: number; clientY: number }): Point {
  const r = el.getBoundingClientRect();
  return { x: e.clientX - r.left, y: e.clientY - r.top };
}

export function VectorEditor({ rootRef, pageId, passThrough }: { rootRef: RefObject<HTMLDivElement | null>; pageId: NodeId; passThrough: boolean }) {
  const tool = useEditor((s) => s.tool);
  const editing = useEditor((s) => s.editingVector);
  const viewport = useEditor((s) => s.viewport);
  const node = useDoc((s) => (editing ? s.doc?.get(editing) : undefined));
  // Vectors, and shapes (P3.1d: they become vectors when a point is first edited).
  const mode: "edit" | "pen" | "pencil" | null = editing && node && POINT_EDITABLE.has(node.kind) ? "edit" : tool === "pen" ? "pen" : tool === "pencil" ? "pencil" : null;

  // Edit mode: vertex selection (shared with the right panel), the edit tool, a network being
  // changed by a gesture (local pixels at the gesture's start transform), and the pen's path.
  const sel = useVectorEdit((s) => s.sel);
  const setSel = useVectorEdit((s) => s.setSel);
  const editTool = useVectorEdit((s) => s.tool);
  const [draft, setDraft] = useState<VectorNetwork | null>(null);
  const [pen, setPen] = useState<PenState | null>(null);
  const [pencil, setPencil] = useState<Point[] | null>(null);
  const [cursor, setCursor] = useState<Point | null>(null);
  const [hover, setHover] = useState<{ kind: "vertex"; i: number } | { kind: "segment"; seg: number; point: Point } | null>(null);
  const [marquee, setMarquee] = useState<{ x: number; y: number; w: number; h: number } | null>(null);
  const [lasso, setLasso] = useState<Point[] | null>(null);
  // Where a point snapped to geometry (screen), and the area the paint bucket would change.
  const [snapMark, setSnapMark] = useState<Point | null>(null);
  const [bucketHover, setBucketHover] = useState<{ face: Face; fill: boolean } | null>(null);
  const gesture = useRef<Gesture | null>(null);
  const penParent = useRef<NodeId | null>(null);
  // Pointer events don't count clicks reliably: track double-clicks here.
  const lastClick = useRef<{ t: number; p: Point } | null>(null);
  const isDouble = (p: Point) => {
    const now = performance.now();
    const prev = lastClick.current;
    const double = !!prev && now - prev.t < 400 && Math.hypot(prev.p.x - p.x, prev.p.y - p.y) < 5;
    lastClick.current = double ? null : { t: now, p };
    return double;
  };

  // A new layer (or leaving edit mode) starts fresh.
  useEffect(() => {
    setSel([]);
    useVectorEdit.getState().setTool("move");
    setDraft(null);
    setPen(null);
    setHover(null);
    setBucketHover(null);
  }, [editing, setSel]);
  // After a click closed (or connected) the pen's path: once the committed vector is the edited
  // one, the pen goes on from that vertex, selected (Figma: the Pen stays the tool).
  const [continueAt, setContinueAt] = useState<{ id: NodeId; v: number } | null>(null);
  // Leaving the pen with a path in progress keeps what was drawn (Figma).
  const penRef = useRef(pen);
  penRef.current = pen;
  const modeRef = useRef(mode);
  modeRef.current = mode;

  // Local pixels → page (edit mode), or page itself while drawing a new path.
  const world: Affine = useMemo(() => {
    const doc = docSnapshot().doc;
    return mode === "edit" && editing && doc ? worldTransform(doc, editing) : { a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 };
    // node: the transform changes when the doc does.
  }, [mode, editing, node]);
  const toScreen = useMemo(() => multiply(viewMatrix(viewport), world), [viewport, world]);
  const fromScreen = useMemo(() => invert(toScreen), [toScreen]);

  const base = useMemo(() => (mode === "edit" && node ? shapeNetwork(node) : EMPTY_NETWORK), [mode, node]);
  const shown = pen?.net ?? draft ?? base;
  useEffect(() => {
    if (!continueAt || continueAt.id !== editing || mode !== "edit" || continueAt.v >= base.vertices.length) return;
    setContinueAt(null);
    if (useEditor.getState().tool !== "pen") return setPen(null);
    setPen(penStart(base, continueAt.v));
    setSel([continueAt.v]);
  }, [continueAt, editing, mode, base, setSel]);
  // The paint bucket's areas (local pixels), computed while it is the tool.
  const faces = useMemo(() => (mode === "edit" && editTool === "paint" ? networkFaces(shown) : []), [mode, editTool, shown]);
  const layerFilled = !!node?.fills.some((p) => p.visible);
  const screenNet = useMemo(() => transformNetwork(shown, toScreen), [shown, toScreen]);
  const validSel = sel.filter((i) => i < shown.vertices.length);

  const local = (screen: Point): Point => (fromScreen ? applyM(fromScreen, screen) : screen);
  /** Points land on whole page pixels (Figma's pixel grid) when the layer isn't rotated or scaled. */
  const snapLocal = (p: Point): Point =>
    useView.getState().snapToPixelGrid && world.a === 1 && world.b === 0 && world.c === 0 && world.d === 1 ? { x: Math.round(p.x + world.e) - world.e, y: Math.round(p.y + world.f) - world.f } : p;
  const localDelta = (dx: number, dy: number): Point => (fromScreen ? applyM(linear(fromScreen), { x: dx, y: dy }) : { x: dx, y: dy });

  /** Preview `net` on the canvas while a gesture runs (edit mode). */
  const preview = (net: VectorNetwork) => {
    setDraft(net);
    if (editing && node) usePreview.getState().set({ [editing]: networkOverride(node, net) });
  };

  const commit = (net: VectorNetwork) => {
    if (!editing) return;
    if (!net.segments.length) {
      // Nothing left: the layer goes (Figma deletes an emptied vector).
      useEditor.getState().setEditingVector(null);
      void run({ command: "node.delete", args: { ids: [editing] } });
      return;
    }
    if (sameNetwork(net, base)) {
      // A point dragged back to where it was: nothing to commit (the server would say `no_op`).
      cancelDraft();
      return;
    }
    setDraft(net);
    usePreview.getState().set({ [editing]: networkOverride(node!, net) });
    void run({ command: "vector.setNetwork", args: { id: editing, network: net } }, { clear: [editing] }).then(() => setDraft(null));
  };

  /**
   * Finish the pen's path: commit it into the edited vector, or create a new vector. `from`: the
   * vertex a click just closed (or connected) the path at — the Pen stays the tool and goes on
   * from it (Figma); without it (Enter, Esc) the tool goes back to Move.
   */
  const finishPen = (s: PenState | null = penRef.current, from: number | null = null) => {
    // While a continued path is committed, what was drawn stays on screen (no rubber band).
    setPen(from === null || !s ? null : { ...s, last: null });
    setCursor(null);
    if (!s || !s.net.segments.length) return;
    if (modeRef.current === "edit") {
      const id = editing;
      if (from === null || !id) {
        commit(s.net);
        // Enter / Esc end the drawing: the Move tool, still in edit mode (as for a new path).
        if (useEditor.getState().tool === "pen") useEditor.getState().setTool("move");
        return;
      }
      // Committing can move the layer's origin (the network is normalized): go on from the stored network.
      if (sameNetwork(s.net, base)) setContinueAt({ id, v: from });
      else void run({ command: "vector.setNetwork", args: { id, network: s.net } }, { clear: [id] }).then((r) => (r ? setContinueAt({ id, v: from }) : setPen(null)));
      return;
    }
    const doc = docSnapshot().doc;
    const parent = penParent.current ?? pageId;
    const inv = doc ? invert(worldTransform(doc, parent)) : null;
    const network = inv ? transformNetwork(s.net, inv) : s.net;
    void run({ command: "shape.createVector", args: { parent, network } }, { select: true }).then((r) => {
      const id = r?.select?.[0];
      if (!id) return setPen(null);
      // Figma leaves you editing the new path; Esc again leaves edit mode.
      const st = useEditor.getState();
      if (from === null && st.tool === "pen") st.setTool("move");
      st.setEditingVector(id);
      if (from !== null) setContinueAt({ id, v: from });
    });
  };

  const hitVertex = (p: Point) => vertexAtPoint(screenNet, p, VERTEX_HIT);
  const visibleHandles = () =>
    validSel.flatMap((v) => vertexHandles(shown, v)).filter((h) => h.tangent.x !== 0 || h.tangent.y !== 0);
  const hitHandle = (p: Point) =>
    visibleHandles().find((h) => {
      const sv = screenNet.vertices[h.vertex]!;
      const s = screenNet.segments[h.seg]!;
      const t = h.end === "start" ? s.tangentStart : s.tangentEnd;
      return Math.hypot(sv.x + t.x - p.x, sv.y + t.y - p.y) <= VERTEX_HIT;
    }) ?? null;
  const hitSegment = (p: Point) => {
    const n = nearestOnNetwork(screenNet, p);
    return n && n.dist <= SEGMENT_HIT ? n : null;
  };

  // ---------- Pointer ----------

  /** A pen click: the point lands now; dragging before release pulls its handles. */
  const penPress = (next: PenState, at: Point) => {
    setPen(next);
    gesture.current = { kind: "pen", at, dragging: false, from: next };
  };

  const onPointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || !mode) return;
    e.preventDefault();
    e.stopPropagation();
    if (document.activeElement instanceof HTMLElement && document.activeElement !== document.body) document.activeElement.blur();
    e.currentTarget.setPointerCapture(e.pointerId);
    const p = canvasPoint(rootRef.current!, e);
    const double = isDouble(p);

    if (mode === "pencil") {
      const w = screenToWorld(viewport, p);
      penParent.current = containerAt(placementDoc()!, pageId, w);
      gesture.current = { kind: "pencil", pts: [w] };
      setPencil([w]);
      return;
    }

    const penActive = mode === "pen" || tool === "pen";
    if (penActive) {
      const s = pen;
      const v = hitVertex(p);
      if (s && s.last !== null) {
        // Close onto the chain's start, or connect to another vertex.
        const closeTo = s.chainStart !== null && Math.hypot(screenNet.vertices[s.chainStart]!.x - p.x, screenNet.vertices[s.chainStart]!.y - p.y) <= CLOSE_HIT ? s.chainStart : v;
        if (closeTo !== null && closeTo !== s.last) {
          const next = penConnect(s, closeTo);
          setPen(next);
          gesture.current = { kind: "penClose", v: closeTo, at: p, from: next };
          return;
        }
        const lastScreen = screenNet.vertices[s.last]!;
        const snapped = e.shiftKey || e.ctrlKey ? null : snapToGeometry(screenNet, p, SNAP_SCREEN_PX);
        const at = e.shiftKey ? snapAngle(lastScreen, p) : (snapped?.point ?? p);
        penPress(penAdd(s, snapped ? local(at) : snapLocal(local(at))), at);
        return;
      }
      if (mode === "edit") {
        if (v !== null) {
          // Continue (or branch) from an existing vertex.
          setPen(penStart(shown, v));
          setSel([v]);
          return;
        }
        const seg = hitSegment(p);
        if (seg) {
          const next = splitSegment(shown, seg.seg, seg.t);
          setSel([next.vertices.length - 1]);
          commit(next);
          return;
        }
        const snapped = e.ctrlKey ? null : snapToGeometry(screenNet, p, SNAP_SCREEN_PX);
        penPress(penAdd(penStart(shown), snapped ? local(snapped.point) : snapLocal(local(p))), snapped?.point ?? p);
        return;
      }
      // A new vector: the first click picks its parent (the frame under it).
      penParent.current = containerAt(placementDoc()!, pageId, screenToWorld(viewport, p));
      penPress(penAdd(penStart(EMPTY_NETWORK), snapLocal(local(p))), p);
      return;
    }

    if (editTool === "paint") {
      // The paint bucket fills an empty area or empties a filled one (Figma's ⇧B).
      const f = faceAt(faces, local(p));
      if (f) commit(bucketToggle(shown, faces, f, layerFilled));
      return;
    }
    if (editTool === "lasso") {
      gesture.current = { kind: "lasso", pts: [p], base: e.shiftKey ? validSel : [], before: validSel };
      setLasso([p]);
      return;
    }

    // Edit mode with the Move tool.
    const h = hitHandle(p);
    if (h) {
      gesture.current = { kind: "handle", seg: h.seg, end: h.end, base: shown };
      return;
    }
    const v = hitVertex(p);
    if (v !== null) {
      if (double) {
        commit(toggleSmooth(shown, v));
        return;
      }
      let ids = validSel;
      let collapseTo: number | null = null;
      if (e.shiftKey) ids = ids.includes(v) ? ids.filter((i) => i !== v) : [...ids, v];
      else if (!ids.includes(v)) ids = [v];
      else collapseTo = v;
      setSel(ids);
      gesture.current = vertexGesture(p, ids.includes(v) ? ids : [], v, collapseTo);
      return;
    }
    const seg = hitSegment(p);
    if (seg) {
      if (e.metaKey || e.ctrlKey) {
        gesture.current = { kind: "bend", seg: seg.seg, t: seg.t, start: p, base: shown };
        return;
      }
      const s = shown.segments[seg.seg]!;
      const pair = [s.start, s.end];
      const ids = e.shiftKey ? [...new Set([...validSel, ...pair])] : pair;
      setSel(ids);
      gesture.current = vertexGesture(p, ids, s.start, null);
      return;
    }
    if (double) {
      useEditor.getState().setEditingVector(null);
      return;
    }
    // ⌥-drag lassoes points (like the Lasso tool, Q).
    if (e.altKey) {
      gesture.current = { kind: "lasso", pts: [p], base: e.shiftKey ? validSel : [], before: validSel };
      setLasso([p]);
      return;
    }
    gesture.current = { kind: "marquee", start: p, base: e.shiftKey ? validSel : [], before: validSel, moved: false };
  };

  /** A drag of vertices `ids` grabbed at `grab`, with the snap targets of what stays put. */
  const vertexGesture = (p: Point, ids: number[], grab: number, collapseTo: number | null): Gesture => {
    const screen = transformNetwork(shown, toScreen);
    const moving = new Set(ids);
    const still = { ...screen, segments: screen.segments.filter((s) => !moving.has(s.start) && !moving.has(s.end)) };
    return { kind: "vertices", start: p, base: shown, ids, grab, moved: false, collapseTo, screen, crossings: segmentCrossings(still) };
  };

  const onPointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (!mode) return;
    // The canvas below would show hover outlines for other layers.
    e.stopPropagation();
    const p = canvasPoint(rootRef.current!, e);
    const g = gesture.current;
    if (!g) {
      setCursor(p);
      if (mode === "pencil") return;
      if (mode === "edit" && editTool === "paint" && !(tool === "pen")) {
        const f = faceAt(faces, local(p));
        setBucketHover(f ? { face: f, fill: bucketWouldFill(shown, f, layerFilled) } : null);
        return;
      }
      // The pen shows where its next point would snap.
      const penOn = mode === "pen" || tool === "pen";
      setSnapMark(penOn && !e.ctrlKey ? (snapToGeometry(screenNet, p, SNAP_SCREEN_PX)?.point ?? null) : null);
      const v = hitVertex(p);
      if (v !== null) setHover({ kind: "vertex", i: v });
      else {
        const seg = mode === "edit" ? hitSegment(p) : null;
        setHover(seg ? { kind: "segment", seg: seg.seg, point: seg.point } : null);
      }
      return;
    }
    switch (g.kind) {
      case "pencil": {
        const w = screenToWorld(viewport, p);
        g.pts.push(w);
        setPencil([...g.pts]);
        return;
      }
      case "pen": {
        if (!g.dragging && Math.hypot(p.x - g.at.x, p.y - g.at.y) < DRAG_THRESHOLD) return;
        g.dragging = true;
        setPen((s) => (s ? penDragHandle(s, localDelta(p.x - g.at.x, p.y - g.at.y), e.altKey) : s));
        return;
      }
      case "penClose": {
        if (Math.hypot(p.x - g.at.x, p.y - g.at.y) < DRAG_THRESHOLD) return;
        setPen((s) => (s ? penDragClose(s, g.v, localDelta(p.x - g.at.x, p.y - g.at.y)) : s));
        return;
      }
      case "vertices": {
        if (!g.moved && Math.hypot(p.x - g.start.x, p.y - g.start.y) < DRAG_THRESHOLD) return;
        g.moved = true;
        let dx = p.x - g.start.x;
        let dy = p.y - g.start.y;
        if (e.shiftKey) {
          if (Math.abs(dx) > Math.abs(dy)) dy = 0;
          else dx = 0;
        }
        // The grabbed point snaps to the other points, crossings and segments (Figma's snap to
        // geometry), else lands on the pixel grid; ⌃/Ctrl turns both off. The others keep their offsets to it.
        const raw = localDelta(dx, dy);
        const from = g.base.vertices[g.grab]!;
        const grabbed = g.screen.vertices[g.grab]!;
        const snap = e.ctrlKey ? null : snapToGeometry(g.screen, { x: grabbed.x + dx, y: grabbed.y + dy }, SNAP_SCREEN_PX, new Set(g.ids), g.crossings);
        setSnapMark(snap?.point ?? null);
        const free = { x: from.x + raw.x, y: from.y + raw.y };
        const to = snap ? local(snap.point) : e.ctrlKey ? free : snapLocal(free);
        g.net = moveVertices(g.base, g.ids, to.x - from.x, to.y - from.y);
        preview(g.net);
        return;
      }
      case "handle": {
        const s = g.base.segments[g.seg]!;
        const v = g.end === "start" ? s.start : s.end;
        const sv = transformNetwork(g.base, toScreen).vertices[v]!;
        // ⇧ turns the handle to the nearest 45° on screen (P3.1f).
        const d = e.shiftKey ? snapHandleAngle({ x: p.x - sv.x, y: p.y - sv.y }) : { x: p.x - sv.x, y: p.y - sv.y };
        const t = localDelta(d.x, d.y);
        g.net = setHandle(g.base, g.seg, g.end, t, e.altKey);
        preview(g.net);
        return;
      }
      case "bend":
        g.net = bendSegment(g.base, g.seg, g.t, localDelta(p.x - g.start.x, p.y - g.start.y));
        preview(g.net);
        return;
      case "lasso": {
        g.pts.push(p);
        setLasso([...g.pts]);
        setSel([...new Set([...g.base, ...lassoVertices(screenNet, g.pts)])]);
        return;
      }
      case "marquee": {
        if (!g.moved && Math.hypot(p.x - g.start.x, p.y - g.start.y) < DRAG_THRESHOLD) return;
        g.moved = true;
        const r = { x: Math.min(g.start.x, p.x), y: Math.min(g.start.y, p.y), w: Math.abs(p.x - g.start.x), h: Math.abs(p.y - g.start.y) };
        setMarquee(r);
        const inside = screenNet.vertices.flatMap((v, i) => (v.x >= r.x && v.x <= r.x + r.w && v.y >= r.y && v.y <= r.y + r.h ? [i] : []));
        setSel([...new Set([...g.base, ...inside])]);
        return;
      }
    }
  };

  const onPointerUp = (e: ReactPointerEvent<HTMLDivElement>) => {
    const g = gesture.current;
    if (g) e.stopPropagation();
    gesture.current = null;
    setSnapMark(null);
    if (!g) return;
    const cancelled = e.type === "pointercancel";
    switch (g.kind) {
      case "pencil": {
        setPencil(null);
        if (cancelled) return;
        const z = viewport.zoom;
        const net = fitFreehand(g.pts, 1.2 / z, CLOSE_HIT / z);
        if (!net) return;
        const doc = docSnapshot().doc;
        const parent = penParent.current ?? pageId;
        const inv = doc ? invert(worldTransform(doc, parent)) : null;
        void run({ command: "shape.createVector", args: { parent, network: inv ? transformNetwork(net, inv) : net } }, { select: true });
        return;
      }
      case "pen":
        return;
      case "penClose":
        // The click closed (or connected) the path: commit it, and go on from that vertex (Figma).
        finishPen(penRef.current, g.v);
        return;
      case "vertices":
        if (!g.moved) {
          if (g.collapseTo !== null) setSel([g.collapseTo]);
          return;
        }
        if (cancelled || !g.net) cancelDraft();
        else commit(g.net);
        return;
      case "handle":
      case "bend":
        if (cancelled || !g.net) cancelDraft();
        else commit(g.net);
        return;
      case "marquee":
        setMarquee(null);
        // A plain click on empty canvas deselects the points (Shift keeps them).
        if (!g.moved && !g.base.length) setSel([]);
        return;
      case "lasso":
        setLasso(null);
        if (cancelled) setSel(g.before);
        return;
    }
  };

  const cancelDraft = () => {
    setDraft(null);
    if (editing) usePreview.getState().clear([editing]);
  };

  /** Esc mid-gesture: undo what it previewed and end it (the pointer-up that follows does nothing). */
  const cancelGesture = () => {
    const g = gesture.current;
    gesture.current = null;
    switch (g?.kind) {
      case "pencil":
        setPencil(null);
        return;
      case "pen":
      case "penClose":
        setPen(g.from);
        return;
      case "marquee":
        setMarquee(null);
        setSel(g.before);
        return;
      case "lasso":
        setLasso(null);
        setSel(g.before);
        return;
      default:
        setSnapMark(null);
        cancelDraft();
    }
  };

  // ---------- Keys ----------

  const keyState = useRef({ validSel, base, shown, finishPen, commit, cancelGesture, editing, world });
  keyState.current = { validSel, base, shown, finishPen, commit, cancelGesture, editing, world };
  useEffect(() => {
    if (!mode) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || isTyping(e.target) || (e.target as HTMLElement | null)?.closest?.('[role="menu"],[role="dialog"],[role="listbox"]')) return;
      const k = keyState.current;
      const s = penRef.current;
      const stop = () => {
        e.preventDefault();
        e.stopImmediatePropagation();
      };
      const mod = e.metaKey || e.ctrlKey;
      if (e.key === "Escape" || (e.key === "Enter" && !mod)) {
        if (gesture.current) {
          // Esc cancels the drag in progress and stops there (the global Esc would deselect).
          if (e.key === "Escape") {
            stop();
            k.cancelGesture();
          }
          return;
        }
        if (s) {
          stop();
          k.finishPen();
          return;
        }
        if (modeRef.current === "edit") {
          stop();
          useEditor.getState().setEditingVector(null);
          if (useEditor.getState().tool === "pen") useEditor.getState().setTool("move");
        }
        return;
      }
      if (mod && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "z" && s) {
        // Undo the last pen click while drawing (back to the network the path started from).
        stop();
        setPen(penUndo(s, k.base));
        return;
      }
      if (modeRef.current !== "edit" || (e.repeat && !e.key.startsWith("Arrow"))) return;
      // Edit tools (Figma): Q lasso, ⇧B paint bucket; V (the Move tool) is the default one.
      if (!mod && !e.altKey) {
        const k2 = e.key.toLowerCase();
        if (k2 === "q" && !e.shiftKey) {
          stop();
          useVectorEdit.getState().setTool("lasso");
          if (useEditor.getState().tool === "pen") useEditor.getState().setTool("move");
          return;
        }
        if (k2 === "b" && e.shiftKey) {
          stop();
          useVectorEdit.getState().setTool("paint");
          if (useEditor.getState().tool === "pen") useEditor.getState().setTool("move");
          return;
        }
        if (k2 === "v" && !e.shiftKey) useVectorEdit.getState().setTool("move");
      }
      if ((e.key === "Backspace" || e.key === "Delete") && !mod) {
        stop();
        if (s) {
          setPen(penUndo(s, k.base));
          return;
        }
        if (k.validSel.length) {
          k.commit(deleteVertices(k.shown, k.validSel));
          useVectorEdit.getState().setSel([]);
        }
        return;
      }
      if (mod && e.key.toLowerCase() === "a" && !e.shiftKey) {
        stop();
        useVectorEdit.getState().setSel(k.shown.vertices.map((_, i) => i));
        return;
      }
      if (e.key.startsWith("Arrow") && !mod && !e.altKey && k.validSel.length) {
        stop();
        // Settings ▸ Keyboard nudge amounts, like moving layers.
        const { small, big } = useApp.getState().nudge;
        const step = e.shiftKey ? big : small;
        const dx = e.key === "ArrowLeft" ? -step : e.key === "ArrowRight" ? step : 0;
        const dy = e.key === "ArrowUp" ? -step : e.key === "ArrowDown" ? step : 0;
        // Nudges are page pixels, like moving layers.
        const inv = invert(linear(k.world));
        const d = inv ? applyM(inv, { x: dx, y: dy }) : { x: dx, y: dy };
        const net = moveVertices(k.shown, k.validSel, d.x, d.y);
        if (!k.editing) return;
        setDraft(net);
        const n = docSnapshot().doc?.get(k.editing);
        if (n) usePreview.getState().set({ [k.editing]: networkOverride(n, net) });
        if (n && n.kind !== "vector") {
          // A shape's first edit converts it: no merging with later nudges.
          void run({ command: "vector.setNetwork", args: { id: k.editing, network: net } }, { clear: [k.editing] }).then(() => setDraft(null));
          return;
        }
        void run({ command: "vector.setNetwork", args: { id: k.editing, network: net } }, { clear: [k.editing], mergeKey: `vector-nudge:${k.editing}` }).then(() => setDraft(null));
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [mode]);

  // Switching away from the pen keeps the path drawn so far. Runs on tool changes only:
  // `finishPen` reads the latest state through refs.
  useEffect(() => {
    if (tool !== "pen" && penRef.current) finishPen();
  }, [tool]);

  if (!mode) return null;

  // ---------- Drawing ----------

  const handles = visibleHandles().map((h) => {
    const sv = screenNet.vertices[h.vertex]!;
    const s = screenNet.segments[h.seg]!;
    const t = h.end === "start" ? s.tangentStart : s.tangentEnd;
    return { key: `${h.seg}-${h.end}`, from: sv, to: { x: sv.x + t.x, y: sv.y + t.y } };
  });
  const degree = adjacency(shown).map((a) => a.length);
  const last = pen?.last != null ? screenNet.vertices[pen.last] : undefined;
  const out = pen && last ? applyM(linear(toScreen), pen.out) : null;
  const closing = pen && pen.chainStart !== null && cursor && Math.hypot(screenNet.vertices[pen.chainStart]!.x - cursor.x, screenNet.vertices[pen.chainStart]!.y - cursor.y) <= CLOSE_HIT;
  const rubber = last && cursor && !gesture.current ? `M${last.x} ${last.y} C${last.x + out!.x} ${last.y + out!.y} ${cursor.x} ${cursor.y} ${cursor.x} ${cursor.y}` : null;
  const pencilD = pencil && pencil.length > 1 ? `M${pencil.map((w) => `${w.x * viewport.zoom + viewport.panX} ${w.y * viewport.zoom + viewport.panY}`).join(" L")}` : null;
  const hoverSeg = hover?.kind === "segment" ? hover : null;
  const penCursor = mode === "pen" || tool === "pen";

  return (
    <>
      <div
        className="vx-layer"
        data-vector-layer
        data-mode={mode}
        data-pen={penCursor || undefined}
        data-closing={closing || undefined}
        data-edit-tool={mode === "edit" && !penCursor ? editTool : undefined}
        style={{ pointerEvents: passThrough ? "none" : undefined, cursor: mode === "edit" && !penCursor && editTool !== "move" ? "crosshair" : undefined }}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
        onDoubleClick={(e) => e.stopPropagation()}
        onContextMenu={(e) => {
          e.preventDefault();
          e.stopPropagation();
        }}
        onPointerLeave={() => {
          if (!gesture.current) {
            setCursor(null);
            setHover(null);
            setSnapMark(null);
            setBucketHover(null);
          }
        }}
      >
        <svg className="vx-layer__svg" aria-hidden="true">
          {bucketHover ? (
            // Blue: the bucket fills this area; red: it empties it (Figma).
            <path
              data-bucket={bucketHover.fill ? "fill" : "empty"}
              d={bucketHover.face.rings.map((r) => `M${r.map((q) => { const s = applyM(toScreen, q); return `${s.x} ${s.y}`; }).join(" L")} Z`).join(" ")}
              fillRule="evenodd"
              fill={bucketHover.fill ? "rgba(20,115,230,0.25)" : "rgba(215,55,63,0.25)"}
              stroke={bucketHover.fill ? "var(--ui-focus-color)" : "var(--ui-danger)"}
              strokeWidth={1}
            />
          ) : null}
          {shown.segments.length ? <path className="vx-path" d={strokeD(screenNet)} /> : null}
          {hoverSeg ? <path className="vx-path vx-path--hover" d={segmentD(screenNet, hoverSeg.seg)} /> : null}
          {rubber ? <path className="vx-rubber" d={rubber} /> : null}
          {pencilD ? <path className="vx-pencil" d={pencilD} /> : null}
          {handles.map((h) => (
            <g key={h.key} className="vx-handle">
              <line x1={h.from.x} y1={h.from.y} x2={h.to.x} y2={h.to.y} />
              <circle cx={h.to.x} cy={h.to.y} r={3} />
            </g>
          ))}
          {mode !== "pencil"
            ? screenNet.vertices.map((v, i) => (
                <rect
                  key={i}
                  className="vx-vertex"
                  data-selected={validSel.includes(i) || undefined}
                  data-hover={(hover?.kind === "vertex" && hover.i === i) || (closing && pen?.chainStart === i) || undefined}
                  data-end={degree[i] === 1 || undefined}
                  x={v.x - 3.5}
                  y={v.y - 3.5}
                  width={7}
                  height={7}
                  rx={3.5}
                />
              ))
            : null}
          {hoverSeg && penCursor && mode === "edit" && !pen ? <circle className="vx-ghost" cx={hoverSeg.point.x} cy={hoverSeg.point.y} r={3.5} /> : null}
          {marquee ? <rect className="vx-marquee" x={marquee.x} y={marquee.y} width={marquee.w} height={marquee.h} /> : null}
          {lasso && lasso.length > 1 ? <path className="vx-marquee" data-lasso d={`M${lasso.map((q) => `${q.x} ${q.y}`).join(" L")} Z`} /> : null}
          {snapMark ? <circle className="vx-snap" data-snap cx={snapMark.x} cy={snapMark.y} r={4} fill="none" stroke="var(--ui-danger)" strokeWidth={1.5} /> : null}
        </svg>
      </div>
      {mode === "edit" ? <VectorEditBar name={node?.name ?? "Vector"} /> : null}
    </>
  );
}

function segmentD(net: VectorNetwork, seg: number): string {
  const c = segmentCubic(net, seg);
  return `M${c.p0.x} ${c.p0.y} C${c.p1.x} ${c.p1.y} ${c.p2.x} ${c.p2.y} ${c.p3.x} ${c.p3.y}`;
}

/** Figma's edit-mode toolbar, condensed: which tool edits the path, and Done. */
function VectorEditBar({ name }: { name: string }) {
  const tool = useEditor((s) => s.tool);
  const setTool = useEditor((s) => s.setTool);
  const editTool = useVectorEdit((s) => s.tool);
  const pick = (t: "move" | "lasso" | "paint") => {
    useVectorEdit.getState().setTool(t);
    setTool("move");
  };
  const done = () => {
    useEditor.getState().setEditingVector(null);
    if (useEditor.getState().tool === "pen") setTool("move");
  };
  return (
    <div className="vx-bar" data-overlay role="toolbar" aria-label="Vector edit mode">
      <span className="vx-bar__title u-truncate" title={name}>
        Editing <strong>{name}</strong>
      </span>
      <div className="seg" role="radiogroup" aria-label="Edit tool">
        <Tooltip content={<>Move points and handles <Kbd shortcut="V" /></>}>
          <button type="button" className="seg__btn vx-bar__tool" role="radio" aria-checked={tool !== "pen" && editTool === "move"} onClick={() => pick("move")}>
            <IconMove aria-hidden="true" /> Move
          </button>
        </Tooltip>
        <Tooltip content={<>Lasso points <Kbd shortcut="Q" /></>}>
          <button type="button" className="seg__btn vx-bar__tool" role="radio" aria-checked={tool !== "pen" && editTool === "lasso"} onClick={() => pick("lasso")}>
            <IconLasso aria-hidden="true" /> Lasso
          </button>
        </Tooltip>
        <Tooltip content={<>Fill or empty closed areas <Kbd shortcut="Shift+B" /></>}>
          <button type="button" className="seg__btn vx-bar__tool" role="radio" aria-checked={tool !== "pen" && editTool === "paint"} onClick={() => pick("paint")}>
            <IconPaint aria-hidden="true" /> Paint
          </button>
        </Tooltip>
        <Tooltip content={<>Add points and paths <Kbd shortcut="P" /></>}>
          <button type="button" className="seg__btn vx-bar__tool" role="radio" aria-checked={tool === "pen"} onClick={() => setTool("pen")}>
            <IconPen aria-hidden="true" /> Pen
          </button>
        </Tooltip>
      </div>
      <span className="vx-bar__hint">
        Double-click a point to curve it · <Kbd shortcut="Mod" />-drag a segment to bend
      </span>
      <Button size="sm" variant="primary" onClick={done}>
        Done
      </Button>
    </div>
  );
}
