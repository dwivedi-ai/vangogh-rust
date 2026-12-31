import { useMutation, useQuery, useQueryClient, type QueryClient } from "@tanstack/react-query";
import { toast } from "@vangogh/ui";
import { api } from "../index";
import { previewAssetText } from "../assets";
import { type AssetMetadata, type ProjectAsset, type GuidanceChange, type FileMeta, type Project, type ProjectDetail, type TrashList, type WorkspaceSettings } from "../types";
import { keys, errorMessage } from "./cache";

export const useHealth = () =>
  useQuery({ queryKey: keys.health, queryFn: () => api.health(), retry: false, refetchInterval: (q) => (q.state.status === "error" ? 3000 : false) });

export const useWorkspace = () => useQuery({ queryKey: keys.workspace, queryFn: () => api.workspace() });
/** Opening a design never walks the entire workspace to compute its storage size. */
export const useWorkspaceAccess = () =>
  useQuery({ queryKey: keys.workspaceAccess, queryFn: () => api.workspaceSettings(false), retry: false });
export const useWorkspaceSettings = () =>
  useQuery({ queryKey: keys.workspaceSettings, queryFn: () => api.workspaceSettings(), retry: false, staleTime: 0 });

async function rememberWorkspace(qc: QueryClient, settings: WorkspaceSettings) {
  await Promise.all([keys.workspaceSettings, keys.workspaceAccess].map((queryKey) => qc.cancelQueries({ queryKey })));
  qc.setQueryData(keys.workspaceSettings, settings);
  qc.setQueryData(keys.workspaceAccess, settings);
}

function refreshWorkspace(qc: QueryClient) {
  invalidateFiles(qc);
  void qc.invalidateQueries({ queryKey: keys.workspaceSettings });
  void qc.invalidateQueries({ queryKey: keys.workspaceAccess });
}

export function useSaveWorkspace() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (root: string) => api.saveWorkspace(root),
    onSuccess: (settings) => rememberWorkspace(qc, settings),
  });
}

export function useClearWorkspaceCache() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: () => api.clearWorkspaceCache(),
    onSuccess: (settings) => rememberWorkspace(qc, settings),
    onError: () => void qc.invalidateQueries({ queryKey: keys.workspaceSettings }),
  });
}

export function useReconnectWorkspace() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: () => api.reconnectWorkspace(),
    onSuccess: async (settings) => {
      await rememberWorkspace(qc, settings);
      invalidateFiles(qc);
      void qc.invalidateQueries({ predicate: (q) => q.state.status === "error" });
    },
  });
}

export function useRestoreBackup() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (directory: string) => api.restoreBackup(directory),
    onSuccess: (project) => {
      refreshWorkspace(qc);
      toast({ title: `Restored “${project.name}”`, description: project.path, tone: "success" });
    },
  });
}

export function useSaveBackup(projectId: string) {
  return useMutation({
    mutationFn: (directory: string) => api.saveBackup(projectId, directory),
    onSuccess: ({ path, files, bytes, missingBlobs = 0, corruptBlobs = 0 }) => {
      if (missingBlobs || corruptBlobs) {
        toast({
          title: "Backup saved with asset warnings", tone: "warning",
          description: `${path} · ${missingBlobs} missing revisions · ${corruptBlobs} damaged asset entries. Keep your earlier backups.`,
        });
      } else {
        toast({ title: "Backup saved", description: `${path} · ${files} files · ${bytes.toLocaleString()} bytes`, tone: "success" });
      }
    },
  });
}

export function useReconnectProject() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (path: string) => api.reconnectProject(path),
    onSuccess: () => refreshWorkspace(qc),
  });
}

export const useProjectGuidance = (projectId: string) =>
  useQuery({ queryKey: keys.guidance(projectId), queryFn: () => api.projectGuidance(projectId), staleTime: 0 });

export function useChangeGuidance(projectId: string) {
  const qc = useQueryClient();
  const queryKey = keys.guidance(projectId);
  return useMutation({
    scope: { id: `guidance:${projectId}` },
    mutationFn: (change: GuidanceChange) => api.changeGuidance(projectId, change),
    onError: () => qc.invalidateQueries({ queryKey }),
    onSuccess: async (guidance) => {
      await qc.cancelQueries({ queryKey });
      qc.setQueryData(queryKey, guidance);
    },
  });
}

export function useWorkingNote(project: string, thread: string) {
  const qc = useQueryClient();
  const queryKey = keys.workingNote(project, thread);
  const note = useQuery({ queryKey, queryFn: () => api.workingNote(project, thread), staleTime: 0, retry: false });
  const save = useMutation({
    mutationFn: (edit: { revision: string; text: string }) => api.saveWorkingNote(project, thread, edit),
    onSuccess: (next) => qc.setQueryData(queryKey, next),
    onError: () => qc.invalidateQueries({ queryKey }),
  });
  return { note, save };
}

