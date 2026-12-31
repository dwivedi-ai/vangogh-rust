import { SyncError, UNCONFIRMED, isActiveRun, pickOps, type AiRunRequest, type RunInfo, type NodeId, type Pick, type RunState } from "@vangogh/engine";
import { toast } from "@vangogh/ui";
import { useEffect } from "react";
import { queryClient } from "../../api/client";
import { api, type AiPolicy, type RuntimeConfig, type SkillInfo } from "../../api";
import { keys, reread } from "../../api/queries";
import { navigate } from "../../navigation";
import type { SceneDoc } from "../doc/geometry";
import { ancestorsOf } from "../doc/selection";
import type { FileSession } from "../doc/session";
import { activeSession, docSnapshot } from "../doc/useFileSync";
import { pinnedModel } from "../../lib/sessions";
import { plural } from "../../lib/text";
import { providerKey, providerName, useApp, type AiMode } from "../../state/app";
import { useEditor } from "../store";
import { fileGuard, undoAction } from "../doc/actions";
import { describeChanges, linkedPicks, orderOwnerFor, safeAcceptance } from "../review/changes";
import { checkedRevision } from "../review/conflicts";
import { commitPending, decide, decidedOps, useDecisions, type DecisionKind } from "../review/decisions";
import { say } from "../messages";
import { draftKey, type ContextChip } from "./chips";
import { useComposerDraft } from "./composerImages";
import { routeForSend } from "./route";
import { RESEARCH_SKILL } from "./skills";

/*
 * Shell-side AI entry points (docs/16). Every surface — the session composer, the quick prompt
 * (⌘↵), Select elements → Ask AI, the Visual edits ✨ field — starts a run through `askAi`, which
 * goes to the active session (or starts a new one) over the file's sync socket.
 */

/** "Login › Form" — the layer's containers, excluding pages. */
export function breadcrumb(doc: SceneDoc, id: NodeId): string {
  return (
    ancestorsOf(doc, id)
      .map((a) => doc.get(a))
      .filter((n) => n && n.kind !== "page" && n.kind !== "document")
      .reverse()
      .map((n) => n!.name)
      .join(" › ") || "Page"
  );
}

function chipFor(id: NodeId) {
  const doc = docSnapshot().doc;
  const n = doc?.get(id);
  if (!doc || !n) return null;
  return { kind: doc.isScreen(id) ? ("screen" as const) : ("element" as const), label: n.name, nodeId: id };
}

/** Attach a layer to the next prompt and show the session composer. */
export function addToSession(id: NodeId) {
  const chip = chipFor(id);
  if (!chip) return;
  const s = useEditor.getState();
  s.addChip(chip);
  s.setRightTab("ai");
  if (!s.sessionOpen) useEditor.setState({ sessionOpen: true });
  say({ tone: "done", text: `Added “${chip.label}” to the next prompt` });
}

/**
 * Ask AI about one layer: with `prompt`, start a run scoped to it right away; without, open the
 * quick prompt on it (Select elements → "Ask AI to fix…").
 */
export function askAiAbout(id: NodeId, prompt?: string, scope: readonly NodeId[] = [id]) {
  const s = useEditor.getState();
  s.select([id]);
  if (prompt) void askAi({ prompt, scope });
  else s.setQuickPrompt(true);
}

/** Open an empty session view; the first prompt creates the session (named after it). */
export function startNewSession() {
  const s = useEditor.getState();
  s.setActiveSession(null);
  useEditor.setState({ sessionOpen: true });
  useEditor.getState().setRightTab("ai");
  requestAnimationFrame(() => document.querySelector<HTMLTextAreaElement>(".composer textarea")?.focus());
}

/** Re-read session lists/details after runs start, finish or get reviewed. */
export function refreshSessions(sessionId?: string | null) {
  const projectId = useEditor.getState().projectId;
  if (!projectId) return;
  void reread(queryClient, { queryKey: keys.sessions(projectId), exact: !!sessionId });
  if (sessionId) void reread(queryClient, { queryKey: keys.session(projectId, sessionId) });
}

