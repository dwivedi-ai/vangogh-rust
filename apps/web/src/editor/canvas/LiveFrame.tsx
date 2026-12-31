import { Button, Spinner } from "@vangogh/ui";
import { IconClose, IconWarning } from "@vangogh/ui/icons";
import { useEffect, useMemo, useRef, useState } from "react";
import { useComments } from "../../api/queries";
import type { CommentLiveTarget } from "../../api/types";
import { worldBounds } from "../doc/geometry";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { LineText } from "../lens/LensLine";
import { LIVE_VIEWPORT_H, frameName, screenRoute, useLive } from "../lens/live";
import { useEditor } from "../store";
import { zoomAt } from "./viewport";

/*
 * Interact mode's live frame (U): the live screen's app in an iframe laid exactly over the
 * screen, at its width and one capture viewport tall, scaled with the canvas. Until the app is up
 * the snapshot stays, dimmed, with what's happening (starting, the consent question, a failure).
 * The frame's script (`live_bridge.js`) tells it where the page is and hands back the canvas's
 * keys: ⌘/Ctrl + wheel zooms, Space held pans, Esc leaves.
 * With the Comment tool the frame stays live and picks instead: a click on an element starts a
 * comment pinned to it (and to the screen, at that spot); pins on live elements follow them.
 */

interface BridgeMessage {
  vangogh: "live";
  fid: string;
  type: "ready" | "nav" | "loaded" | "wheel" | "space" | "esc" | "focus" | "error" | "picked" | "pins";
  path?: string;
  title?: string;
  x?: number;
  y?: number;
  dy?: number;
  mode?: number;
  down?: boolean;
  message?: string;
  source?: string;
  line?: number;
  target?: CommentLiveTarget;
  items?: { id: string; x: number | null; y: number | null }[];
}

/**
 * `passThrough`: the hand is on (Space held here or in the app): presses go to the canvas.
 * `mode`: "use" (Interact: the app takes input) or "comment" (Comment tool: a click picks).
 */
