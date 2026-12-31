import type { Affine, DocMirror, DraftPreview, NodeId } from "@vangogh/engine";
import { create } from "zustand";
import { worldTransform, type SceneDoc } from "./geometry";
import { docSnapshot, useDoc } from "./useFileSync";

/*
 * What the canvas draws, and what a press on it may change (docs/design/03-ai.md § Working with the
 * preview). The canvas can draw a suggestion's "After" view in place of the document people edit
 * (`docSnapshot`). Presses, Layers and selection then go by the layers drawn. A layer drawn as the
 * suggestion makes it belongs to the suggestion until it is accepted: moving, resizing or typing in
 * it would change the edited document's layer hidden behind it, so it is refused
 * (`heldBySuggestion`, doc/actions.ts). New, dropped and wrapped layers only go into layers that
 * the edited document has where they are drawn.
 */

/** A suggestion's After view on the canvas, and the layers it draws differently from the edited document. */
interface ShownSuggestion {
  readonly runId: string;
  readonly doc: DocMirror;
  /** Layers it adds or changes, and the layers inside those it draws elsewhere. */
  readonly held: ReadonlySet<NodeId>;
  /** The held layers drawn where the edited document doesn't have them: added, or inside a moved layer. */
  readonly moved: ReadonlySet<NodeId>;
}

interface Scene {
  /** What the canvas draws in place of the server's document (a suggestion's After view, or the decided document); null: that document. */
  doc: DocMirror | null;
  /** The suggestion `doc` is the After view of. */
  suggestion: ShownSuggestion | null;
}

export const useScene = create<Scene>(() => ({ doc: null, suggestion: null }));

const sameAffine = (p: Affine, q: Affine) => p.a === q.a && p.b === q.b && p.c === q.c && p.d === q.d && p.e === q.e && p.f === q.f;

/** Which layers `preview` (applied to `edited`) draws differently from `edited`. */
export function describeSuggestion(runId: string, preview: DraftPreview, edited: SceneDoc): ShownSuggestion {
  const after = preview.doc;
  const held = new Set<NodeId>([...preview.added, ...preview.changed]);
  const moved = new Set<NodeId>(preview.added);
  const inside = (id: NodeId) => {
    for (const child of after.children(id)) {
      if (moved.has(child)) continue;
      moved.add(child);
      held.add(child);
      inside(child);
    }
  };
  for (const id of preview.changed) {
    if (moved.has(id) || !edited.get(id) || sameAffine(worldTransform(after, id), worldTransform(edited, id))) continue;
    moved.add(id);
    inside(id);
  }
  return { runId, doc: after, held, moved };
}

/** Draw `doc` in place of the server's document (null: that one), as the After view of `suggestion` when it is one. */
export function showScene(doc: DocMirror | null, suggestion: { runId: string; preview: DraftPreview } | null): void {
  const edited = docSnapshot().doc;
  useScene.setState({ doc, suggestion: doc && suggestion && edited ? describeSuggestion(suggestion.runId, suggestion.preview, edited) : null });
}

/** The document the canvas shows, without a gesture's own preview: the After view in view, else the document people edit. */
export function shownDoc(): DocMirror | null {
  return useScene.getState().doc ?? docSnapshot().doc;
}

/**
 * Whether the canvas draws `id` as the suggestion in view makes it. A layer it removes isn't drawn,
 * so nothing on the canvas hits it: editing it otherwise (a link, another tab) is an edit Review
 * resolves as a conflict.
 */
export function inSuggestion(id: NodeId): boolean {
  return !!useScene.getState().suggestion?.held.has(id);
}

const placements = new WeakMap<ShownSuggestion, SceneDoc>();

/**
 * The shown document as edits can place layers in it: without the layers it draws where the edited
 * document doesn't have them, so a new, dropped or wrapped layer never goes into, or takes in, a
 * layer that isn't there or is somewhere else.
 */
export function placementDoc(): SceneDoc | null {
  const s = useScene.getState().suggestion;
  if (!s) return docSnapshot().doc;
  let doc = placements.get(s);
  if (!doc) {
    const { doc: after, moved } = s;
    const placed: SceneDoc & { readonly revision: number } = {
      get: (id) => (moved.has(id) ? undefined : after.get(id)),
      children: (id) => after.children(id).filter((child) => !moved.has(child)),
      // The hit index keeps a cache per revision of the document it indexes.
      get revision() {
        return after.revision;
      },
    };
    placements.set(s, (doc = placed));
  }
  return doc;
}

/** The document the canvas shows, re-rendering as it changes. */
export function useShownDoc(): DocMirror | null {
  const drawn = useScene((s) => s.doc);
  const edited = useDoc((s) => s.doc);
  useDoc((s) => s.version);
  return drawn ?? edited;
}

/** Select from the document the canvas shows: `useDoc` over the After view while one is drawn. */
export function useShown<T>(select: (doc: DocMirror | null) => T, isEqual: (a: T, b: T) => boolean = Object.is): T {
  const drawn = useScene((s) => s.doc);
  return useDoc((s) => select(drawn ?? s.doc), isEqual);
}

/** Whether `ids` include a layer the suggestion in view holds (`heldBySuggestion` refuses edits to them). */
export function useInSuggestion(ids: readonly NodeId[]): boolean {
  const suggestion = useScene((s) => s.suggestion);
  return !!suggestion && ids.some(inSuggestion);
}
