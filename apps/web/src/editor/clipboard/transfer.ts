import type { DocMirror, Node, NodeId, Rect } from "@vangogh/engine";
import { definitionsClosure } from "../designSystem/definitions";
import { fontForNewText } from "../doc/richText";
import { takesLayers } from "../doc/kinds";
import { isRaster, placeImages, RASTER_TYPES, uploadImage } from "../paint/imageUpload";
import { toast, shortcutLabel } from "@vangogh/ui";
import { isTyping } from "../../lib/hotkeys";
import { loadClipper } from "../export/svg/shapes";
import { inlineImages, layersToSvg, paintOrder, selectionPng } from "../export";
import { attachImages, describeSkipped, svgToNodes, SvgImportError, type LoadedImage } from "./svgImport";
import { beginUndoGroup, deleteSelection, endUndoGroup, exec, fileGuard, heldBySuggestion, run, selectedIds, serial } from "../doc/actions";
import { selectionBounds, worldBounds, worldTransform, type Point, type SceneDoc } from "../doc/geometry";
import { containerAt } from "../doc/selection";
import { activeSession, docSnapshot } from "../doc/useFileSync";
import { placementDoc } from "../doc/scene";
import { canvasSize, revealSelection } from "../canvas/viewport";
import { asSystem } from "../doc/selectionSteps";
import { effectiveChord } from "../../lib/keymap";
import { useEditor } from "../store";

/*
 * Copy / cut / paste (TODO P1.8.4). The system clipboard carries a JSON payload as text, so it
 * works across files and tabs without permission prompts (through the copy/cut/paste events);
 * an in-memory copy backs the menu commands. Pasting plain text creates a text layer.
 */

export const CLIPBOARD_FORMAT = "vangogh/clipboard@1";

interface ClipPayload {
  format: typeof CLIPBOARD_FORMAT;
  /** The copied layers and their descendants; top-level transforms are in page space. */
  nodes: Node[];
  /** Original parent of each top-level layer (to paste back in place when nothing is selected). */
  parents: Record<NodeId, NodeId>;
  /** Page-space bounds of the copied layers. */
  bounds: Rect;
  /**
   * The file they were copied from and the definitions they use there (components, variables,
   * styles). Keep the source even when there are no definitions. It lets the local server
   * transfer just the image revisions this paste uses, without putting bytes on the clipboard.
   */
  from?: { file: string; definitions: Node[] };
}

let memory: ClipPayload | null = null;

/** Serialize layers for the clipboard. */
export function buildPayload(doc: SceneDoc & { subtree(id: NodeId): NodeId[] }, roots: readonly NodeId[], file?: { id: string; doc: DocMirror }): ClipPayload | null {
  const bounds = selectionBounds(doc, roots);
  if (!roots.length || !bounds) return null;
  const nodes: Node[] = [];
  const parents: Record<NodeId, NodeId> = {};
  for (const id of roots) {
    for (const sid of doc.subtree(id)) {
      const n = doc.get(sid)!;
      nodes.push(sid === id ? { ...n, transform: worldTransform(doc, id) } : n);
    }
    const p = doc.get(id)!.parent;
    if (p) parents[id] = p;
  }
  const definitions = file ? definitionsClosure(file.doc, roots) : [];
  return { format: CLIPBOARD_FORMAT, nodes, parents, bounds, ...(file ? { from: { file: file.id, definitions } } : {}) };
}

// Only local payloads share layer and parent IDs with the destination.
const localSource = (payload: ClipPayload) => !payload.from || payload.from.file === activeSession()?.fileId;

/** `node.paste`'s `from`: the definitions, when the copy came from another file than this one. */
export function pasteFrom(payload: ClipPayload): { from: NonNullable<ClipPayload["from"]> } | Record<string, never> {
  return payload.from && !localSource(payload) ? { from: payload.from } : {};
}

export function parsePayload(text: string): ClipPayload | null {
  if (!text.startsWith("{") || !text.includes(CLIPBOARD_FORMAT)) return null;
  try {
    const v = JSON.parse(text) as ClipPayload;
    return v.format === CLIPBOARD_FORMAT && Array.isArray(v.nodes) && v.nodes.length ? v : null;
  } catch {
    return null;
  }
}