export const useProjects = () => useQuery({ queryKey: keys.projects, queryFn: () => api.listProjects() });
export const useProject = (id: string) => useQuery({ queryKey: keys.project(id), queryFn: () => api.getProject(id) });
export const useAllFiles = (enabled = true) => useQuery({ enabled, queryKey: keys.allFiles, queryFn: () => api.listFiles() });
export const useRecentFiles = () => useQuery({ queryKey: keys.recent, queryFn: () => api.recentFiles() });
export const useRecentScreens = () => useQuery({ queryKey: ["files", "recent", "screens"], queryFn: () => api.recentScreens() });
export const useStarredFiles = () => useQuery({ queryKey: keys.starred, queryFn: () => api.listFiles({ starred: true }) });
export const useFile = (id: string) => useQuery({ queryKey: keys.file(id), queryFn: () => api.getFile(id) });
export const useTrash = (enabled = true) => useQuery({ queryKey: keys.trash, queryFn: () => api.listTrash(), enabled });
/** Trash for a count beside other things: only while the workspace folder is reachable (the server answers 409 otherwise). */
export function useTrashCount(): number {
  const access = useWorkspaceAccess();
  const trash = useTrash(access.data !== undefined && !access.data.rootDisconnected);
  return trash.data ? trash.data.projects.length + trash.data.files.length : 0;
}

/* ---------- Cache helpers ---------- */

type Snapshot = Array<[readonly unknown[], unknown]>;

function patchFileEverywhere(qc: QueryClient, id: string, patch: (f: FileMeta) => FileMeta | null): Snapshot {
  const snapshot: Snapshot = [];
  const save = (key: readonly unknown[]) => snapshot.push([key, qc.getQueryData(key)]);

  for (const key of [keys.allFiles, keys.recent]) {
    save(key);
    qc.setQueryData<FileMeta[]>(key, list => list?.map(patch).filter((f): f is FileMeta => f !== null));
  }
  save(keys.starred);
  qc.setQueryData<FileMeta[]>(keys.starred, (list) => list?.map(patch).filter((f): f is FileMeta => f !== null && f.starred));
  save(keys.file(id));
  qc.setQueryData<FileMeta>(keys.file(id), (f) => (f ? (patch(f) ?? undefined) : f));
  for (const [key] of qc.getQueriesData<ProjectDetail>({ queryKey: ["project"] })) {
    save(key);
    qc.setQueryData<ProjectDetail>(key, (p) => (p ? { ...p, files: p.files.map(patch).filter((f): f is FileMeta => f !== null) } : p));
  }
  return snapshot;
}

function restore(qc: QueryClient, snapshot: Snapshot | undefined) {
  snapshot?.forEach(([key, data]) => qc.setQueryData(key, data));
}

export const invalidateFiles = (qc: QueryClient) => {
  void qc.invalidateQueries({ queryKey: ["files"] });
  void qc.invalidateQueries({ queryKey: ["project"] });
  void qc.invalidateQueries({ queryKey: keys.projects });
  void qc.invalidateQueries({ queryKey: keys.trash });
};

/* ---------- Mutations (optimistic + rollback + toast) ---------- */

export function useUpdateFile() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, patch }: { id: string; patch: { name?: string; starred?: boolean } }) => api.updateFile(id, patch),
    onMutate: async ({ id, patch }) => {
      await qc.cancelQueries({ queryKey: ["files"] });
      return patchFileEverywhere(qc, id, (f) => (f.id === id ? { ...f, ...patch } : f));
    },
    onError: (err, vars, snapshot) => {
      restore(qc, snapshot);
      toast({ tone: "danger", title: vars.patch.name !== undefined ? "Couldn't rename file" : "Couldn't update file", description: errorMessage(err) });
    },
    onSettled: (_d, _e, { id }) => {
      void qc.invalidateQueries({ queryKey: keys.file(id) });
      invalidateFiles(qc);
    },
  });
}

export function useDeleteFile() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (file: FileMeta) => api.deleteFile(file.id),
    onMutate: async (file) => {
      await qc.cancelQueries({ queryKey: ["files"] });
      return patchFileEverywhere(qc, file.id, (f) => (f.id === file.id ? null : f));
    },
    onError: (err, file, snapshot) => {
      restore(qc, snapshot);
      toast({ tone: "danger", title: `Couldn't delete “${file.name}”`, description: errorMessage(err) });
    },
    onSuccess: (_d, file) =>
      toast({
        tone: "success",
        title: `Moved “${file.name}” to trash`,
        duration: 6000,
        action: { label: "Undo", onClick: () => void api.restoreFile(file.id).then(() => invalidateFiles(qc), (err) => toast({ tone: "danger", title: "Couldn't restore", description: errorMessage(err) })) },
      }),
    onSettled: () => invalidateFiles(qc),
  });
}

