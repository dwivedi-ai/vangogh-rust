import type { Paint } from "@vangogh/engine";
import { toast } from "@vangogh/ui";
import { api } from "../../api";
import type { BlobInfo } from "../../api/types";
import { errorMessage } from "../../api/queries";
import { fileGuard, run } from "../doc/actions";
import { toLocal, type Point } from "../doc/geometry";
import { containerAt } from "../doc/selection";
import { activeSession, docSnapshot } from "../doc/useFileSync";
import { placementDoc } from "../doc/scene";
import { canvasSize } from "../canvas/viewport";
import { currentImageFile } from "./images";
import { useEditor } from "../store";
import { pickFiles } from "../../lib/files";

/*
 * Getting pictures into a file (P3.4): upload to the project's blob store, then place them as
 * rectangles with image fills (`image.place`) or swap a paint's picture.
 */

export const RASTER_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];
export const isRaster = (f: File) => RASTER_TYPES.includes(f.type) || /\.(png|jpe?g|gif|webp)$/i.test(f.name);

/** Upload one image; errors become a toast and `null`. */
export async function uploadImage(file: Blob, name = "image"): Promise<BlobInfo | null> {
  const fileId = currentImageFile();
  const { fileId: owner, projectId: project } = useEditor.getState();
  if (!fileId || fileId !== activeSession()?.fileId || (owner && owner !== fileId)) return null;
  try {
    // Attachments still use the temporary blob path. A placed image has a visible
    // original as well as the immutable bytes used by its paint.
    if (!project) return await api.uploadBlob(fileId, file);
    const extension = file.type.split("/")[1] ?? "png";
    const leaf = name.split(/[\\/]/).pop()?.replace(/[?#].*$/, "") || "image";
    const original = /\.(png|jpe?g|gif|webp)$/i.test(leaf) ? leaf : `${leaf}.${extension}`;
    const { hash, width, height, bytes, mime } = await api.importAsset(project, original, file);
    if (!width || !height) throw new Error("Missing image dimensions");
    return { hash, width, height, bytes, mime };
  } catch (err) {
    toast({ tone: "danger", title: `Couldn't add “${name}”`, description: errorMessage(err) });
    return null;
  }
}

/** Open the system file picker for images. */
export const pickImageFiles = (multiple = true): Promise<File[]> => pickFiles(RASTER_TYPES.join(","), multiple);

/**
 * Place images at their natural size, centered on `at` (page point; default: the middle of the
 * view), inside the frame there. Several images step down and right so each stays visible.
 */
export async function placeImages(files: readonly File[], at?: Point): Promise<void> {
  const current = fileGuard();
  const st = useEditor.getState();
  // Into the frame drawn there, when the document has it there too.
  const doc = placementDoc();
  if (!doc || !st.pageId) return;
  const v = st.viewport;
  const center = at ?? { x: (canvasSize.width / 2 - v.panX) / v.zoom, y: (canvasSize.height / 2 - v.panY) / v.zoom };
  const parent = containerAt(doc, st.pageId, center);
  // Upload them all, then place them with one command: one undo step (W23).
  const uploads = await Promise.all(files.map((f) => uploadImage(f, f.name)));
  if (!current()) return;
  const items = uploads.flatMap((info, i) => {
    if (!info) return [];
    const step = i * 24;
    const pageXY = { x: Math.round(center.x - info.width / 2 + step), y: Math.round(center.y - info.height / 2 + step) };
    const local = parent === st.pageId ? pageXY : (toLocal(docSnapshot().doc!, parent, pageXY) ?? pageXY);
    const name = files[i]!.name.replace(/\.(png|jpe?g|gif|webp)$/i, "") || "Image";
    return [{ name, hash: info.hash, width: info.width, height: info.height, x: Math.round(local.x), y: Math.round(local.y) }];
  });
  if (!items.length) return;
  await run({ command: "image.place", args: { parent, items } }, { select: true });
}

/** A picked image as a paint that keeps `prev`'s scale mode and visibility (Replace image). */
export function imagePaint(info: BlobInfo, prev?: Paint): Paint {
  const keep = prev?.type === "image" ? prev : null;
  return {
    type: "image",
    hash: info.hash,
    width: info.width,
    height: info.height,
    scaleMode: keep?.scaleMode ?? "fill",
    scale: keep?.scale ?? 1,
    opacity: prev?.opacity ?? 1,
    visible: prev?.visible ?? true,
  };
}