const isContainer = (doc: SceneDoc, id: NodeId) => ["frame", "group", "page"].includes(doc.get(id)?.kind ?? "");

/** Page-space rect of the canvas the person is looking at. */
function viewRect(): Rect {
  const v = useEditor.getState().viewport;
  return { x: -v.panX / v.zoom, y: -v.panY / v.zoom, w: canvasSize.width / v.zoom, h: canvasSize.height / v.zoom };
}

const intersects = (a: Rect, b: Rect) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
const contains = (outer: Rect, r: Rect) => r.x >= outer.x && r.y >= outer.y && r.x + r.w <= outer.x + outer.w && r.y + r.h <= outer.y + outer.h;

interface Placement {
  parent: NodeId;
  dx: number;
  dy: number;
  /** Bring the paste into view afterwards (it went into a frame at the edge of the view). */
  reveal?: boolean;
  /** Position among the parent's layers (0 = bottom); absent = on top. */
  position?: number;
}

/**
 * Where a paste goes (Figma, docs/research/figma-canvas-parity.md § 9): into the one selected
 * frame or group, at the same place within it as in the original parent when that fits, else
 * centred in it; with nothing (or a non-container) selected, back where it was copied from. Unless
 * that place is far from what the person is looking at (outside the view grown by half): then it
 * goes to the centre of the view, into the frame there if it fits in it. `view` is page space;
 * without one, placement ignores the view.
 */
export function pastePlacement(doc: SceneDoc, payload: ClipPayload, pageId: NodeId, selection: readonly NodeId[], view: Rect | null = null): Placement {
  const copied = new Set(payload.nodes.map((n) => n.id));
  const b = payload.bounds;
  const sel = selection.length === 1 ? selection[0]! : null;
  const pageOf = (id: NodeId): NodeId | null => {
    let cur: NodeId | null | undefined = id;
    while (cur && doc.get(cur)?.kind !== "page") cur = doc.get(cur)?.parent;
    return cur ?? null;
  };
  // Figma looks at an area 50 % larger than the view.
  const near = (r: Rect) => !view || intersects(r, { x: view.x - view.w / 4, y: view.y - view.h / 4, w: view.w * 1.5, h: view.h * 1.5 });
  const centreOn = (r: Rect) => ({ dx: Math.round(r.x + (r.w - b.w) / 2 - b.x), dy: Math.round(r.y + (r.h - b.h) / 2 - b.y) });
  const topLevel = payload.nodes.some((n) => n.screen && !copied.has(n.parent ?? ""));
  const inView = (): Placement => {
    const c = { x: view!.x + view!.w / 2, y: view!.y + view!.h / 2 };
    const parent = topLevel ? pageId : containerAt(doc, pageId, c, undefined, undefined, { w: b.w, h: b.h });
    return { parent, ...centreOn({ x: c.x, y: c.y, w: 0, h: 0 }) };
  };
  const local = localSource(payload);
  const original = local ? Object.values(payload.parents)[0] : undefined;
  if (sel && (!local || !copied.has(sel)) && isContainer(doc, sel) && doc.get(sel)!.kind !== "page" && pageOf(sel) === pageId) {
    const f = worldBounds(doc, sel);
    if (!near(f)) return inView();
    // The same place within the frame as within the original parent, if it fits.
    const origin = original && doc.get(original) && doc.get(original)!.kind !== "page" ? worldBounds(doc, original) : null;
    const same = origin ? { ...b, x: f.x + b.x - origin.x, y: f.y + b.y - origin.y } : b;
    const at = contains(f, same) ? { dx: Math.round(same.x - b.x), dy: Math.round(same.y - b.y) } : centreOn(f);
    return { parent: sel, ...at, reveal: true };
  }
  if (!near(b)) return inView();
  if (original && doc.get(original) && isContainer(doc, original) && pageOf(original) === pageId) return { parent: original, dx: 0, dy: 0 };
  return { parent: pageId, dx: 0, dy: 0 };
}

