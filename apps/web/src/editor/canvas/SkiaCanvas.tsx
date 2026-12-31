import { CanvasFonts } from "./fonts";
import { useTextSession } from "./textSession";
import type { CanvasEngine, NodeId, Op } from "@vangogh/engine";
import { Button, EmptyState } from "@vangogh/ui";
import { IconScreenError } from "@vangogh/ui/icons";
import { useEffect, useRef } from "react";
import type { FontCatalog } from "../../api/types";
import { queryClient } from "../../api/client";
import { keys, useFonts } from "../../api/queries";
import { usePreview } from "../doc/preview";
import { activeSession, liveSnapshot } from "../doc/useFileSync";
import type { Overrides } from "../doc/geometry";
import { useEditor } from "../store";
import { imageUrl } from "../paint/images";
import { colorProfileOf, useRenderSettings } from "./renderSettings";
import { useScene } from "../doc/scene";
import { previewDoc as versionDoc, useVersionPreview } from "../doc/versionPreview";
import type { DecodeRequest, DecodeResult } from "./imageDecode.worker";
// The e2e suites' renderer-independent view of the canvas (`window.__vangoghTest`), installed with it.
import "../testHooks";
import { sharedEngine } from "./sharedEngine";
import { themeCanvasColor } from "./pageBackground";

export { preloadCanvasModule, readCanvasPixels, textGeometry } from "./sharedEngine";

/** Largest side an image is decoded at for the canvas (bigger ones are downscaled). */
const MAX_DECODE = 4096;
/** After the view last moved, how long until heavy pages are drawn in full again (ms). */
const SETTLE_MS = 150;

/** Images being fetched and decoded (the engine says which it's missing; it may drop some later). */
const inFlight = new Set<string>();
let decoder: Worker | null = null;
let nextDecode = 0;
const decodes = new Map<number, (r: DecodeResult) => void>();

/** Decode an image off the main thread (P3.4c). */
function decode(url: string): Promise<DecodeResult> {
  if (!decoder) {
    decoder = new Worker(new URL("./imageDecode.worker.ts", import.meta.url), { type: "module" });
    decoder.onmessage = (e: MessageEvent<DecodeResult>) => {
      decodes.get(e.data.id)?.(e.data);
      decodes.delete(e.data.id);
    };
  }
  const id = ++nextDecode;
  return new Promise((resolve) => {
    decodes.set(id, resolve);
    decoder!.postMessage({ id, url: new URL(url, window.location.href).href, max: MAX_DECODE } satisfies DecodeRequest);
  });
}

/** Fetch and decode the images the engine is missing, hand them over, then redraw. */
async function feedImages(e: CanvasEngine, redraw: () => void): Promise<void> {
  const missing = e.missingImages().filter((h) => !inFlight.has(h));
  await Promise.all(
    missing.map(async (hash) => {
      inFlight.add(hash);
      try {
        const r = await decode(imageUrl(hash));
        // A failure is tried again on the next change (e.g. the upload finished later).
        if (r.ok) {
          e.putImage(hash, r.width, r.height, new Uint8Array(r.pixels));
          redraw();
        }
      } finally {
        inFlight.delete(hash);
      }
    }),
  );
}

const fonts = new CanvasFonts();
const feedFonts = (engine: CanvasEngine, draw: () => void, editOnly = false) =>
  fonts.sync({ engine, draw, catalog: queryClient.getQueryData<FontCatalog>(keys.fonts), editing: useTextSession.getState().session, editOnly });

/*
 * The canvas (P0.8.5, D20: the only renderer): the Rust engine (`crates/vangogh-wasm`) draws the
 * page into a WebGL2 canvas under the overlays. It keeps its own copy of the synced document
 * (loaded once, then the server's applied ops), follows the viewport and page, and draws
 * uncommitted previews (drags, scrubbing) from the overrides, whole-document previews
 * (drags that change the tree, a suggestion's "After" view) from the ops that make them, and
 * outline mode. One engine and canvas live for the whole page load and move between editor
 * mounts (WebGL contexts are expensive).
 */

/** Preview overrides as engine patches: in-place editors hide their layer. */
export function enginePatches(ov: Overrides): Record<NodeId, Record<string, unknown>> {
  const out: Record<NodeId, Record<string, unknown>> = {};
  for (const [id, o] of Object.entries(ov)) {
    if (!o) continue;
    const { editing, ...rest } = o;
    out[id] = editing ? { ...rest, visible: false } : rest;
  }
  return out;
}