/** Tell the person what went wrong, in their terms. */
export function reportAiError(err: unknown, title: string) {
  const code = err instanceof SyncError ? err.code : "";
  const message = err instanceof Error ? err.message : String(err);
  switch (code) {
    case "ai_unavailable":
      void queryClient.invalidateQueries({ queryKey: keys.aiStatus });
      toast({
        tone: "warning",
        title: "Agent unavailable",
        description: message,
        action: { label: "AI settings", onClick: () => void navigate({ to: "/settings/$section", params: { section: "ai" } }) },
      });
      return;
    case "session_busy":
      toast({ tone: "warning", title: "This session is still working", description: "Wait for it to finish, or stop it first." });
      return;
    case "ai_paused":
      toast({
        tone: "warning",
        title: "AI is paused",
        description: "Nothing new starts until you resume it.",
        action: {
          label: "Resume AI",
          onClick: () =>
            void api.pauseAi(false).then(
              (st) => {
                queryClient.setQueryData(keys.aiStatus, st);
                toast({ tone: "success", title: "AI resumed" });
              },
              (e) => toast({ tone: "danger", title: "Couldn't resume the AI", description: e instanceof Error ? e.message : String(e) }),
            ),
        },
      });
      return;
    case "skill_changed": {
      const project = useEditor.getState().projectId;
      if (project) void queryClient.invalidateQueries({ queryKey: keys.skills(project) });
      toast({ tone: "warning", title, description: message });
      return;
    }
    case "policy":
      toast({ tone: "warning", title: "Not allowed by this project's AI policy", description: message });
      return;
    case "disconnected":
    case UNCONFIRMED:
      toast({ tone: "warning", title, description: message });
      return;
    default:
      toast({ tone: "danger", title, description: message });
  }
}

interface AskOptions {
  prompt: string;
  /** Layers the AI may change; empty = the whole file. */
  scope: readonly NodeId[];
  /** Session to continue. Default: the active one; null starts a new session. */
  sessionId?: string | null;
  /** Skill to follow (`name`); the prompt may then be empty. */
  skill?: string;
  skillScope?: SkillInfo["scope"];
  /** The runtime and effective mode shown at submission. */
  expected?: RuntimeConfig;
  mode?: AiMode;
  /** Attached images (blob hashes, at most 4): the model sees them (P2.2.2). */
  images?: readonly string[];
  /** Direction comparisons always stage canvas edits for review. */
  suggestOnly?: boolean;
  nextDirection?: string;
  /** Only the composer consumes its own submitted text and attachments. */
  onSent?: () => void;
}

/** Browser submissions always carry the mode the editor shows, including the initial Suggest. */
export function requestedMode(picked: AiMode | null, allowApply: boolean | undefined): AiMode {
  return picked === "apply" && allowApply !== false ? "apply" : "suggest";
}

/** Start a run. Resolves with the run id, or null if it could not start (already reported). */
export async function askAi(options: AskOptions): Promise<string | null> {
  const { prompt, scope, sessionId, skill, images, suggestOnly, nextDirection, onSent } = options;
  const session = activeSession();
  const text = prompt.trim();
  if (!session || (!text && !skill)) return null;
  const st = useEditor.getState();
  const initial = sessionId === undefined ? st.activeSessionId : sessionId;
  let target = initial;
  // "Continue in new session" (S4.3): the first send creates the continuing session with the
  // handoff the person approved; whichever AI surface sends it (4A).
  const from = draftKey(st.projectId, session.fileId, initial);
  const currentHandoff = () => useComposerDraft.getState().drafts[from]?.handoff;
  const handoff = currentHandoff();
  if (handoff && !handoff.text?.trim()) {
    say({ tone: "info", text: "Review the handoff or dismiss it before sending." });
    return null;
  }
  const app = useApp.getState();
  const key = providerKey(initial, session.fileId);
  const policy = queryClient.getQueryData<AiPolicy>(["ai-policy", st.projectId ?? ""]);
  const mode = suggestOnly || nextDirection ? "suggest" : requestedMode(options.mode ?? app.aiMode, policy?.allowApply);
  const stillHere = () => activeSession() === session && useEditor.getState().activeSessionId === initial && currentHandoff() === handoff;
  let route: Awaited<ReturnType<typeof routeForSend>> | undefined;
  const adopt = (id: string, runId?: string) => {
    // A replacement handoff is a different draft, even in the same file.
    if (currentHandoff() !== handoff) return;
    const here = stillHere();
    if (route?.provider) app.pinProvider(route.provider, key, id, route);
    if (runId) onSent?.();
    if (initial !== id) {
      const to = draftKey(st.projectId, session.fileId, id);
      const draft = useComposerDraft.getState();
      if (handoff) draft.edit(from, { handoff: undefined });
      draft.move(from, to);
      const move = (c: ContextChip) => c.owner === from ? { ...c, owner: to } : c;
      useEditor.setState(s => ({ draftChips: s.draftChips.map(move), parkedChips: s.parkedChips.map(move) }));
    }
    if (here) {
      const now = useEditor.getState();
      // Starting another direction must leave its queue and Stop control accessible.
      // Keep navigation choices made while the server acknowledged the request.
      if (st.tool === now.tool && st.rightTab === now.rightTab && st.drawer === now.drawer && st.sessionOpen === now.sessionOpen
        && st.reviewPanel === now.reviewPanel && st.checkPanel === now.checkPanel && st.versionsPanel === now.versionsPanel) {
        now.openSession(id);
        if (runId) now.setReviewRun(runId);
      } else now.setActiveSession(id);
    }
  };
  try {
    [route] = await Promise.all([routeForSend(session.fileId, initial, options.expected), commitPending(session)]);
    if (images?.length && route.images === false) {
      throw new Error("This model accepts text only. Choose a model with image input or remove the images.");
    }
    const checkDraft = () => {
      if (!stillHere()) throw new Error("The session changed. Review the draft before sending.");
    };
    checkDraft();
    if (handoff?.text && st.projectId) {
      // A failed send must keep the new session's approved handoff for retry.
      target = (await api.continueSession(st.projectId, handoff.from.id, handoff.text)).id;
      checkDraft();
      refreshSessions();
    }
    const started = await session.aiRun({
      ...route.request, prompt: text, mode, scope: [...scope], sessionId: target ?? undefined,
      ...(nextDirection ? { nextDirection } : {}),
      ...(skill ? { skill, skillScope: options.skillScope ?? "selection" } : {}),
      ...(images?.length ? { images: [...images] } : {}),
    });
    adopt(started.sessionId, started.runId);
    if (useEditor.getState().projectId === st.projectId) refreshSessions(started.sessionId);
    return started.runId;
  } catch (err) {
    if (target && target !== initial) adopt(target);
    reportAiError(err, "Couldn't start the AI");
    return null;
  }
}

