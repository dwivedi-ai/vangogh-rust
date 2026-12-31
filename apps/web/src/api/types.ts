// The local server API (docs/api/local-server-api.md). Wire types come from the server (generated).

import type * as Wire from "@vangogh/engine";

export type { LintCategory, LintFinding, LintRuleInfo, LintSeverity } from "@vangogh/engine";

// The server's response types are generated from its Rust types (`packages/engine/src/generated`,
// `pnpm gen:contracts`; H1 D8). What stays here is client-side or owned elsewhere.
export type {
  ActiveSession,
  ActivityItem,
  AiPolicy,
  AiStatus,
  BlobInfo,
  CodeTarget,
  CommentAnchor,
  CommentLiveTarget,
  CommentAuthor,
  CommentThread,
  DirListing,
  FileMeta,
  FileStatus,
  LayerHistoryEntry,
  LensOpened,
  LensPlan,
  LensRun,
  LensSource,
  LensStatus,
  LiveApp,
  Project,
  ProjectDetail,
  RecentScreen,
  SessionHandoff,
  SessionInfo,
  SessionRun,
  SkillInfo,
  SkillProblem,
  NoteInfo,
  StepSummary,
  ThreadResponse,
  TrashedFile,
  TrashedProject,
  TrashList,
} from "@vangogh/engine";

/** Machine preference and current server state are separate. Saving never moves the active root. */
export interface WorkspaceSettings {
  root: string;
  rootDisconnected: boolean;
  issue: string | null;
  readOnly: boolean;
  readOnlyProjects: string[];
  readOnlyFiles: string[];
  savedRoot: string | null;
  savedRootMissing: boolean;
  override: boolean;
  disconnected: string[];
  restartRequired: boolean;
  storageBytes: number | null;
  storage?: { designs: number; assets: number; history: number; cache: number; other: number } | null;
}

/** Explicit decisions saved in this project, separate from runtime conversation history. */
export interface DecisionInput {
  topic?: string;
  layers?: readonly string[];
  text: string;
  reason?: string;
  source?: string;
  scope?: string;
}

export interface ProjectDecision {
  topic?: string;
  layers?: readonly string[];
  id: string;
  text: string;
  reason: string | null;
  source: string | null;
  scope: string | null;
  createdAt: string;
  supersedes: string | null;
  retired: boolean;
}

export type ProjectGuidance = { brief: string; decisions: ProjectDecision[]; conflicts?: string[]; revision?: string };

type WorkingNote = { thread: string; text: string; revision: string; provider: string | null };

export type GuidanceChange = { revision?: string } & (
  | { kind: "brief"; brief: string }
  | { kind: "remember"; decision: DecisionInput; supersedes?: string }
  | { kind: "edit"; id: string; decision: DecisionInput }
  | { kind: "forget"; id: string }
);

/** Opaque provider protocol. A reply addresses a single live callback within one run. */
export type NativeRequest = { id: string; method: string; params: unknown };

export type RuntimeConfig = { provider?: string; model?: string; effort?: string };

/** `POST /api/files/:fileId/research`: what to find out, and the three skippable opening fields. */
type ResearchRequest = RuntimeConfig & { question: string; audience?: string; goal?: string; fixed?: string };

/** A project's `lint.json`: per-rule switches (`"off"`, a severity, or `{ enabled, severity }`) and rule options. */
export type LintConfig = { rules?: Record<string, unknown> } & Record<string, unknown>;
/** `config` = effective (defaults filled in); `saved` = the `lint.json` as saved — edit and PUT that. */
export type LintRules = { config: LintConfig; saved: LintConfig; rules: Wire.LintRuleInfo[] };

/** A face of a font family (`GET /api/fonts`). */
type FontStyleInfo = { weight: number; italic: boolean; name: string };
/** A variable font axis (`GET /api/fonts`). */
type FontAxis = { tag: string; min: number; max: number; default: number };
/**
 * A font family text can use: Geist (bundled) or a system font. `features`: the OpenType feature
 * tags it has; `axes`: its variable axes (weight included).
 */
