import { folderName, shortPath } from "./displayPath";
import { CopiedAnnouncement, CopyGlyph } from "./CopyGlyph";
import { useCopy } from "../lib/useCopy";
import { Button, Skeleton } from "@vangogh/ui";
import { IconFindFolder, IconLink, IconOpenFolder, IconRefresh, IconRestore, IconTrash } from "@vangogh/ui/icons";
import { useState } from "react";
import { errorMessage, reveal, useClearWorkspaceCache, useReconnectProject, useReconnectWorkspace, useRestoreBackup, useSaveWorkspace, useTrashCount, useWorkspaceSettings } from "../api/queries";
import { Link } from "../navigation";
import { plural } from "../lib/text";
import { ConfirmDialog } from "./ConfirmDialog";
import { useApp } from "../state/app";
import { FolderPicker } from "./FolderPicker";
import { SettingsGroup, SettingsRow } from "./SettingsRow";

export function ReconnectProject({ path, disabled }: { path: string; disabled?: boolean }) {
  const reconnect = useReconnectProject();
  return (
    <SettingsRow label="Linked project unavailable" desc={<>
      <code className="workspace-path">{path}</code>
      {reconnect.error && <span role="alert">{errorMessage(reconnect.error)}</span>}
    </>}>
      <Button size="sm" disabled={disabled} loading={reconnect.isPending} onClick={() => reconnect.mutate(path)}>Reconnect</Button>
    </SettingsRow>
  );
}

function storage(bytes: number | null) {
  if (bytes == null) return "Unavailable";
  if (bytes < 1024) return `${bytes} ${bytes === 1 ? "byte" : "bytes"}`;
  const power = Math.min(4, Math.floor(Math.log2(bytes) / 10));
  return `${(bytes / 1024 ** power).toLocaleString(undefined, { maximumFractionDigits: 1 })} ${["bytes", "KiB", "MiB", "GiB", "TiB"][power]}`;
}

/** Copy path confirms in place: its icon turns into a check for a moment (no toast). */
function CopyPathButton({ path }: { path: string }) {
  const { copied, copy } = useCopy("Couldn’t copy the path");
  return <>
    <Button variant="secondary" className="copy-text" icon={<CopyGlyph copied={copied} />} aria-label="Copy path" onClick={() => void copy(path)}>{copied ? "Copied" : "Copy path"}</Button>
    <CopiedAnnouncement copied={copied} />
  </>;
}

type WorkspaceSection = "location" | "storage" | "backup";
const ALL_SECTIONS: readonly WorkspaceSection[] = ["location", "storage", "backup"];

/**
 * The workspace folder, its storage and recovery. Settings shows every section; the workspace gate
 * (`gate`) shows the location as its recovery and each other section behind its own disclosure
 * (Q-04 861:1), without actions that need the missing folder.
 */
