import { type ChangeSet, DocMirror } from "./doc";
import type { AiEvent, ClientMessage, CloseReason, DraftSummary, WelcomeDraft, NodeId, Op, PersonalDefaults, Pick, RunInfo, RunStatus, ServerMessage, SkillScope, Transaction } from "./generated";

/** What staged `set` ops replaced, as first changed: node → path → value (conflict hints). */
export type BaseValues = Record<NodeId, Record<string, unknown>>;

// The wire types (`ServerMessage`, `ClientMessage`, `RunInfo`, `RunStatus`, `AiEvent`, `Pick`) are
// generated from the server's Rust types (`./generated`, H1 D8): docs/api/local-server-api.md.

export interface AiRunRequest {
  prompt: string;
  personal?: PersonalDefaults;
  /** Optional second Suggest brief. The server orders it after this run. */
  nextDirection?: string;
  /** Layers the AI may change; empty = the whole file. */
  scope?: NodeId[];
  provider?: string;
  model?: string;
  effort?: string;
  /** vanGogh session to continue; omitted = start a new session named after the prompt. */
  sessionId?: string;
  /** Skill to follow (its max scope turns `scope`, the selection, into the write scope). */
  skill?: string;
  /** Scope shown on invocation, or "selection" to keep the exact roots when retrying. */
  skillScope?: SkillScope;
  /** Apply = commit when done (one undoable step) unless the destructive-change gate stops it. */
  mode?: "suggest" | "apply";
  /** Images the model sees with the task: blob hashes from `POST /api/files/:id/blobs` (at most 4). */
  images?: string[];
}

export interface AiStarted {
  runId: string;
  sessionId: string;
}

/** Everything the client knows about one run. */
export interface RunState {
  readonly info: RunInfo;
  /** Live progress since this client connected (consecutive text deltas are merged). */
  readonly events: readonly AiEvent[];
  /** Deferred or refreshing. Refresh keeps the existing ops visible until the reply arrives. */
  readonly preview?: DraftSummary & { error?: string };
  /** Staged changes (cumulative); empty once resolved or deferred. */
  readonly ops: readonly Op[];
  /** Current font geometry, for display only. Never part of a decision or a streamed delta. */
  readonly layout?: readonly Op[];
  /** Values the staged changes replaced (sent once the run is ready for review). */
  readonly base?: BaseValues;
}

export type SyncStatus = "connecting" | "open" | "reconnecting" | "closed";

/** Code of the error requests in flight fail with when the server closes the session. */
export const SESSION_ENDED = "session_ended";

/**
 * Code of the error a request fails with when the connection dropped after it was sent and before
 * its answer: the server may or may not have committed it. The fresh document from the reconnect
 * shows which, so it isn't a failure to report.
 */
export const UNCONFIRMED = "unconfirmed";

export type SyncEvent =
  | { type: "status"; status: SyncStatus }
  /** A fresh document arrived (first connect or resync after a reconnect). */
  | { type: "document"; doc: DocMirror; diskConflict?: string; journalIssue?: string }
  | { type: "disk.conflict"; revision: string | null; journalIssue?: string }
  /** A committed change was applied to `doc`. `mine` = made by this client's session. */
  | { type: "applied"; tx: Transaction; changes: ChangeSet; mine: boolean }
  | { type: "history"; canUndo: boolean; canRedo: boolean }
  /** AI runs changed (status, progress or draft). Read `client.runs`. */
  | { type: "ai"; runId: string | null }
  /** Comment threads on the file changed (re-read them over REST). */
  | { type: "comments"; threadId: string }
  /** The file's version history changed (re-read it over REST: `GET /api/files/:id/versions`). */
  | { type: "versions" }
  /** A new local font catalog, including replacements that change no text metrics. */
  | { type: "fonts"; revision: string }
  /** Library `file` (enabled here, used here, or this file) published `version`: re-read the libraries and this file's updates. */
  | { type: "library"; file: string; version: number }
  /** A Lens run on this file moved on (`lens.progress`; docs/api § Lens): `run` is its `LensRun`. */
  | { type: "lens"; run: unknown };

export interface ExecResult {
  txId: string;
  /** Node ids the command suggests selecting (e.g. what it created). */
  select: NodeId[] | null;
  /** Folded into the previous undo step (same `mergeKey`, within a second). */
  merged?: boolean;
  /** Undo/redo: the selection to put back (sent with the step, or with the undo for a redo). */
  restoreSelection?: NodeId[];
}

