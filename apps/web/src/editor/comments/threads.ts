import type { NodeId } from "@vangogh/engine";
import { toast } from "@vangogh/ui";
import { useQuery } from "@tanstack/react-query";
import { useEffect } from "react";
import { api, type CommentAnchor, type CommentThread, type ThreadResponse } from "../../api";
import { queryClient } from "../../api/client";
import { confirmAction } from "../../components/ConfirmDialog";
import { errorMessage, invalidateComments, keys } from "../../api/queries";
import { routeForSend } from "../ai/route";
import { refreshSessions } from "../ai/runs";
import { worldBounds, type Point, type SceneDoc } from "../doc/geometry";
import type { FileSession } from "../doc/session";
import { hitTest } from "../doc/selection";
import { canvasSize, openHeight } from "../canvas/viewport";
import { docSnapshot } from "../doc/useFileSync";
import { useEditor } from "../store";

/*
 * Comments v0 (TODO P1.9, docs/16 § 1): pins on layers (they follow them) or on the page,
 * threads, resolve, and `@ai` — which starts a run in the thread's session; the AI replies in
 * the thread with a suggestion card.
 */

/** Pin a comment at page point `p`: to the deepest layer there (offset from its corner), else the page. */
export function anchorAt(doc: SceneDoc, pageId: NodeId, p: Point, path: readonly NodeId[] | null): CommentAnchor {
  const nodeId = path?.length ? path[path.length - 1]! : null;
  if (nodeId && doc.get(nodeId)) {
    const b = worldBounds(doc, nodeId);
    return { pageId, nodeId, offset: { x: p.x - b.x, y: p.y - b.y }, point: { x: p.x, y: p.y } };
  }
  return { pageId, nodeId: null, offset: null, point: { x: p.x, y: p.y } };
}

/** Where a pin is now (page space): it follows its layer; orphaned pins stay where they were. */
export function pinPosition(doc: SceneDoc | null, a: CommentAnchor): Point {
  if (doc && a.nodeId && a.offset && doc.get(a.nodeId)) {
    const b = worldBounds(doc, a.nodeId);
    return { x: b.x + a.offset.x, y: b.y + a.offset.y };
  }
  return a.point;
}

/** Center the canvas on a thread's pin — where it is now: a pin on a layer moves with it — and open the thread. */
export function revealThread(t: CommentThread, doc: SceneDoc | null = docSnapshot().doc): void {
  const st = useEditor.getState();
  if (st.pageId !== t.anchor.pageId) st.setPage(t.anchor.pageId);
  const p = pinPosition(doc, t.anchor);
  const z = st.viewport.zoom;
  st.setViewport({ panX: canvasSize.width / 2 - p.x * z, panY: openHeight() / 2 - p.y * z });
  st.setOpenThread(t.id);
}

export const CODE_SCOPE = "For local apps, AI edits source files directly. Undo covers recorded Lens edits only. Native tools use the agent’s permissions.";

/** "@ai" as a word (mirrors the server's rule). */
export function mentionsAi(body: string): boolean {
  return body.split(/[^\p{L}\p{N}@_-]+/u).some((w) => w.toLowerCase() === "@ai");
}

function updateCache(fileId: string, thread: CommentThread) {
  queryClient.setQueryData<CommentThread[]>(keys.comments(fileId), (list) => {
    const rest = (list ?? []).filter((t) => t.id !== thread.id);
    return [...rest, thread].sort((a, b) => a.createdAt.localeCompare(b.createdAt));
  });
}

function afterWrite(fileId: string, res: ThreadResponse) {
  const { ai, ...thread } = res;
  updateCache(fileId, thread);
  if (ai && useEditor.getState().fileId === fileId) {
    useEditor.getState().setReviewRun(ai.runId);
    refreshSessions(ai.sessionId);
  }
  invalidateComments(queryClient, fileId);
}

// Omitting runtime invokes a legacy server default. Only an explicit null
// can save a mention without dispatching it when the selected agent is down.
async function mentionRoute(fileId: string, body: string, sessionId?: string | null) {
  if (!mentionsAi(body)) return;
  try {
    return (await routeForSend(fileId, sessionId ?? undefined)).request;
  } catch (err) {
    const post = await confirmAction({
      title: "Post without asking the agent?",
      description: errorMessage(err),
      confirmLabel: "Post comment only",
      tone: "primary",
    });
    return post ? null : false;
  }
}

export async function createThread(fileId: string, anchor: CommentAnchor, body: string): Promise<CommentThread | null> {
  try {
    const runtime = await mentionRoute(fileId, body);
    if (runtime === false) return null;
    const res = await api.createComment(fileId, { anchor, body, runtime });
    afterWrite(fileId, res);
    return res;
  } catch (err) {
    toast({ tone: "danger", title: "Couldn't post the comment", description: errorMessage(err) });
    return null;
  }
}

export async function replyThread(fileId: string, threadId: string, body: string, sessionId?: string | null): Promise<boolean> {
  try {
    const runtime = await mentionRoute(fileId, body, sessionId);
    if (runtime === false) return false;
    afterWrite(fileId, await api.replyComment(fileId, threadId, body, runtime));
    return true;
  } catch (err) {
    toast({ tone: "danger", title: "Couldn't post the reply", description: errorMessage(err) });
    return false;
  }
}