export function WorkspaceSettings({ sections = ALL_SECTIONS, gate = false }: { sections?: readonly WorkspaceSection[]; gate?: boolean } = {}) {
  const show = (section: WorkspaceSection) => sections.includes(section);
  const [picker, setPicker] = useState<"workspace" | "backup" | null>(null);
  const [confirmClear, setConfirmClear] = useState(false);
  const clear = useClearWorkspaceCache();
  const save = useSaveWorkspace();
  const restore = useRestoreBackup();
  const reconnect = useReconnectWorkspace();
  const { data, isPending, error, isFetching, refetch } = useWorkspaceSettings();
  if (isPending) return <div className="set-row"><Skeleton width="var(--ui-size-220)" /></div>;
  if (!data) return (
    <SettingsRow label="Couldn’t read workspace settings" desc={<span role="alert">{errorMessage(error)}</span>}>
      <Button size="sm" loading={isFetching} onClick={() => void refetch()}>Try again</Button>
    </SettingsRow>
  );
  return <>
    {show("location") && <>
    <div className="workspace-active" data-gate={gate || undefined}>
      <div className="workspace-active__head">
        <IconOpenFolder aria-hidden="true" />
        <div className="workspace-active__text">
          <strong>{data.root ? folderName(data.root) : "Current folder"}</strong>
          <code className="workspace-path" title={data.root || undefined}>{data.root ? shortPath(data.root) : "No folder selected"}</code>
        </div>
        <div className="workspace-actions">
          {data.root && <CopyPathButton path={data.root} />}
          <Button variant="ghost" icon={<IconFindFolder />} disabled={data.rootDisconnected} onClick={() => reveal({}, "the workspace")}>Reveal</Button>
        </div>
      </div>
      {(data.issue || (data.rootDisconnected && !gate)) && <span role="status">{data.issue || "Reconnect the original workspace folder to resume."}</span>}
      {data.readOnly && <span role="status">Workspace is read-only. Creating and linking projects requires write access to this folder.</span>}
      {data.override && <span className="u-muted">This launch uses an explicit folder or the development sandbox. It takes priority over your saved preference.</span>}
      <div className="workspace-actions">
        {data.root && data.rootDisconnected && <Button variant="primary" icon={<IconRefresh />} loading={reconnect.isPending} onClick={() => reconnect.mutate()}>Reconnect</Button>}
        {/* Hierarchy by role (DS-05 610:217): changing the folder leads; Reconnect takes the lead while disconnected. */}
        <Button variant={data.rootDisconnected ? "secondary" : "primary"} onClick={() => setPicker("workspace")}>Change workspace</Button>
        {!gate && <Button icon={<IconLink />} disabled={data.rootDisconnected || data.readOnly} onClick={() => useApp.getState().setOpenFolderOpen(true)}>Link project folder</Button>}
      </div>
      {reconnect.error && <span role="alert">{errorMessage(reconnect.error)}</span>}
      {error && <span role="alert">{errorMessage(error)}</span>}
    </div>
    {data.savedRoot && <SettingsRow label="Next normal launch" desc={<div role="status">
      <code className="workspace-path">{data.savedRoot}</code>
      {data.savedRootMissing ? "Reconnect the drive or choose another folder." :
        data.restartRequired ? "Finish active work, then restart the server without a workspace override. No files will move." : "Saved as your workspace preference."}
    </div>}>
      {data.savedRootMissing && !data.rootDisconnected && <Button size="sm" loading={isFetching} onClick={() => void refetch()}>Reconnect</Button>}
    </SettingsRow>}
    {!data.rootDisconnected && data.disconnected.map((path) => <ReconnectProject key={path} path={path} disabled={data.readOnly} />)}
    {data.readOnlyProjects?.map((path) => <SettingsRow key={path} label="Read-only project" desc={<code className="workspace-path">{path}</code>} />)}
    {!!data.readOnlyFiles?.length && <SettingsRow label="Read-only design files" desc="Restore write access to edit these files."><span className="u-num">{data.readOnlyFiles.length}</span></SettingsRow>}
    </>}
    {show("storage") && <SettingsGroup title="Storage" hideTitle={gate} aside={<span className="u-num">{storage(data.storageBytes)}</span>}>
    <p className="set-group__note">Includes hidden files. Excludes linked folders and symbolic links.</p>
    {data.storage && <>
      <SettingsRow label="Design files"><span className="u-num">{storage(data.storage.designs)}</span></SettingsRow>
      <SettingsRow label="Assets and revisions"><span className="u-num">{storage(data.storage.assets)}</span></SettingsRow>
      <SettingsRow label="Project data, history and Trash"><span className="u-num">{storage(data.storage.history)}</span></SettingsRow>
      <SettingsRow label="Other files"><span className="u-num">{storage(data.storage.other)}</span></SettingsRow>
      <SettingsRow label="Removable cache" desc={clear.error ? <span role="alert">{errorMessage(clear.error)}</span> : "Generated thumbnails and log indexes."}>
        <span className="u-num">{storage(data.storage.cache)}</span>
        <Button size="sm" disabled={!data.storage.cache || data.readOnly || data.rootDisconnected} loading={clear.isPending}
          onClick={() => setConfirmClear(true)}>Clear cache</Button>
      </SettingsRow>
      <ConfirmDialog open={confirmClear} onOpenChange={setConfirmClear} title="Clear workspace cache?"
        description="vanGogh will regenerate thumbnails and indexes when needed. Designs, assets, history and backups stay untouched."
        confirmLabel="Clear generated files" onConfirm={() => clear.mutate()} />
    </>}
    </SettingsGroup>}
    {show("backup") && <><SettingsGroup title="Backup & recovery" hideTitle={gate}>
      <SettingsRow label="Project backup" desc="Restore a copy here and keep existing files intact.">
        <Button size="sm" icon={<IconRestore />} disabled={data.rootDisconnected || data.readOnly} onClick={() => setPicker("backup")}>Restore project backup</Button>
      </SettingsRow>
      <TrashRow />
    </SettingsGroup>
    {!gate && <p className="set-group__note">Changes save automatically. Each file keeps its own version history.</p>}
    </>}
    {picker === "workspace" && <FolderPicker initialPath={data.root || undefined} title="Change workspace" label="Workspace folder"
      description="Choose an existing folder for the next normal server launch. Projects, linked folders and saved proposals stay where they are."
      confirmLabel="Save for next launch" onSubmit={save.mutateAsync} close={() => setPicker(null)} />}
    {picker === "backup" && <FolderPicker title="Restore project backup" label="Backup folder"
      description="Choose the folder containing the backed-up project. vanGogh copies it into this workspace and keeps the original IDs. Existing projects and files stay untouched."
      confirmLabel="Restore project" onSubmit={restore.mutateAsync} close={() => setPicker(null)} />}
  </>;
}

function TrashRow() {
  const n = useTrashCount();
  return (
    <SettingsRow label="Trash" desc={n ? `${plural(n, "item")} can be restored.` : "Recover deleted projects and files."}>
      <Link to="/trash" className="bui-btn" data-variant="ghost" data-size="sm">
        <IconTrash aria-hidden="true" />
        Open Trash
      </Link>
    </SettingsRow>
  );
}
