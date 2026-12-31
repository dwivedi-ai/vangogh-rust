import { useEffect, useState, type ReactNode } from "react";
import { useFile, useSession } from "../api/queries";
import { proposalThumbnailUrl } from "../api/thumbnail";
import type { ActiveSession } from "../api/types";

/** The companion's pixel drawing (assets/pixel-companion.svg) in its 16-unit grid. */
const COMPANION = "M1 0h2v2H1zM13 0h2v2h-2zM3 2h2v2h6V2h2v2h1v2h1v2h1v4h-2v2h-2v2h-2v-2H6v2H4v-2H2v-2H0V8h1V6h1V4h1zM4 6h8v1h1v4h-1v1H4v-1H3V7h1zM5 8h2v2H5zM9 8h2v2H9z";

/**
 * Starry foothills (W-01 460:130, 96 × 88): a far Sky ridge, the Starry Blue valley, the Ink cypress, a few
 * sky and Sunflower pixels, and the violet companion with its ready antenna lit. Coordinates in px.
 */
const RIDGE = "0,56 8,56 8,60 16,60 16,64 24,64 24,68 32,68 32,72 40,72 40,68 48,68 48,64 56,64 56,60 68,60 68,64 76,64 76,68 80,68 80,72 84,72 84,76 88,76 88,80 92,80 92,84 96,84 96,88 0,88";
const VALLEY = "0,64 16,64 16,68 24,68 24,72 36,72 36,76 48,76 48,72 56,72 56,68 64,68 64,64 72,64 72,68 76,68 76,72 80,72 80,76 84,76 84,80 88,80 88,84 92,84 92,88 0,88";
const CYPRESS = "0,72 8,72 8,68 12,68 12,48 16,48 16,32 20,32 20,44 24,44 24,60 28,60 28,72 36,72 36,76 48,76 48,80 60,80 60,84 72,84 72,88 0,88";

export function Foothills({ x = 0, y = 0 }: { x?: number; y?: number }) {
  const [cx, cy] = [32, 22];
  return (
    <g className="foothills" transform={`translate(${x} ${y})`}>
      <polygon className="foothills__sky" points={RIDGE} />
      <polygon className="foothills__starry" points={VALLEY} />
      <polygon className="foothills__ink" points={CYPRESS} />
      <path className="foothills__companion" d={COMPANION} fillRule="evenodd" transform={`translate(${cx} ${cy}) scale(2)`} />
      <rect className="foothills__ready" x={cx + 26} y={cy} width={4} height={4} />
    </g>
  );
}

/**
 * The night sky behind a session's screenshot (Home 7:94 portrait 132 × 112, 10:116 landscape 184 × 112;
 * All sessions 22:162): distant Sky stars, Sunflower starlight, the foothills and, under a wide shot,
 * the Starry ridge it stands on. Decorative.
 */
const SKY = {
  portrait: { w: 132, stars: "M8 28h3v3H8zM34 12h4v4h-4zM60 16h3v3h-3zM123 26h3v3h-3zM123 84h4v4h-4z", light: "M14 18h2v-2h2v2h2v2h-2v2h-2v-2h-2zM53 24h3v3h-3z", hills: 0 },
  landscape: { w: 184, stars: "M6 14h3v3H6zM38 10h4v4h-4zM48 27h3v3h-3zM175 34h3v3h-3zM154 10h3v3h-3zM94 96h4v4h-4zM82 12h3v3h-3z", light: "M18 17h2v-2h2v2h2v2h-2v2h-2v-2h-2zM122 9h3v3h-3z", hills: -12 },
} as const;

export function NightSky({ shape, children }: { shape: keyof typeof SKY; children?: ReactNode }) {
  const s = SKY[shape];
  return (
    <span className="session-art" data-shape={shape}>
      <svg className="session-art__sky" viewBox={`0 0 ${s.w} 112`} width={s.w} height={112} aria-hidden="true" focusable="false">
        <Foothills x={s.hills} y={24} />
        <path className="session-art__stars" d={s.stars} />
        <path className="session-art__light" d={s.light} />
        {shape === "landscape" ? <>
          <path className="foothills__starry" d="M102 112v-4h8v-4h12v-4h8v4h8v4h8v-4h8v-4h8v-4h8v-4h14v20z" />
          <path className="foothills__ink" d="M114 112v-4h12v-4h8v-4h12v4h8v4h16v-4h6v-4h8v12z" />
        </> : null}
      </svg>
      {children}
    </span>
  );
}

/** Decode an image off the main thread; the URL once it shows something, else null. */
type Shot = { src: string; w: number; h: number };
/** Decoded images by URL for this page's life: a card that comes back (paging, returning Home) shows its
 * screen at once instead of fetching and fading it in again. One request per URL, however many ask. */
const decoded = new Map<string, Promise<Shot | null>>();
const ready = new Map<string, Shot | null>();
function decodeImage(src: string): Promise<Shot | null> {
  let p = decoded.get(src);
  if (!p) {
    const img = new Image();
    img.decoding = "async";
    const done = typeof img.decode === "function"
      ? (img.src = src, img.decode())
      : new Promise<void>((resolve, reject) => { img.onload = () => resolve(); img.onerror = reject; img.src = src; });
    p = done.then(() => (img.naturalWidth > 0 ? { src, w: img.naturalWidth, h: img.naturalHeight } : null), () => null);
    p.then((shot) => { ready.set(src, shot); if (!shot) decoded.delete(src); });
    decoded.set(src, p);
  }
  return p;
}

export function useDecoded(src: string | null) {
  const [shown, setShown] = useState<Shot | null>(() => (src ? ready.get(src) ?? null : null));
  useEffect(() => {
    if (!src) return void setShown(null);
    if (ready.has(src)) return void setShown(ready.get(src) ?? null);
    let live = true;
    void decodeImage(src).then((shot) => { if (live) setShown(shot); });
    return () => { live = false; };
  }, [src]);
  return src && shown?.src === src ? shown : src ? ready.get(src) ?? null : null;
}

/** The session's latest waiting suggestion, if any. */
function useWaitingRun(session: ActiveSession) {
  const runs = useSession(session.projectId, session.id).data?.runs;
  return runs?.filter(r => r.status === "awaitingReview").at(-1) ?? null;
}

/** The whole screen the session's latest waiting suggestion changes, as it would look accepted. */
export function useSuggestionShot(session: ActiveSession) {
  const run = useWaitingRun(session);
  const src = run ? proposalThumbnailUrl(run.fileId, run.runId, run.finishedAt ?? run.createdAt, undefined, true) : null;
  return useDecoded(src);
}

/** "Project  /  File": where the session's work is. */
export function useSessionFile(session: ActiveSession) {
  const fileId = session.fileIds.at(-1) ?? "";
  const file = useFile(fileId).data;
  return { fileId, fileName: file?.name ?? null, file };
}