export async function askAiOnThread(fileId: string, threadId: string, sessionId?: string | null): Promise<boolean> {
  try {
    const { request } = await routeForSend(fileId, sessionId ?? undefined);
    afterWrite(fileId, await api.askAiOnThread(fileId, threadId, request));
    return true;
  } catch (err) {
    toast({ tone: "warning", title: "Couldn't ask the AI", description: errorMessage(err) });
    return false;
  }
}

/**
 * Interact: the AI works through the file's open comments in the codebase's code (one run; it
 * replies in each thread as it goes). Returns whether it started.
 */
export async function fixAllComments(fileId: string, threadIds?: string[]): Promise<boolean> {
  try {
    const { request } = await routeForSend(fileId);
    const r = await api.fixComments(fileId, threadIds, request);
    refreshSessions(r.sessionId);
    invalidateComments(queryClient, fileId);
    toast({ title: r.threads === 1 ? "The AI is working on the comment" : `The AI is working on ${r.threads} comments`, description: "It changes the code and replies in each thread. The live app updates as it saves." });
    return true;
  } catch (err) {
    toast({ tone: "warning", title: "Couldn't start the AI", description: errorMessage(err) });
    return false;
  }
}

/** The codebase a file was opened from (null: none, or not known yet). */
export function useCodebase(fileId: string) {
  return useQuery(
    { queryKey: keys.codebase(fileId), queryFn: () => api.fileCodebase(fileId).catch(() => null), enabled: !!fileId, staleTime: Infinity },
    queryClient,
  ).data ?? null;
}

/** What a code run changed (null: it changed no code, or isn't a code run). */
export function useCodeChanges(fileId: string, runId: string | null | undefined) {
  return useQuery(
    {
      queryKey: keys.codeRun(fileId, runId ?? ""),
      queryFn: () => api.codeRunChanges(fileId, runId!).catch(() => null),
      enabled: !!runId,
      staleTime: 10_000,
    },
    queryClient,
  ).data ?? null;
}

/** Put back what a code run changed for one comment. */
export async function undoCodeFor(fileId: string, threadId: string, runId: string): Promise<void> {
  try {
    const r = await api.undoThreadCode(fileId, threadId, runId);
    void queryClient.invalidateQueries({ queryKey: keys.codeRun(fileId, runId) });
    invalidateComments(queryClient, fileId);
    if (r.conflicts.length) toast({ tone: "warning", title: "Some files changed since", description: `Left as they are: ${r.conflicts.join(", ")}` });
  } catch (err) {
    toast({ tone: "danger", title: "Couldn't undo", description: errorMessage(err) });
  }
}

export async function setResolved(fileId: string, threadId: string, resolved: boolean): Promise<void> {
  const prev = queryClient.getQueryData<CommentThread[]>(keys.comments(fileId));
  queryClient.setQueryData<CommentThread[]>(keys.comments(fileId), (l) => l?.map((t) => (t.id === threadId ? { ...t, resolved } : t)));
  try {
    updateCache(fileId, await api.updateThread(fileId, threadId, { resolved }));
    if (resolved) {
      if (useEditor.getState().openThread === threadId) useEditor.getState().setOpenThread(null);
      toast({ tone: "success", title: "Comment resolved", action: { label: "Undo", onClick: () => void setResolved(fileId, threadId, false) } });
    }
  } catch (err) {
    queryClient.setQueryData(keys.comments(fileId), prev);
    toast({ tone: "danger", title: "Couldn't update the comment", description: errorMessage(err) });
  }
}

export async function deleteThread(fileId: string, threadId: string): Promise<void> {
  const prev = queryClient.getQueryData<CommentThread[]>(keys.comments(fileId));
  queryClient.setQueryData<CommentThread[]>(keys.comments(fileId), (l) => l?.filter((t) => t.id !== threadId));
  if (useEditor.getState().openThread === threadId) useEditor.getState().setOpenThread(null);
  try {
    await api.deleteThread(fileId, threadId);
  } catch (err) {
    queryClient.setQueryData(keys.comments(fileId), prev);
    toast({ tone: "danger", title: "Couldn't delete the comment", description: errorMessage(err) });
  }
}

export async function deleteReply(fileId: string, threadId: string, commentId: string): Promise<void> {
  try {
    updateCache(fileId, await api.deleteReply(fileId, threadId, commentId));
  } catch (err) {
    toast({ tone: "danger", title: "Couldn't delete the reply", description: errorMessage(err) });
  }
}

/** Re-read the file's comments when the server announces a change. */
export function useCommentsSync(session: FileSession) {
  useEffect(
    () =>
      session.onSyncEvent((e) => {
        if (e.type === "comments") invalidateComments(queryClient, session.fileId);
      }),
    [session],
  );
}

/** Start a comment pinned to the middle of a layer (switches to the Comment tool). */
export function commentOn(id: NodeId): void {
  const doc = docSnapshot().doc;
  const st = useEditor.getState();
  const node = doc?.get(id);
  const page = doc?.pageOf(id);
  if (!doc || !node || !page) return;
  const b = worldBounds(doc, id);
  st.setTool("comment");
  st.setDraftPin(anchorAt(doc, page, { x: b.x + b.w / 2, y: b.y + b.h / 2 }, [id]));
}

/** Start a comment at a page point (context menu → Add comment here). */
export function commentAt(point: { x: number; y: number }): void {
  const doc = docSnapshot().doc;
  const st = useEditor.getState();
  if (!doc || !st.pageId) return;
  st.setTool("comment");
  st.setDraftPin(anchorAt(doc, st.pageId, point, hitTest(doc, st.pageId, point)));
}