/** A kept draft is already on the canvas. Continue from its outstanding
 * requests, never send the old edit prompt again as a new instruction. */
export function continuing(info: RunInfo) {
  return (info.status === "applied" || info.status === "completed") &&
    (info.work?.state === "partial" || info.work?.state === "unverified" || !!info.work?.refused?.length);
}

/**
 * Only replay editor design requests. Server-initiated code/comment jobs use session 0
 * and research has a separate workflow. Older records lack reliable routing data.
 */
export function retryRequest(info: RunInfo, retarget = false): AiRunRequest | null {
  const resume = continuing(info);
  if ((resume && retarget) || (!resume && info.status !== "failed" && info.status !== "cancelled" && !(retarget && info.status === "awaitingReview")) || !info.requestedBy ||
    !info.provider || info.provider === "external" || !info.projectId || !info.sessionId ||
    !info.model || info.skill === RESEARCH_SKILL) return null;
  return {
    provider: info.provider, model: pinnedModel(info), ...(info.effort ? { effort: info.effort } : {}), mode: resume ? "suggest" : info.mode,
    prompt: resume
      ? "Continue the last unfinished request in this session. Inspect the current design, preserve completed edits and address only what remains."
      : [info.prompt, ...info.steering ?? []].join("\n\nFollow-up\n"),
    sessionId: info.sessionId, scope: [...info.scope],
    // These are the effective roots, including a previous skill's expansion.
    ...(info.skill ? { skill: info.skill, skillScope: info.scope.length ? "selection" : "file" } : {}),
    ...(info.images?.length ? { images: [...info.images] } : {}),
  };
}