export interface ExecOptions {
  /** Consecutive commands with the same key within ~1 s become one undo step (nudges, slider keys). */
  mergeKey?: string;
  /**
   * Commands of one gesture (creating a text layer and typing into it) become one undo step,
   * whatever the time between them, while nothing else is recorded in between.
   * `discardGroup` reverts and forgets it.
   */
  undoGroup?: string;
  /** The selection before this change: undoing it puts it back (`ExecResult.restoreSelection`). */
  selection?: readonly NodeId[];
}

/** Error thrown by `exec`/`undo`/`redo`. `code` is machine-readable (see CommandError). */
export class SyncError extends Error {
  readonly code: string;
  constructor(code: string, message: string) {
    super(message);
    this.code = code;
    this.name = "SyncError";
  }
}

/** Minimal WebSocket surface used here (lets tests inject a fake). */
export interface SocketLike {
  readonly readyState: number;
  send(data: string): void;
  close(code?: number, reason?: string): void;
  onopen: ((ev: unknown) => void) | null;
  onmessage: ((ev: { data: unknown }) => void) | null;
  onclose: ((ev: unknown) => void) | null;
  onerror: ((ev: unknown) => void) | null;
}

export function openSocket(url: string): SocketLike {
  return new WebSocket(resolveWsUrl(url)) as unknown as SocketLike;
}

interface SyncOptions {
  /** e.g. `ws://127.0.0.1:7410/api/files/<id>/sync` or a relative `/api/...` path in the browser. */
  url: string;
  createSocket?: (url: string) => SocketLike;
  /** Reconnect backoff bounds in ms. */
  minBackoff?: number;
  maxBackoff?: number;
  /** Requests not answered within this many ms reject with code "timeout". */
  requestTimeout?: number;
}

interface Pending {
  resolve: (r: never) => void;
  reject: (e: SyncError) => void;
  timer: ReturnType<typeof setTimeout>;
}

const OPEN = 1;

/**
 * Live connection to one file on the local server. The server is authoritative: the mirror
 * changes only when an `applied` message arrives, so every client sees the same history.
 */
export class SyncClient {
  doc: DocMirror | null = null;
  sessionId: number | null = null;
  status: SyncStatus = "connecting";
  canUndo = false;
  canRedo = false;
  /** Set when the server closed the session for good: status is "closed" and it never reconnects. */
  closeReason: CloseReason | null = null;
  /** AI runs on this file, oldest first. Replaced (not mutated) on every change. */
  runs: ReadonlyMap<string, RunState> = new Map();

  private socket: SocketLike | null = null;
  private fontRevision?: string;
  private focusedPreview: string | null = null;
  private loading = new WeakSet<DraftSummary>();
  private retained: ReadonlySet<string> = new Set();
  private listeners = new Set<(e: SyncEvent) => void>();
  private pending = new Map<number, Pending>();
  private seq = 0;
  private backoff: number;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private ended = false;
  private readonly opts: Required<SyncOptions>;

  constructor(opts: SyncOptions) {
    this.opts = {
      createSocket: openSocket,
      minBackoff: 500,
      maxBackoff: 8000,
      requestTimeout: 15000,
      ...opts,
    };
    this.backoff = this.opts.minBackoff;
    this.connect();
  }

