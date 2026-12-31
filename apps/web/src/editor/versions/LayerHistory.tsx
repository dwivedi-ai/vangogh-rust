import type { NodeId } from "@vangogh/engine";
import { Skeleton } from "@vangogh/ui";
import { IconCompanion, IconRedo, IconUndo, IconUser } from "@vangogh/ui/icons";
import { useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import type { LayerHistoryEntry } from "../../api";
import { errorMessage, refetchHistoryAfterEdits, useLayerHistory, useProfile } from "../../api/queries";
import { relativeTime } from "../../lib/time";
import { activeSession, useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";

/*
 * A layer's history (TODO P2.6.2), in the Inspect tab: every change to it — by you, by an AI run
 * (with its prompt; click to open the session) or by undo/redo — newest first, with what changed.
 * Read from the server's per-file history journal, which outlives snapshots and restarts.
 */

const CHANGE_LABEL: Record<string, string> = {
  created: "Created",
  deleted: "Deleted",
  moved: "Moved",
  transform: "Position",
  size: "Size",
  fills: "Fill",
  strokes: "Stroke",
  strokeWeight: "Stroke weight",
  opacity: "Opacity",
  blendMode: "Blend",
  cornerRadius: "Radius",
  name: "Name",
  visible: "Visibility",
  locked: "Lock",
  text: "Text",
  clipsContent: "Clip",
  screen: "Device",
  line: "Line ends",
  polygon: "Shape",
  exports: "Export",
  page: "Background",
};

const changeLabel = (c: string) => CHANGE_LABEL[c] ?? c;

function Entry({ e, me }: { e: LayerHistoryEntry; me: string }) {
  const ai = e.actor.type === "agent";
  const who = ai ? "AI" : e.actor.type === "user" ? me : "vanGogh";
  const icon = e.origin === "undo" ? <IconUndo /> : e.origin === "redo" ? <IconRedo /> : ai ? <IconCompanion /> : <IconUser />;
  const sessionId = e.run?.sessionId ?? null;
  const body = (
    <>
      <span className="lh__icon" data-ai={ai || undefined}>
        {icon}
      </span>
      <span className="lh__text">
        <span className="lh__title u-truncate">{e.label}</span>
        {ai && e.run?.prompt ? <span className="lh__prompt u-truncate">“{e.run.prompt}”</span> : null}
        <span className="lh__meta">
          {who} · <time dateTime={e.at} title={new Date(e.at).toLocaleString()}>{relativeTime(e.at)}</time>
          {e.changes.length ? ` · ${e.changes.map(changeLabel).join(", ")}` : ""}
        </span>
      </span>
    </>
  );
  return (
    <li>
      {sessionId ? (
        <button type="button" className="lh__row" title="Open the session this change came from" onClick={() => useEditor.getState().openSession(sessionId)}>
          {body}
        </button>
      ) : (
        <div className="lh__row">{body}</div>
      )}
    </li>
  );
}

export function LayerHistory({ id }: { id: NodeId }) {
  const fileId = activeSession()?.fileId ?? null;
  const qc = useQueryClient();
  useEffect(() => {
    const session = activeSession();
    return session && fileId ? refetchHistoryAfterEdits(qc, session, fileId) : undefined;
  }, [qc, fileId]);
  const hasChildren = useDoc((s) => (s.doc?.children(id).length ?? 0) > 0);
  const [deep, setDeep] = useState(false);
  const profile = useProfile();
  const q = useLayerHistory(fileId ?? "", fileId ? id : null, deep && hasChildren);
  const me = profile.data?.name?.trim() || "You";
  return (
    <section className="lh" aria-label="History">
      <div className="lh__head">
        <span className="inspect__label">History</span>
        {hasChildren ? (
          <label className="lh__deep">
            <input type="checkbox" checked={deep} onChange={(e) => setDeep(e.target.checked)} />
            Include layers inside
          </label>
        ) : null}
      </div>
      {q.isPending ? (
        <div className="lh__loading" aria-busy="true">
          <Skeleton width="70%" height="var(--ui-size-10)" />
          <Skeleton width="45%" height="var(--ui-size-8)" />
        </div>
      ) : q.isError ? (
        <p className="list-note">{errorMessage(q.error)}</p>
      ) : q.data.entries.length ? (
        <ol className="lh__list">
          {q.data.entries.map((e) => (
            <Entry key={e.txId} e={e} me={me} />
          ))}
        </ol>
      ) : (
        <p className="list-note">No changes recorded yet. Edits made from now on show up here, with who made them.</p>
      )}
    </section>
  );
}
