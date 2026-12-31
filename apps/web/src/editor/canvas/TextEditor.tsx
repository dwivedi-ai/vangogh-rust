import type { Affine, NodeId, Paint, TextData, TextStyle } from "@vangogh/engine";
import { toast } from "@vangogh/ui";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { cssText } from "../export";
import { worldTransform, type NodeOverride, type Point } from "../doc/geometry";
import { usePreview } from "../doc/preview";
import { FRAGMENT_MIME, fontForNewText, insertFragment, merged, parseFragment, replace, resolve, runAt, setParagraphs, sliceText, styleForInsert, validateText } from "../doc/richText";
import {
  adjustSize, clampFontSize, indentList, inList, mapRangeStyle, normalizeLink, paragraphAt, sessionCommit, styleRange, toggleBold, toggleDecoration, toggleItalic, toggleList,
  type TextCommit,
} from "../doc/textEdits";
import { asSystem } from "../doc/selectionSteps";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { elsToHtml, LINE_SEPARATOR, textEls } from "../text/richTextHtml";
import { offsetAtPoint, offsetToDom, rangeToOffsets, readSelection, writeSelection } from "./textDom";
import { KEEP_EDITING, useTextSession } from "./textSession";

/*
 * In-place rich text editing (docs/09), laid exactly over the text layer: the same element tree
 * the canvas draws, made editable. The browser only provides the caret, selection, IME and OS
 * integration — every edit is intercepted (`beforeinput`) and applied to a rich-text model with
 * the shared rules (`doc/richText.ts`), then the content is re-rendered from the model. IME
 * composition is left to the browser and folded into the model when it ends.
 *
 * Figma's behavior: Enter adds a line, Esc (or clicking outside) finishes and keeps the changes,
 * ⌘B/⌘I/⌘U/⇧⌘X format, ⇧⌘7/⇧⌘8 make lists, Tab/⇧Tab indent list items, ⇧⌘>/⇧⌘< change the size,
 * ⌥⌘L/T/R/J align. The whole editing session is one undoable command.
 */

const BLACK: Paint[] = [{ type: "solid", color: { r: 0, g: 0, b: 0, a: 1 }, opacity: 1, visible: true }];
const HIGHLIGHT = "vangogh-text-selection";

interface Sel {
  anchor: number;
  focus: number;
}
const ordered = (s: Sel) => ({ start: Math.min(s.anchor, s.focus), end: Math.max(s.anchor, s.focus) });

interface Props {
  /** Page-space transform of the box's top-left. */
  world: Affine;
  text: TextData;
  fills: readonly Paint[];
  size: { w: number; h: number };
  label: string;
  /** The layer being edited (null until a new text layer exists). */
  id: NodeId | null;
  /** The editable element, for measuring (a new text's baseline). */
  elRef?: React.RefObject<HTMLDivElement | null>;
  /** A client point to put the caret at (a click that started the edit); otherwise all text is selected. */
  caretAt?: { x: number; y: number } | null;
  /** Where the selection starts (a session reopened after a failed commit), instead of all text. */
  selection?: Sel;
  /**
   * The session ends (Esc, click outside, unmount): commit `model` (`sel`: the selection then).
   * Resolves false when the commit failed, and the editor then stays open with every change.
   */
  onFinish: (model: TextData, sel: Sel) => Promise<boolean> | boolean;
}

/** Undo history of one editing session. */
interface Snapshot {
  model: TextData;
  sel: Sel;
}