  subscribe(listener: (e: SyncEvent) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  /** Run a registered command (see `GET /api/commands`). Resolves after it is committed. */
  exec(command: string, args: unknown = {}, opts: ExecOptions = {}): Promise<ExecResult> {
    return this.request((clientSeq) => ({
      type: "exec",
      clientSeq,
      command,
      args,
      ...(opts.mergeKey ? { mergeKey: opts.mergeKey } : {}),
      ...(opts.undoGroup ? { undoGroup: opts.undoGroup } : {}),
      ...(opts.selection ? { selection: [...opts.selection] } : {}),
    }));
  }

  /**
   * Revert this session's open undo group (see `ExecOptions.undoGroup`) and forget it: nothing is
   * left to undo or redo. Rejects with `nothing_to_discard` once another step came after it.
   */
  discardGroup(group: string): Promise<ExecResult> {
    return this.request((clientSeq) => ({ type: "discardGroup", clientSeq, group }));
  }

  /** Ask the AI to work on this file. Resolves when the run has started (progress → `runs`). */
  aiRun(req: AiRunRequest): Promise<AiStarted> {
    return this.request<AiStarted>((clientSeq) => ({
      type: "ai.run",
      clientSeq,
      prompt: req.prompt,
      ...(req.personal ? { personal: req.personal } : {}),
      ...(req.nextDirection ? { nextDirection: req.nextDirection } : {}),
      scope: req.scope ?? [],
      ...(req.provider ? { provider: req.provider } : {}),
      ...(req.model ? { model: req.model } : {}),
      ...(req.effort ? { effort: req.effort } : {}),
      ...(req.sessionId ? { sessionId: req.sessionId } : {}),
      ...(req.skill ? { skill: req.skill } : {}),
      ...(req.skillScope ? { skillScope: req.skillScope } : {}),
      ...(req.mode ? { mode: req.mode } : {}),
      ...(req.images?.length ? { images: [...req.images] } : {}),
    }));
  }

  /** Keep the active proposal and decisions in flight. An approval broadcast,
   * replacement or reconnect always wins over an older private preview reply. */
  loadPreview(runId: string, retain: ReadonlySet<string>): void {
    if (this.status !== "open") return;
    this.focusedPreview = runId;
    this.retained = retain;
    let trimmed: Map<string, RunState> | undefined;
    for (const [id, run] of this.runs) {
      const next = this.compact(run);
      if (next !== run) (trimmed ??= new Map(this.runs)).set(id, next);
    }
    if (trimmed) {
      this.runs = trimmed;
      this.emit({ type: "ai", runId: null });
    }
    const preview = this.runs.get(runId)?.preview;
    if (preview && !this.loading.has(preview)) void this.requestPreview(runId, preview);
  }

  private async requestPreview(runId: string, preview: DraftSummary): Promise<void> {
    this.loading.add(preview);
    const isCurrent = (run?: RunState): run is RunState =>
      this.focusedPreview === runId && run?.preview === preview && run.info.status === "awaitingReview";
    try {
      // Only the font overlay depends on a live snapshot. Refresh once if it
      // crossed an edit, then keep the stored proposal during continuous edits.
      for (let attempt = 0; attempt < 2; attempt++) {
        const version = this.doc?.version;
        const draft = await this.request<WelcomeDraft>((clientSeq) => ({ type: "ai.preview", runId, clientSeq }));
        const run = this.runs.get(runId);
        if (!isCurrent(run)) return;
        if (draft.runId !== runId || !draft.ops.length) throw new Error("No preview returned. Reopen the design.");
        const stale = version !== this.doc?.version;
        if (stale && draft.layout?.length && attempt === 0) continue;
        this.updateRun(runId, () => ({
          info: run.info, events: run.events, ops: draft.ops, base: draft.base, layout: stale ? undefined : draft.layout,
        }));
        return;
      }
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      this.updateRun(runId, (run) => isCurrent(run) ? { ...run, preview: { ...preview, error: message } } : undefined);
    } finally {
      this.loading.delete(preview);
    }
  }

  private refreshPreviewFonts(revision: string): void {
    const id = this.focusedPreview;
    const run = id && this.runs.get(id);
    if (!run || run.info.status !== "awaitingReview" || run.preview?.error || run.info.verification?.fontRevision === revision) return;
    if (!run.preview && !run.ops.some((op) => op.op === "create" ? op.node.text
      : op.op === "set" && (op.path === "text" || this.doc?.get(op.id)?.text))) return;
    // A new identity invalidates an earlier private reply without dropping the visible preview.
    const preview = run.preview ? { ...run.preview } : { count: run.ops.length, nodeId: previewLayer(run.ops) };
    this.updateRun(id, () => ({ ...run, preview }));
    this.loadPreview(id, this.retained);
  }

  /** Accept all or selected changes as one undoable AI transaction. The rest stays reviewable. */
  aiAccept(runId: string, only?: Pick[]): Promise<ExecResult> {
    return this.request((clientSeq) => ({ type: "ai.accept", clientSeq, runId, ...(only ? { only } : {}) }));
  }

  /** "Undo run": undo everything applied from a run as one step on this session's history. */
  aiRevert(runId: string): Promise<ExecResult> {
    return this.request((clientSeq) => ({ type: "ai.revert", clientSeq, runId }));
  }

  /** Reject a suggestion, or only some changes (`only`); the rest stays reviewable. */
  aiReject(runId: string, only?: Pick[]): Promise<void> {
    return this.request<ExecResult>((clientSeq) => ({ type: "ai.reject", clientSeq, runId, ...(only ? { only } : {}) })).then(() => undefined);
  }

  /** Stop a running run (its staged changes are discarded). */
  aiCancel(runId: string): Promise<void> {
    return this.request<ExecResult>((clientSeq) => ({ type: "ai.cancel", clientSeq, runId })).then(() => undefined);
  }

  /** Undo this session's last step; `selection` (the selection now) is what its redo puts back. */
  undo(selection?: readonly NodeId[]): Promise<ExecResult> {
    return this.request((clientSeq) => ({ type: "undo", clientSeq, ...(selection ? { selection: [...selection] } : {}) }));
  }

  keepBoth(revision: string): Promise<ExecResult> {
    return this.request((clientSeq) => ({ type: "disk.keepBoth", clientSeq, revision }));
  }

  retrySave(): Promise<ExecResult> {
    return this.request((clientSeq) => ({ type: "disk.retry", clientSeq }));
  }

  redo(): Promise<ExecResult> {
    return this.request((clientSeq) => ({ type: "redo", clientSeq }));
  }

  /**
   * Record a selection change the person made (a click, a marquee, ⌘A — not one a command or an
   * undo made) as an undo step, as Figma does: undo gives `before` back, redo `selection`. An
   * edit right after it is one step with it. Resolves with `txId: ""` (no layer changes).
   */
  select(before: readonly NodeId[], selection: readonly NodeId[]): Promise<ExecResult> {
    return this.request((clientSeq) => ({ type: "select", clientSeq, before: [...before], selection: [...selection] }));
  }

  close(): void {
    this.end("closed", "the connection was closed");
  }

  /** Skip backoff or a stuck handshake, keeping the session and unconfirmed requests. */
  retry(): void {
    if (this.ended || this.status === "open") return;
    this.detach();
    this.connect();
  }

  private detach(): void {
    if (this.retryTimer !== null) clearTimeout(this.retryTimer);
    this.retryTimer = null;
    // Detached first, so its close event (possibly synchronous) can't fail requests as "disconnected".
    const socket = this.socket;
    this.socket = null;
    socket?.close(1000, "client closed");
  }

  /** Stop for good: no reconnect, requests in flight fail with `code`. */
  private end(code: string, message: string): void {
    this.ended = true;
    this.detach();
    this.failPending(code, message);
    this.setStatus("closed");
  }

  private request<T = ExecResult>(build: (clientSeq: number) => ClientMessage): Promise<T> {
    if (!this.socket || this.socket.readyState !== OPEN || this.status !== "open") {
      return Promise.reject(new SyncError("disconnected", "not connected to the vanGogh server"));
    }
    const clientSeq = ++this.seq;
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(clientSeq);
        reject(new SyncError("timeout", "the server did not answer in time"));
      }, this.opts.requestTimeout);
      this.pending.set(clientSeq, { resolve: resolve as (r: never) => void, reject, timer });
      this.socket!.send(JSON.stringify(build(clientSeq)));
    });
  }

  private settle(clientSeq: number, value: unknown): void {
    const p = this.pending.get(clientSeq);
    if (!p) return;
    clearTimeout(p.timer);
    this.pending.delete(clientSeq);
    (p.resolve as (r: unknown) => void)(value);
  }

  // A proposal can finish in the background while another stays selected.
  // Keep streamed deltas intact until a complete proposal is reviewable.
  private compact(run: RunState): RunState {
    const { info, events, ops } = run;
    if (!this.focusedPreview || this.focusedPreview === info.runId || info.status !== "awaitingReview"
        || !ops.length || this.retained.has(info.runId)) return run;
    return { info, events, ops: [], preview: { count: ops.length, nodeId: previewLayer(ops) } };
  }

  private updateRun(runId: string, patch: (r: RunState | undefined) => RunState | undefined): void {
    const r = patch(this.runs.get(runId));
    if (!r) return;
    const runs = new Map(this.runs).set(runId, this.compact(r));
    // A socket can stay open for days. Older receipts come from the paged
    // transcript. Always keep live work, pending reviews and the latest event.
    if (runs.size > 32 && !isActiveRun(r.info.status)) {
      const finished = [];
      for (const [id, value] of runs) if (id !== runId && !isActiveRun(value.info.status)) finished.push(id);
      for (const id of finished.slice(0, -31)) runs.delete(id);
    }
    this.runs = runs;
    this.emit({ type: "ai", runId });
  }

  private connect(): void {
    this.setStatus(this.doc ? "reconnecting" : "connecting");
    // A reconnect asks for its editing session back, so undo survives a dropped connection (H1 W10).
    const url = this.sessionId === null ? this.opts.url : `${this.opts.url}?resume=${this.sessionId}`;
    const socket = this.opts.createSocket(url);
    this.socket = socket;
    socket.onmessage = (ev) => {
      if (this.socket !== socket) return;
      let msg: ServerMessage;
      try {
        msg = JSON.parse(String(ev.data)) as ServerMessage;
      } catch {
        return;
      }
      this.handle(msg);
    };
    socket.onclose = () => {
      if (this.socket !== socket) return;
      this.socket = null;
      // Requests in flight stay pending (their timeouts still run): the server may have committed
      // them, and the reconnect's `welcome` settles them as UNCONFIRMED with the true document.
      if (this.ended) return;
      this.retryTimer = setTimeout(() => this.connect(), this.backoff);
      this.backoff = Math.min(this.backoff * 2, this.opts.maxBackoff);
      this.setStatus("reconnecting");
    };
    socket.onerror = () => {
      /* onclose follows and handles retry */
    };
  }

  private handle(msg: ServerMessage): void {
    // `lens.progress` (docs/api § Lens) is read before the generated union knows it.
    const lens = msg as unknown as { type: string; run?: unknown };
    if (lens.type === "lens.progress") {
      this.emit({ type: "lens", run: lens.run });
      return;
    }
    switch (msg.type) {
      case "welcome": {
        // Answers to requests sent on an earlier socket can't arrive any more; the document below
        // already includes whatever of them the server committed.
        this.failPending(UNCONFIRMED, "the connection dropped before the server confirmed this change");
        this.backoff = this.opts.minBackoff;
        this.sessionId = msg.sessionId;
        this.doc = new DocMirror(msg.document, msg.version);
        this.canUndo = msg.canUndo;
        this.canRedo = msg.canRedo;
        // Live progress isn't replayed on reconnect; keep what this client already saw.
        this.fontRevision = undefined;
        this.focusedPreview = null;
        this.retained = new Set();
        const drafts = new Map((msg.drafts ?? []).map((d) => [d.runId, d]));
        this.runs = new Map(
          (msg.runs ?? []).map((info) => [
            info.runId,
            { info, events: this.runs.get(info.runId)?.events ?? [], ops: drafts.get(info.runId)?.ops ?? [], base: drafts.get(info.runId)?.base, preview: drafts.get(info.runId)?.preview },
          ]),
        );
        this.setStatus("open");
        this.emit({
          type: "document", doc: this.doc,
          ...(msg.diskConflict ? { diskConflict: msg.diskConflict } : {}),
          ...(msg.journalIssue ? { journalIssue: msg.journalIssue } : {}),
        });
        this.emit({ type: "history", canUndo: this.canUndo, canRedo: this.canRedo });
        this.emit({ type: "ai", runId: null });
        return;
      }
      case "disk.conflict":
        this.emit(msg);
        return;
      case "applied": {
        if (!this.doc) return;
        if (msg.version !== this.doc.version + 1) {
          // Missed something: drop the socket; the reconnect brings a fresh snapshot.
          this.socket?.close(4000, "version gap");
          return;
        }
        let changes: ChangeSet;
        try {
          changes = this.doc.apply(msg.tx, msg.version);
        } catch {
          this.socket?.close(4001, "mirror out of sync");
          return;
        }
        this.emit({ type: "applied", tx: msg.tx, changes, mine: msg.session === this.sessionId });
        // An AI run applied for us (Apply mode) lands on our history without an ack: it can be undone.
        if (msg.session === this.sessionId && msg.tx.actor.type === "agent" && !this.canUndo) {
          this.canUndo = true;
          this.canRedo = false;
          this.emit({ type: "history", canUndo: true, canRedo: false });
        }
        return;
      }
      case "ack": {
        // Acks for requests that don't touch the document (ai.reject/cancel) carry no history.
        if (typeof msg.canUndo === "boolean" && typeof msg.canRedo === "boolean") {
          this.canUndo = msg.canUndo;
          this.canRedo = msg.canRedo;
          this.emit({ type: "history", canUndo: msg.canUndo, canRedo: msg.canRedo });
        }
        this.settle(msg.clientSeq, { txId: msg.txId ?? "", select: msg.select, ...(msg.merged ? { merged: true } : {}), ...(msg.restoreSelection ? { restoreSelection: msg.restoreSelection } : {}) });
        return;
      }
      case "ai.started":
        this.settle(msg.clientSeq, { runId: msg.runId, sessionId: msg.sessionId });
        return;
      case "ai.preview":
        this.settle(msg.clientSeq, msg.draft);
        return;
      case "ai.run":
        this.updateRun(msg.run.runId, (r) => ({
          info: msg.run, events: r?.events ?? [], ops: r?.ops ?? [], base: r?.base,
          preview: msg.run.status === "awaitingReview" ? r?.preview : undefined,
          layout: msg.run.status === "awaitingReview" ? r?.layout : undefined,
        }));
        return;
      case "ai.event":
        this.updateRun(msg.runId, (r) => {
          if (!r) return;
          const event = msg.event;
          if (event.kind !== "steered") {
            const info = event.kind === "tool" ? { ...r.info, stepCount: r.info.stepCount + 1 } : r.info;
            return { ...r, info, events: appendEvent(r.events, event) };
          }
          const steering = r.info.steering ?? [];
          // Welcome may already include this acknowledgement.
          if (r.info.status !== "running" || event.index !== steering.length) return r;
          return { ...r, info: { ...r.info, steering: [...steering, event.text] } };
        });
        return;
      case "ai.draft":
        this.updateRun(msg.runId, (r) => {
          if (!r) return undefined;
          // A delta's `from` is never past what this client has (its welcome had the draft so far).
          const ops = msg.from === undefined ? msg.ops : [...r.ops.slice(0, msg.from), ...msg.ops];
          return { ...r, preview: undefined, layout: undefined, ops, base: msg.base ?? (ops.length ? r.base : undefined) };
        });
        return;
      case "reject": {
        const p = this.pending.get(msg.clientSeq);
        if (!p) return;
        clearTimeout(p.timer);
        this.pending.delete(msg.clientSeq);
        p.reject(new SyncError(msg.error.code, msg.error.message));
        return;
      }
      case "comments.changed":
        this.emit({ type: "comments", threadId: msg.threadId });
        return;
      case "versions.changed":
        this.emit({ type: "versions" });
        return;
      case "fonts.changed":
        if (this.fontRevision === msg.revision) return;
        this.fontRevision = msg.revision;
        this.emit({ type: "fonts", revision: msg.revision });
        this.refreshPreviewFonts(msg.revision);
        return;
      case "library.published":
        this.emit({ type: "library", file: msg.file, version: msg.version });
        return;
      case "closed":
        this.closeReason = msg.reason;
        this.end(SESSION_ENDED, msg.reason === "trashed" ? "the file was moved to the trash" : "the server closed this file");
        return;
      case "pong":
      case "error":
        return;
    }
  }

  private failPending(code: string, message: string): void {
    for (const [, p] of this.pending) {
      clearTimeout(p.timer);
      p.reject(new SyncError(code, message));
    }
    this.pending.clear();
  }

  private setStatus(status: SyncStatus): void {
    if (this.status === status) return;
    this.status = status;
    this.emit({ type: "status", status });
  }

  private emit(e: SyncEvent): void {
    for (const l of this.listeners) l(e);
  }
}