/** Retry against today's design without reading, sending, or clearing the composer draft. */
export async function retryRun(info: RunInfo, fileId: string, retarget?: readonly NodeId[]): Promise<boolean> {
  const session = activeSession();
  const editor = useEditor.getState();
  const request = retryRequest(info, !!retarget);
  if (!request || !session || session.fileId !== fileId || editor.fileId !== fileId ||
    editor.projectId !== info.projectId || editor.activeSessionId !== info.sessionId) {
    say({ tone: "info", text: "Retry from the original file and session." });
    return false;
  }
  const doc = docSnapshot().doc;
  const missing = info.scope.some((id) => !doc?.get(id));
  if (retarget) {
    if (info.status === "awaitingReview") {
      const run = session.getActivity().runs.get(info.runId);
      if (run?.info.status !== "awaitingReview" || run.preview || !run.ops.length) {
        say({ tone: "info", text: "Open the latest suggestion in Review first." });
        return false;
      }
    }
    // The selection may have changed since rendering the button. A skill that expands
    // to a page, screen or file cannot promise to stay within the replacement selection.
    const skills = queryClient.getQueryData<SkillInfo[]>(keys.skills(editor.projectId!));
    const scoped = !info.skill || skills?.some((s) => s.valid && s.name === info.skill && s.scope === "selection");
    if (!missing || !scoped || !retarget.length || retarget.length !== editor.selection.length ||
      retarget.some((id, i) => id !== editor.selection[i] || !doc?.get(id))) {
      say({ tone: "info", text: "Review the current selection before retrying." });
      return false;
    }
    request.scope = [...retarget];
    request.mode = "suggest";
  } else if (missing) {
    say({ tone: "info", text: "The original scope is missing a layer. Select a replacement to retry." });
    return false;
  }
  try {
    await commitPending(session);
    if (activeSession() !== session || useEditor.getState().activeSessionId !== info.sessionId) return false;
    const started = await session.aiRun(request);
    const current = useEditor.getState();
    if (session === activeSession() && current.activeSessionId === started.sessionId) {
      current.setReviewRun(started.runId);
      refreshSessions(started.sessionId);
    }
    return true;
  } catch (error) {
    reportAiError(error, `Couldn’t retry with ${providerName(info.provider)}`);
    return false;
  }
}

/*
 * Accept / Reject go through the commit window (decisions.ts): the canvas shows the decision at
 * once, the status line offers Undo, and it reaches the server after COMMIT_MS. Accept all
 * includes deletions and commits the whole suggestion as one undoable step.
 */

/** Accept a whole suggestion (one undoable step, attributed to the AI, once it lands). */
export function acceptRun(runId: string, changes?: number): boolean {
  return decideOn(runId, "accept", null, changes ? plural(changes, "change") : "the suggestion");
}

/** Reject a whole suggestion. */
export function rejectRun(runId: string, changes?: number): boolean {
  return decideOn(runId, "reject", null, changes ? plural(changes, "change") : "the suggestion");
}

/** Accept only some changes of a suggestion (the rest stays to review). */
export function acceptChanges(runId: string, only: Pick[], what: string): boolean {
  return decideOn(runId, "accept", only, what);
}

/** Reject only some changes of a suggestion (the rest stays to review). */
export function rejectChanges(runId: string, only: Pick[], what: string): boolean {
  return decideOn(runId, "reject", only, what);
}

function decideOn(runId: string, kind: DecisionKind, picks: Pick[] | null, what: string): boolean {
  const session = activeSession();
  if (!session) return false;
  const { writeIssue: issue, doc } = docSnapshot();
  if (issue) {
    toast({ tone: "warning", title: "Review is read-only", description: issue });
    return false;
  }
  const run = session.getActivity().runs.get(runId);
  if (run?.preview) {
    const editor = useEditor.getState();
    editor.setReviewRun(runId);
    editor.setReviewPanel(true);
    return false;
  }
  // Check again at activation, including keyboard activation and prior pending decisions.
  const check = run && doc && (kind === "accept" || picks) ? checkedRevision(session.fileId, run, doc.version) : undefined;
  const orderOwner = run && check ? orderOwnerFor(run.ops, check) : undefined;
  if (kind === "accept") {
    if (!run || !doc || run.info.status !== "awaitingReview") {
      say({ tone: "info", text: "This suggestion is no longer available to accept." });
      return false;
    }
    if (check === null) {
      const editor = useEditor.getState();
      editor.setReviewRun(runId);
      editor.setReviewPanel(true);
      say({ tone: "info", text: "Check the latest changes in Review before accepting." });
      return false;
    }
    const { rest, accepted } = decidedOps(runId, run.ops, useDecisions.getState().list);
    if (!rest.length) return false;
    const safe = safeAcceptance(describeChanges(doc, rest, run.base, check, run.ops), picks);
    if (safe !== picks) {
      const editor = useEditor.getState();
      editor.setReviewRun(runId);
      editor.setReviewPanel(true);
      editor.setReviewView("before");
      toast({ tone: "warning", title: "Newer edits protected", description: "Conflicting changes stay in Review. Choose Keep mine to dismiss them." });
      if (!safe?.length) return false;
      picks = safe;
      what = "only changes without conflicts";
    }
    // A pending rejection can remove a main before the server has replaced
    // the draft. Do not preview a dependent edit, even via Accept all.
    if (check?.requiredComponents?.length) {
      const selected = new Set(picks ? pickOps(rest, picks, orderOwner)[0] : rest);
      const available = new Set<NodeId>();
      for (const op of [...accepted, ...selected]) if (op.op === "create") available.add(op.node.id);
      for (const [i, main] of check.requiredComponents) {
        const op = run.ops[check.inputIndices?.[i] ?? i];
        if (op && selected.has(op) && !available.has(main)) {
          say({ tone: "info", text: "This change needs its new component. Accept the component first or include both." });
          return false;
        }
      }
    }
    // When this decision completes a proposal, the next waiting alternative
    // becomes current. Keep the accepted design visible until the user asks
    // to see that alternative, including during the Undo window.
    if ([...session.getActivity().runs.values()].some((r) => r.info.runId !== runId && r.info.status === "awaitingReview")
      && (!picks || !pickOps(rest, picks, orderOwner)[1].length)) {
      useEditor.getState().setReviewView("before");
    }
  }
  if (run && check && picks && orderOwner) picks = linkedPicks(run.ops, picks, check, orderOwner);
  decide(session, { runId, kind, picks, what, orderOwner });
  return true;
}

