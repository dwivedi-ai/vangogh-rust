import type { NodeId } from "@vangogh/engine";
import { toast } from "@vangogh/ui";

/** A link that opens this file with the element selected and in view (`?node=`). */
export function elementLink(fileId: string, id: NodeId, origin = location.origin): string {
  return `${origin}/files/${encodeURIComponent(fileId)}?node=${encodeURIComponent(id)}`;
}

/** Copy an element link and confirm it. */
export function copyElementLink(fileId: string, id: NodeId, what = "element"): void {
  void navigator.clipboard?.writeText(elementLink(fileId, id));
  toast({ tone: "success", title: `Link to ${what} copied` });
}
