import type { CanvasEngine, TextStyle, UsedFont } from "@vangogh/engine";
import { useEffect } from "react";
import { queryClient } from "../../api/client";
import { fetchFallbackFonts, fetchFontFile, fontKey } from "../../api/fonts";
import { keys, refreshFonts } from "../../api/queries";
import type { FontCatalog } from "../../api/types";
import type { FileSession } from "../doc/session";
import { merged, styleForInsert } from "../doc/richText";
import type { TextSession } from "./textSession";

/** Listen immediately, including while WASM loads. Reconnects do not replay changes. */
export function useFontSync(session: FileSession): void {
  useEffect(() => {
    let revalidate = !!queryClient.getQueryData(keys.fonts);
    return session.onSyncEvent((event) => {
      if (event.type === "fonts") void refreshFonts(queryClient, event.revision);
      if (event.type === "document") {
        if (revalidate) void refreshFonts(queryClient);
        revalidate = true;
      }
    });
  }, [session]);
}

type Engine = Pick<CanvasEngine, "missingFonts" | "missingChars" | "putFont" | "resetFonts">;
type Request = {
  engine: Engine;
  catalog?: FontCatalog;
  draw: () => void;
  editing?: Pick<TextSession, "model" | "pending" | "selection"> | null;
  editOnly?: boolean;
};

const faceKey = (face: UsedFont) => JSON.stringify([fontKey(face.family), face.weight, face.italic]);

/** The DOM text editor can see system fonts, but not downloaded or captured
 * aliases. Decode the same bytes under the authored name for both renderers. */
async function download(face: UsedFont, revision: string | undefined, signal: AbortSignal, editable: boolean) {
  const file = await fetchFontFile(face, revision, signal).catch(() => undefined);
  let editor: FontFace | null | undefined = editable && file?.managed ? null : undefined;
  if (editor === null && file?.index === 0 && typeof FontFace !== "undefined" && document.fonts) {
    try {
      editor = await new FontFace(face.family, file.bytes, {
        weight: String(face.weight), style: face.italic ? "italic" : "normal",
      }).load();
    } catch {
      // A format unsupported in the browser can still work in Skia. Remember
      // the attempt so the next character doesn't download the same file.
    }
  }
  return { file, editor };
}

/**
 * One loader for the shared canvas. Keep drawing the old faces while preparing
 * a new catalog. A page change while the requests are in flight queues a fresh
 * read of the current scene. An obsolete revision never reaches the engine.
 */
export class CanvasFonts {
  private revision?: string | null;
  private installed?: Map<string, boolean>;
  private editorFonts = new Map<string, FontFace | null>();
  private pending?: Request;
  private active?: { revision?: string; controller: AbortController };
  private loading?: Promise<void>;
  private retry = "";
  private failedFace = false;

  get needsRetry() {
    return this.failedFace || !!this.retry;
  }

  sync(request: Request) {
    // An edit can update the requested faces, but cannot cancel a queued page scan.
    this.pending = this.pending && !this.pending.editOnly ? { ...request, editOnly: false } : request;
    if (this.active && this.active.revision !== request.catalog?.revision) this.active.controller.abort();
    return this.loading ??= this.flush();
  }

  private async flush() {
    try {
      while (this.pending) {
        const request = this.pending;
        this.pending = undefined;
        await this.load(request);
      }
    } finally {
      this.active = undefined;
      this.loading = undefined;
    }
  }

  private async load({ engine, catalog, draw, editing, editOnly }: Request) {
    const revision = catalog?.revision;
    const reset = this.revision !== undefined && this.revision !== (revision ?? null);
    const scan = !editOnly || reset;
    const faces = scan ? engine.missingFonts(reset) : [];
    const chars = scan ? (reset ? "" : this.retry) + engine.missingChars(reset) : "";
    if (scan) this.failedFace = false;
    // Before catalog warmup, resolve just the faces this page actually uses.
    if (this.revision === undefined) this.revision = revision ?? null;
    const installed = reset || !this.installed
      ? catalog && new Map(catalog.families.map((f) => [fontKey(f.family), !!f.managed]))
      : this.installed;
    if (!reset) this.installed = installed;
    // A style chosen in the editor won't enter the scene until commit. Only
    // managed aliases need bytes for the DOM. Typing never walks the page.
    if (editing && installed) {
      const { model, pending, selection } = editing;
      const seen = new Set(faces.map(faceKey));
      const include = (style?: TextStyle) => {
        const family = style?.fontFamily ?? model.fontFamily;
        if (!installed.get(fontKey(family))) return;
        const face = { family, weight: style?.fontWeight ?? model.fontWeight, italic: style?.italic ?? model.italic ?? false };
        const key = faceKey(face);
        if (seen.has(key) || (!reset && this.editorFonts.has(key))) return;
        seen.add(key);
        faces.push(face);
      };
      include();
      for (const run of model.runs ?? []) include(run.style);
      if (pending) include(merged(styleForInsert(model, selection.start) ?? {}, pending));
    }
    if (!reset && !faces.length && !chars) return;
    const controller = new AbortController();
    this.active = { revision, controller };

    // A family can be both explicitly requested and a fallback for multiple
    // scripts. Share its bytes within this batch, but register every locale.
    const downloads = new Map<string, ReturnType<typeof download>>();
    const stage = async (face: UsedFont, locale = "") => {
      const key = faceKey(face);
      if (!locale && installed && !installed.has(fontKey(face.family))) return { face, locale, key, file: null, editor: undefined };
      let request = downloads.get(key);
      if (!request) {
        request = download(face, revision, controller.signal, !locale && (reset || !this.editorFonts.has(key)));
        downloads.set(key, request);
      }
      return { face, locale, key, ...await request };
    };
    const jobs = faces.map((f) => stage(f));
    let retry = false;
    if (chars) {
      try {
        for (const f of await fetchFallbackFonts(chars, revision, controller.signal)) jobs.push(stage(f, f.locale));
      } catch {
        retry = true;
      }
    }
    const ready = await Promise.all(jobs);
    if (controller.signal.aborted) {
      if (!reset) this.retry = chars;
      return;
    }

    // Commit synchronously. In particular, a removal must redraw even when
    // no document operation changed the metrics of the affected text.
    if (reset) {
      engine.resetFonts(chars);
      for (const face of this.editorFonts.values()) if (face) document.fonts.delete(face);
      this.editorFonts.clear();
    }
    this.revision = revision ?? null;
    this.installed = installed;
    for (const { face, locale, key, file, editor } of ready) {
      if (file !== undefined) {
        try {
          engine.putFont(face, file?.bytes ?? null, file?.index, locale);
          if (editor !== undefined && !locale && !this.editorFonts.has(key)) {
            if (editor) document.fonts.add(editor);
            this.editorFonts.set(key, editor);
          }
          continue;
        } catch {
          // A malformed face remains eligible on the next scene change.
        }
      }
      if (locale) retry = true;
      else this.failedFace = true;
    }
    if (scan) this.retry = retry ? chars : "";
    draw();
  }
}