function Editor({ world, text, fills, size, label, id, elRef, caretAt, selection, onFinish }: Props) {
  const viewport = useEditor((s) => s.viewport);
  const ownRef = useRef<HTMLDivElement>(null);
  const ref = elRef ?? ownRef;
  const [model, setModelState] = useState(text);
  const modelRef = useRef(text);
  const selRef = useRef<Sel>(selection ?? { anchor: 0, focus: text.characters.length });
  const pending = useRef<TextStyle | null>(null);
  const past = useRef<Snapshot[]>([]);
  const future = useRef<Snapshot[]>([]);
  const composing = useRef<{ start: number; end: number } | null>(null);
  const [version, setVersion] = useState(0);
  const done = useRef(false);
  const ownSelection = useRef(false);
  const alive = useRef(false);
  const caretPending = useRef(caretAt ?? null);
  /** The ⌘K link field, at the selection (viewport coordinates). */
  const [link, setLink] = useState<{ x: number; y: number; value: string; had: boolean } | null>(null);

  const paints = fills.length ? fills : BLACK;
  const root = useMemo(() => textEls(model, paints, size), [model, paints, size]);
  const html = useMemo(() => (root.children ?? []).map((c) => elsToHtml(c, cssText, { root: false, keepData: true })).join(""), [root]);

  /**
   * The selection right now. `selectionchange` arrives asynchronously, so a fast keystroke can
   * come before it: read the DOM when the editor has focus (and drop a pending typing style if the
   * caret moved), else keep the last known selection (e.g. while the panel has focus).
   */
  const liveSelection = (): Sel => {
    const el = ref.current;
    const s = el && document.activeElement === el && !composing.current ? readSelection(el) : null;
    if (s && (s.anchor !== selRef.current.anchor || s.focus !== selRef.current.focus)) {
      pending.current = null;
      selRef.current = s;
    }
    return selRef.current;
  };

  const publish = () => useTextSession.getState().update({ model: modelRef.current, selection: ordered(selRef.current), pending: pending.current });

  /** Replace the model (recording undo) and where the selection goes. */
  const edit = (next: TextData, sel: Sel, record = true) => {
    if (record) {
      past.current.push({ model: modelRef.current, sel: selRef.current });
      if (past.current.length > 200) past.current.shift();
      future.current = [];
    }
    modelRef.current = next;
    selRef.current = sel;
    setModelState(next);
    publish();
  };

  /** While the session's commit is in flight, the text is read-only. */
  const [committing, setCommitting] = useState(false);
  const finish = () => {
    if (done.current) return;
    const m = modelRef.current;
    // The panel and shortcuts keep values inside the server's limits; this is the backstop.
    const problem = m.characters.trim() ? validateText(m) : null;
    if (problem) {
      toast({ tone: "danger", title: "Couldn't edit the text", description: problem });
      return;
    }
    done.current = true;
    setCommitting(true);
    void Promise.resolve(onFinish(m, selRef.current)).then((ended) => {
      if (ended || !alive.current) return;
      done.current = false;
      setCommitting(false);
    });
  };

  /** Insert typed/pasted text over [start, end) in the typing style. */
  const insert = (data: string, start: number, end: number) => {
    const m = modelRef.current;
    const base = end > start ? undefined : styleForInsert(m, start);
    const style = pending.current ? merged(base ?? {}, pending.current) : undefined;
    const next = replace(m, start, end, data, style);
    pending.current = null;
    const at = start + data.length;
    edit(next, { anchor: at, focus: at });
  };

  /** Copy (or cut) the selected range: its characters as text, and as a styled fragment for vanGogh. */
  const copyRange = (e: React.ClipboardEvent, cut: boolean) => {
    const r = ordered(liveSelection());
    if (r.start === r.end || composing.current) return;
    e.preventDefault();
    const m = modelRef.current;
    const fragment = sliceText(m, r.start, r.end, paints);
    e.clipboardData.setData("text/plain", fragment.characters.replaceAll(LINE_SEPARATOR, "\n"));
    e.clipboardData.setData(FRAGMENT_MIME, JSON.stringify(fragment));
    if (cut) edit(replace(m, r.start, r.end, ""), { anchor: r.start, focus: r.start });
  };

  /** Character styles: the selection, or what typing at the caret will produce. */
  const styleSelection = (patch: TextStyle) => {
    const r = ordered(liveSelection());
    if (r.start === r.end) {
      pending.current = merged(pending.current ?? {}, patch);
      publish();
      return;
    }
    edit(styleRange(modelRef.current, r, patch), selRef.current);
  };

  // The box as drawn (layer px, before the canvas transform) for the panel's W/H while typing.
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const publish = () => {
      const s = useTextSession.getState().session;
      const next = { w: el.offsetWidth, h: el.offsetHeight };
      if (s && (s.liveSize?.w !== next.w || s.liveSize?.h !== next.h)) useTextSession.getState().update({ liveSize: next });
    };
    const ro = new ResizeObserver(publish);
    ro.observe(el);
    return () => ro.disconnect();
  }, [ref]);

  // ------------------------------------------------------------------ mount, session, sync
  useLayoutEffect(() => {
    const el = ref.current!;
    alive.current = true;
    el.focus();
    useTextSession.getState().open({
      id,
      model: modelRef.current,
      selection: ordered(selRef.current),
      pending: null,
      history: (step) => {
        if (!alive.current || done.current) return false;
        if (!composing.current) (step === "undo" ? undo : redo)();
        return true;
      },
      styleSelection,
      styleEach: (prop, f) => {
        const r = ordered(liveSelection());
        const m = modelRef.current;
        if (r.start === r.end) {
          // The caret's typing style has one value: change it.
          const cur = resolve(m, merged(styleForInsert(m, r.start) ?? {}, pending.current ?? {}));
          styleSelection(prop.patch(cur, f(prop.read(cur))));
        } else edit(mapRangeStyle(m, r, prop, f), selRef.current);
      },
      setBase: (patch) => edit({ ...modelRef.current, ...patch }, selRef.current),
      list: (kind) => {
        const r = ordered(liveSelection());
        const m = modelRef.current;
        edit(kind === "none" ? setParagraphs(m, r.start, r.end, () => ({})) : toggleList(m, r, kind), selRef.current);
      },
    });
    return () => {
      alive.current = false;
      // A single press can mount the next editor before the deferred commit.
      // Release this session now so its cleanup cannot clear the next one.
      useTextSession.getState().close();
      if (typeof CSS !== "undefined" && "highlights" in CSS) CSS.highlights.delete(HIGHLIGHT);
      // Unmounted while open (page switch, tool change…): keep the changes. Deferred so React's
      // development double-mount (StrictMode) doesn't end the session it immediately restarts.
      setTimeout(() => {
        if (!alive.current) finish();
      }, 0);
    };
    // Mount only: the editor owns its content until it closes.
  }, []);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || composing.current) return;
    el.innerHTML = html;
    // Started by a click (Text tool, or a press on another text while editing): the caret goes there.
    if (caretPending.current) {
      const at = offsetAtPoint(el, caretPending.current);
      caretPending.current = null;
      if (at !== null) selRef.current = { anchor: at, focus: at };
    }
    const s = selRef.current;
    if (document.activeElement === el) {
      ownSelection.current = true;
      writeSelection(el, s.anchor, s.focus);
    } else showInactiveSelection();
  }, [html, version]);

  // A new text layer gets its id once the server created it: the panel then edits it.
  useEffect(() => {
    if (alive.current) useTextSession.getState().update({ id });
  }, [id]);

  // Editing again after a failed commit: focus and selection come back.
  useLayoutEffect(() => {
    const el = ref.current;
    if (committing || !el || document.activeElement === el) return;
    el.focus();
    ownSelection.current = true;
    writeSelection(el, selRef.current.anchor, selRef.current.focus);
  }, [committing]);

  /** While the panel has focus, keep showing the text selection (CSS custom highlight). */
  const showInactiveSelection = () => {
    const el = ref.current;
    if (!el || typeof CSS === "undefined" || !("highlights" in CSS)) return;
    const r = ordered(selRef.current);
    if (r.start === r.end) return CSS.highlights.delete(HIGHLIGHT);
    const a = offsetToDom(el, r.start);
    const b = offsetToDom(el, r.end);
    const range = document.createRange();
    try {
      range.setStart(a.node, a.offset);
      range.setEnd(b.node, b.offset);
      CSS.highlights.set(HIGHLIGHT, new Highlight(range));
    } catch {
      CSS.highlights.delete(HIGHLIGHT);
    }
  };

  // Track the selection; moving the caret drops a pending typing style.
  useEffect(() => {
    const onSel = () => {
      const el = ref.current;
      if (!el || composing.current || document.activeElement !== el) return;
      const s = readSelection(el);
      if (!s) return;
      if (ownSelection.current) ownSelection.current = false;
      else if (s.anchor !== selRef.current.anchor || s.focus !== selRef.current.focus) pending.current = null;
      selRef.current = s;
      publish();
    };
    document.addEventListener("selectionchange", onSel);
    return () => document.removeEventListener("selectionchange", onSel);
  }, []);

  // Clicking outside (but not in the panels or their menus) finishes editing.
  useEffect(() => {
    const onDown = (e: PointerEvent) => {
      const t = e.target as Element | null;
      if (!t || ref.current?.contains(t) || t.closest?.(KEEP_EDITING)) return;
      finish();
    };
    document.addEventListener("pointerdown", onDown, true);
    return () => document.removeEventListener("pointerdown", onDown, true);
  }, []);

  // ------------------------------------------------------------------ input
  useEffect(() => {
    const el = ref.current!;
    const onBeforeInput = (e: InputEvent) => {
      if (e.isComposing || e.inputType === "insertCompositionText") return;
      e.preventDefault();
      const ranges = e.getTargetRanges?.() ?? [];
      const cur = liveSelection();
      const r = ranges.length ? rangeToOffsets(el, ranges[0]!) : ordered(cur);
      const m = modelRef.current;
      const type = e.inputType;
      if (type === "insertText" || type === "insertReplacementText" || type === "insertFromDrop" || type === "insertFromYank") {
        const data = e.data ?? e.dataTransfer?.getData("text/plain") ?? "";
        if (data) insert(data.replace(/\r\n?/g, "\n"), r.start, r.end);
      } else if (type === "insertLineBreak") {
        // ⇧Enter (Figma): a line break inside the paragraph — same list item, no paragraph spacing.
        insert(LINE_SEPARATOR, r.start, r.end);
      } else if (type === "insertParagraph") {
        const p = paragraphAt(m, r.start);
        // Enter on an empty list item ends the list.
        if (r.start === r.end && p.start === p.end && inList(m, r)) edit(setParagraphs(m, r.start, r.end, () => ({})), cur);
        else insert("\n", r.start, r.end);
      } else if (type.startsWith("delete")) {
        const c = ordered(cur);
        const p = paragraphAt(m, c.start);
        // Backspace at the start of a list item leaves the list first.
        if (type === "deleteContentBackward" && c.start === c.end && c.start === p.start && inList(m, c)) {
          edit(setParagraphs(m, c.start, c.end, () => ({})), cur);
        } else if (r.end > r.start) {
          edit(replace(m, r.start, r.end, ""), { anchor: r.start, focus: r.start });
        }
      } else if (type === "historyUndo") undo();
      else if (type === "historyRedo") redo();
      else if (type === "formatBold") styleSelection(toggleBold(m, ordered(cur)));
      else if (type === "formatItalic") styleSelection(toggleItalic(m, ordered(cur)));
      else if (type === "formatUnderline") styleSelection(toggleDecoration(m, ordered(cur), "underline"));
      else if (type === "formatStrikeThrough") styleSelection(toggleDecoration(m, ordered(cur), "strikethrough"));
    };
    el.addEventListener("beforeinput", onBeforeInput);
    return () => el.removeEventListener("beforeinput", onBeforeInput);
  }, []);

  const undo = () => {
    const s = past.current.pop();
    if (!s) return;
    future.current.push({ model: modelRef.current, sel: selRef.current });
    edit(s.model, s.sel, false);
  };
  const redo = () => {
    const s = future.current.pop();
    if (!s) return;
    past.current.push({ model: modelRef.current, sel: selRef.current });
    edit(s.model, s.sel, false);
  };

  const onKeyDown = (e: React.KeyboardEvent) => {
    e.stopPropagation();
    if (e.nativeEvent.isComposing) return;
    const mod = e.metaKey || e.ctrlKey;
    const k = e.key.toLowerCase();
    const m = modelRef.current;
    const r = ordered(liveSelection());
    const handled = () => e.preventDefault();
    if (e.key === "Escape") {
      handled();
      finish();
    } else if (mod && !e.altKey && k === "z") {
      handled();
      if (e.shiftKey) redo();
      else undo();
    } else if (mod && !e.altKey && !e.shiftKey && k === "y") {
      handled();
      redo();
    } else if (mod && !e.altKey && !e.shiftKey && (k === "b" || k === "i" || k === "u")) {
      handled();
      styleSelection(k === "b" ? toggleBold(m, r) : k === "i" ? toggleItalic(m, r) : toggleDecoration(m, r, "underline"));
    } else if (mod && e.shiftKey && e.code === "KeyX") {
      handled();
      styleSelection(toggleDecoration(m, r, "strikethrough"));
    } else if (mod && e.shiftKey && (e.code === "Digit7" || e.code === "Digit8")) {
      handled();
      edit(toggleList(m, r, e.code === "Digit7" ? "ordered" : "bullet"), selRef.current);
    } else if (e.key === "Tab" && !mod && !e.altKey) {
      handled();
      if (inList(m, r)) edit(indentList(m, r, e.shiftKey ? -1 : 1), selRef.current);
    } else if (mod && e.shiftKey && (e.code === "Period" || e.code === "Comma")) {
      handled();
      const d = e.code === "Period" ? 1 : -1;
      if (r.start === r.end) edit({ ...m, fontSize: clampFontSize(m.fontSize + d) }, selRef.current);
      else edit(adjustSize(m, r, d), selRef.current);
    } else if (mod && !e.altKey && !e.shiftKey && k === "k") {
      handled();
      if (r.start === r.end) return;
      const rect = window.getSelection()?.rangeCount ? window.getSelection()!.getRangeAt(0).getBoundingClientRect() : ref.current!.getBoundingClientRect();
      const current = runAt(m, r.start)?.link ?? "";
      setLink({ x: rect.left, y: rect.bottom + 8, value: current, had: !!current });
    } else if (mod && e.altKey && ["KeyL", "KeyT", "KeyR", "KeyJ"].includes(e.code)) {
      handled();
      const align = ({ KeyL: "left", KeyT: "center", KeyR: "right", KeyJ: "justify" } as const)[e.code as "KeyL"];
      edit({ ...m, align }, selRef.current);
    }
  };

  const z = viewport.zoom;
  const w = world;
  const transform = `matrix(${w.a * z}, ${w.b * z}, ${w.c * z}, ${w.d * z}, ${w.e * z + viewport.panX}, ${w.f * z + viewport.panY})`;
  const firstPaint = paints.filter((p) => p.visible).at(-1);
  const caret = firstPaint?.type === "solid" ? `rgb(${firstPaint.color.r * 255} ${firstPaint.color.g * 255} ${firstPaint.color.b * 255})` : undefined;

  /** Close the link field and give the text its focus and selection back. */
  const closeLink = () => {
    setLink(null);
    const el = ref.current;
    if (!el) return;
    el.focus();
    ownSelection.current = true;
    writeSelection(el, selRef.current.anchor, selRef.current.focus);
  };
  const applyLink = (value: string) => {
    const url = normalizeLink(value);
    if (url === null) return false;
    // Figma underlines new links; removing one leaves the text as it is.
    styleSelection(url ? { link: url, decoration: "underline" } : { link: "" });
    closeLink();
    return true;
  };

  return (
    <>
    <div
      ref={ref}
      className="cv-text-editor rich-text"
      data-overlay
      role="textbox"
      aria-multiline="true"
      aria-label={label}
      contentEditable={!committing}
      aria-busy={committing || undefined}
      suppressContentEditableWarning
      spellCheck={false}
      style={{ ...root.style, transform, outlineWidth: 1.5 / z, minWidth: root.style?.width === "max-content" ? 4 : undefined, caretColor: caret }}
      onFocus={() => {
        if (typeof CSS !== "undefined" && "highlights" in CSS) CSS.highlights.delete(HIGHLIGHT);
      }}
      onBlur={() => {
        // `selectionchange` is asynchronous: a selection made just before focus left (⌘A, then a
        // click in the Type panel) would arrive once the editor no longer has focus and be lost.
        const el = ref.current;
        const s = el && !composing.current ? readSelection(el) : null;
        if (s && (s.anchor !== selRef.current.anchor || s.focus !== selRef.current.focus)) {
          pending.current = null;
          selRef.current = s;
          publish();
        }
        showInactiveSelection();
      }}
      onPointerDown={(e) => e.stopPropagation()}
      onKeyDown={onKeyDown}
      onPaste={(e) => {
        e.preventDefault();
        e.stopPropagation();
        const r = ordered(liveSelection());
        // Text copied from a vanGogh text layer keeps its styles and lists (⇧⌘V pastes plain text).
        const rich = parseFragment(e.clipboardData.getData(FRAGMENT_MIME));
        if (rich?.characters) {
          pending.current = null;
          const at = r.start + rich.characters.length;
          edit(insertFragment(modelRef.current, r.start, r.end, rich, paints), { anchor: at, focus: at });
          return;
        }
        const data = e.clipboardData.getData("text/plain").replace(/\r\n?/g, "\n");
        if (data) insert(data, r.start, r.end);
      }}
      onCopy={(e) => {
        e.stopPropagation();
        copyRange(e, false);
      }}
      onCut={(e) => {
        e.stopPropagation();
        copyRange(e, true);
      }}
      onCompositionStart={() => {
        composing.current = ordered(liveSelection());
      }}
      onCompositionEnd={(e) => {
        const r = composing.current;
        composing.current = null;
        if (!r) return;
        // The browser drew the composition into the DOM; fold it into the model and redraw.
        if (e.data) insert(e.data, r.start, r.end);
        setVersion((v) => v + 1);
      }}
    />
    {link ? <LinkField at={link} onApply={applyLink} onClose={closeLink} /> : null}
    </>
  );
}