/** Engine ids for the temporary `dup:<n>` copies of an ⌥-drag preview: session 0, high counters. */
const dupId = (id: string): string => (id.startsWith("dup:") ? `0:${2 ** 31 + Number(id.slice(4))}` : id);

/**
 * A preview's ops as the engine takes them. The ⌥-drag preview's copies have `dup:` ids, which
 * the engine's ids can't spell: they get session-0 ids, which sort below every real layer at the
 * same index — the place the copy left behind takes — so the `<index>!` move that lifts the
 * original above its copy (not a valid index either) is left out.
 */
export function engineOps(ops: readonly Op[]): Op[] {
  const out: Op[] = [];
  for (const op of ops) {
    switch (op.op) {
      case "create":
        out.push({ ...op, node: { ...op.node, id: dupId(op.node.id), parent: op.node.parent && dupId(op.node.parent) } });
        break;
      case "move":
        if (!op.index.endsWith("!")) out.push({ ...op, id: dupId(op.id), parent: dupId(op.parent) });
        break;
      default:
        out.push({ ...op, id: dupId(op.id) });
    }
  }
  return out;
}

/**
 * In place of the canvas when the engine can't draw. There is no other renderer (D20): say why,
 * and what to do about it.
 */
export function EngineUnavailable({ reason }: { reason: string }) {
  const noWebGl = /webgl/i.test(reason);
  return (
    <div className="canvas__unavailable" role="alert">
      <EmptyState
        icon={<IconScreenError />}
        title={noWebGl ? "This browser can't draw the canvas" : "The canvas stopped drawing"}
        description={
          noWebGl
            ? "vanGogh draws designs with WebGL 2, which is turned off or missing here. Turn on hardware acceleration (graphics acceleration) in your browser's settings, or open vanGogh in a current Chrome, Edge, Firefox or Safari."
            : `The drawing engine hit an error (${reason}). Your work is saved on the server; reload to start the canvas again.`
        }
        action={<Button onClick={() => window.location.reload()}>Reload</Button>}
      />
    </div>
  );
}