/** "Undo run": undo everything applied from a run as one step (⌘Z brings it back). */
export async function revertRun(runId: string): Promise<boolean> {
  const session = activeSession();
  if (!session) return false;
  const current = fileGuard();
  try {
    await session.aiRevert(runId);
    if (current()) say({ tone: "undone", text: "Undid the AI run’s canvas edits", action: undoAction("Bring back"), ttl: 6000 });
    return true;
  } catch (err) {
    reportAiError(err, "Couldn't undo the AI run");
    return false;
  }
}

/** Stop a running run (what it staged so far is discarded). */
export async function stopRun(runId: string): Promise<boolean> {
  const session = activeSession();
  if (!session) return false;
  try {
    await session.aiCancel(runId);
    return true;
  } catch (err) {
    reportAiError(err, "Couldn't stop the AI");
    return false;
  }
}

const COMMAND_NAMESPACES = new Set(["node", "text", "shape", "frame", "page", "screen"]);

/** `node_setFill` → `node.setFill` (the registered command); other tools keep their name. */
export function toolLabel(tool: string): string {
  const i = tool.indexOf("_");
  return i > 0 && COMMAND_NAMESPACES.has(tool.slice(0, i)) ? `${tool.slice(0, i)}.${tool.slice(i + 1)}` : tool;
}

/**
 * The run whose suggestion the canvas shows: the chosen one, else the newest with changes. Runs
 * whose every change is already decided (`settled`, in the commit window) are skipped.
 */
export function pickReviewRun(runs: ReadonlyMap<string, RunState>, chosen: string | null, settled: ReadonlySet<string> = new Set()): RunState | null {
  if (chosen && !settled.has(chosen)) {
    const r = runs.get(chosen);
    if (r && isActiveRun(r.info.status)) return r;
  }
  let latest: RunState | null = null;
  for (const r of runs.values()) if (isActiveRun(r.info.status) && (r.preview?.count || r.ops.length) && !settled.has(r.info.runId)) latest = r;
  return latest;
}

/** Keep session lists fresh while runs on this file change status. */
export function useRunStatusSync(session: FileSession) {
  useEffect(() => {
    let last = new Map<string, string>();
    const check = () => {
      const runs = session.getActivity().runs;
      const next = new Map<string, string>();
      const changed = new Set<string | null>();
      let finished = false;
      for (const [id, r] of runs) {
        const key = r.info.status;
        next.set(id, key);
        if (last.get(id) !== key) changed.add(r.info.sessionId);
        if (last.get(id) === "running" && key !== "running") finished = true;
      }
      if (finished) void queryClient.invalidateQueries({ queryKey: keys.aiStatus });
      last = next;
      for (const sid of changed) refreshSessions(sid);
    };
    check();
    let receivedDocument = !!session.getSnapshot().doc;
    return session.onSyncEvent((event) => {
      if (event.type === "ai") check();
      if (event.type === "document") {
        // A restarted server can have a different provider. Discard its previous
        // model list immediately so sends wait for the current catalog.
        if (receivedDocument) void queryClient.resetQueries({ queryKey: keys.aiStatus });
        receivedDocument = true;
      }
    });
  }, [session]);
}