/** The ⌘K link field: Enter applies (empty = remove), Esc closes. */
function LinkField({ at, onApply, onClose }: { at: { x: number; y: number; value: string; had: boolean }; onApply: (v: string) => boolean; onClose: () => void }) {
  const [value, setValue] = useState(at.value);
  const [invalid, setInvalid] = useState(false);
  return (
    <div className="text-link" data-keep-text-editing role="dialog" aria-label="Link" style={{ left: at.x, top: at.y }} onPointerDown={(e) => e.stopPropagation()}>
      <input
        autoFocus
        aria-label="Link URL"
        aria-invalid={invalid || undefined}
        placeholder="Paste or type a link"
        value={value}
        onChange={(e) => {
          setValue(e.target.value);
          setInvalid(false);
        }}
        onKeyDown={(e) => {
          e.stopPropagation();
          if (e.key === "Enter") {
            e.preventDefault();
            if (!onApply(value)) setInvalid(true);
          } else if (e.key === "Escape") {
            e.preventDefault();
            onClose();
          }
        }}
        onBlur={(e) => {
          if (!e.currentTarget.parentElement?.contains(e.relatedTarget as Node)) onClose();
        }}
      />
      {at.had ? (
        <button type="button" className="text-link__remove" onClick={() => onApply("")}>
          Remove
        </button>
      ) : null}
    </div>
  );
}