/** A small representative crop for an inactive design alternative. */
export function previewLayer(ops: readonly Op[]): NodeId | undefined {
  const removed = new Set<NodeId>();
  for (const op of ops) if (op.op === "delete") removed.add(op.id);
  for (const op of ops) {
    const id = op.op === "create" ? op.node.id : op.id;
    if (!removed.has(id)) return id;
  }
}

/** Merge streamed text deltas into the previous text event. */
function appendEvent(events: readonly AiEvent[], e: AiEvent): readonly AiEvent[] {
  const last = events[events.length - 1];
  if (e.kind === "text" && last?.kind === "text") return [...events.slice(0, -1), { kind: "text", text: last.text + e.text }];
  if (e.kind === "thinking" && last?.kind === "thinking") return events;
  return [...events, e];
}

/** Runs that still need a decision or are in progress. */
export function isActiveRun(status: RunStatus): boolean {
  return status === "running" || status === "awaitingReview";
}

/** Turn a relative `/api/...` path into a ws(s):// URL for the current page. */
function resolveWsUrl(url: string): string {
  if (/^wss?:\/\//.test(url)) return url;
  if (typeof location === "undefined") throw new Error(`relative WebSocket URL ${url} needs a browser location`);
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  return `${proto}//${location.host}${url.startsWith("/") ? "" : "/"}${url}`;
}

export function fileSyncUrl(fileId: string, base = ""): string {
  return `${base}/api/files/${encodeURIComponent(fileId)}/sync`;
}
