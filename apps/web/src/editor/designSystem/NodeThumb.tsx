import { thumbnailUrl } from "../../api/thumbnail";
import { useFontRevision } from "../../api/queries";
import type { Color, DocMirror, Node, NodeId } from "@vangogh/engine";
import { useState } from "react";
import { colorToCss } from "../paint/color";
import { activeSession, useDoc } from "../doc/useFileSync";
import { definitionsClosure, references } from "./definitions";

/*
 * A layer's picture (a main component in the swap preview and in Assets), rendered by the server
 * from the open document as it is now (`/thumbnail?node=&live=true`). The URL carries a stamp of
 * the layer's subtree, so the browser keeps a picture until that layer (or anything in it)
 * changes, and fetches a new one then. Until it loads — or when it can't — the fallback shows.
 */

const ids = new WeakMap<Node, number>();
let next = 0;
const identity = (n: Node) => {
  let i = ids.get(n);
  if (i === undefined) ids.set(n, (i = ++next));
  return i;
};

/** A stamp and what it was made from: each layer read, as it was then, with its child list. */
interface Stamped {
  stamp: string;
  hasText: boolean;
  read: [NodeId, Node | undefined, readonly NodeId[]][];
}

/** By the layer's node (replaced when it changes, so the memo goes with the old one). */
const stamps = new WeakMap<Node, Stamped>();

/**
 * Changes exactly when what the layer looks like can: `id` or a layer inside it, or a definition
 * they use — the mains of nested instances, bound variables, styles (nodes and child lists are
 * replaced, never mutated). Made once and kept while none of what it read changed: an edit
 * elsewhere costs a tile a look at those nodes, not a walk of what it uses (Assets has dozens).
 */
export function thumbStamp(doc: DocMirror, id: NodeId, fonts?: string): string {
  const layer = doc.get(id);
  if (!layer) return "";
  const memo = stamps.get(layer);
  const version = (s: Stamped) => s.hasText && fonts ? `${s.stamp}-${encodeURIComponent(fonts)}` : s.stamp;
  if (memo?.read.every(([at, n, kids]) => doc.get(at) === n && doc.children(at) === kids)) return version(memo);
  let h = 0x811c9dc5;
  let hasText = false;
  const read: Stamped["read"] = [];
  const seen = new Set<NodeId>();
  const note = (at: NodeId) => {
    if (seen.has(at)) return;
    seen.add(at);
    const n = doc.get(at);
    read.push([at, n, doc.children(at)]);
    // What it uses, even if missing now (an undo can bring a deleted main back).
    if (n) for (const r of references(doc, n)) note(r);
  };
  const add = (n: Node) => {
    if (n.kind === "text") hasText = true;
    h = Math.imul(h ^ identity(n), 0x01000193) >>> 0;
    note(n.id);
  };
  for (const at of doc.subtree(id)) {
    const n = doc.get(at);
    if (n) add(n);
  }
  for (const n of definitionsClosure(doc, [id])) add(n);
  const next = { stamp: h.toString(36), read, hasText };
  stamps.set(layer, next);
  return version(next);
}

/**
 * What a layer is drawn on where it lives: the nearest ancestor's opaque solid fill, else its
 * page's background; null under Definitions (a library's copy). A picture shows the layer on its
 * backdrop — dark icons made for a light frame stay visible, as on the canvas.
 */
export function backdropOf(doc: DocMirror, id: NodeId): Color | null {
  for (const a of doc.ancestors(id)) {
    const n = doc.get(a);
    if (!n) return null;
    if (n.kind === "page") return n.page?.background ?? null;
    const fill = [...(n.fills ?? [])].reverse().find((p) => p.visible && p.type === "solid" && p.opacity * p.color.a >= 0.999);
    if (fill?.type === "solid") return fill.color;
  }
  return null;
}

export function NodeThumb({ id, alt, fallback, className }: { id: NodeId; alt: string; fallback?: React.ReactNode; className?: string }) {
  const fileId = activeSession()?.fileId;
  const fonts = useFontRevision();
  const stamp = useDoc((s) => (s.doc ? thumbStamp(s.doc, id, fonts) : ""));
  const backdrop = useDoc((s) => (s.doc ? backdropOf(s.doc, id) : null));
  const src = fileId ? thumbnailUrl(fileId, id, stamp, true) : null;
  const [loaded, setLoaded] = useState<{ src: string; ok: boolean } | null>(null);
  // The last picture stays while the next one loads (no flash back to the fallback on an edit).
  const [shown, setShown] = useState<string | null>(null);
  if (!src) return <>{fallback ?? null}</>;
  const state = loaded?.src === src ? (loaded.ok ? "ready" : "failed") : shown ? "ready" : "loading";
  return (
    <span className={["node-thumb", className].filter(Boolean).join(" ")} data-state={state} style={backdrop && state === "ready" ? { background: colorToCss(backdrop) } : undefined}>
      {state !== "ready" ? <span className="node-thumb__fallback">{fallback ?? null}</span> : null}
      {shown && shown !== src ? <img src={shown} alt="" draggable={false} /> : null}
      <img
        key={src}
        src={src}
        alt={alt}
        draggable={false}
        style={shown && shown !== src ? { position: "absolute", opacity: 0 } : undefined}
        onLoad={() => {
          setLoaded({ src, ok: true });
          setShown(src);
        }}
        onError={() => setLoaded({ src, ok: false })}
      />
    </span>
  );
}
