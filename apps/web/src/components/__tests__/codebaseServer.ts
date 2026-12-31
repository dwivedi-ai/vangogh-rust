// A stand-in for the server behind "Open a codebase" and "Open folder": three codebases under
// /home/you/Code, and the answers docs/api § Lens gives about them (plans, consent, reopening).

import { ApiError, type LensOpenRequest, type LensOpened, type LensPlan, type LensRun, type LensSource, type Project, type VanGoghApi } from "../../api/types";

const HOME = "/home/you";
const CODE = `${HOME}/Code`;
const CODEBASES: Record<string, Pick<LensPlan, "summary" | "rungs" | "commands" | "alsoRuns">> = {
  shop: { summary: "Vite + React app · npm · not built yet", rungs: ["dev", "build", "ask"], commands: ["npm install", "npm run dev"], alsoRuns: ["postinstall: husky install"] },
  site: { summary: "Astro app · npm · built 2 months ago", rungs: ["dev", "build", "built", "ask"], commands: ["npm run dev"], alsoRuns: [] },
  kit: { summary: "HTML folder · 10 pages", rungs: ["static"], commands: [], alsoRuns: [] },
};

const trim = (path: string) => path.trim().replace(/\/+$/, "");
const keyOf = (source: LensSource) => ("url" in source ? source.url : trim(source.path));
const codebaseAt = (path: string) => (path.startsWith(`${CODE}/`) ? CODEBASES[path.slice(CODE.length + 1)] : undefined);

export function codebaseServer(): Partial<VanGoghApi> {
  /** Source → the file it was captured into, and the plan consented to. */
  const opened = new Map<string, { projectId: string; fileId: string; consented: string | null }>();
  let seq = 0;

  const plan = (source: LensSource): LensPlan => {
    const known = opened.get(keyOf(source));
    const existing = known && { existing: { projectId: known.projectId, fileId: known.fileId } };
    if ("url" in source) {
      if (!/^https?:\/\/[^/\s]+/.test(source.url)) throw new ApiError(400, "invalid_request", "enter an address starting with http:// or https://");
      const host = new URL(source.url).host;
      return { source, name: host, summary: `A running site at ${host}`, rungs: ["url"], commands: [], needsConsent: false, consentKey: "", alsoRuns: [], ...existing };
    }
    const path = trim(source.path);
    if (!path.startsWith("/")) throw new ApiError(400, "invalid_request", "enter the folder's full path");
    const found = codebaseAt(path);
    if (!found) throw new ApiError(404, "not_found", `No folder at ${path}`);
    const consentKey = found.commands.length ? JSON.stringify([found.commands, found.alsoRuns]) : "";
    const needsConsent = found.commands.length > 0 && known?.consented !== consentKey;
    return { source: { path }, name: path.split("/").at(-1)!, ...found, needsConsent, consentKey, ...existing };
  };

  const run = (source: LensSource, ids: { projectId: string; fileId: string }): LensRun => ({
    id: `LR${++seq}`, ...ids, source, status: "probing", line: "Looking at the project", details: [], rung: null,
    screens: { done: 0, total: null }, routes: [], startedAt: new Date().toISOString(), finishedAt: null,
  });

  const answer = <T>(fn: () => T): Promise<T> => {
    try {
      return Promise.resolve(fn());
    } catch (err) {
      return Promise.reject(err);
    }
  };

  return {
    lensProbe: (source) => answer(() => plan(source)),
    lensOpen: ({ consent, consentKey, again, ...source }: LensOpenRequest) =>
      answer((): LensOpened => {
        const p = plan(source as LensSource);
        const key = keyOf(p.source);
        const known = opened.get(key);
        if (known && !again) return { run: null, projectId: known.projectId, fileId: known.fileId };
        const ask = () => new ApiError(409, "consent_required", `Opening it runs its code: ${p.commands.map((c) => `\`${c}\``).join(", then ")}. Run it?`, { plan: { ...p, needsConsent: true } });
        // A yes covers the plan it was asked about.
        if ((p.needsConsent && consent === undefined) || (consent && p.commands.length && consentKey !== p.consentKey)) throw ask();
        const ids = { projectId: known?.projectId ?? `P${++seq}`, fileId: `F${++seq}` };
        opened.set(key, { ...ids, consented: consent ? p.consentKey : (known?.consented ?? null) });
        return { run: run(p.source, ids), ...ids };
      }),
    listDirs: (path) =>
      answer(() => {
        const at = trim(path ?? HOME) || "/";
        const names = at === HOME ? ["Code", "Designs"] : at === CODE ? Object.keys(CODEBASES) : [];
        return {
          path: at,
          parent: at === "/" ? null : at.split("/").slice(0, -1).join("/") || "/",
          entries: names.map((name) => ({ name, path: `${at}/${name}`, isProject: false })),
          vangoghFiles: 0,
          isProject: false,
          truncated: false,
        };
      }),
    openFolder: (path, opts) =>
      answer((): Project => {
        const at = trim(path);
        if (!opts?.asFolder && codebaseAt(at)) throw new ApiError(409, "looks_like_codebase", "This folder looks like a codebase", { path: at });
        const now = new Date().toISOString();
        return { id: `P${++seq}`, name: at.split("/").at(-1) || "Project", description: "", path: at, createdAt: now, updatedAt: now, fileCount: 0, linked: true };
      }),
  };
}