/*
 * Ending a session (Esc, a click outside) is instant, like Figma (P1.X3): the canvas draws the
 * committed text as a preview, the editor closes, and the commit settles in the background; a tool
 * key and a drag right after Esc work. If the commit fails, the editor opens again with the
 * session's text (H1.W2: a failed commit never loses what was typed).
 */

/** Sessions whose commit failed: reopened with this text and selection. */
const drafts = new Map<NodeId, { model: TextData; sel: Sel }>();

/** The editor's box in page units (its CSS transform does the zoom). */
const editorBox = (el: HTMLElement | null) => (el ? { w: el.offsetWidth, h: el.offsetHeight } : null);

/** How the canvas draws `text` until its commit lands: the editor's box for the sizes that follow the text. */
function committedLook(box: { w: number; h: number } | null, text: TextData, size: { w: number; h: number }): NodeOverride {
  if (!box || text.resize === "fixed") return { text };
  return { text, size: text.resize === "autoWidth" ? box : { w: size.w, h: box.h } };
}

/** Show `look` for `id` until `commit` settles; reopen the editor with `draft` if it failed. Resolves whether it succeeded. */
async function settleInBackground(id: NodeId, look: NodeOverride, draft: { model: TextData; sel: Sel }, commit: Promise<boolean>): Promise<boolean> {
  usePreview.getState().set({ [id]: look });
  const ok = await commit.catch(() => false);
  // Unless a gesture on the layer has replaced the preview meanwhile.
  if (usePreview.getState().explicit[id] === look) usePreview.getState().clear([id]);
  if (!ok && docSnapshot().doc?.get(id) && !useEditor.getState().editingText) {
    drafts.set(id, draft);
    asSystem(() => {
      useEditor.getState().select([id]);
      useEditor.getState().setEditingText(id);
    });
  }
  return ok;
}