/* ---------- Trash ---------- */

type TrashItem = { kind: "file" | "project"; id: string; name: string };

/** Drop an item from the cached trash list right away; returns the previous list for rollback. */
async function removeFromTrash(qc: QueryClient, item: TrashItem): Promise<TrashList | undefined> {
  await qc.cancelQueries({ queryKey: keys.trash });
  const prev = qc.getQueryData<TrashList>(keys.trash);
  if (prev) {
    qc.setQueryData<TrashList>(keys.trash, {
      projects: item.kind === "project" ? prev.projects.filter((p) => p.id !== item.id) : prev.projects,
      files: item.kind === "file" ? prev.files.filter((f) => f.id !== item.id) : prev.files,
    });
  }
  return prev;
}

/** Restore a trashed file or project. */
export function useRestoreFromTrash() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (item: TrashItem): Promise<{ name: string }> => (item.kind === "file" ? api.restoreFile(item.id) : api.restoreProject(item.id)),
    onMutate: (item) => removeFromTrash(qc, item),
    onSuccess: (restored, item) => {
      const renamed = restored.name !== item.name ? ` as “${restored.name}”` : "";
      toast({ tone: "success", title: `Restored “${item.name}”${renamed}` });
    },
    onError: (err, item, prev) => {
      if (prev) qc.setQueryData(keys.trash, prev);
      toast({ tone: "danger", title: `Couldn't restore “${item.name}”`, description: errorMessage(err) });
    },
    onSettled: () => invalidateFiles(qc),
  });
}

/** Delete a trashed file or project for good. */
export function usePurgeFromTrash() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (item: TrashItem) => (item.kind === "file" ? api.purgeFile(item.id) : api.purgeProject(item.id)),
    onMutate: (item) => removeFromTrash(qc, item),
    onSuccess: (_d, item) => toast({ tone: "success", title: `Deleted “${item.name}” forever` }),
    onError: (err, item, prev) => {
      if (prev) qc.setQueryData(keys.trash, prev);
      toast({ tone: "danger", title: `Couldn't delete “${item.name}”`, description: errorMessage(err) });
    },
    onSettled: () => void qc.invalidateQueries({ queryKey: keys.trash }),
  });
}

export function useEmptyTrash() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: () => api.emptyTrash(),
    onSuccess: ({ removed }) => toast({ tone: "success", title: removed === 1 ? "Deleted 1 item forever" : `Deleted ${removed} items forever` }),
    onError: (err) => toast({ tone: "danger", title: "Couldn't empty the trash", description: errorMessage(err) }),
    onSettled: () => void qc.invalidateQueries({ queryKey: keys.trash }),
  });
}

export function useDuplicateFile() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (file: FileMeta) => api.duplicateFile(file.id),
    onSuccess: (copy) => toast({ tone: "success", title: `Duplicated as “${copy.name}”` }),
    onError: (err) => toast({ tone: "danger", title: "Couldn't duplicate file", description: errorMessage(err) }),
    onSettled: () => invalidateFiles(qc),
  });
}

export function useCreateFile() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ projectId, name }: { projectId: string; name?: string }) => api.createFile(projectId, { name }),
    onError: (err) => toast({ tone: "danger", title: "Couldn't create file", description: errorMessage(err) }),
    onSettled: () => invalidateFiles(qc),
  });
}

export function useCreateProject() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (input: { name: string; description?: string }) => api.createProject(input),
    onError: (err) => toast({ tone: "danger", title: "Couldn't create project", description: errorMessage(err) }),
    onSettled: () => void qc.invalidateQueries({ queryKey: keys.projects }),
  });
}

export function useUpdateProject() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, patch }: { id: string; patch: { name?: string; description?: string } }) => api.updateProject(id, patch),
    onMutate: async ({ id, patch }) => {
      await qc.cancelQueries({ queryKey: keys.project(id) });
      const prevDetail = qc.getQueryData<ProjectDetail>(keys.project(id));
      const prevList = qc.getQueryData<Project[]>(keys.projects);
      qc.setQueryData<ProjectDetail>(keys.project(id), (p) => (p ? { ...p, ...patch } : p));
      qc.setQueryData<Project[]>(keys.projects, (l) => l?.map((p) => (p.id === id ? { ...p, ...patch } : p)));
      return { prevDetail, prevList };
    },
    onError: (err, { id }, ctx) => {
      qc.setQueryData(keys.project(id), ctx?.prevDetail);
      qc.setQueryData(keys.projects, ctx?.prevList);
      toast({ tone: "danger", title: "Couldn't update project", description: errorMessage(err) });
    },
    onSettled: () => invalidateFiles(qc),
  });
}

