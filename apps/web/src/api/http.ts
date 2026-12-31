import { ApiError, ServerUnreachableError, type ApiErrorBody, type VanGoghApi } from "./types";

/** `raw` sends a string body as is (already-serialized JSON, e.g. an imported file). */
async function request<T>(method: string, path: string, body?: unknown, raw?: string): Promise<T> {
  let res: Response;
  try {
    res = await fetch(`/api${path}`, {
      method,
      headers: body === undefined && raw === undefined ? undefined : { "content-type": "application/json" },
      body: raw ?? (body === undefined ? undefined : JSON.stringify(body)),
    });
  } catch (err) {
    throw new ServerUnreachableError(err);
  }
  // Vite's proxy answers 502/504 (or 500 with an empty body) when the server is down.
  if ((res.status === 502 || res.status === 504 || res.status === 500) && !(res.headers.get("content-type") ?? "").includes("json")) {
    throw new ServerUnreachableError(res.status);
  }
  if (res.status === 204) return undefined as T;
  const text = await res.text();
  const data: unknown = text ? JSON.parse(text) : undefined;
  if (!res.ok) {
    const { code = "http_error", message = `Request failed (${res.status})`, ...more } = (data as Partial<ApiErrorBody> | undefined)?.error ?? {};
    throw new ApiError(res.status, code, message, more);
  }
  return data as T;
}

const enc = encodeURIComponent;
const directionPath = (project: string, session: string, run: string) =>
  `/projects/${enc(project)}/sessions/${enc(session)}/direction/${enc(run)}`;

/** Upload raw bytes (images): like `request`, with a binary body. */
async function upload<T>(path: string, data: Blob): Promise<T> {
  let res: Response;
  try {
    res = await fetch(`/api${path}`, { method: "POST", headers: { "content-type": data.type || "application/octet-stream" }, body: data });
  } catch (err) {
    throw new ServerUnreachableError(err);
  }
  const text = await res.text();
  const json = (() => {
    try {
      return text ? (JSON.parse(text) as unknown) : undefined;
    } catch {
      return undefined;
    }
  })();
  if (!res.ok) {
    if (res.status === 413) throw new ApiError(413, "too_large", "Images can be at most 32 MB");
    const err = (json as ApiErrorBody | undefined)?.error;
    throw new ApiError(res.status, err?.code ?? "http_error", err?.message ?? `Upload failed (${res.status})`);
  }
  return json as T;
}