/** Edit an existing text layer (double-click with Move, Enter, or click with Visual edits). */
export function ExistingTextEditor({ id, onCommit, onDone }: {
  id: NodeId;
  /** `text.setContent` args, or null to delete the emptied layer. Resolves whether it succeeded. */
  onCommit: (id: NodeId, args: TextCommit["args"] | null) => Promise<boolean>;
  onDone: () => void;
}) {
  const node = useDoc((s) => s.doc?.get(id));
  const world = useDoc((s) => (s.doc ? worldTransform(s.doc, id) : null), (a, b) => JSON.stringify(a) === JSON.stringify(b));
  const mounted = useRef(true);
  const committing = useRef(false);
  // The text and box the session starts from; the editor grows with its content.
  const [start] = useState(() => node);
  const [caretAt] = useState(() => useEditor.getState().editingTextCaret);
  // Reopened after a failed commit: the session's text, not the layer's.
  const [draft] = useState(() => {
    const d = drafts.get(id);
    drafts.delete(id);
    return d;
  });
  const elRef = useRef<HTMLDivElement>(null);

  // Hide the rendered text while the editor draws it.
  useEffect(() => {
    mounted.current = true;
    usePreview.getState().set({ [id]: { editing: true } });
    return () => {
      mounted.current = false;
      // A commit in flight shows the new text when it lands, so the old one never flashes back.
      if (!committing.current) usePreview.getState().clear([id]);
    };
  }, [id]);

  if (!start?.text || !world) return null;
  return (
    <Editor
      id={id}
      elRef={elRef}
      world={world}
      text={draft?.model ?? start.text}
      selection={draft?.sel}
      fills={start.fills}
      size={start.size}
      label={`Edit ${start.name}`}
      caretAt={caretAt}
      onFinish={(model, sel) => {
        // Only the session's own changes, on top of whatever landed meanwhile (AI runs, other tabs).
        const latest = docSnapshot().doc?.get(id)?.text;
        const next = latest ? sessionCommit(start.text!, model, latest) : null;
        if (next) {
          const keep = !!next.text.characters.trim();
          // The unmount leaves the preview to the commit (an emptied layer stays hidden until it's deleted).
          committing.current = true;
          void settleInBackground(id, keep ? committedLook(editorBox(elRef.current), next.text, start.size) : { editing: true }, { model, sel }, onCommit(id, keep ? next.args : null));
        }
        if (mounted.current) onDone();
        return true;
      }}
    />
  );
}

