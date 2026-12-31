import type { ListKind, Node, TextData, TextStyle } from "@vangogh/engine";
import { useTextSession } from "../canvas/textSession";
import { exec, selectedIds } from "../doc/actions";
import { paragraph, resolve, spans } from "../doc/richText";
import { toggleBold, toggleDecoration, toggleItalic } from "../doc/textEdits";
import { docSnapshot } from "../doc/useFileSync";

/*
 * The main menu's Text items (Figma): bold, italic, underline, strikethrough and lists, for the
 * text being edited (its selection, like ⌘B in the editor) or for the selected text layers (all
 * of their text, `text.setStyle` / `text.setList`).
 */

type TextToggle = "bold" | "italic" | "underline" | "strikethrough";

/** What a toggle sets for `texts`: off when every character already has it (like the editor's ⌘B). */
function togglePatch(texts: readonly TextData[], kind: TextToggle): TextStyle {
  const styles = texts.flatMap((t) => spans(t).map((s) => resolve(t, s.style)));
  if (kind === "bold") return { fontWeight: styles.every((s) => s.fontWeight >= 600) ? 400 : 700 };
  if (kind === "italic") return { italic: !styles.every((s) => s.italic) };
  return { decoration: styles.every((s) => s.decoration === kind) ? "none" : kind };
}

const selectedTexts = (): Node[] => {
  const doc = docSnapshot().doc;
  return doc ? selectedIds().map((id) => doc.get(id)!).filter((n) => n?.text) : [];
};

export function textToggle(kind: TextToggle): void {
  const session = useTextSession.getState().session;
  if (session) {
    const r = session.selection;
    const m = session.model;
    session.styleSelection(kind === "bold" ? toggleBold(m, r) : kind === "italic" ? toggleItalic(m, r) : toggleDecoration(m, r, kind));
    return;
  }
  const nodes = selectedTexts();
  if (!nodes.length) return;
  void exec("text.setStyle", { ids: nodes.map((n) => n.id), ...togglePatch(nodes.map((n) => n.text!), kind) });
}

export function textList(kind: ListKind): void {
  const session = useTextSession.getState().session;
  if (session) {
    session.list(kind);
    return;
  }
  const nodes = selectedTexts();
  if (!nodes.length) return;
  // Off when every paragraph is already that list.
  const on = nodes.every((n) => {
    const t = n.text!;
    const count = t.characters.split("\n").length;
    return Array.from({ length: count }, (_, i) => paragraph(t, i).list === kind).every(Boolean);
  });
  void exec("text.setList", { ids: nodes.map((n) => n.id), list: on ? "none" : kind });
}