/** A file the server exports: POST with `body`, or GET without one. */
async function exportBlob(url: string, body: unknown, what: string): Promise<Blob> {
  let res: Response;
  try {
    res = await fetch(url, body === undefined ? undefined : { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
  } catch (err) {
    throw new ServerUnreachableError(err);
  }
  if (!res.ok) {
    const data = (await res.json().catch(() => undefined)) as ApiErrorBody | undefined;
    throw new ApiError(res.status, data?.error?.code ?? "http_error", data?.error?.message ?? `${what} export failed (${res.status})`);
  }
  return res.blob();
}

export const httpApi: VanGoghApi = {
  health: () => request("GET", "/health"),
  workspace: () => request("GET", "/workspace"),
  workspaceSettings: (storage = true) => request("GET", storage ? "/workspace/settings" : "/workspace/settings?storage=false"),
  reconnectWorkspace: () => request("POST", "/workspace/reconnect", {}),
  clearWorkspaceCache: () => request("POST", "/workspace/cache/clear", {}),
  restoreBackup: (directory) => request("POST", "/workspace/restore", { directory }),
  saveBackup: (projectId, directory) => request("POST", `/projects/${enc(projectId)}/backup`, { directory }),
  projectGuidance: (projectId) => request("GET", `/projects/${enc(projectId)}/guidance`),
  workingNote: (id, thread) => request("GET", `/projects/${enc(id)}/sessions/${enc(thread)}/working-note`),
  saveWorkingNote: (id, thread, edit) => request("PUT", `/projects/${enc(id)}/sessions/${enc(thread)}/working-note`, edit),
  changeGuidance: (projectId, change) => {
    const path = `/projects/${enc(projectId)}/guidance`;
    const expected = change.revision ? `?revision=${enc(change.revision)}` : "";
    switch (change.kind) {
      case "brief": return request("PUT", path + expected, { brief: change.brief });
      case "remember": return request("POST", path + expected, { ...change.decision, supersedes: change.supersedes });
      case "edit": return request("PATCH", `${path}/${enc(change.id)}${expected}`, change.decision);
      case "forget": return request("DELETE", `${path}/${enc(change.id)}${expected}`);
    }
  },
  saveWorkspace: (root) => request("PUT", "/workspace/settings", { root }),
  getProfile: () => request("GET", "/profile"),
  updateProfile: (patch) => request("PATCH", "/profile", patch),
  listFonts: () => request("GET", "/fonts"),
  shareableFonts: (faces) => request("POST", "/fonts/shareable", { faces }),
  rescanFonts: () => request("POST", "/fonts/rescan"),
  googleFonts: () => request("GET", "/fonts/google"),
  installGoogleFont: (family) => request("POST", "/fonts/google/install", { family }),
  exportPdf: (fileId, ids, title) => exportBlob(`/api/files/${enc(fileId)}/export/pdf`, { ids, title }, "PDF"),
  exportImage: (fileId, ids, format, scale) => exportBlob(`/api/files/${enc(fileId)}/export`, { ids, format, scale }, format.toUpperCase()),
  exportVanGogh: (fileId) => exportBlob(`/api/files/${enc(fileId)}/export/vangogh`, undefined, ".vangogh"),
  listProjects: () => request("GET", "/projects"),
  createProject: (input) => request("POST", "/projects", input),
  projectAssets: (id) => request("GET", `/projects/${enc(id)}/assets`),
  importAsset: (id, name, file) => upload(`/projects/${enc(id)}/assets?name=${enc(name)}`, file),
  setOriginal: (id, asset, hash, action, file) =>
    upload(`/projects/${enc(id)}/assets/${enc(asset)}/original?hash=${enc(hash)}&action=${action}`, file),
  updateAsset: (id, asset, patch) => request("PATCH", `/projects/${enc(id)}/assets/${enc(asset)}`, patch),
  assetUsage: (id, asset, hash) => request("GET", `/projects/${enc(id)}/assets/${enc(asset)}/usage?hash=${enc(hash)}`),
  revealAsset: (id, asset) => request("POST", `/projects/${enc(id)}/assets/${enc(asset)}/reveal`),
  restoreAsset: (id, asset) => request("POST", `/projects/${enc(id)}/assets/${enc(asset)}/restore`, {}),
  getProject: (id) => request("GET", `/projects/${enc(id)}`),
  updateProject: (id, patch) => request("PATCH", `/projects/${enc(id)}`, patch),
  deleteProject: (id) => request("DELETE", `/projects/${enc(id)}`),
  openFolder: (path, opts) => request("POST", "/projects/open", { path, ...(opts?.asFolder ? { asFolder: true } : {}), relink: opts?.relink }),
  reconnectProject: (path) => request("POST", "/projects/open", { path, reconnect: true }),
  lensProbe: (source) => request("POST", "/lens/probe", source),
  lensOpen: (body) => request("POST", "/lens/open", body),
  lensRuns: (fileId) => request("GET", `/lens/runs?fileId=${enc(fileId)}`),
  lensRunUrl: (id, url) => request("POST", `/lens/runs/${enc(id)}/url`, { url }),
  cancelLensRun: (id) => request("POST", `/lens/runs/${enc(id)}/cancel`),
  liveOpen: (body) => request("POST", "/live/open", body),
  getLive: (id) => request("GET", `/live/${enc(id)}`),
  livePing: (id) => request("POST", `/live/${enc(id)}/ping`),
  listDirs: (path) => request("GET", path ? `/fs/dirs?path=${enc(path)}` : "/fs/dirs"),
  reveal: (target) => request("POST", "/reveal", target),
  createFile: (projectId, input = {}) => request("POST", `/projects/${enc(projectId)}/files`, input),
  importFile: (projectId, name, text) => request("POST", `/projects/${enc(projectId)}/files/import?name=${enc(name)}`, undefined, text),
  uploadBlob: (fileId, data) => upload(`/files/${enc(fileId)}/blobs`, data),
  listFiles: (filter = {}) => request("GET", filter.starred ? "/files?starred=true" : "/files"),
  recentFiles: () => request("GET", "/files/recent"),
  recentScreens: () => request("GET", "/screens/recent"),
  getFile: (id) => request("GET", `/files/${enc(id)}`),
  updateFile: (id, patch) => request("PATCH", `/files/${enc(id)}`, patch),
  duplicateFile: (id) => request("POST", `/files/${enc(id)}/duplicate`),
  deleteFile: (id) => request("DELETE", `/files/${enc(id)}`),
  getDocument: (id) => request("GET", `/files/${enc(id)}/document`),
  aiStatus: refresh => request("GET", refresh ? `/ai/status?refresh=${enc(refresh)}` : "/ai/status"),
  configureBilling: (runtime, settings) => request("POST", `/ai/${enc(runtime)}/billing`, settings),
  startLogin: (runtime) => request("POST", "/ai/" + enc(runtime) + "/login", {}),
  cancelLogin: (runtime) => request("POST", "/ai/" + enc(runtime) + "/login/cancel", {}),
  listSessions: (projectId) => request("GET", `/projects/${enc(projectId)}/sessions`),
  getSession: (projectId, id, before) => {
    const page = before === undefined ? "" : "?limit=32" + (before ? `&before=${enc(before)}` : "");
    return request("GET", `/projects/${enc(projectId)}/sessions/${enc(id)}${page}`);
  },
  cancelDirection: (project, session, run) => request("DELETE", directionPath(project, session, run)),
  resumeDirection: (project, session, run, revision) => request("POST", directionPath(project, session, run), { revision }),
  updateSession: (projectId, id, patch) => request("PATCH", `/projects/${enc(projectId)}/sessions/${enc(id)}`, patch),
  activeSessions: () => request("GET", "/sessions/active"),
  allSessions: () => request("GET", "/sessions"),
  filesStatus: () => request("GET", "/files/status"),
  listComments: (fileId) => request("GET", `/files/${enc(fileId)}/comments`),
  createComment: (fileId, input) => request("POST", `/files/${enc(fileId)}/comments`, input),
  replyComment: (fileId, threadId, body, runtime) => request("POST", `/files/${enc(fileId)}/comments/${enc(threadId)}/replies`, { body, runtime }),
  updateThread: (fileId, threadId, patch) => request("PATCH", `/files/${enc(fileId)}/comments/${enc(threadId)}`, patch),
  deleteThread: (fileId, threadId) => request("DELETE", `/files/${enc(fileId)}/comments/${enc(threadId)}`),
  deleteReply: (fileId, threadId, commentId) => request("DELETE", `/files/${enc(fileId)}/comments/${enc(threadId)}/replies/${enc(commentId)}`),
  askAiOnThread: (fileId, threadId, runtime) => request("POST", `/files/${enc(fileId)}/comments/${enc(threadId)}/ai`, { runtime }),
  fixComments: (fileId, threadIds, runtime) => request("POST", `/files/${enc(fileId)}/comments/fix`, { threadIds, runtime }),
  fileCodebase: (fileId) => request("GET", `/files/${enc(fileId)}/codebase`),
  codeRunChanges: (fileId, runId) => request("GET", `/files/${enc(fileId)}/code-runs/${enc(runId)}`),
  undoThreadCode: (fileId, threadId, runId) => request("POST", `/files/${enc(fileId)}/comments/${enc(threadId)}/undo`, { runId }),
  forkSession: (projectId, id, runId) => request("POST", `/projects/${enc(projectId)}/sessions/${enc(id)}/fork`, { runId }),
  sessionHandoff: (projectId, id) => request("POST", `/projects/${enc(projectId)}/sessions/${enc(id)}/handoff`),
  continueSession: (projectId, id, handoff) => request("POST", `/projects/${enc(projectId)}/sessions/${enc(id)}/continue`, { handoff }),
  pauseAi: (paused) => request("POST", "/ai/pause", { paused }),
  getAiPolicy: (projectId) => request("GET", `/projects/${enc(projectId)}/ai-policy`),
  setAiPolicy: (projectId, policy) => request("PUT", `/projects/${enc(projectId)}/ai-policy`, policy),
  listTrash: () => request("GET", "/trash"),
  restoreFile: (id) => request("POST", `/trash/files/${enc(id)}/restore`),
  purgeFile: (id) => request("DELETE", `/trash/files/${enc(id)}`),
  restoreProject: (id) => request("POST", `/trash/projects/${enc(id)}/restore`),
  purgeProject: (id) => request("DELETE", `/trash/projects/${enc(id)}`),
  emptyTrash: () => request("DELETE", "/trash"),
  listSkills: (projectId) => request("GET", `/projects/${enc(projectId)}/skills`),
  getSkill: (projectId, name) => request("GET", `/projects/${enc(projectId)}/skills/${enc(name)}`),
  saveSkill: (projectId, name, content) => request("PUT", `/projects/${enc(projectId)}/skills/${enc(name)}`, { content }),
  deleteSkill: (projectId, name) => request("DELETE", `/projects/${enc(projectId)}/skills/${enc(name)}`),
  validateSkill: (content) => request("POST", "/skills/validate", { content }),
  listResearchNotes: (projectId) => request("GET", `/projects/${enc(projectId)}/research/notes`),
  getResearchNote: (projectId, noteId) =>
    request("GET", `/projects/${enc(projectId)}/research/notes/${enc(noteId)}`),
  startResearch: (fileId, body) => request("POST", `/files/${enc(fileId)}/research`, body),
  getResearchSession: (projectId, sessionId) => request("GET", `/projects/${enc(projectId)}/research/sessions/${enc(sessionId)}`),
  startResearchPlan: (fileId, sessionId, questions, options) =>
    request("POST", `/files/${enc(fileId)}/research/${enc(sessionId)}/start`, { questions, ...options }),
  activity: (filter = {}) => {
    const q = new URLSearchParams();
    if (filter.projectId) q.set("projectId", filter.projectId);
    if (filter.fileId) q.set("fileId", filter.fileId);
    if (filter.kind) q.set("kind", filter.kind);
    if (filter.offset) q.set("offset", String(filter.offset));
    if (filter.limit) q.set("limit", String(filter.limit));
    const qs = q.toString();
    return request("GET", qs ? `/activity?${qs}` : "/activity");
  },
  nativeRequests: (fileId, runId) => request("GET", `/files/${enc(fileId)}/runs/${enc(runId)}/requests`),
  steer: (fileId, runId, text) => request("POST", `/files/${enc(fileId)}/runs/${enc(runId)}/steer`, { text }),
  nativeReply: (fileId, runId, id, result) => request("POST", `/files/${enc(fileId)}/runs/${enc(runId)}/requests`, { id, result }),
  getRun: (fileId, runId) => request("GET", `/files/${enc(fileId)}/runs/${enc(runId)}`),
  reviewConflicts: (fileId, runId) => request("GET", `/files/${enc(fileId)}/runs/${enc(runId)}/conflicts`),
  layerHistory: (fileId, node, deep) => request("GET", `/files/${enc(fileId)}/history?node=${enc(node)}${deep ? "&deep=true" : ""}`),
  fileCode: (fileId, node, target, nodeIds) =>
    request("GET", `/files/${enc(fileId)}/code?node=${enc(node)}&target=${target}${nodeIds ? "&nodeIds=true" : ""}`),
  fileLint: (fileId, scope) => request("GET", `/files/${enc(fileId)}/lint${scope?.length ? `?scope=${scope.map(enc).join(",")}` : ""}`),
  lintRules: (projectId) => request("GET", `/projects/${enc(projectId)}/lint-config`),
  saveLintRules: (projectId, config) => request("PUT", `/projects/${enc(projectId)}/lint-config`, config),
  fileVersions: (fileId, after) => request("GET", `/files/${enc(fileId)}/versions?limit=30${after ? `&after=${enc(after)}` : ""}`),
  getVersion: (fileId, vid) => request("GET", `/files/${enc(fileId)}/versions/${enc(vid)}`),
  versionContent: (fileId, vid) => request("GET", `/files/${enc(fileId)}/versions/${enc(vid)}/content`),
  versionCompare: (fileId, vid, against) => request("GET", `/files/${enc(fileId)}/versions/${enc(vid)}/compare${against ? `?against=${enc(against)}` : ""}`),
  saveVersion: (fileId, input) => request("POST", `/files/${enc(fileId)}/versions`, input),
  restoreVersion: (fileId, vid, session) => request("POST", `/files/${enc(fileId)}/versions/${enc(vid)}/restore`, { session }),
  screenRestorePlan: (fileId, vid, screen) => request("GET", `/files/${enc(fileId)}/versions/${enc(vid)}/screens/${enc(screen)}`),
  restoreScreen: (fileId, vid, screen, session, components) => request("POST", `/files/${enc(fileId)}/versions/${enc(vid)}/screens/${enc(screen)}/restore`, { session, components: [...components] }),
  listLibraries: () => request("GET", "/libraries"),
  libraryPreview: (fileId) => request("GET", `/files/${enc(fileId)}/library/preview`),
  publishLibrary: (fileId, body) => request("POST", `/files/${enc(fileId)}/library/publish`, body),
  libraryDefinitions: (file, keys) => request("GET", `/libraries/${enc(file)}/definitions?keys=${keys.map(enc).join(",")}`),
  libraryUpdates: (fileId) => request("GET", `/files/${enc(fileId)}/library/updates`),
  updateLibraries: (fileId, session, updates) => request("POST", `/files/${enc(fileId)}/library/update`, { session, updates }),
  librarySwapPreview: (fileId, from, to) => request("GET", `/files/${enc(fileId)}/library/swap?from=${enc(from)}&to=${enc(to)}`),
  swapLibrary: (fileId, session, body) => request("POST", `/files/${enc(fileId)}/library/swap`, { session, ...body }),
  importTokens: (fileId, session, body) => request("POST", `/files/${enc(fileId)}/tokens/import`, { session, ...body }),
  exportTokens: (fileId, format) => request("GET", `/files/${enc(fileId)}/tokens/export?format=${enc(format)}`),
  fileNamedVersions: (fileId) => request("GET", `/files/${enc(fileId)}/named-versions`),
  nameVersion: (projectId, input) => request("POST", `/projects/${enc(projectId)}/named-versions`, input),
  renameNamedVersion: (projectId, nameId, input) => request("PATCH", `/projects/${enc(projectId)}/named-versions/${enc(nameId)}`, input),
  deleteNamedVersion: (projectId, nameId) => request("DELETE", `/projects/${enc(projectId)}/named-versions/${enc(nameId)}`),
  purgeVersion: (projectId, vid) => request("DELETE", `/projects/${enc(projectId)}/versions/${enc(vid)}`),
};