export function SkiaCanvas({ pageId, onUnavailable }: { pageId: NodeId; onUnavailable: (reason: string) => void }) {
  const host = useRef<HTMLDivElement>(null);
  const revision = useFonts().data?.revision;
  const unavailable = useRef(onUnavailable);
  unavailable.current = onUnavailable;
  const page = useRef(pageId);
  page.current = pageId;

  useEffect(() => {
    let alive = true;
    let engine: CanvasEngine | null = null;
    let raf = 0;
    let settle = 0;
    const cleanups: (() => void)[] = [];
    const draw = () => {
      if (!engine || raf) return;
      raf = requestAnimationFrame(() => {
        raf = 0;
        try {
          engine?.frame();
        } catch (err) {
          fail(err);
        }
      });
    };
    const fail = (err: unknown) => {
      if (!alive) return;
      alive = false;
      cleanups.forEach((c) => c());
      unavailable.current(err instanceof Error ? err.message : String(err));
    };
    // The scene in place of the server's document (doc/scene.ts), and a drag's own changes on top
    // of what it started from.
    const showPreview = (e: CanvasEngine) => {
      const drag = usePreview.getState().doc?.madeFrom;
      e.setSuggestion((drag ? drag.source : useScene.getState().doc)?.previewOps ?? null);
      e.setPreview(drag ? engineOps(drag.ops) : null);
    };
    const reload = () => {
      // The engine holds the server's document and applies its transactions; what people see on
      // top of it (an AI draft, a decision in its commit window, a drag) is drawn as a preview.
      // A version from the history replaces it while it is previewed (read-only; versions/history.ts).
      const doc = versionDoc() ?? liveSnapshot().doc;
      if (!engine || !doc) return;
      engine.load(doc.toDocument({ sortIds: false }));
      engine.setColorProfile(colorProfileOf(doc));
      engine.setPage(page.current);
      showPreview(engine);
      engine.setOverrides(enginePatches(usePreview.getState().overrides));
      draw();
      void feedImages(engine, draw);
      void feedFonts(engine, draw);
    };
    sharedEngine()
      .then((e) => {
        if (!alive) return;
        engine = e;
        const el = host.current!;
        el.append(e.canvas);
        cleanups.push(() => e.canvas.remove());
        const size = () => {
          const r = el.getBoundingClientRect();
          e.resize(r.width, r.height, window.devicePixelRatio || 1);
          draw();
        };
        const ro = new ResizeObserver(size);
        ro.observe(el);
        cleanups.push(() => ro.disconnect());
        size();
        const v = useEditor.getState().viewport;
        e.setView(v.zoom, v.panX, v.panY);
        e.setOutline(useEditor.getState().outlineMode);
        e.setPixelPreview(useRenderSettings.getState().pixelPreview);
        // A page without a colour of its own shows the app theme's canvas (the root's, not the
        // canvas island's: that one only differs for pages with a colour of their own).
        const themed = () => {
          const c = themeCanvasColor();
          if (c) e.setCanvasColor(c);
          draw();
        };
        const themes = new MutationObserver(themed);
        themes.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
        cleanups.push(() => themes.disconnect());
        const c = themeCanvasColor();
        if (c) e.setCanvasColor(c);
        reload();
        // The document: applied ops as they arrive; a fresh document (reconnect) reloads.
        const session = activeSession();
        if (session) {
          cleanups.push(
            session.onSyncEvent((ev) => {
              try {
                if (ev.type === "document") {
                  reload();
                } else if (ev.type === "applied" && !versionDoc()) {
                  const doc = liveSnapshot().doc;
                  try {
                    e.apply(ev.tx.ops);
                    if (doc) e.setColorProfile(colorProfileOf(doc));
                  } catch {
                    reload(); // out of step (e.g. a missed message): start from the mirror again
                    return;
                  }
                  draw();
                  void feedImages(e, draw);
                  // Moving a whole subtree between pages can expose text without editing it.
                  if (!doc || doc.textRevision === doc.revision || ev.changes.reparented.length || fonts.needsRetry) {
                    void feedFonts(e, draw);
                  }
                }
              } catch (err) {
                fail(err);
              }
            }),
          );
        }
        cleanups.push(
          useEditor.subscribe((s, prev) => {
            if (s.viewport !== prev.viewport) {
              // Moving: heavy pages move their snapshot; drawn in full once the view settles.
              e.setView(s.viewport.zoom, s.viewport.panX, s.viewport.panY);
              e.setMotion(true);
              clearTimeout(settle);
              settle = window.setTimeout(() => {
                if (!alive) return;
                e.setMotion(false);
                draw();
              }, SETTLE_MS);
              draw();
            }
            if (s.outlineMode !== prev.outlineMode) {
              e.setOutline(s.outlineMode);
              draw();
            }
          }),
        );
        cleanups.push(() => clearTimeout(settle));
        cleanups.push(
          useTextSession.subscribe(({ session }, prev) => {
            if (session && (session.model !== prev.session?.model || session.pending !== prev.session?.pending)) {
              void feedFonts(e, draw, true);
            }
          }),
        );
        cleanups.push(
          useRenderSettings.subscribe((s, prev) => {
            if (s.pixelPreview !== prev.pixelPreview) {
              e.setPixelPreview(s.pixelPreview);
              draw();
            }
          }),
        );
        cleanups.push(
          usePreview.subscribe((s, prev) => {
            if (s.doc !== prev.doc) showPreview(e);
            if (s.overrides !== prev.overrides || s.doc !== prev.doc) {
              e.setOverrides(enginePatches(s.overrides));
              draw();
            }
          }),
        );
        // Into or out of a version preview: the engine loads that document (back: the live one).
        cleanups.push(useVersionPreview.subscribe((s, prev) => s.preview?.doc !== prev.preview?.doc && reload()));
        cleanups.push(
          useScene.subscribe((s, prev) => {
            if (s.doc !== prev.doc) {
              showPreview(e);
              e.setOverrides(enginePatches(usePreview.getState().overrides));
              draw();
              void feedImages(e, draw);
              void feedFonts(e, draw);
            }
          }),
        );
      })
      .catch(fail);
    return () => {
      alive = false;
      if (raf) cancelAnimationFrame(raf);
      cleanups.forEach((c) => c());
    };
  }, []);

  // A rescan can change outlines without changing any server-side box.
  useEffect(() => {
    if (revision) void sharedEngine().then((e) => feedFonts(e, () => e.frame())).catch(() => {});
  }, [revision]);

  // Page switches redraw the new page, and hand over the images it shows (the engine only reports
  // the current page's missing images).
  useEffect(() => {
    void sharedEngine()
      .then((e) => {
        e.setPage(pageId);
        e.frame();
        void feedImages(e, () => e.frame());
        void feedFonts(e, () => e.frame());
      })
      .catch(() => {});
  }, [pageId]);

  return <div ref={host} className="canvas__skia-host" aria-hidden="true" />;
}
