import { Button, EmptyState, PanelHeader, ScrollArea, Skeleton, Tooltip } from "@vangogh/ui";
import { IconCheck, IconComment, IconCompanion } from "@vangogh/ui/icons";
import { RuntimePicker } from "../../components/ModelSelect";
import { providerKey } from "../../state/app";
import { useParams } from "../../navigation";
import { useComments, errorMessage } from "../../api/queries";
import type { CommentThread } from "../../api/types";
import { plural } from "../../lib/text";
import { relativeTime } from "../../lib/time";
import { useCallback, useState } from "react";
import { CODE_SCOPE, fixAllComments, revealThread, useCodebase } from "./threads";
import type { ActivitySnapshot } from "../doc/session";
import { useActivity, useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";

function Row({ t }: { t: CommentThread }) {
  const openId = useEditor((s) => s.openThread);
  const layer = useDoc((s) => (t.anchor.nodeId ? s.doc?.get(t.anchor.nodeId)?.name : undefined));
  const page = useDoc((s) => s.doc?.get(t.anchor.pageId)?.name);
  const first = t.comments[0];
  const last = t.comments.at(-1);
  const replies = t.comments.length - 1;
  return (
    <button type="button" className="cmt-row" data-active={t.id === openId || undefined} data-resolved={t.resolved || undefined} onClick={() => revealThread(t)}>
      <span className="cmt-row__head">
        <b>{first?.author.kind === "ai" ? "vanGogh AI" : (first?.author.kind === "user" ? first.author.name : "You")}</b>
        <span className="u-muted">{relativeTime(t.updatedAt)}</span>
        {t.resolved ? (
          <Tooltip content="Resolved">
            <IconCheck className="cmt-row__resolved" aria-label="Resolved" />
          </Tooltip>
        ) : null}
      </span>
      <span className="cmt-row__body">{first?.body}</span>
      <span className="cmt-row__meta u-truncate">
        {last?.author.kind === "ai" ? <IconCompanion /> : null}
        {replies ? plural(replies, "reply", "replies") : "No replies"} · {layer ?? page ?? "Page"}
        {t.anchor.live ? <span title={`In the live app at ${t.anchor.live.path}`}> · live: {t.anchor.live.label}</span> : null}
      </span>
    </button>
  );
}

/**
 * Interact: in a file opened from a codebase, the AI can work through every open comment in the
 * code (one run; it replies in each thread). Hidden elsewhere, and busy while it works.
 */
function FixAll({ fileId, open }: { fileId: string; open: CommentThread[] }) {
  const key = useEditor((s) => providerKey(s.activeSessionId, fileId));
  const fromCode = !!useCodebase(fileId)?.editable;
  const [starting, setStarting] = useState(false);
  const sessions = open.map((t) => t.sessionId).filter(Boolean).join(",");
  const working = useActivity(
    useCallback(
      (s: ActivitySnapshot) => {
        const ids = new Set(sessions.split(","));
        for (const r of s.runs.values()) if (r.info.status === "running" && r.info.sessionId && ids.has(r.info.sessionId)) return true;
        return false;
      },
      [sessions],
    ),
  );
  if (!fromCode || !open.length) return null;
  return (
    <div className="cmt-fix">
      <div className="sess-head__controls"><RuntimePicker sessionKey={key} /></div>
      <Button
        variant="secondary"
        size="sm"
        icon={<IconCompanion />}
        loading={starting || working}
        disabled={starting || working}
        onClick={async () => {
          setStarting(true);
          await fixAllComments(fileId);
          setStarting(false);
        }}
      >
        {working ? "The AI is working…" : open.length === 1 ? "Run AI on the comment" : `Run AI on all ${open.length} comments`}
      </Button>
      <p className="u-muted">{CODE_SCOPE}</p>
    </div>
  );
}

/** The right panel in Comment mode: every thread on the file (docs/15 § 3b). */
export function CommentsPanel() {
  const fileId = useParams("fileId");
  const comments = useComments(fileId);
  const showResolved = useEditor((s) => s.showResolved);
  const setShowResolved = useEditor((s) => s.setShowResolved);
  const all = comments.data ?? [];
  const list = all.filter((t) => showResolved || !t.resolved).sort((a, b) => b.updatedAt.localeCompare(a.updatedAt));
  const resolvedCount = all.filter((t) => t.resolved).length;
  return (
    <aside className="right-panel" aria-label="Comments">
      <PanelHeader
        title="Comments"
        actions={
          <button type="button" className="cmt-filter" aria-pressed={showResolved} onClick={() => setShowResolved(!showResolved)} disabled={!resolvedCount && !showResolved}>
            {showResolved ? "Hide resolved" : `Show resolved${resolvedCount ? ` (${resolvedCount})` : ""}`}
          </button>
        }
      />
      <FixAll fileId={fileId} open={all.filter((t) => !t.resolved)} />
      <ScrollArea className="right-panel__scroll">
        {comments.isPending ? (
          <div className="cmt-list">
            {[0, 1].map((i) => (
              <div key={i} className="cmt-row" aria-hidden="true">
                <Skeleton width="40%" height="var(--ui-size-10)" />
                <Skeleton width="90%" height="var(--ui-size-10)" />
              </div>
            ))}
          </div>
        ) : comments.isError ? (
          <p className="list-note" role="alert">Couldn't load comments: {errorMessage(comments.error)}</p>
        ) : list.length ? (
          <div className="cmt-list" role="list">
            {list.map((t) => (
              <Row key={t.id} t={t} />
            ))}
          </div>
        ) : (
          <EmptyState
            icon={<IconComment />}
            title={all.length ? "No open comments" : "No comments yet"}
            description="Click the canvas to leave a comment. Mention @ai to ask for help."
          />
        )}
      </ScrollArea>
    </aside>
  );
}