export type FontFamilyInfo = { family: string; styles: FontStyleInfo[]; bundled: boolean; managed?: boolean; features?: string[]; axes?: FontAxis[] };
export type FontCatalog = { revision: string; families: FontFamilyInfo[] };
/** A family of the Google Fonts catalog (bundled with the server, so it lists offline; CAT.1). `styles`: "400", "400i", … */
export type GoogleFontFamily = { family: string; category: string; styles: string[]; axes?: unknown; installed: boolean };

/**
 * `POST /api/lens/open`: a source and the person's answers (`consent: false` = declined running its code;
 * `consent: true` with the `consentKey` of the plan they said yes to).
 */
export type LensOpenRequest = Wire.LensSource & { consent?: boolean; consentKey?: string; again?: boolean };

/** A file's document (`GET /api/files/:id/document`), as the engine reads it. */
export type DocumentSnapshot = Wire.Document;

/** Every error body (docs/api § Errors). A few refusals carry more on the error object (`plan`, `path`: § Lens). */
export type ApiErrorBody = { error: { code: string; message: string; [more: string]: unknown } };

export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  /** The error object's other fields: what some refusals carry for the client (409 `consent_required` its `plan`). */
  readonly data: Readonly<Record<string, unknown>>;
  constructor(status: number, code: string, message: string, data: Record<string, unknown> = {}) {
    super(message);
    this.name = "ApiError";
    this.status = status;
    this.code = code;
    this.data = data;
  }
}

/** Thrown when the local server can't be reached at all (not an HTTP error). */
export class ServerUnreachableError extends Error {
  constructor(cause?: unknown) {
    super("The local vanGogh server isn't reachable.");
    this.name = "ServerUnreachableError";
    this.cause = cause;
  }
}

export type AssetMetadata = { origin: string; attribution: string; license: string };
type AssetRevision = AssetMetadata & {
  retrievedAt: string;
  bytes: number;
  mime: string;
  width?: number | null;
  height?: number | null;
};

export type ProjectAsset = AssetRevision & {
  id: string;
  path: string;
  hash: string;
  width: number | null;
  height: number | null;
  missing: boolean;
  revisions: string[];
  history?: Record<string, AssetRevision>;
};

export type AssetHistory = {
  groups: Array<{ kind: string; count: number; examples: string[] }>;
  incomplete: string[];
};

type AssetUsage = {
  history?: AssetHistory;
  hash: string;
  scope: "activeDocuments";
  scanned: number;
  skipped: number;
  uses: Array<{ fileId: string; fileName: string; nodeId: string; nodeName: string }>;
};

export interface ReviewConflicts {
  version: number;
  pending: boolean;
  recovered: boolean;
  acceptedSome: boolean;
  blocked: Record<string, string>;
  stale: Record<string, string[]>;
  inputIndices?: number[];
  /** [dependent input, owning layout, wrapper or instance input] in the original suggestion. */
  orderLinks?: [number, number][];
  /** [dependent input, required new main] for one-way dependencies. */
  requiredComponents?: [number, string][];
}

