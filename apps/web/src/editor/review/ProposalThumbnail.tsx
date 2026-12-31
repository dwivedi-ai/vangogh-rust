import { previewLayer, type RunState } from "@vangogh/engine";
import { IconLayers } from "@vangogh/ui/icons";
import { useEffect, useMemo, useRef, useState } from "react";
import { useFontRevision } from "../../api/queries";
import { proposalThumbnailUrl } from "../../api/thumbnail";
import { activeSession, useDoc } from "../doc/useFileSync";
import { layerIcon } from "../layers/layerIcons";

/** Previews decoded in this session: reopening the picker shows them at its first paint, without a fade. */
const ready = new Set<string>();

/** Decodes `src` off screen; resolves false when it can't be shown. */
function decoded(src: string): Promise<boolean> {
  if (ready.has(src)) return Promise.resolve(true);
  const img = new Image();
  img.decoding = "async";
  const done = typeof img.decode === "function"
    ? (img.src = src, img.decode())
    : new Promise<void>((resolve, reject) => { img.onload = () => resolve(); img.onerror = reject; img.src = src; });
  return done.then(() => {
    if (img.naturalWidth > 0) ready.add(src);
    return img.naturalWidth > 0;
  }, () => false);
}

/**
 * A suggestion's preview in the suggestion picker (M-01 §7). The 48 × 32 slot is there from the first
 * paint, a quiet tinted well with the glyph of the layer the suggestion changes, so the name beside it
 * never moves. The image is fetched for the file, run, version and scope, decoded off screen, then faded
 * in over the glyph in the same slot; a newer version keeps the old image until its own is ready, and a
 * response for a stamp that is no longer current is dropped. When no image can be made the glyph stays.
 * Directions compare in their shared frame.
 */
export function ProposalThumbnail({ label, run }: { label: string; run: RunState }) {
  const id = run.info.runId;
  const file = activeSession()?.fileId;
  const version = useDoc((s) => s.version);
  const fonts = useFontRevision();
  const direction = /^Direction ([AB])\n/.test(run.info.prompt);
  const frame = direction && run.info.scope.length === 1 ? run.info.scope[0] : undefined;
  const node = useMemo(() => run.preview?.nodeId ?? previewLayer(run.ops), [run.preview, run.ops]);
  const at = frame ?? node;
  const layer = useDoc((s) => (at ? s.doc?.get(at) : undefined));
  const screen = useDoc((s) => !!at && !!s.doc?.isScreen(at));
  const stamp = `${version}-${run.preview?.count ?? run.ops.length}-${node ?? ""}${fonts ? `-${fonts}` : ""}`;
  const src = file ? proposalThumbnailUrl(file, id, stamp, frame) : null;
  const [shown, setShown] = useState<string | null>(() => (src && ready.has(src) ? src : null));
  const initial = useRef(shown);
  const current = useRef("");
  const first = useRef(true);
  useEffect(() => {
    if (!src) return;
    current.current = src;
    if (ready.has(src)) {
      setShown(src);
      return;
    }
    // The first preview is asked for at once; later versions (people editing while it waits) settle first.
    const wait = first.current ? 0 : 250;
    first.current = false;
    const timer = setTimeout(() => {
      void decoded(src).then((ok) => {
        if (current.current !== src) return; // a newer version or another suggestion asked since
        setShown(ok ? src : null); // a failed preview leaves the glyph
      });
    }, wait);
    return () => clearTimeout(timer);
  }, [src]);
  return (
    <span className="rv-thumb" data-state={shown ? "ready" : "waiting"}>
      <span className="rv-thumb__glyph" aria-hidden="true">{layer ? layerIcon(layer, screen) : <IconLayers />}</span>
      {shown ? <img key={shown} className="rv-thumb__img" data-fade={shown === initial.current ? undefined : ""} alt={`${label}, suggested design`} src={shown} /> : null}
    </span>
  );
}