/** Delete a project: to the trash (Undo restores it), or just unlink a linked folder. */
export function useDeleteProject() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (p: Project) => api.deleteProject(p.id),
    onMutate: async (p) => {
      await qc.cancelQueries({ queryKey: keys.projects });
      const prev = qc.getQueryData<Project[]>(keys.projects);
      qc.setQueryData<Project[]>(keys.projects, (l) => l?.filter((x) => x.id !== p.id));
      return prev;
    },
    onError: (err, p, prev) => {
      if (prev) qc.setQueryData(keys.projects, prev);
      toast({ tone: "danger", title: `Couldn't delete “${p.name}”`, description: errorMessage(err) });
    },
    onSuccess: (_d, p) => {
      qc.removeQueries({ queryKey: keys.project(p.id) });
      return p.linked
        ? toast({ tone: "success", title: `Removed “${p.name}” from the workspace`, description: `The folder stays at ${p.path}.` })
        : toast({
            tone: "success",
            title: `Moved “${p.name}” to trash`,
            duration: 6000,
            action: {
              label: "Undo",
              onClick: () => void api.restoreProject(p.id).then(() => invalidateFiles(qc), (err) => toast({ tone: "danger", title: "Couldn't restore", description: errorMessage(err) })),
            },
          });
    },
    onSettled: () => invalidateFiles(qc),
  });
}

export function useOpenFolder() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ path, ...opts }: { path: string; asFolder?: boolean; relink?: string }) => api.openFolder(path, opts),
    onSettled: () => refreshWorkspace(qc),
  });
}

export const useDirListing = (path: string | undefined, enabled: boolean) =>
  useQuery({ queryKey: ["fs", "dirs", path ?? ""], queryFn: () => api.listDirs(path), enabled, staleTime: 5_000, retry: false });

/** "Reveal in folder": open the system file manager. */
export function reveal(target: { projectId?: string; fileId?: string }, what: string): void {
  api.reveal(target).catch((err) => toast({ tone: "danger", title: `Couldn't show ${what} in its folder`, description: errorMessage(err) }));
}

export function useImportFile() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ projectId, file }: { projectId: string; file: File }) => file.text().then((text) => api.importFile(projectId, file.name, text)),
    onSuccess: (f) => toast({ tone: "success", title: `Imported “${f.name}”`, description: `Into ${f.projectName}.` }),
    onSettled: () => invalidateFiles(qc),
  });
}

export function useProjectAssets(project: string) {
  const qc = useQueryClient();
  const queryKey = keys.assets(project);
  const list = useQuery({ queryKey, queryFn: () => api.projectAssets(project), staleTime: 0, retry: false });
  const change = useMutation({
    mutationFn: async (input: File | string) => {
      if (typeof input === "string") await api.restoreAsset(project, input);
      else await api.importAsset(project, input.name, input);
    },
    onSuccess: () => qc.invalidateQueries({ queryKey }),
  });
  return { list, change };
}

export function useAssetOriginal(project: string, asset: ProjectAsset, action: "locate" | "replace") {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (file: File) => api.setOriginal(project, asset.id, asset.hash, action, file),
    onSuccess: () => qc.invalidateQueries({ queryKey: keys.assets(project) }),
    retry: false,
  });
}

/** Both operations are explicit. Never rescan or open a folder automatically on reconnect. */
export function useAssetActions(project: string, id: string, hash: string) {
  const usage = useMutation({
    mutationFn: () => api.assetUsage(project, id, hash), retry: false, networkMode: "always",
  });
  const reveal = useMutation({
    mutationFn: () => api.revealAsset(project, id), retry: false, networkMode: "always",
  });
  return { usage, reveal };
}

export function useAssetText(project: string, id: string, hash: string) {
  return useMutation({
    mutationFn: () => previewAssetText(project, id, hash), retry: false, networkMode: "always", gcTime: 0,
  });
}

/** Keep the edit bound to the revision the person inspected, including during a refresh. */
export function useUpdateAsset(project: string, asset: ProjectAsset) {
  const { id, hash, origin, attribution, license } = asset;
  const qc = useQueryClient();
  const queryKey = keys.assets(project);
  return useMutation({
    mutationFn: (metadata: AssetMetadata) => api.updateAsset(project, id, { hash, ...metadata, expected: { origin, attribution, license } }),
    retry: false,
    onSuccess: async (updated) => {
      await qc.cancelQueries({ queryKey });
      qc.setQueryData<{ assets: ProjectAsset[]; skipped: number }>(queryKey, (current) => current && ({
        ...current,
        assets: current.assets.map((asset) => asset.id === id && asset.hash === hash ? updated : asset),
      }));
    },
  });
}