export interface NewText {
  /** Where the Text tool clicked (page space): the text box's top-left goes there (Figma T7). */
  at: Point;
  /** A Text-tool drag: a fixed box (page space). */
  box: { x: number; y: number; w: number; h: number } | null;
}

/**
 * A new text layer (Figma): it exists from the Text tool's click, so the layers panel and the
 * Type panel show it while you type. A click makes an auto-width layer whose top-left is at the
 * click; a drag makes a fixed box. Creating, typing and any panel change made meanwhile are
 * one undo step (an undo group); a layer still empty when editing ends is discarded with no undo
 * step left.
 */
export function NewTextEditor({ spec, create, commit, discard, onDone }: {
  spec: NewText;
  /** Run `text.create` for the empty layer at this page-space top-left; resolves its id (null if it failed). */
  create: (topLeft: Point) => Promise<NodeId | null>;
  /** `text.setContent` args for the typed text. Resolves whether it succeeded. */
  commit: (id: NodeId, args: TextCommit["args"]) => Promise<boolean>;
  /** The layer is still empty: remove it, leaving nothing to undo. */
  discard: (id: NodeId) => Promise<void>;
  /** Editing ended (`id`: the layer, null if it couldn't be created). */
  onDone: (id: NodeId | null) => void;
}) {
  const elRef = useRef<HTMLDivElement>(null);
  const [start] = useState<TextData>(() => ({
    characters: "", fontFamily: fontForNewText(docSnapshot().doc), fontWeight: 400, fontSize: 16,
    letterSpacing: 0, align: "left", resize: spec.box ? "fixed" : "autoWidth",
  }));
  const [topLeft] = useState<Point>(() => {
    const at = spec.box ?? spec.at;
    return { x: Math.round(at.x), y: Math.round(at.y) };
  });
  const [id, setId] = useState<NodeId | null>(null);
  const created = useRef<Promise<NodeId | null> | null>(null);
  const mounted = useRef(true);
  // Once the layer exists, the editor sits exactly on it (in auto layout that is its slot in the flow).
  const placed = useDoc((s) => (id && s.doc?.get(id) ? worldTransform(s.doc, id) : null), (a, b) => JSON.stringify(a) === JSON.stringify(b));

  // Create the layer at once. Once (React's development double-mount keeps refs).
  useLayoutEffect(() => {
    if (created.current) return;
    created.current = create(topLeft).then((nid) => {
      if (nid) {
        // The editor draws the text; hide the layer's own rendering under it.
        usePreview.getState().set({ [nid]: { editing: true } });
        if (mounted.current) setId(nid);
      }
      return nid;
    });
    // Mount only.
  }, []);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  return (
    <Editor
      id={id}
      elRef={elRef}
      world={placed ?? { a: 1, b: 0, c: 0, d: 1, e: topLeft.x, f: topLeft.y }}
      text={start}
      fills={BLACK}
      size={spec.box ? { w: Math.max(1, Math.round(spec.box.w)), h: Math.max(1, Math.round(spec.box.h)) } : { w: 0, h: 0 }}
      label="New text"
      onFinish={(model, sel) => {
        // The session ends now, even when the layer is still being created (Esc right after typing):
        // the commit follows once it exists (`commit` names the undo group itself).
        const box = editorBox(elRef.current);
        onDone(id);
        void created.current!.then((nid) => {
          if (!nid) return;
          if (!model.characters.trim()) {
            // Hidden until it's gone.
            void discard(nid).finally(() => usePreview.getState().clear([nid]));
            return;
          }
          const latest = docSnapshot().doc?.get(nid)?.text;
          const next = latest ? sessionCommit(start, model, latest) : null;
          if (next) void settleInBackground(nid, committedLook(box, next.text, { w: 0, h: 0 }), { model, sel }, commit(nid, next.args));
          else usePreview.getState().clear([nid]);
        });
        return true;
      }}
    />
  );
}