/**
 * Paste over the selection (⇧⌘V, Figma): the copy goes right above the selected layer, in its
 * parent (never inside it), with its top-left at the selection's.
 */
export function pasteOverPlacement(doc: SceneDoc, payload: ClipPayload, sel: NodeId): Placement & { position: number } {
  const n = doc.get(sel)!;
  const parent = n.parent!;
  const s = worldBounds(doc, sel);
  const position = doc.children(parent).indexOf(sel) + 1;
  return { parent, dx: Math.round(s.x - payload.bounds.x), dy: Math.round(s.y - payload.bounds.y), position };
}

function currentPayload(): ClipPayload | null {
  const doc = docSnapshot().doc;
  const file = activeSession()?.fileId;
  return doc ? buildPayload(doc, selectedIds(), file ? { id: file, doc } : undefined) : null;
}

/** The selected frames a paste goes into, one copy each (Figma, UF2.19): two or more, none of them copied. */
export function pasteTargets(doc: SceneDoc, payload: ClipPayload, selection: readonly NodeId[]): NodeId[] {
  const copied = new Set(localSource(payload) ? payload.nodes.map((n) => n.id) : []);
  const frames = selection.filter((id) => !copied.has(id) && takesLayers(doc.get(id)));
  return frames.length >= 2 && frames.length === selection.length ? frames : [];
}

// Paste over may fall back to this operation inside the current queue slot.
async function pasteLayers(payload: ClipPayload): Promise<void> {
  const current = fileGuard();
  const doc = docSnapshot().doc;
  const st = useEditor.getState();
  if (!doc || !st.pageId) return;
  const targets = pasteTargets(doc, payload, st.selection);
  if (targets.length) {
    // One copy into each selected frame, at the same place as in the original parent (or centred), as one step.
    const group = beginUndoGroup("paste");
    const created: NodeId[] = [];
    try {
      for (const f of targets) {
        const { parent, dx, dy } = pastePlacement(doc, payload, st.pageId, [f], null);
        const r = await run({ command: "node.paste", args: { nodes: payload.nodes, parent, dx, dy, ...pasteFrom(payload) } }, { undoGroup: group });
        if (!current()) return;
        if (!r) break;
        created.push(...(r.select ?? []));
      }
    } finally {
      endUndoGroup(group);
    }
    if (created.length) asSystem(() => useEditor.getState().select(created));
    return;
  }
  const { parent, dx, dy, reveal } = pastePlacement(doc, payload, st.pageId, st.selection, viewRect());
  const ok = await run({ command: "node.paste", args: { nodes: payload.nodes, parent, dx, dy, ...pasteFrom(payload) } }, { select: true });
  if (ok && reveal) requestAnimationFrame(() => { if (current()) revealSelection(); });
}

const paste = serial(pasteLayers);

/** ⇧⌘V: paste over the selected layer (Figma), else an ordinary paste. */
export const pasteOver = serial(async function pasteOver(payload: ClipPayload): Promise<void> {
  // It goes where the selected layer is: one the suggestion in view holds isn't there yet.
  if (heldBySuggestion(useEditor.getState().selection)) return;
  const doc = docSnapshot().doc;
  const sel = selectedIds();
  if (!doc || sel.length !== 1 || (localSource(payload) && payload.nodes.some((n) => n.id === sel[0]))) return pasteLayers(payload);
  const { parent, dx, dy, position } = pasteOverPlacement(doc, payload, sel[0]!);
  await run({ command: "node.paste", args: { nodes: payload.nodes, parent, dx, dy, position, ...pasteFrom(payload) } }, { select: true });
});

/**
 * ⇧⌘R (Figma): the copy that replaces `old` takes its place in the layout too — its constraints and
 * its auto-layout item settings (Fill/Fixed, Ignore auto layout, alignment, min/max). Hug only
 * carries over to a copy that can hug (text, auto-layout frames). Only for a single copied layer.
 */
