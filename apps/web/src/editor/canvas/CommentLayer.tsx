import { RuntimePicker } from "../../components/ModelSelect";
import { providerKey } from "../../state/app";
import type { RunState } from "@vangogh/engine";
import { Badge, IconButton, Menu, MenuContent, MenuItem, MenuTrigger, Spinner, Tooltip } from "@vangogh/ui";
import { IconCheck, IconClose, IconCompanion, IconMore, IconPlayScreen, IconReset, IconReturn, IconThread, IconTrash } from "@vangogh/ui/icons";
import { Fragment, useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { useComments, useProfile } from "../../api/queries";
import type { CommentAuthor, CommentLiveTarget, CommentThread } from "../../api/types";
import { relativeTime } from "../../lib/time";
import { plural } from "../../lib/text";
import { RunActions } from "../ai/AiControls";
import { CODE_SCOPE, askAiOnThread, createThread, deleteReply, deleteThread, mentionsAi, pinPosition, replyThread, setResolved, undoCodeFor, useCodeChanges } from "../comments/threads";
import { worldBounds, worldToScreen, type Point } from "../doc/geometry";
import { LIVE_VIEWPORT_H, useLive } from "../lens/live";
import type { ActivitySnapshot } from "../doc/session";
import { useActivity, useDoc } from "../doc/useFileSync";
import { useReview } from "../review/useReview";
import { useReviewConflicts } from "../review/conflicts";
import { useEditor } from "../store";

/*
 * Comment pins and threads on the canvas (Comment tool, C). Pins are drawn in screen space at
 * their anchor (bottom-left corner on the point) and follow their layer. Colors: docs/18
 * (panel pin, unresolved = accent ring, AI = scope).
 */

const PIN = 28;
const POPOVER_W = 320;

/** Body text with `@ai` highlighted and `code` (file names in the AI's replies) in mono. */
function Body({ text }: { text: string }) {
  const parts = text.split(/(@ai\b|`[^`\n]+`)/gi);
  return (
    <p className="cmt-body">
      {parts.map((p, i) =>
        p.toLowerCase() === "@ai" ? (
          <span key={i} className="cmt-mention">{p}</span>
        ) : p.length > 2 && p.startsWith("`") && p.endsWith("`") ? (
          <code key={i} className="cmt-code-name">{p.slice(1, -1)}</code>
        ) : (
          <Fragment key={i}>{p}</Fragment>
        ),
      )}
    </p>
  );
}

/** A code run's changes for this thread (Interact): keep them (resolve), or undo them exactly. */
function CodeCard({ fileId, threadId, runId }: { fileId: string; threadId: string; runId: string }) {
  const changes = useCodeChanges(fileId, runId);
  const [busy, setBusy] = useState(false);
  const mine = changes?.changes.filter((c) => c.thread === threadId) ?? [];
  if (!changes || !mine.length) return null;
  const undone = changes.undone.includes(threadId);
  return (
    <div className="cmt-run" data-status={undone ? "undone" : "code"}>
      <div className="cmt-run__head">
        <span>{undone ? "Recorded Lens edits undone" : `${plural(mine.length, "file")} changed in the code`}</span>
        {undone ? null : <Badge tone="success">Live</Badge>}
      </div>
      {undone ? null : (
        <div className="cmt-run__actions">
          <span className="u-muted">Check it in the live app</span>
          <span className="run-card__sp" />
          <button
            type="button"
            className="run-card__link"
            disabled={busy}
            title="Undo recorded Lens edits for this comment only"
            onClick={async () => {
              setBusy(true);
              await undoCodeFor(fileId, threadId, runId);
              setBusy(false);
            }}
          >
            {busy ? "Undoing…" : "Undo"}
          </button>
        </div>
      )}
    </div>
  );
}

function Avatar({ author }: { author?: CommentAuthor }) {
  const ai = author?.kind === "ai";
  return (
    <span className="cmt-avatar" data-ai={ai || undefined} aria-hidden="true">
      {ai ? <IconCompanion /> : (author?.name ?? "You").slice(0, 1).toUpperCase()}
    </span>
  );
}

/** The AI reply's run: review its suggestion right in the thread. */
function RunCard({ runId }: { runId: string }) {
  const run = useActivity(useCallback((s: ActivitySnapshot) => s.runs.get(runId) ?? null, [runId]));
  const review = useReview();
  const after = useEditor((s) => s.reviewView === "after");
  const check = useReviewConflicts(review?.run.info.runId === runId ? review.run : null);
  const setReviewRun = useEditor((s) => s.setReviewRun);
  if (!run) return null;
  const status = run.info.status;
  const isReview = review?.run.info.runId === runId;
  const count = isReview ? (review.preview?.count ?? 0) : 0;
  if (status === "awaitingReview") {
    return (
      <div className="cmt-run" data-status="review">
        <div className="cmt-run__head">
          <span>{isReview && count ? `${plural(count, "change")} suggested` : "Suggestion ready"}</span>
          <Badge tone="warning">Review</Badge>
        </div>
        <div className="cmt-run__actions">
          {isReview && review.preview && after ? (
            <span className="run-card__shown">On canvas</span>
          ) : (
            <button type="button" className="run-card__link" onClick={() => setReviewRun(runId)}>
              Show on canvas
            </button>
          )}
          <span className="run-card__sp" />
          <RunActions run={run} changes={count || undefined} check={check} />
        </div>
      </div>
    );
  }
  if (status === "applied") return <div className="cmt-run__outcome" data-tone="success"><IconCheck /> Applied</div>;
  if (status === "rejected") return <div className="cmt-run__outcome"><IconClose /> Rejected</div>;
  if (status === "cancelled") return <div className="cmt-run__outcome"><IconClose /> Stopped</div>;
  return null;
}

/** Live run for this thread that is still working, if any. */
function useWorking(thread: CommentThread): RunState | null {
  const sid = thread.sessionId ?? null;
  return useActivity(
    useCallback((s: ActivitySnapshot) => {
      if (!sid) return null;
      for (const r of s.runs.values()) if (r.info.sessionId === sid && r.info.status === "running") return r;
      return null;
    }, [sid]),
  );
}

function ReplyBox({ placeholder, onSend, live, footer, sessionId }: {
  placeholder: string; onSend: (text: string) => Promise<boolean>; live: boolean; footer?: ReactNode; sessionId?: string | null;
}) {
  const key = useEditor((s) => providerKey(sessionId ?? s.activeSessionId, s.fileId));
  const [text, setText] = useState("");
  const mention = mentionsAi(text);
  const [sending, setSending] = useState(false);
  const ref = useRef<HTMLTextAreaElement>(null);
  useEffect(() => {
    const frame = requestAnimationFrame(() => ref.current?.focus());
    return () => cancelAnimationFrame(frame);
  }, []);
  const send = async () => {
    if (!text.trim() || sending) return;
    setSending(true);
    const ok = await onSend(text.trim());
    setSending(false);
    if (ok) setText("");
  };
  const onKey = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    e.stopPropagation();
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      void send();
    }
    if (e.key === "Escape") {
      e.preventDefault();
      if (text) setText("");
      else useEditor.getState().setOpenThread(null);
    }
  };
  return (
    <div className="cmt-reply">
      <textarea ref={ref} rows={1} value={text} placeholder={placeholder} aria-label={placeholder} onChange={(e) => setText(e.target.value)} onKeyDown={onKey} disabled={sending} />
      {(mention || footer) && <>
        <div className="sess-head__controls"><RuntimePicker sessionKey={key} /></div>
        {live && <span className="u-muted">{CODE_SCOPE}</span>}
      </>}
      <div className="cmt-reply__bar">
        {footer}
        <span className="cmt-reply__hint">{mention ? "The AI will work on this" : null}</span>
        <button type="button" className="cmt-reply__send" aria-label="Send" disabled={!text.trim() || sending} onClick={() => void send()}>
          {sending ? <Spinner label="Sending" /> : <IconReturn />}
        </button>
      </div>
    </div>
  );
}

/** Where a live comment was left (the element and the app's page), with a way back to it. */
function LiveContext({ target, fileId, screenId }: { target: CommentLiveTarget; fileId: string; screenId: string | null }) {
  const showing = useLive((s) => s.screenId === screenId && s.app?.status === "ready");
  return (
    <div className="cmt-live">
      <IconPlayScreen aria-hidden />
      <span className="u-truncate" title={`${target.label} · ${target.path}`}>
        {target.label} <span className="u-muted">· {target.path}</span>
      </span>
      {!showing && screenId ? (
        <button type="button" className="cmt-live__open" onClick={() => useLive.getState().enter(fileId, screenId, target.path)}>
          Show live
        </button>
      ) : null}
    </div>
  );
}

function usePopover(anchor: Point, root: HTMLElement | null) {
  const ref = useRef<HTMLDivElement>(null);
  const [height, setHeight] = useState(0);
  useLayoutEffect(() => {
    const pop = ref.current!;
    const measure = () => setHeight(pop.offsetHeight);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(pop);
    return () => observer.disconnect();
  }, []);
  const w = root?.clientWidth ?? 9999;
  const h = root?.clientHeight ?? 9999;
  let left = anchor.x + PIN + 8;
  if (left + POPOVER_W > w - 8) left = Math.max(8, anchor.x - POPOVER_W - 8);
  const top = Math.max(8, Math.min(anchor.y - PIN, h - height - 8));
  return { ref, style: { transform: `translate(${left}px, ${top}px)`, maxWidth: "calc(100% - 16px)" } };
}

function ThreadPopover({ thread, fileId, at, rootRef }: { thread: CommentThread; fileId: string; at: Point; rootRef: RefObject<HTMLElement | null> }) {
  const layerName = useDoc((s) => (thread.anchor.nodeId ? s.doc?.get(thread.anchor.nodeId)?.name : undefined));
  const working = useWorking(thread);
  const { setOpenThread, openSession } = useEditor.getState();
  const pop = usePopover(at, rootRef.current);
  const listRef = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (listRef.current) listRef.current.scrollTop = listRef.current.scrollHeight;
  }, [thread.comments.length, working]);

  return (
    <div {...pop} className="cmt-pop" data-overlay role="dialog" aria-label="Comment thread" onPointerDown={(e) => e.stopPropagation()}>
      <div className="cmt-pop__head">
        <span className="cmt-pop__title u-truncate">
          Comment{thread.anchor.live ? <span className="u-muted"> in the live app</span> : layerName ? <span className="u-muted"> on {layerName}</span> : thread.anchor.nodeId ? <span className="u-muted"> (layer deleted)</span> : null}
        </span>
        <IconButton
          label={thread.resolved ? "Reopen" : "Resolve"}
          icon={thread.resolved ? <IconReset /> : <IconCheck />}
          size="sm"
          onClick={() => void setResolved(fileId, thread.id, !thread.resolved)}
        />
        <Menu>
          <MenuTrigger asChild>
            <IconButton label="Thread actions" icon={<IconMore />} size="sm" tooltip={false} />
          </MenuTrigger>
          <MenuContent align="end">
            {thread.sessionId ? <MenuItem icon={<IconThread />} onSelect={() => openSession(thread.sessionId!)}>Open AI session</MenuItem> : null}
            <MenuItem icon={<IconTrash />} tone="danger" onSelect={() => void deleteThread(fileId, thread.id)}>Delete thread</MenuItem>
          </MenuContent>
        </Menu>
        <IconButton label="Close" icon={<IconClose />} size="sm" onClick={() => setOpenThread(null)} />
      </div>
      {thread.anchor.live ? <LiveContext target={thread.anchor.live} fileId={fileId} screenId={thread.anchor.nodeId ?? null} /> : null}
      <div className="cmt-pop__list" ref={listRef}>
        {thread.comments.map((c, i) => (
          <div key={c.id} className="cmt-item" data-ai={c.author.kind === "ai" || undefined}>
            <Avatar author={c.author} />
            <div className="cmt-item__main">
              <div className="cmt-item__meta">
                <b>{c.author.kind === "ai" ? "vanGogh AI" : c.author.name}</b>
                <span className="u-muted">{relativeTime(c.createdAt)}</span>
                {i > 0 && c.author.kind === "user" ? (
                  <button type="button" className="cmt-item__del" aria-label="Delete reply" onClick={() => void deleteReply(fileId, thread.id, c.id)}>
                    <IconTrash />
                  </button>
                ) : null}
              </div>
              <Body text={c.body} />
              {c.runId ? <RunCard runId={c.runId} /> : null}
              {/* The undo log is published after the run's final reply. */}
              {c.runId && working?.info.runId !== c.runId && c.author.kind === "ai" ? <CodeCard fileId={fileId} threadId={thread.id} runId={c.runId} /> : null}
            </div>
          </div>
        ))}
        {working ? (
          <div className="cmt-item" data-ai>
            <Avatar author={{ kind: "ai" }} />
            <div className="cmt-item__main">
              <div className="cmt-item__meta">
                <b>vanGogh AI</b>
              </div>
              <div className="cmt-working">
                <Spinner label="Working" /> Working on it…
                <span className="run-card__sp" />
                <RunActions run={working} />
              </div>
            </div>
          </div>
        ) : null}
      </div>
      <ReplyBox
        key={thread.id}
        placeholder="Reply… (@ai to ask AI)"
        live={!!thread.anchor.live}
        sessionId={thread.sessionId}
        onSend={(text) => replyThread(fileId, thread.id, text, thread.sessionId)}
        footer={
          <Tooltip content={thread.anchor.live ? "Ask AI to address this comment" : "Ask AI for a suggestion"}>
            <button type="button" className="cmt-ask" disabled={!!working} onClick={() => void askAiOnThread(fileId, thread.id, thread.sessionId)}>
              <IconCompanion /> Ask AI
            </button>
          </Tooltip>
        }
      />
    </div>
  );
}

function DraftComposer({ fileId, at, rootRef }: { fileId: string; at: Point; rootRef: RefObject<HTMLElement | null> }) {
  const anchor = useEditor((s) => s.draftPin)!;
  const name = useProfile().data?.name ?? "You";
  const { setDraftPin, setOpenThread } = useEditor.getState();
  const layerName = useDoc((s) => (anchor.nodeId ? s.doc?.get(anchor.nodeId)?.name : undefined));
  const pop = usePopover(at, rootRef.current);
  return (
    <>
      <span className="cmt-pin" data-state="draft" aria-hidden="true" style={{ transform: `translate(${at.x}px, ${at.y - PIN}px)` }}>
        <Avatar author={{ kind: "user", name }} />
      </span>
      <div {...pop} className="cmt-pop cmt-pop--draft" data-overlay role="dialog" aria-label="New comment" onPointerDown={(e) => e.stopPropagation()}>
        <div className="cmt-pop__head">
          <span className="cmt-pop__title u-truncate">New comment{anchor.live ? <span className="u-muted"> on {anchor.live.label}</span> : layerName ? <span className="u-muted"> on {layerName}</span> : null}</span>
          <IconButton label="Cancel" icon={<IconClose />} size="sm" onClick={() => setDraftPin(null)} />
        </div>
        {anchor.live ? <p className="cmt-live cmt-live--draft u-muted u-truncate">In the live app at {anchor.live.path}</p> : null}
        <ReplyBox
          placeholder="Add a comment… (@ai to ask AI)"
          live={!!anchor.live}
          onSend={async (text) => {
            const t = await createThread(fileId, anchor, text);
            if (t) setOpenThread(t.id);
            return !!t;
          }}
        />
      </div>
    </>
  );
}

/** Pins, the open thread and the new-comment composer, in screen space over the canvas. */
export function CommentLayer({ fileId, rootRef }: { fileId: string; rootRef: RefObject<HTMLElement | null> }) {
  const comments = useComments(fileId);
  const viewport = useEditor((s) => s.viewport);
  const pageId = useEditor((s) => s.pageId);
  const openId = useEditor((s) => s.openThread);
  const draft = useEditor((s) => s.draftPin);
  const showResolved = useEditor((s) => s.showResolved);
  const doc = useDoc((s) => s.doc);
  useDoc((s) => s.version); // pins follow their layers
  const setOpenThread = useEditor((s) => s.setOpenThread);
  const liveScreen = useLive((s) => (s.app?.status === "ready" ? s.screenId : null));
  const livePins = useLive((s) => s.livePins);
  const threads = (comments.data ?? []).filter((t) => t.anchor.pageId === pageId && (showResolved || !t.resolved || t.id === openId));
  const fallback = (t: CommentThread) => worldToScreen(viewport, pinPosition(doc, t.anchor));
  /** Where its pin is drawn; null: its element isn't shown in the live app's current state. */
  const screenOf = (t: CommentThread): Point | null => {
    const a = t.anchor;
    if (!a.live || !a.nodeId || a.nodeId !== liveScreen || !doc?.get(a.nodeId)) return fallback(t);
    const p = livePins[t.id];
    const b = worldBounds(doc, a.nodeId);
    if (!p || p.x < 0 || p.y < 0 || p.x > b.w || p.y > Math.min(b.h, LIVE_VIEWPORT_H)) return null;
    return worldToScreen(viewport, { x: b.x + p.x, y: b.y + p.y });
  };
  const open = threads.find((t) => t.id === openId);

  return (
    <>
      {threads.map((t) => {
        const at = screenOf(t);
        if (!at) return null;
        const last = t.comments.at(-1);
        const first = t.comments[0];
        return (
          <button
            key={t.id}
            type="button"
            className="cmt-pin"
            data-overlay
            data-state={t.resolved ? "resolved" : "open"}
            data-active={t.id === openId || undefined}
            data-ai={last?.author.kind === "ai" || undefined}
            style={{ transform: `translate(${at.x}px, ${at.y - PIN}px)` }}
            aria-label={`Comment: ${first?.body.slice(0, 80) ?? ""}${t.comments.length > 1 ? ` (${plural(t.comments.length - 1, "reply", "replies")})` : ""}`}
            onPointerDown={(e) => e.stopPropagation()}
            onClick={() => setOpenThread(t.id === openId ? null : t.id)}
          >
            <Avatar author={last?.author} />
            {t.comments.length > 1 ? <span className="cmt-pin__count u-num">{t.comments.length}</span> : null}
          </button>
        );
      })}
      {open ? <ThreadPopover thread={open} fileId={fileId} at={screenOf(open) ?? fallback(open)} rootRef={rootRef} /> : null}
      {draft && draft.pageId === pageId ? <DraftComposer fileId={fileId} at={worldToScreen(viewport, pinPosition(doc, draft))} rootRef={rootRef} /> : null}
    </>
  );
}