export interface VanGoghApi {
  assetUsage(projectId: string, id: string, hash: string): Promise<AssetUsage>;
  revealAsset(projectId: string, id: string): Promise<void>;
  projectAssets(projectId: string): Promise<{ assets: ProjectAsset[]; skipped: number; recordedOnly?: boolean }>;
  importAsset(projectId: string, name: string, file: Blob): Promise<ProjectAsset>;
  setOriginal(projectId: string, id: string, hash: string, action: "locate" | "replace", file: File): Promise<ProjectAsset>;
  updateAsset(projectId: string, id: string, patch: AssetMetadata & { hash: string; expected: AssetMetadata }): Promise<ProjectAsset>;
  restoreAsset(projectId: string, id: string): Promise<void>;
  health(): Promise<Wire.Health>;
  workspace(): Promise<Wire.WorkspaceInfo>;
  workspaceSettings(storage?: boolean): Promise<WorkspaceSettings>;
  reconnectWorkspace(): Promise<WorkspaceSettings>;
  clearWorkspaceCache(): Promise<WorkspaceSettings>;
  restoreBackup(directory: string): Promise<Wire.Project>;
  saveBackup(projectId: string, directory: string): Promise<{
    path: string; files: number; bytes: number; missingBlobs?: number; corruptBlobs?: number;
  }>;
  projectGuidance(projectId: string): Promise<ProjectGuidance>;
  workingNote(projectId: string, thread: string): Promise<WorkingNote>;
  saveWorkingNote(projectId: string, thread: string, edit: Pick<WorkingNote, "text" | "revision">): Promise<WorkingNote>;
  changeGuidance(projectId: string, change: GuidanceChange): Promise<ProjectGuidance>;
  saveWorkspace(root: string): Promise<WorkspaceSettings>;
  getProfile(): Promise<Wire.Profile>;
  updateProfile(patch: { name: string }): Promise<Wire.Profile>;
  listFonts(): Promise<FontCatalog>;
  /** Which of these faces' files an export may include (their licence lets anyone share them). */
  shareableFonts(faces: Wire.FontUse[]): Promise<Wire.ShareableFonts>;
  /** Rebuild the server's font list now (fonts installed while vanGogh runs). */
  rescanFonts(): Promise<FontCatalog>;
  /** The Google Fonts catalog, most popular first. */
  googleFonts(): Promise<{ families: GoogleFontFamily[] }>;
  /** Download a Google family's faces and register them; the rebuilt font list. 503 `offline` without a connection. */
  installGoogleFont(family: string): Promise<FontCatalog & { family: string; faces: number }>;
  /** A vector PDF of layers, one page each (drawn by the server's Skia renderer). */
  exportPdf(fileId: string, ids: readonly string[], title?: string): Promise<Blob>;
  /** The file as a `.vangogh` with the images it uses ("Save local copy", P3.4d). */
  exportVanGogh(fileId: string): Promise<Blob>;
  /** A PNG or JPG of layers drawn together at `scale` (the server's Skia renderer; JPG over white). */
  exportImage(fileId: string, ids: readonly string[], format: "png" | "jpg", scale: number): Promise<Blob>;
  listProjects(): Promise<Wire.Project[]>;
  createProject(input: { name: string; description?: string }): Promise<Wire.Project>;
  getProject(projectId: string): Promise<Wire.ProjectDetail>;
  updateProject(projectId: string, patch: { name?: string; description?: string }): Promise<Wire.Project>;
  /** Move to trash (or, for a linked folder, remove it from the workspace). */
  deleteProject(projectId: string): Promise<void>;
  /** "Open folder…": add an existing folder (absolute path) as a project. */
  /** `asFolder`: open a folder that looks like a codebase as a vanGogh folder anyway (the person chose to). */
  openFolder(path: string, opts?: { asFolder?: boolean; relink?: string }): Promise<Wire.Project>;
  /** Verify a known path and project identity. Never create a missing project. */
  reconnectProject(path: string): Promise<Wire.Project>;
  /** "Open a codebase…": what opening `source` would do (reads, runs nothing). */
  lensProbe(source: Wire.LensSource): Promise<Wire.LensPlan>;
  /** Open `source` into a new file (409 `consent_required` with its `plan` when it runs commands without `consent`). */
  lensOpen(request: LensOpenRequest): Promise<Wire.LensOpened>;
  /** A file's Lens runs, newest first. */
  lensRuns(fileId: string): Promise<Wire.LensRun[]>;
  /** Answer `needsUrl`: capture from this address instead. */
  lensRunUrl(runId: string, url: string): Promise<Wire.LensRun>;
  /** Stop a run and what it started; screens already applied stay. */
  cancelLensRun(runId: string): Promise<Wire.LensRun>;
  /** Interact: start (or reuse) the file's live app (docs/api § Live apps). */
  liveOpen(request: LiveOpenRequest): Promise<Wire.LiveApp>;
  getLive(id: string): Promise<Wire.LiveApp>;
  /** Someone is still looking at it (an app nobody pings for 10 min stops). */
  livePing(id: string): Promise<Wire.LiveApp>;
  /** Sub-folders of `path` (default: home) for the folder browser. */
  listDirs(path?: string): Promise<Wire.DirListing>;
  /** Show a project folder or a file in the system file manager. */
  reveal(target: { projectId?: string; fileId?: string }): Promise<void>;
  createFile(projectId: string, input?: { name?: string }): Promise<Wire.FileMeta>;
  /** Import a `.vangogh` file (its text) into a project as a new file. */
  importFile(projectId: string, name: string, text: string): Promise<Wire.FileMeta>;
  /** Store an image (PNG/JPEG/GIF/WebP bytes) in the file's project blob store. */
  uploadBlob(fileId: string, data: Blob): Promise<Wire.BlobInfo>;
  /** All files across projects (only starred ones with `{ starred: true }`), most recently updated first. */
  listFiles(filter?: { starred?: boolean }): Promise<Wire.FileMeta[]>;
  recentFiles(): Promise<Wire.FileMeta[]>;
  /** Up to 12 screens from the most recently opened files. */
  recentScreens(): Promise<Wire.RecentScreen[]>;
  getFile(fileId: string): Promise<Wire.FileMeta>;
  updateFile(fileId: string, patch: { name?: string; starred?: boolean }): Promise<Wire.FileMeta>;
  duplicateFile(fileId: string): Promise<Wire.FileMeta>;
  deleteFile(fileId: string): Promise<void>;
  getDocument(fileId: string): Promise<DocumentSnapshot>;
  aiStatus(refresh?: string): Promise<Wire.AiStatus>;
  configureBilling(runtime: string, settings: {
    source: string | null;
    allowMetered: boolean;
    consoleKey?: string;
  }): Promise<void>;
  startLogin(runtime: string): Promise<{ url: string | null }>;
  cancelLogin(runtime: string): Promise<{ cancelled: boolean }>;
  /** A project's AI sessions, most recently active first (archived included). */
  listSessions(projectId: string): Promise<Wire.SessionInfo[]>;
  /** A null cursor requests the latest page. Omit it for a full transcript export. */
  getSession(projectId: string, sessionId: string, before?: string | null): Promise<Wire.SessionDetail>;
  cancelDirection(projectId: string, sessionId: string, afterRunId: string): Promise<void>;
  resumeDirection(projectId: string, sessionId: string, afterRunId: string, revision: string): Promise<{ runId: string; sessionId: string }>;
  updateSession(projectId: string, sessionId: string, patch: { name?: string; archived?: boolean }): Promise<Wire.SessionInfo>;
  /** Sessions working or waiting for review, across projects (Home). */
  activeSessions(): Promise<Wire.ActiveSession[]>;
  allSessions(): Promise<Wire.ActiveSession[]>;
  /** Per-file badges (Home, file cards). */
  filesStatus(): Promise<Record<string, Wire.FileStatus>>;
  listComments(fileId: string): Promise<Wire.CommentThread[]>;
  createComment(fileId: string, input: { anchor: Wire.CommentAnchor; body: string; runtime?: RuntimeConfig | null }): Promise<Wire.ThreadResponse>;
  replyComment(fileId: string, threadId: string, body: string, runtime?: RuntimeConfig | null): Promise<Wire.ThreadResponse>;
  updateThread(fileId: string, threadId: string, patch: { resolved?: boolean; anchor?: Wire.CommentAnchor }): Promise<Wire.CommentThread>;
  deleteThread(fileId: string, threadId: string): Promise<void>;
  deleteReply(fileId: string, threadId: string, commentId: string): Promise<Wire.CommentThread>;
  /** "Ask AI to resolve": start a run for the thread. */
  askAiOnThread(fileId: string, threadId: string, runtime?: RuntimeConfig): Promise<Wire.ThreadResponse>;
  /** Interact: the AI works through the file's open comments (or these) in the codebase's code. */
  fixComments(fileId: string, threadIds?: string[], runtime?: RuntimeConfig): Promise<Wire.CodeRunStarted>;
  /** What the file was opened from (null: not from a codebase). */
  fileCodebase(fileId: string): Promise<Wire.FileCodebase | null>;
  /** Which files a code run changed, per comment (null: it changed no code). */
  codeRunChanges(fileId: string, runId: string): Promise<Wire.CodeRunChanges | null>;
  /** Put back what a code run changed for one comment (files changed since are left). */
  undoThreadCode(fileId: string, threadId: string, runId: string): Promise<Wire.CodeUndone>;
  /** Branch a session after one of its runs (docs/16: fork from any message). */
  forkSession(projectId: string, sessionId: string, runId: string): Promise<Wire.SessionInfo>;
  /** "Continue in new session" (S4.3): the AI's summary of the session and the facts vanGogh recorded. */
  sessionHandoff(projectId: string, sessionId: string): Promise<Wire.SessionHandoff>;
  /** A new session continuing `sessionId` from the handoff the person approved (linked both ways). */
  continueSession(projectId: string, sessionId: string, handoff: string): Promise<Wire.SessionInfo>;
  /** Pause AI (kill switch): refuse new runs and stop running ones; false resumes. */
  pauseAi(paused: boolean): Promise<Wire.AiStatus>;
  getAiPolicy(projectId: string): Promise<Wire.AiPolicy>;
  setAiPolicy(projectId: string, policy: Wire.AiPolicy): Promise<Wire.AiPolicy>;
  /** Deleted projects and files, newest first. */
  listTrash(): Promise<Wire.TrashList>;
  /** Put a file back in its project (same id; renamed if the name was taken). */
  restoreFile(fileId: string): Promise<Wire.FileMeta>;
  /** Delete a trashed file for good. */
  purgeFile(fileId: string): Promise<void>;
  restoreProject(projectId: string): Promise<Wire.Project>;
  purgeProject(projectId: string): Promise<void>;
  emptyTrash(): Promise<Wire.TrashEmptied>;
  listSkills(projectId: string): Promise<Wire.SkillInfo[]>;
  getSkill(projectId: string, name: string): Promise<Wire.SkillDetail>;
  /** Create or replace a project skill (400 with the first problem if invalid). */
  saveSkill(projectId: string, name: string, content: string): Promise<Wire.SkillDetail>;
  deleteSkill(projectId: string, name: string): Promise<void>;
  validateSkill(content: string): Promise<Wire.SkillValidation>;
  /** The project's research notes (Libraries ▸ Research), by id. */
  listResearchNotes(projectId: string): Promise<Wire.NoteInfo[]>;
  /** One research note: its summary and its Markdown. */
  getResearchNote(projectId: string, noteId: string): Promise<{ note: Wire.NoteInfo; content: string }>;
  /** A new research session and its plan run (Sessions ▸ New ▸ Research); the three fields are optional ("" = inferred). */
  startResearch(fileId: string, body: ResearchRequest): Promise<Wire.ResearchStarted>;
  /** A research session's record: its question, answers and (once the plan run proposed it) plan. */
  getResearchSession(projectId: string, sessionId: string): Promise<Wire.ResearchSession>;
  /** Research the plan (its questions as edited, 1–8): the research run, in the same session. */
  startResearchPlan(fileId: string, sessionId: string, questions: string[], options: RuntimeConfig & { afterRunId: string }): Promise<Wire.ResearchStarted>;
  activity(filter?: { projectId?: string; fileId?: string; limit?: number; offset?: number; kind?: "run" | "comment" }): Promise<Wire.ActivityItem[]>;
  nativeRequests(fileId: string, runId: string): Promise<NativeRequest[]>;
  steer(fileId: string, runId: string, text: string): Promise<void>;
  nativeReply(fileId: string, runId: string, id: string, result: unknown): Promise<void>;
  getRun(fileId: string, runId: string): Promise<Wire.RunRecord>;
  reviewConflicts(fileId: string, runId: string): Promise<ReviewConflicts>;
  layerHistory(fileId: string, node: string, deep: boolean): Promise<Wire.LayerHistory>;
  /** A layer as code (Inspect ▸ Code). `nodeIds` tags web output with `data-node-id`. */
  fileCode(fileId: string, node: string, target: Wire.CodeTarget, nodeIds?: boolean): Promise<Wire.GeneratedCode>;
  /** Design check: lint findings of the file, or of the given layers / pages. */
  fileLint(fileId: string, scope?: string[]): Promise<Wire.LintReport>;
  lintRules(projectId: string): Promise<LintRules>;
  /** Save the project's lint rules (as sent; `{}` resets to the defaults). */
  saveLintRules(projectId: string, config: LintConfig): Promise<LintRules>;
  /** Version history (S4.4c; docs/api § Versions): a page of this file's versions, newest first. */
  fileVersions(fileId: string, after?: string | null): Promise<Wire.VersionPage>;
  getVersion(fileId: string, versionId: string): Promise<Wire.VersionInfo>;
  /** The file as it was in a version (a `.vangogh` document, for a read-only preview). */
  versionContent(fileId: string, versionId: string): Promise<Wire.Document>;
  /** What a version changed against its parent, or `"live"` (what restoring it would change). */
  versionCompare(fileId: string, versionId: string, against?: string): Promise<Wire.VersionCompare>;
  /** Save to version history (`created: false` when nothing changed since the latest version). */
  saveVersion(fileId: string, input: { name?: string; description?: string }): Promise<Wire.SavedVersion>;
  /** Restore a version as one undoable change on the sync session `session` (its `welcome.sessionId`). */
  restoreVersion(fileId: string, versionId: string, session: number): Promise<Wire.Restored>;
  /** What restoring one screen from a version would do: its layers, and the components that changed since (opt-ins). */
  screenRestorePlan(fileId: string, versionId: string, screen: string): Promise<Wire.ScreenRestorePlan>;
  /** Restore one screen (and the `components` opted in) as one undoable change on the sync session `session`. */
  restoreScreen(fileId: string, versionId: string, screen: string, session: number, components: readonly string[]): Promise<Wire.Restored>;
  /** Import a token file as new variable collections: one undoable change on the sync session `session`. */
  importTokens(fileId: string, session: number, body: TokenImportBody): Promise<Wire.TokenImport>;
  /** Every library published in the workspace (latest versions). */
  listLibraries(): Promise<Wire.LibrarySummary[]>;
  /** What publishing the file's library would change (Libraries ▸ This file ▸ Publish). */
  libraryPreview(fileId: string): Promise<Wire.PublishPreview>;
  /** Publish the chosen changes (default: all) as the library's next version. */
  /** `items`: the changes the person reviewed and chose, with their preview hashes (409 `changed_since_preview` when one moved on). */
  publishLibrary(fileId: string, body: { description: string; items: { key: string; hash: string }[] }): Promise<Wire.PublishResult>;
  /** Items of a library's latest version and what they use: `instance.create`'s / `library.import`'s `from`. */
  libraryDefinitions(libraryFileId: string, keys: string[]): Promise<Wire.Definitions>;
  /** Per library the file uses, the items a newer version changed or removed. */
  libraryUpdates(fileId: string): Promise<Wire.LibraryUpdates[]>;
  /** Take updates (per library: all its items, or `items`), one undo step of `session`. */
  updateLibraries(fileId: string, session: number, updates: { file: string; items?: string[] }[]): Promise<Wire.UpdateResult>;
  /** Swap library's preview: what the file has from library `from` and its match by name in `to` (none: "None found"). */
  librarySwapPreview(fileId: string, from: string, to: string): Promise<Wire.LibrarySwapPreview>;
  /** Swap library: what the file uses from `from` comes from `to` instead, one undo step of `session`. */
  swapLibrary(fileId: string, session: number, body: { from: string; to: string; stylesInInstances: boolean }): Promise<Wire.SwapResult>;
  /** The file's variables (and token-shaped styles) as a token file. */
  exportTokens(fileId: string, format: Wire.TokenFormat): Promise<Wire.TokenExport>;
  fileNamedVersions(fileId: string): Promise<Wire.NamedVersion[]>;
  nameVersion(projectId: string, input: { version: string; name: string; description?: string }): Promise<Wire.NamedVersion>;
  renameNamedVersion(projectId: string, nameId: string, input: { name: string; description?: string }): Promise<Wire.NamedVersion>;
  deleteNamedVersion(projectId: string, nameId: string): Promise<void>;
  /** Purge a version for good (later versions get new ids). */
  purgeVersion(projectId: string, versionId: string): Promise<Wire.Purged>;
  /** WebSocket URL for the sync protocol. */
}

/** `variable.import`'s arguments (docs/api § tokens/import). */
export type TokenImportBody =
  | { format: "dtcg" | "figma" | "css"; text: string }
  | { format: "dtcg"; files: { collection: string; mode: string; json: string }[] };

/** `POST /live/open`: `consent` with the `consentKey` a `needsConsent` app showed runs the codebase's commands. */
interface LiveOpenRequest {
  fileId: string;
  consent?: boolean;
  consentKey?: string;
}
