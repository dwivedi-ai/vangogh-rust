import { personalDefaults } from "../../state/personal";
import { sendDecisionBeacon } from "../../api/sync";
import { checkWorkspaceError } from "../../api/client";
import {
  DocMirror, SyncClient, SyncError, fileSyncUrl, openSocket, type AiRunRequest, type AiStarted, type ExecOptions, type ExecResult, type NodeId, type RunState,
  type CloseReason, type Pick, type SocketLike, type SyncEvent, type SyncStatus,
} from "@vangogh/engine";
import { appUpdate } from "../../lib/appUpdate";
import { commitPending, decidedRuns, useDecisions } from "../review/decisions";

/**
 * A live connection to one file, exposed as two external stores for React.
 *
 * The document store's snapshots are immutable objects that change identity only when something
 * a consumer could observe changed: connection status, history flags or the document (`version`).
 * The `DocMirror` inside keeps unchanged nodes by reference, so selectors that read single nodes
 * stay referentially stable across unrelated edits. The activity store holds what changes far
 * more often — AI runs (every streamed text delta) and the in-flight request count (twice per
 * command) — so those don't run every document selector (H1 W13).
 */

export interface DocSnapshot {
  readonly status: SyncStatus;
  /** Why the server ended the session for good (e.g. the file was trashed); null otherwise. */
  readonly closeReason: CloseReason | null;
  /** Null until the first `welcome` arrives. */
  readonly doc: DocMirror | null;
  /** Increments on every applied transaction and on every fresh document (resync). */
  readonly version: number;
  readonly canUndo: boolean;
  readonly canRedo: boolean;
  /** Consecutive failed connection attempts since the last successful welcome. */
  readonly retries: number;
  readonly diskConflict: string | null;
  readonly journalIssue?: string | null;
  readonly writeIssue?: string | null;
}

/** AI runs on this file and local requests in flight. */
export interface ActivitySnapshot {
  /** AI runs on this file, oldest first. A new map whenever any run changes. */
  readonly runs: ReadonlyMap<string, RunState>;
  /** Commands sent but not yet acknowledged. */
  readonly pending: number;
}

export const EMPTY_ACTIVITY: ActivitySnapshot = Object.freeze({ runs: new Map<string, RunState>(), pending: 0 });

export const EMPTY_SNAPSHOT: DocSnapshot = Object.freeze({
  status: "connecting",
  closeReason: null,
  doc: null,
  version: 0,
  canUndo: false,
  canRedo: false,
  retries: 0,
  diskConflict: null,
});

/** How long a stopped session waits for its requests in flight before it closes the socket. */
const STOP_GRACE_MS = 5000;

interface SessionOptions {
  /** Test seam: open a socket (defaults to a browser WebSocket). */
  createSocket?: (url: string) => SocketLike;
}

export class FileSession {
  private client: SyncClient | null = null;
  private reviewOrder?: Promise<unknown>;
  private openedReadOnly = false;
  private accessIssue: string | null = null;
  private unsubscribe: (() => void) | null = null;
  private releaseReload: (() => void) | null = null;
  private snap: DocSnapshot = EMPTY_SNAPSHOT;
  private readonly listeners = new Set<() => void>();
  private act: ActivitySnapshot = EMPTY_ACTIVITY;
  private readonly actListeners = new Set<() => void>();
  private readonly docListeners = new Set<(e: SyncEvent) => void>();

  constructor(
    readonly fileId: string,
    private readonly opts: SessionOptions = {},
  ) {}

  getSnapshot = (): DocSnapshot => this.snap;

  subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  getActivity = (): ActivitySnapshot => this.act;

  subscribeActivity = (listener: () => void): (() => void) => {
    this.actListeners.add(listener);
    return () => this.actListeners.delete(listener);
  };

  /** Raw sync events (applied transactions, fresh documents) for non-React consumers. */
  onSyncEvent(listener: (e: SyncEvent) => void): () => void {
    this.docListeners.add(listener);
    return () => this.docListeners.delete(listener);
  }

  /** Connect (idempotent). Safe to call again after `stop()`. */
  start(): void {
    if (this.client) return;
    let attempts = 0;
    const open = this.opts.createSocket ?? openSocket;
    const client = new SyncClient({
      url: fileSyncUrl(this.fileId),
      // Count connection attempts so the UI can say "retry 3" while the server is away.
      createSocket: (url) => {
        attempts += 1;
        if (attempts > 1 && this.client === client) this.update({ retries: this.snap.retries + 1 });
        return open(url);
      },
    });
    this.client = client;
    this.reviewOrder = undefined;
    this.updateActivity({ pending: 0 });
    this.unsubscribe = client.subscribe((e) => this.onEvent(client, e));
    this.releaseReload = appUpdate.hold(() => this.act.pending > 0);
    this.update({ status: client.status, closeReason: null });
  }

