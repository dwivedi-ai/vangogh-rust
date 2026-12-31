import { isFrameLike, type Node, type NodeId } from "@vangogh/engine";

/*
 * Kind groups the editor asks about. Components, component sets and instances are frames with
 * more to them (Rust `NodeKind::is_frame_like`): they clip, lay out, take radii and guides. Not
 * every frame-like layer takes new layers: an instance's layers are its main's (only its slots
 * take the instance's own), and a component set holds only its variants.
 */

/** A frame, component, component set or instance. */
export function frameLike(n: Pick<Node, "kind"> | null | undefined): boolean {
  return !!n && isFrameLike(n.kind);
}

/** A frame-like layer that layers can be put into by moving, dropping or pasting. */
export function takesLayers(n: Pick<Node, "kind" | "instanceSource" | "componentPropertyReferences"> | null | undefined): boolean {
  if (!n || (n.kind !== "frame" && n.kind !== "component")) return false;
  // Inside an instance only a slot takes layers (the instance's own).
  return !n.instanceSource || !!n.componentPropertyReferences?.slot;
}

/** The layer is a copy inside an instance: it can be selected and its properties overridden, not moved, resized or deleted. */
export function inInstance(n: Pick<Node, "instanceSource"> | null | undefined): boolean {
  return !!n?.instanceSource;
}

interface Tree {
  get(id: NodeId): Node | undefined;
}

/**
 * Whether the canvas draws `id`'s outline in the component colour (Figma: purple for mains,
 * sets, instances and the layers inside them).
 */
export function componentTinted(doc: Tree, id: NodeId): boolean {
  for (let at: NodeId | null | undefined = id, depth = 0; at && depth < 256; depth++) {
    const n = doc.get(at);
    if (!n) return false;
    if (n.kind === "component" || n.kind === "componentSet" || n.kind === "instance" || n.instanceSource) return true;
    if (n.kind === "page") return false;
    at = n.parent;
  }
  return false;
}

/**
 * The slots of instance `id` (Figma § 3: a pink border when the instance is hovered or selected):
 * its copies of the main's slot frames. A nested instance's slots are its own, not the outer one's.
 */
export function instanceSlots(doc: Tree & { children(id: NodeId): readonly NodeId[] }, id: NodeId): NodeId[] {
  if (doc.get(id)?.kind !== "instance") return [];
  const out: NodeId[] = [];
  const visit = (at: NodeId) => {
    for (const c of doc.children(at)) {
      const n = doc.get(c);
      if (!n || n.kind === "instance") continue;
      if (n.instanceSource && n.componentPropertyReferences?.slot) out.push(c);
      else visit(c);
    }
  };
  visit(id);
  return out;
}