export function replaceSettingsCommands(old: Node, copy: Node, ids: readonly NodeId[]): { command: string; args: Record<string, unknown> }[] {
  const out: { command: string; args: Record<string, unknown> }[] = [];
  if (old.constraints) out.push({ command: "node.setConstraints", args: { ids, ...old.constraints } });
  const l = old.layout;
  if (l) {
    const canHug = copy.kind === "text" || !!copy.autoLayout;
    const sizing = (s: string | undefined) => (s === "hug" && !canHug ? "fixed" : s);
    out.push({
      command: "node.setLayout",
      args: {
        ids,
        sizingH: sizing(l.sizingH),
        sizingV: sizing(l.sizingV),
        absolute: !!l.absolute,
        ...(l.minW !== undefined ? { minW: l.minW } : {}),
        ...(l.maxW !== undefined ? { maxW: l.maxW } : {}),
        ...(l.minH !== undefined ? { minH: l.minH } : {}),
        ...(l.maxH !== undefined ? { maxH: l.maxH } : {}),
        ...(l.alignSelf !== undefined ? { alignSelf: l.alignSelf } : {}),
        ...(l.justifySelf !== undefined ? { justifySelf: l.justifySelf } : {}),
        ...(l.gridColumn !== undefined ? { gridColumn: l.gridColumn } : {}),
        ...(l.gridRow !== undefined ? { gridRow: l.gridRow } : {}),
      },
    });
  }
  return out;
}

/**
 * ⇧⌘R: replace the selected layers with the copy (Figma): each is swapped for a copy at its place
 * in the stack, its top-left at the replaced layer's. One undo step.
 */
export const pasteReplace = serial(async function pasteReplace(payload: ClipPayload): Promise<void> {
  if (heldBySuggestion(useEditor.getState().selection)) return;
  const current = fileGuard();
  const doc = docSnapshot().doc;
  const copied = new Set(localSource(payload) ? payload.nodes.map((n) => n.id) : []);
  const sel = selectedIds().filter((id) => !copied.has(id));
  if (!doc || !sel.length) return;
  const group = beginUndoGroup("replace");
  const created: NodeId[] = [];
  try {
    for (const id of sel) {
      const { parent, dx, dy, position } = pasteOverPlacement(doc, payload, id);
      const r = await run({ command: "node.paste", args: { nodes: payload.nodes, parent, dx, dy, position, ...pasteFrom(payload) } }, { undoGroup: group });
      if (!r || !current()) return;
      created.push(...(r.select ?? []));
      const tops = payload.nodes.filter((n) => payload.parents[n.id] !== undefined);
      if (tops.length === 1 && r.select?.length === 1) {
        for (const c of replaceSettingsCommands(doc.get(id)!, tops[0]!, r.select)) {
          await run(c, { undoGroup: group });
          if (!current()) return;
        }
      }
    }
    const deleted = await run({ command: "node.delete", args: { ids: sel } }, { undoGroup: group });
    if (deleted && current()) asSystem(() => useEditor.getState().select(created));
  } finally {
    endUndoGroup(group);
  }
});

/** Plain text from elsewhere becomes a text layer in the middle of the view (or the selected frame). */
async function pasteText(text: string): Promise<void> {
  const doc = docSnapshot().doc;
  const st = useEditor.getState();
  if (!doc || !st.pageId) return;
  const characters = text.replace(/\r\n?/g, "\n").trim().slice(0, 10_000);
  if (!characters) return;
  const v = st.viewport;
  const center = { x: (canvasSize.width / 2 - v.panX) / v.zoom, y: (canvasSize.height / 2 - v.panY) / v.zoom };
  const sel = st.selection.length === 1 ? st.selection[0]! : null;
  const parent = sel && isContainer(doc, sel) && doc.get(sel)!.kind !== "page" ? sel : st.pageId;
  // Inside a frame: its top-left corner, inset (coordinates are local to the parent).
  const at = parent === st.pageId ? center : { x: 16, y: 16 };
  await exec("text.create", { parent, characters, x: Math.round(at.x), y: Math.round(at.y) }, { select: true });
}