  stop(): void {
    this.unsubscribe?.();
    this.unsubscribe = null;
    this.releaseReload?.();
    this.releaseReload = null;
    const client = this.client;
    this.client = null;
    if (!client) return;
    // Requests still in flight (an AI decision sent as the file closes) get their answers first:
    // closing now would fail them although the server may well have applied them.
    if (this.act.pending === 0) return client.close();
    const close = () => {
      clearTimeout(timer);
      client.close();
    };
    const timer = setTimeout(close, STOP_GRACE_MS);
    void this.whenIdle().then(close);
  }

  /** Retry keeps the editing session unless it ended (e.g. Restore after Trash). */
  restart(): void {
    if (this.client && this.client.status !== "closed") return this.client.retry();
    this.reopen();
  }

  private reopen(): void {
    this.stop();
    this.update({ status: this.snap.doc ? "reconnecting" : "connecting" });
    this.start();
  }

  /** Retain the live mirror, pending requests and review state while write
   * access is interrupted. A new edit still needs a fresh user action. */
  setWriteIssue(writeIssue: string | null): void {
    this.accessIssue = writeIssue;
    if (!writeIssue && this.openedReadOnly && this.client) {
      // A server mirror first loaded read-only needs a fresh writer and
      // recovery pass. A brief outage in an editable session keeps its undo stack.
      this.openedReadOnly = false;
      this.reopen();
    }
    this.update({ writeIssue: writeIssue ?? this.snap.journalIssue });
  }

  /**
   * Run a command. An AI decision still in its commit window is sent first, on the same socket, so
   * the server applies it before the edit: people edit the document they see (useFileSync).
   */
  exec(command: string, args: unknown = {}, opts?: ExecOptions): Promise<ExecResult> {
    commitPending();
    return this.track((c) => c.exec(command, args, opts));
  }

  /** Resolves once no command of this client is waiting for its ack (or at once if none is). */
  whenIdle(): Promise<void> {
    if (this.act.pending === 0) return Promise.resolve();
    return new Promise((resolve) => {
      const off = this.subscribeActivity(() => {
        if (this.act.pending === 0) {
          off();
          resolve();
        }
      });
    });
  }

  /** Revert and forget an open undo group (see `ExecOptions.undoGroup`). */
  discardGroup(group: string): Promise<ExecResult> {
    commitPending();
    return this.track((c) => c.discardGroup(group));
  }

  undo(selection?: readonly NodeId[]): Promise<ExecResult> {
    return this.track((c) => c.undo(selection));
  }

  keepBoth(revision: string): Promise<ExecResult> {
    return this.track((c) => c.keepBoth(revision));
  }

  /** Retry only the guarded snapshot. The server clears the issue for all
   * tabs after saving, independently of whether this socket sees the ack. */
  retrySave(): Promise<ExecResult> {
    return this.track((c) => c.retrySave(), "save");
  }

  redo(): Promise<ExecResult> {
    commitPending();
    return this.track((c) => c.redo());
  }

  /** A selection change the person made, as an undo step (UF2.24; `selectionSteps.ts`). */
  select(before: readonly NodeId[], selection: readonly NodeId[]): Promise<ExecResult> {
    return this.track((c) => c.select(before, selection));
  }

  /** The sync session's id (`welcome.sessionId`; null until connected): REST calls that act on its history name it. */
  get sessionId(): number | null {
    return this.client?.sessionId ?? null;
  }

  /** History flags a REST call reported for this session (a version restore). */
  noteHistory(canUndo: boolean, canRedo: boolean): void {
    this.update({ canUndo, canRedo });
  }

  /** Start an AI run on this file (see `SyncClient.aiRun`). */
  aiRun(req: AiRunRequest): Promise<AiStarted> {
    return this.track((c) => c.aiRun({ ...req, personal: personalDefaults() }), "start");
  }

  loadPreview(runId: string): void {
    this.client?.loadPreview(runId, decidedRuns(useDecisions.getState().list));
  }

  /** Count the dependent choice immediately, and keep its original socket through stop(). */
  queueDecision(send: (client: SyncClient) => Promise<boolean>): Promise<boolean> {
    return this.track(send, "review");
  }

  aiAccept(runId: string, only?: Pick[]): Promise<ExecResult> {
    return this.track((c) => c.aiAccept(runId, only));
  }

