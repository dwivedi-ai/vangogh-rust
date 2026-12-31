import { toast } from "@vangogh/ui";
import { create } from "zustand";
import { api } from "../../api";
import { imageAssetUrl } from "../../api/assets";
import { currentImageFile } from "../paint/images";

/** The run takes at most this many images, each at most this big. */
export const MAX_IMAGES = 4;
const MAX_IMAGE_BYTES = 5 * 1024 * 1024;
const TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];

export interface ComposerImage {
  key: string;
  name: string;
  /** A local preview during upload, then the project's immutable blob. */
  url: string;
  hash: string | null;
  failed: boolean;
  owner?: string;
  /** Kept in memory until the upload succeeds, so a failed image can retry in place. */
  file?: File;
  fileId?: string;
}

export type ScopeChoice = "attached" | "page" | "selection" | "file" | "personal";
/** "Continue in new session" (S4.3): the handoff card for a new session continuing `from`. */
export interface HandoffDraft {
  from: { id: string; name: string };
  /** The editable text; null while the AI writes its summary. */
  text: string | null;
  /** Why the card has only the facts vanGogh recorded (the AI is off, or its request failed). */
  note: string | null;
}

type Input = { text: string; scope: ScopeChoice; handoff?: HandoffDraft };
const empty: Input = { text: "", scope: "attached" };

interface ComposerState {
  drafts: Record<string, Input>;
  images: ComposerImage[];
  edit: (owner: string, patch: Partial<Input>) => void;
  add: (owner: string, fileId: string, files: readonly File[]) => void;
  remove: (key: string) => void;
  /** Upload a failed image again, keeping its place and the draft. */
  retry: (key: string) => void;
  move: (from: string, to: string) => void;
  clear: () => void;
}

let seq = 0;

/** Unsent prompts stay in their own tab and conversation. Never write them to the
 * shared browser preferences. Keep local blobs in memory only during upload. */
export const useComposerDraft = create<ComposerState>()((set, get) => {
  /** The local preview stays until the upload lands or the image is removed. */
  function upload(img: ComposerImage) {
    const { file, fileId } = img;
    if (!file || !fileId) return;
    // A retry or removal supersedes this attempt.
    const current = () => get().images.find((i) => i.key === img.key);
    api.uploadBlob(fileId, file).then(
      (info) => {
        const now = current();
        if (!now || now.failed) return;
        if (now.url.startsWith("blob:")) URL.revokeObjectURL(now.url);
        const url = imageAssetUrl(fileId, null, info.hash);
        set((s) => ({ images: s.images.map((i) => i.key === img.key ? { ...i, hash: info.hash, url, failed: false, file: undefined } : i) }));
      },
      (err: unknown) => {
        if (!current() || current()!.hash) return;
        set((s) => ({ images: s.images.map((i) => i.key === img.key ? { ...i, failed: true } : i) }));
        toast({ title: `Couldn't attach “${img.name}”`, description: err instanceof Error ? err.message : undefined, tone: "danger" });
      },
    );
  }
  return {
    drafts: {},
    images: [],
    edit: (owner, patch) => set((s) => {
      const next = { ...(s.drafts[owner] ?? empty), ...patch };
      const drafts = { ...s.drafts, [owner]: next };
      if (!next.text && !next.handoff && next.scope === "attached") delete drafts[owner];
      return { drafts };
    }),
    add: (owner, fileId, files) => {
      const room = MAX_IMAGES - get().images.filter((i) => i.owner === owner).length;
      const images = files.filter((f) => TYPES.includes(f.type));
      if (!fileId || fileId !== currentImageFile() || !images.length) return;
      if (images.length > room) toast({ title: `A message takes at most ${MAX_IMAGES} images`, tone: "warning" });
      for (const file of images.slice(0, Math.max(0, room))) {
        if (file.size > MAX_IMAGE_BYTES) {
          toast({ title: `“${file.name}” is over 5 MB`, description: "Attach a smaller image (PNG, JPEG, GIF or WebP).", tone: "warning" });
          continue;
        }
        const img: ComposerImage = { key: `img${++seq}`, owner, name: file.name || "Pasted image", url: URL.createObjectURL(file), hash: null, failed: false, file, fileId };
        set((s) => ({ images: [...s.images, img] }));
        upload(img);
      }
    },
    retry: (key) => {
      const img = get().images.find((i) => i.key === key);
      if (!img?.failed || !img.file || img.fileId !== currentImageFile()) return;
      const again = { ...img, failed: false };
      set((s) => ({ images: s.images.map((i) => i.key === key ? again : i) }));
      upload(again);
    },
    remove: (key) => set((s) => {
      const gone = s.images.find((i) => i.key === key);
      if (gone?.url.startsWith("blob:")) URL.revokeObjectURL(gone.url);
      return { images: s.images.filter((i) => i.key !== key) };
    }),
    move: (from, to) => set((s) => {
      if (from === to) return s;
      const drafts = { ...s.drafts };
      if (drafts[from]) drafts[to] = drafts[from];
      delete drafts[from];
      return { drafts, images: s.images.map((i) => i.owner === from ? { ...i, owner: to } : i) };
    }),
    clear: () => set((s) => {
      for (const i of s.images) if (i.url.startsWith("blob:")) URL.revokeObjectURL(i.url);
      return { images: [], drafts: {} };
    }),
  };
});

/** The image files in a paste or drop (none: let the event do its default). */
export function imageFiles(data: DataTransfer | null): File[] {
  if (!data) return [];
  const fromItems = [...data.items].filter((i) => i.kind === "file" && TYPES.includes(i.type)).flatMap((i) => i.getAsFile() ?? []);
  return fromItems.length ? fromItems : [...data.files].filter((f) => TYPES.includes(f.type));
}

/** Hashes ready to send, or null while one is still uploading. */
export function readyHashes(images: readonly ComposerImage[]): string[] | null {
  const live = images.filter((i) => !i.failed);
  return live.every((i) => i.hash) ? live.map((i) => i.hash!) : null;
}
