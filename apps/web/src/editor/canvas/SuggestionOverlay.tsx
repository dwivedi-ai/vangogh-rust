import type { NodeId, RunState } from "@vangogh/engine";
import { addedRoots } from "@vangogh/engine";
import { memo, type ReactNode } from "react";
import { type Point, type SceneDoc, worldCorners } from "../doc/geometry";
import { useDoc } from "../doc/useFileSync";
import { topLevelOf } from "../layers/layerStatus";
import type { Review } from "../review/useReview";
import { useEditor } from "../store";

/*
 * AI presence on the canvas (docs/16 § Core ideas, docs/18 § Canvas overlay colors):
 * - a running run's scope: dashed --ui-scope outline + --ui-scope-subtle fill;
 * - what it is working on right now: --ui-accent-live outline with a soft pulse;
 * - the suggestion under review: changed = solid, added = dashed, removed = struck through
 *   (all --ui-scope); in the Before view only what exists before is outlined;
 * - layers hovered in the session view: --ui-accent-hover.
 */

const points = (pts: Point[]) => pts.map((p) => `${p.x},${p.y}`).join(" ");

function corners(doc: SceneDoc, id: NodeId) {
  const n = doc.get(id);
  if (!n || n.kind === "page" || n.kind === "document") return null;
  return worldCorners(doc, id);
}

function Quad({ doc, id, kind }: { doc: SceneDoc; id: NodeId; kind: string }) {
  const c = corners(doc, id);
  if (!c) return null;
  return <polygon className="cv-ai" data-kind={kind} points={points(c)} />;
}

function Struck({ doc, id }: { doc: SceneDoc; id: NodeId }) {
  const c = corners(doc, id);
  if (!c) return null;
  const [a, , b] = c;
  return (
    <g>
      <polygon className="cv-ai" data-kind="removed" points={points(c)} />
      <line className="cv-ai" data-kind="removed" x1={a.x} y1={a.y} x2={b.x} y2={b.y} />
    </g>
  );
}

/** The layers the latest tool call of a running run touched. */
function workingOn(run: RunState): NodeId[] {
  for (let i = run.events.length - 1; i >= 0; i--) {
    const e = run.events[i]!;
    if (e.kind === "tool" && e.changed.length) return e.changed;
  }
  return [];
}

/** Keep outlines in page space. Panning updates one transform even when
 * reviewing thousands of changes. .cv-ai uses non-scaling strokes. */
function OverlayCamera({ children }: { children: ReactNode }) {
  const { panX, panY, zoom } = useEditor((s) => s.viewport);
  return (
    <svg className="cv-overlay cv-ai-layer" aria-hidden="true">
      <g transform={`translate(${panX} ${panY}) scale(${zoom})`}>{children}</g>
    </svg>
  );
}

export const SuggestionOverlay = memo(function SuggestionOverlay({ review, running }: { review: Review | null; running: RunState[] }) {
  const view = useEditor((s) => s.reviewView);
  const highlight = useEditor((s) => s.aiHighlight);
  const page = useEditor((s) => s.pageId);
  // With decisions in their commit window, "before" is the document they make (useFileSync).
  const live = useDoc((s) => s.doc);
  useDoc((s) => s.version); // follow document changes
  if (!live || !page) return null;

  const preview = review?.preview ?? null;
  const after = preview && view === "after" ? preview.doc : live;
  const showGhost = !!preview && review!.run.info.status !== "applied";
  // Pages share one coordinate space: only this page's layers are outlined on it.
  const here = (doc: SceneDoc, ids: Iterable<NodeId>) => [...ids].filter((id) => topLevelOf(doc, page, id));
  const working = (r: RunState) => (preview && review?.run === r ? preview.doc : live);
  const hovered = (id: NodeId) => (preview?.doc.get(id) ? preview.doc : live);

  return (
    <OverlayCamera>
      {running.map((r) => (
        <g key={r.info.runId} data-run={r.info.runId}>
          {here(live, r.info.scope).map((id) => (
            <Quad key={`s${id}`} doc={live} id={id} kind="scope" />
          ))}
          {here(working(r), workingOn(r)).map((id) => (
            <Quad key={`w${id}`} doc={working(r)} id={id} kind="working" />
          ))}
        </g>
      ))}
      {showGhost ? (
        <g data-ghost={view}>
          {here(after, preview!.changed).map((id) => (
            <Quad key={`c${id}`} doc={after} id={id} kind="changed" />
          ))}
          {view === "after"
            ? here(preview!.doc, addedRoots(preview!)).map((id) => <Quad key={`a${id}`} doc={preview!.doc} id={id} kind="added" />)
            : null}
          {here(live, preview!.removed).map((id) => (
            <Struck key={`r${id}`} doc={live} id={id} />
          ))}
        </g>
      ) : null}
      {highlight.filter((id) => topLevelOf(hovered(id), page, id)).map((id) => (
        <Quad key={`h${id}`} doc={hovered(id)} id={id} kind="highlight" />
      ))}
    </OverlayCamera>
  );
});