/** SVG markup pasted as text, or dropped/picked as a file. */
export const looksLikeSvg = (text: string) => /^\s*(<\?xml[^>]*>\s*)?(<!--[\s\S]*?-->\s*)*(<!DOCTYPE[^>]*>\s*)?<svg[\s>]/i.test(text);

/**
 * Import SVG markup as a frame of layers (one `node.paste`): centered on `at` (page space;
 * default the middle of the view), selected afterwards. Unsupported elements are reported.
 */
export async function importSvg(text: string, name = "SVG", at?: { x: number; y: number }): Promise<void> {
  const current = fileGuard();
  const st = useEditor.getState();
  if (!docSnapshot().doc || !st.pageId) return;
  let result;
  const label = name.replace(/\.svg$/i, "") || "SVG";
  try {
    result = svgToNodes(text, label, fontForNewText(docSnapshot().doc));
  } catch (err) {
    toast({ tone: "danger", title: "Couldn't import the SVG", description: err instanceof SvgImportError ? err.message : String(err) });
    return;
  }
  if (result.images.length) await attachImages(result, (href) => loadSvgImage(href, current));
  if (!current()) return;
  const v = st.viewport;
  const c = at ?? { x: (canvasSize.width / 2 - v.panX) / v.zoom, y: (canvasSize.height / 2 - v.panY) / v.zoom };
  const ok = await run({ command: "node.paste", args: { nodes: result.nodes, parent: st.pageId, dx: Math.round(c.x - result.w / 2), dy: Math.round(c.y - result.h / 2) } }, { select: true });
  if (!ok) return;
  const skipped = describeSkipped(result.skipped);
  toast(
    skipped
      ? {
          tone: "warning",
          title: `Imported “${label}” without ${skipped}`,
          description: !result.skipped.image
            ? "Unsupported elements were left out."
            : Object.keys(result.skipped).length > 1
              ? "Pictures that couldn't be loaded and unsupported elements were left out."
              : "Pictures that couldn't be loaded were left out.",
        }
      : { tone: "success", title: `Imported “${label}”` },
  );
}