  /**
   * An AI decision sent as the page goes away (its socket is closing): `navigator.sendBeacon` to
   * this editing session's decision endpoint, which the browser delivers after the page is gone.
   * An accept is still an undo step of this session. False when it can't be sent that way.
   */
  beaconDecision(runId: string, kind: "accept" | "reject", only?: Pick[]): boolean {
    const sid = this.sessionId;
    if (sid == null || this.snap.writeIssue) return false;
    return sendDecisionBeacon(this.fileId, sid, runId, kind, only);
  }

  aiRevert(runId: string): Promise<ExecResult> {
    return this.track((c) => c.aiRevert(runId));
  }

  aiReject(runId: string, only?: Pick[]): Promise<void> {
    return this.track((c) => c.aiReject(runId, only));
  }

  aiCancel(runId: string): Promise<void> {
    return this.track((c) => c.aiCancel(runId), "cancel");
  }

  /**
   * Before a change made over REST (a version restore, a token import): the waiting AI decision
   * is sent and every command of this client is answered first, so the server applies them in
   * the order the person acted (the socket orders its own commands; REST is outside that order).
   */
  settle(): Promise<void> {
    commitPending();
    return this.whenIdle();
  }

  /** Track writes in socket order. Count queued starts through acknowledgment. Cancellation must work immediately, even with a disconnected volume. */
  private track<T>(run: (c: SyncClient) => Promise<T>, kind: "edit" | "review" | "save" | "start" | "cancel" = "edit"): Promise<T> {
    const issue = kind === "save" ? this.accessIssue : this.snap.writeIssue;
    if (issue && kind !== "cancel") return Promise.reject(new SyncError("read_only", issue));
    const client = this.client;
    if (!client) return Promise.reject(new SyncError("disconnected", "not connected to the vanGogh server"));
    if (kind === "start") {
      const pending = commitPending(this);
      if (pending) return this.count(pending.then(() => run(client)));
      const request = run(client);
      void request.catch(checkWorkspaceError);
      return request;
    }
    const send = () => run(client);
    const request = this.reviewOrder && kind !== "cancel" ? this.reviewOrder.then(send, send) : send();
    if (kind === "review") this.reviewOrder = request;
    return this.count(request);
  }

  /** Count `p` as in flight until it settles (`pending`, `whenIdle`). */
  private count<T>(p: Promise<T>): Promise<T> {
    const client = this.client;
    this.updateActivity({ pending: this.act.pending + 1 });
    const done = () => {
      if (p === this.reviewOrder) this.reviewOrder = undefined;
      if (this.client && this.client !== client) return;
      this.updateActivity({ pending: Math.max(0, this.act.pending - 1) });
    };
    p.then(done, (error) => { done(); checkWorkspaceError(error); });
    return p;
  }

  private storage(diskConflict: string | null = null, journalIssue: string | null = null) {
    return { diskConflict, journalIssue, writeIssue: this.accessIssue ?? journalIssue };
  }

  private onEvent(client: SyncClient, e: SyncEvent): void {
    if (client !== this.client) return;
    switch (e.type) {
      case "status": {
        // Back after a drop: the server may have been updated meanwhile.
        if (e.status === "open" && this.snap.doc) void appUpdate.check();
        this.update({
          status: e.status,
          closeReason: client.closeReason,
          retries: e.status === "open" ? 0 : this.snap.retries,
          // `pending` follows the requests themselves: across a reconnect they stay in flight
          // until the welcome settles them (see UNCONFIRMED).
        });
        break;
      }
      case "document":
        this.openedReadOnly = !!this.accessIssue;
        this.update({ doc: e.doc, version: this.snap.version + 1, ...this.storage(e.diskConflict, e.journalIssue) });
        break;
      case "disk.conflict":
        this.update(this.storage(e.revision, e.journalIssue));
        break;
      case "applied":
        this.update({ version: this.snap.version + 1 });
        break;
      case "history":
        this.update({ canUndo: e.canUndo, canRedo: e.canRedo });
        break;
      case "ai":
        this.updateActivity({ runs: client.runs });
        break;
    }
    for (const l of this.docListeners) l(e);
  }

  private update(patch: Partial<DocSnapshot>): void {
    let changed = false;
    for (const k of Object.keys(patch) as (keyof DocSnapshot)[]) {
      if (patch[k] !== this.snap[k]) changed = true;
    }
    if (!changed) return;
    this.snap = { ...this.snap, ...patch };
    for (const l of this.listeners) l();
  }

  private updateActivity(patch: Partial<ActivitySnapshot>): void {
    if ((Object.keys(patch) as (keyof ActivitySnapshot)[]).every((k) => patch[k] === this.act[k])) return;
    this.act = { ...this.act, ...patch };
    for (const l of this.actListeners) l();
  }
}