export function LiveFrame({ passThrough = false, mode = "use" }: { passThrough?: boolean; mode?: "use" | "comment" }) {
  const screenId = useLive((s) => s.screenId);
  const fileId = useLive((s) => s.fileId);
  const startPath = useLive((s) => s.startPath);
  const comments = useComments(fileId ?? "");
  const app = useLive((s) => s.app);
  const error = useLive((s) => s.error);
  const page = useLive((s) => s.page);
  const appErrors = useLive((s) => s.appErrors);
  const node = useDoc((s) => (screenId ? s.doc?.get(screenId) : undefined));
  const doc = useDoc((s) => s.doc);
  const viewport = useEditor((s) => s.viewport);
  const frame = useRef<HTMLIFrameElement>(null);
  const [details, setDetails] = useState(false);
  // Where the frame sits, for the bridge's coordinates (read in the message handler).
  const at = useRef({ left: 0, top: 0, zoom: 1 });

  const ready = app?.status === "ready";
  const origin = ready ? app.origin : null;
  // Bumped on every page load in the frame (its script greets again, and is told the mode).
  const [loads, setLoads] = useState(0);
  const send = (msg: object) => {
    if (origin) frame.current?.contentWindow?.postMessage({ vangogh: "live", ...msg }, origin);
  };

  // Comment pins on this screen's live elements: the frame says where those elements are now.
  const tracked = useMemo(
    () =>
      (comments.data ?? [])
        .filter((t) => t.anchor.live && t.anchor.nodeId === screenId)
        .map((t) => ({ id: t.id, selector: t.anchor.live!.selector, path: t.anchor.live!.path, at: t.anchor.live!.at })),
    [comments.data, screenId],
  );
  useEffect(() => {
    if (loads) send({ type: "pick", on: mode === "comment" });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [mode, loads, origin]);
  useEffect(() => {
    if (loads) send({ type: "track", items: tracked });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tracked, loads, origin]);

  // The bridge's messages: only from this app's address, about this frame.
  useEffect(() => {
    if (!origin || !screenId) return;
    const onMessage = (e: MessageEvent) => {
      const m = e.data as BridgeMessage;
      if (e.origin !== origin || !m || m.vangogh !== "live" || m.fid !== screenId) return;
      const live = useLive.getState();
      switch (m.type) {
        case "ready":
        case "nav":
          live.setPage({ path: m.path ?? "/", title: m.title ?? "" });
          return;
        case "wheel": {
          const { viewport: v } = useEditor.getState();
          const factor = Math.exp(-(m.dy ?? 0) * (m.mode === 1 ? 0.05 : 0.0025));
          zoomAt(v.zoom * factor, at.current.left + (m.x ?? 0) * at.current.zoom, at.current.top + (m.y ?? 0) * at.current.zoom);
          return;
        }
        case "space":
          live.setSpace(!!m.down);
          return;
        case "esc": {
          // In the Comment tool, Esc closes what's open (as on the canvas); in Interact it leaves.
          const ed = useEditor.getState();
          if (ed.tool === "comment") {
            ed.setDraftPin(null);
            ed.setOpenThread(null);
          } else live.leave();
          return;
        }
        case "picked": {
          const ed = useEditor.getState();
          const d = docSnapshot().doc;
          const sid = live.screenId;
          if (!m.target || !sid || !d || !ed.pageId) return;
          // A click closes an open thread or draft first (as on the canvas); the next one pins.
          if (ed.openThread || ed.draftPin) {
            ed.setOpenThread(null);
            ed.setDraftPin(null);
            return;
          }
          const sb = worldBounds(d, sid);
          const offset = { x: m.x ?? 0, y: m.y ?? 0 };
          ed.setDraftPin({ pageId: ed.pageId, nodeId: sid, offset, point: { x: sb.x + offset.x, y: sb.y + offset.y }, live: m.target });
          return;
        }
        case "pins": {
          const pins: Record<string, { x: number; y: number } | null> = {};
          for (const p of m.items ?? []) pins[p.id] = p.x === null || p.y === null ? null : { x: p.x, y: p.y };
          live.setPins(pins);
          return;
        }
        case "error":
          live.addError(m.source ? `${m.message} (${m.source}${m.line ? `:${m.line}` : ""})` : (m.message ?? "Error"));
          return;
      }
    };
    window.addEventListener("message", onMessage);
    return () => window.removeEventListener("message", onMessage);
  }, [origin, screenId]);

  // Entering puts the keyboard in the app (typing goes there; Esc comes back). Commenting keeps
  // it on the canvas, so the editor's keys work.
  useEffect(() => {
    if (ready && mode === "use") frame.current?.focus();
  }, [ready, screenId, mode]);

  if (!screenId || !node || !doc) return null;
  const b = worldBounds(doc, screenId);
  const z = viewport.zoom;
  const left = viewport.panX + b.x * z;
  const top = viewport.panY + b.y * z;
  const h = Math.min(b.h, LIVE_VIEWPORT_H);
  at.current = { left, top, zoom: z };
  const route = screenRoute(node);
  const leave = () => useLive.getState().leave();

  const hello = () => {
    send({ type: "hello" });
    setLoads((n) => n + 1);
  };

  const status = (() => {
    if (error) {
      return (
        <>
          <p className="live-status__line">{error}</p>
          <div className="live-status__actions">
            <Button size="sm" onClick={() => useLive.getState().retry()}>Try again</Button>
            <Button size="sm" variant="ghost" onClick={leave}>Close</Button>
          </div>
        </>
      );
    }
    if (!app || app.status === "starting") {
      return (
        <>
          <div className="live-status__row">
            <Spinner label="Starting the app" />
            <p className="live-status__line"><LineText line={app?.line ?? "Starting the app"} /></p>
          </div>
          {app?.details.length ? <DetailsToggle open={details} onToggle={() => setDetails(!details)} lines={app.details} /> : null}
        </>
      );
    }
    if (app.status === "needsConsent") {
      return (
        <>
          <p className="live-status__line"><LineText line={app.line} /></p>
          <div className="live-status__actions">
            <Button size="sm" variant="primary" onClick={() => useLive.getState().consent()}>Run it</Button>
            <Button size="sm" variant="ghost" onClick={leave}>Not now</Button>
          </div>
        </>
      );
    }
    if (app.status === "failed" || app.status === "stopped") {
      return (
        <>
          <p className="live-status__line">{app.status === "stopped" ? "The live app stopped (nobody was using it)." : <LineText line={app.line} />}</p>
          <div className="live-status__actions">
            <Button size="sm" onClick={() => useLive.getState().retry()}>{app.status === "stopped" ? "Start it again" : "Try again"}</Button>
            <Button size="sm" variant="ghost" onClick={leave}>Close</Button>
          </div>
          {app.details.length ? <DetailsToggle open={details} onToggle={() => setDetails(!details)} lines={app.details} /> : null}
        </>
      );
    }
    return null;
  })();

  const shown = page?.path ?? route;
  return (
    <>
      <div
        className="live-frame"
        data-overlay
        data-live={app?.status ?? "starting"}
        style={{ left, top, width: b.w * z, height: h * z, pointerEvents: passThrough ? "none" : undefined }}
      >
        {ready ? (
          <iframe
            key={`${app.id}:${screenId}`}
            ref={frame}
            name={frameName(screenId)}
            title={`${node.name}, live`}
            src={`${app.origin}${startPath ?? route}`}
            onLoad={hello}
            className="live-frame__app"
            style={{ width: b.w, height: h, transform: `scale(${z})`, pointerEvents: passThrough ? "none" : undefined }}
            allow="clipboard-read; clipboard-write; fullscreen"
          />
        ) : (
          <div className="live-status" role="status">
            {status}
          </div>
        )}
      </div>
      {ready && b.h > LIVE_VIEWPORT_H ? (
        <div className="live-below" style={{ left, top: top + h * z, width: b.w * z, height: (b.h - h) * z }}>
          {z * (b.h - h) > 40 ? <span>The live app is one screen tall: scroll inside it</span> : null}
        </div>
      ) : null}
      <div className="live-chip" data-overlay style={{ left, top: top + h * z }}>
        <span className="live-chip__dot" data-status={app?.status ?? "starting"} aria-hidden />
        <span className="live-chip__text" title={page?.title || undefined}>
          Live · {shown}
        </span>
        {appErrors.length ? (
          <span className="live-chip__errors" title={appErrors.join("\n")}>
            <IconWarning aria-hidden />
            {appErrors.length}
          </span>
        ) : null}
        <button type="button" className="live-chip__close" onClick={leave} aria-label="Leave the live app (Esc)" title="Leave (Esc)">
          <IconClose aria-hidden />
        </button>
      </div>
    </>
  );
}

function DetailsToggle({ open, onToggle, lines }: { open: boolean; onToggle: () => void; lines: string[] }) {
  return (
    <div className="live-status__details">
      <button type="button" className="live-status__more" onClick={onToggle} aria-expanded={open}>
        {open ? "Hide details" : "Details"}
      </button>
      {open ? <pre>{lines.join("\n")}</pre> : null}
    </div>
  );
}