/** An SVG `<image>`'s picture (a `data:` URI or a URL the browser may fetch), uploaded to the blob store. */
async function loadSvgImage(href: string, current: () => boolean): Promise<LoadedImage | null> {
  if (!current()) return null;
  const res = await fetch(href);
  if (!res.ok) return null;
  const blob = await res.blob();
  if (!current() || !RASTER_TYPES.includes(blob.type)) return null;
  return uploadImage(blob, href.startsWith("data:") ? "embedded image" : href.split(/[?#]/)[0]!.split("/").pop() || "image");
}

/** Files dropped on the canvas, pasted, or picked with Place image (⇧⌘K): SVGs import as layers, PNG/JPEG/GIF/WebP become image fills. */
export async function importFiles(files: readonly File[], at?: { x: number; y: number }): Promise<void> {
  const current = fileGuard();
  const raster: File[] = [];
  for (const f of files) {
    if (f.type === "image/svg+xml" || /\.svg$/i.test(f.name)) {
      const text = await f.text();
      if (!current()) return;
      await importSvg(text, f.name, at);
      if (!current()) return;
    } else if (isRaster(f)) raster.push(f);
    else toast({ tone: "warning", title: `Couldn't import “${f.name}”`, description: "Drop images (PNG, JPEG, GIF, WebP, SVG) on the canvas, or import .vangogh files from Home." });
  }
  if (raster.length) await placeImages(raster, at);
}

/**
 * Paste here (Figma, help.figma.com "Copy and paste objects"; UF2.28): the copy's top-left goes at
 * `point` (page space), into the frame or section under it. Over an auto-layout frame it goes on
 * top of that frame, not into its flow (the nearest container without auto layout holds it, right
 * above the frame). Screens stay on the page.
 */
export function pasteHerePlacement(doc: SceneDoc, payload: ClipPayload, pageId: NodeId, point: Point): Placement {
  const b = payload.bounds;
  const at = { dx: Math.round(point.x - b.x), dy: Math.round(point.y - b.y) };
  const copied = new Set(payload.nodes.map((n) => n.id));
  if (payload.nodes.some((n) => n.screen && !copied.has(n.parent ?? ""))) return { parent: pageId, ...at };
  let parent = containerAt(doc, pageId, point);
  let above: NodeId | null = null;
  while (parent !== pageId && doc.get(parent)?.autoLayout) {
    above = parent;
    parent = doc.get(parent)!.parent ?? pageId;
  }
  return above ? { parent, ...at, position: doc.children(parent).indexOf(above) + 1 } : { parent, ...at };
}

/** Context menu → Paste here: the copy at a page point, into the frame drawn there. */
export const pasteAt = serial(async function pasteAt(point: Point): Promise<void> {
  const doc = placementDoc();
  const st = useEditor.getState();
  if (!doc || !st.pageId || !memory) return;
  const { parent, dx, dy, position } = pasteHerePlacement(doc, memory, st.pageId, point);
  await run({ command: "node.paste", args: { nodes: memory.nodes, parent, dx, dy, ...(position !== undefined ? { position } : {}), ...pasteFrom(memory) } }, { select: true });
});

/** Menu commands (no clipboard event): use the in-memory copy. */
export function copy(): void {
  memory = currentPayload();
}

export function cut(): void {
  if (heldBySuggestion(useEditor.getState().selection)) return;
  copy();
  if (memory) void deleteSelection();
}

export function pasteFromMemory(): void {
  if (memory) void paste(memory);
}

/**
 * ⇧⌘V / ⇧⌘R from the keyboard or menus. ⇧⌘V also makes the browser fire its paste event (with
 * the system clipboard, which may hold a copy from another tab): it picks the mode up; if no event
 * comes, the in-app copy is pasted. ⇧⌘R (the browser's reload, blocked) uses the in-app copy.
 */
let nextPaste: { mode: "over"; at: number } | null = null;
let ignorePasteUntil = 0;
export function pasteSpecial(mode: "over" | "replace"): void {
  if (mode === "replace") {
    if (memory) void pasteReplace(memory);
    return;
  }
  const current = fileGuard();
  const pending = nextPaste = { mode, at: Date.now() };
  setTimeout(() => {
    if (nextPaste !== pending) return;
    nextPaste = null;
    if (!memory || !current()) return;
    ignorePasteUntil = Date.now() + 500;
    void pasteOver(memory);
  }, 100);
}

export const hasClipboard = () => memory !== null;

/** Install document-level copy/cut/paste handlers for the editor (skipped while typing). */
export function installClipboard(): () => void {
  const onCopy = (e: ClipboardEvent, isCut: boolean) => {
    if (isTyping(e.target) || window.getSelection()?.toString()) return;
    if (isCut && heldBySuggestion(useEditor.getState().selection)) return e.preventDefault();
    const payload = currentPayload();
    if (!payload) return;
    memory = payload;
    e.clipboardData?.setData("text/plain", JSON.stringify(payload));
    e.preventDefault();
    if (isCut) void deleteSelection();
  };
  const onPaste = (e: ClipboardEvent) => {
    if (isTyping(e.target)) return;
    const files = [...(e.clipboardData?.files ?? [])];
    const text = e.clipboardData?.getData("text/plain") ?? "";
    e.preventDefault();
    if (files.length && !text) return void importFiles(files);
    if (Date.now() < ignorePasteUntil) return; // a late event for a ⇧⌘V already pasted
    const payload = parsePayload(text) ?? (text ? null : memory);
    const over = !!nextPaste && Date.now() - nextPaste.at < 1000;
    nextPaste = null;
    if (payload) void (over ? pasteOver(payload) : paste(payload));
    else if (looksLikeSvg(text)) void importSvg(text, "SVG");
    else if (text) void pasteText(text);
  };
  const copyListener = (e: ClipboardEvent) => onCopy(e, false);
  const cutListener = (e: ClipboardEvent) => onCopy(e, true);
  document.addEventListener("copy", copyListener);
  document.addEventListener("cut", cutListener);
  document.addEventListener("paste", onPaste);
  return () => {
    nextPaste = null;
    ignorePasteUntil = 0;
    document.removeEventListener("copy", copyListener);
    document.removeEventListener("cut", cutListener);
    document.removeEventListener("paste", onPaste);
  };
}

/** Selected layers that can be drawn (top-level within the selection, visible). */
function drawableSelection(): { doc: NonNullable<ReturnType<typeof docSnapshot>["doc"]>; ids: NodeId[] } | null {
  const doc = docSnapshot().doc;
  const ids = selectedIds().filter((id) => doc?.get(id)?.visible);
  if (!doc || !ids.length) return null;
  const set = new Set(ids);
  return { doc, ids: ids.filter((id) => !doc.ancestors(id).some((a) => set.has(a))) };
}

/**
 * ⇧⌘C (Figma): copy the selection as a PNG image at 2x. The image is produced inside the
 * clipboard write (a promise), so the browser still treats it as part of the key press.
 */
export async function copyAsPng(): Promise<void> {
  const sel = drawableSelection();
  if (!sel) return;
  if (typeof ClipboardItem === "undefined" || !navigator.clipboard?.write) {
    toast({ tone: "warning", title: "Couldn't copy as PNG", description: "This browser can't put images on the clipboard." });
    return;
  }
  try {
    await navigator.clipboard.write([new ClipboardItem({ "image/png": selectionPng(sel.doc, sel.ids, 2) })]);
    toast({ tone: "success", title: "Copied as PNG" });
  } catch (err) {
    toast({ tone: "danger", title: "Couldn't copy as PNG", description: err instanceof Error ? err.message : String(err) });
  }
}

/** Copy the selection as SVG markup (text), like Figma's Copy as SVG. */
export async function copyAsSvg(): Promise<void> {
  const sel = drawableSelection();
  if (!sel) return;
  try {
    await loadClipper(); // match SVG export even on the first copy
    await navigator.clipboard.writeText(await inlineImages(layersToSvg(sel.doc, paintOrder(sel.doc, sel.ids)).svg));
    toast({ tone: "success", title: "Copied as SVG" });
  } catch (err) {
    toast({ tone: "danger", title: "Couldn't copy as SVG", description: err instanceof Error ? err.message : String(err) });
  }
}

/* ---------- Copy / paste properties (⌥⌘C / ⌥⌘V, P3.8) ---------- */

/** The style ⌥⌘C took from a layer, in `node.applyStyle`'s shape. */
let copiedStyle: Record<string, unknown> | null = null;

export const hasCopiedStyle = () => copiedStyle !== null;

/** The parts of a layer's look that paste onto others (Figma's Copy properties). */
function styleOf(n: Node): Record<string, unknown> {
  const style: Record<string, unknown> = {
    fills: n.fills,
    strokes: n.strokes,
    strokeWeight: n.strokeWeight,
    effects: n.effects ?? [],
    opacity: n.opacity,
    blendMode: n.blendMode ?? "normal",
  };
  if (n.strokeStyle) style.strokeStyle = n.strokeStyle;
  if (n.kind === "rectangle" || n.kind === "frame") style.cornerRadius = n.cornerRadius;
  if (n.text) {
    const { fontFamily, fontSize, fontWeight, lineHeight, letterSpacing, align } = n.text;
    style.text = { fontFamily, fontSize, fontWeight, lineHeight: lineHeight ?? null, letterSpacing, align };
  }
  return style;
}

export function copyProperties(): void {
  const doc = docSnapshot().doc;
  const id = selectedIds()[0];
  const n = id ? doc?.get(id) : undefined;
  if (!n) return;
  copiedStyle = styleOf(n);
  toast({ title: "Copied properties", description: `Paste them onto other layers with ${shortcutLabel(effectiveChord("Mod+Alt+V"))}.` });
}

export function pasteProperties(): void {
  const ids = selectedIds();
  // Nothing copied, or nothing selected: a no-op, quietly (Figma; UF2.14, UF2.38c). Success shows no toast either.
  if (!copiedStyle || !ids.length) return;
  void run({ command: "node.applyStyle", args: { ids, ...copiedStyle } });
}
