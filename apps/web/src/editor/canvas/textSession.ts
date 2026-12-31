import type { NodeId, TextData, TextStyle } from "@vangogh/engine";
import type { CharNumber } from "../doc/textEdits";
import { create } from "zustand";

/*
 * The open in-place text editing session, shared with the Type panel: while a text layer is being
 * edited, the panel shows the style of the text selection and its changes apply to that selection
 * (or to what typing at the caret will produce), not to the whole layer — like Figma.
 */

interface TextSelection {
  start: number;
  end: number;
}

export interface TextSession {
  /** The layer being edited (`null` for a new text layer that doesn't exist yet). */
  id: NodeId | null;
  model: TextData;
  selection: TextSelection;
  /** Style the next typed characters get (set by ⌘B etc. with a collapsed caret). */
  pending: TextStyle | null;
  /** Keep undo and redo local when a panel control has focus during the edit. */
  history: (step: "undo" | "redo") => boolean;
  /** The text's box as it is drawn while typing (layer px): the panel's W/H show it (Figma), the stored size only updates on commit. */
  liveSize?: { w: number; h: number } | null;
  /** Apply character styles to the selection (or the pending typing style). */
  styleSelection: (patch: TextStyle) => void;
  /** Change a number property of the selection by `f` from each character's own value (Mixed ↑/↓, `+N`). */
  styleEach: (prop: CharNumber, f: (v: number) => number) => void;
  /** Change layer-wide settings (alignment, line height, paragraph spacing…) of the edited text. */
  setBase: (patch: Partial<TextData>) => void;
  /** Lists on the selected paragraphs. */
  list: (kind: "bullet" | "ordered" | "none") => void;
}

interface State {
  session: TextSession | null;
  open: (s: TextSession) => void;
  update: (patch: Partial<Pick<TextSession, "id" | "model" | "selection" | "pending" | "liveSize">>) => void;
  close: () => void;
}

export const useTextSession = create<State>()((set) => ({
  session: null,
  open: (session) => set({ session }),
  update: (patch) => set((s) => (s.session ? { session: { ...s.session, ...patch } } : s)),
  close: () => set({ session: null }),
}));

/** Elements whose clicks keep the editor open (panels, their menus and popovers). */
export const KEEP_EDITING = ".right-panel, [data-radix-popper-content-wrapper], [role='dialog'], [role='menu'], [role='listbox'], [data-keep-text-editing]";
