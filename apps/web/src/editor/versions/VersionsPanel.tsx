import type { VersionInfo } from "@vangogh/engine";
import { Button, Dialog, DialogContent, EmptyState, IconButton, Input, Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger, PanelHeader, ScrollArea, Skeleton } from "@vangogh/ui";
import { useQueryClient } from "@tanstack/react-query";
import { IconChevronRight, IconClock, IconClose, IconCompanion, IconEditVersion, IconHistory, IconMore, IconNameVersion, IconPlus, IconReset, IconSave, IconTrash, IconUnnameVersion } from "@vangogh/ui/icons";
import { useMemo, useState } from "react";
import { api } from "../../api";
import { errorMessage, isRunVersion, keys, useFileVersions, useNamedVersions, useVersionCompare } from "../../api/queries";
import { HoldButton } from "../../components/HoldButton";
import { plural } from "../../lib/text";
import { say } from "../messages";
import { useEditor } from "../store";
import { changedSincePrevious, exitPreview, openVersionDialog, previewVersion, restoreVersion, useVersionDialog, useVersionPreview, versionByline, versionTime, versionTitle, type VersionDialog } from "./history";

/*
 * Version history (S4.4c), Figma's right-sidebar timeline: the current version on top, named
 * versions, then the history newest first, autosaves folded into groups (Figma), "Show older"
 * pages. Selecting a version previews it read-only on the canvas (versions/history.ts); its menu names,
 * restores or purges it. vanGogh's additions: who made it (the AI run and who accepted it), and
 * purge — destructive, so it is held to confirm, one version at a time (Decision Kit).
 */

const KIND_ICON = { runAccepted: IconCompanion, runApplied: IconCompanion, checkpoint: IconClock, manual: IconSave, restore: IconReset } as const;


/** History rows: versions, with runs of unnamed autosaves folded into one group (Figma). */
type Row = { type: "version"; version: VersionInfo } | { type: "autosaves"; id: string; versions: VersionInfo[] };

export function historyRows(versions: readonly VersionInfo[]): Row[] {
  const rows: Row[] = [];
  for (const v of versions) {
    const autosave = v.kind.type === "checkpoint" && v.tags.length === 0;
    const last = rows[rows.length - 1];
    if (autosave && last?.type === "autosaves") last.versions.push(v);
    else if (autosave) rows.push({ type: "autosaves", id: v.id, versions: [v] });
    else rows.push({ type: "version", version: v });
  }
  // A lone autosave is a plain row.
  return rows.map((r) => (r.type === "autosaves" && r.versions.length === 1 ? { type: "version", version: r.versions[0]! } : r));
}

export function VersionsPanel({ fileId }: { fileId: string }) {
  const close = () => {
    exitPreview();
    useEditor.getState().setVersionsPanel(false);
  };
  const versions = useFileVersions(fileId);
  const named = useNamedVersions(fileId);
  const preview = useVersionPreview((s) => s.preview);
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set());
  const all = useMemo(() => versions.data?.pages.flatMap((p) => p.versions) ?? [], [versions.data]);
  const rows = useMemo(() => historyRows(all), [all]);
  const byId = useMemo(() => new Map(all.map((v) => [v.id, v])), [all]);
  const olderNamed = useMemo(() => (versions.isPending ? [] : (named.data ?? []).filter((n) => !byId.has(n.version))), [named.data, byId, versions.isPending]);
  const selected = preview?.version.id ?? null;
  const select = (v: VersionInfo) => void previewVersion(fileId, v);

  const row = (v: VersionInfo, nested = false) => (
    <VersionRow
      key={v.id}
      fileId={fileId}
      version={v}
      nested={nested}
      selected={selected === v.id}
      onSelect={() => select(v)}
    />
  );

  return (
    <aside className="right-panel versions-panel" aria-label="Version history">
      <PanelHeader
        title="Version history"
        actions={
          <>
            <IconButton label="Save to version history" shortcut="Mod+Alt+S" icon={<IconPlus />} size="sm" onClick={() => openVersionDialog({ kind: "save" })} />
            <IconButton label="Close version history" icon={<IconClose />} size="sm" onClick={close} />
          </>
        }
      />
      <ScrollArea className="right-panel__scroll">
        <div className="vh-list" aria-label="Versions">
          <div className="vh-row vh-row--current" data-selected={!selected || undefined}>
            <button type="button" className="vh-row__main" aria-current={!selected || undefined} onClick={exitPreview}>
              <span className="vh-row__dot" aria-hidden="true" />
              <span className="vh-row__text">
                <span className="vh-row__title">Current version</span>
              </span>
            </button>
          </div>
          {/* Named versions are rows of the timeline (Figma); ones older than the pages shown stay in reach here. */}
          {olderNamed.length ? (
            <>
              <p className="vh-label">Older named versions</p>
              {olderNamed.map((n) => (
                <NamedOnly key={n.id} fileId={fileId} name={n.name} versionId={n.version} selected={selected === n.version} />
              ))}
            </>
          ) : null}
          {versions.isPending ? (
            <div className="vh-skeleton" aria-label="Loading versions">
              {[0, 1, 2].map((i) => (
                <Skeleton key={i} height="var(--ui-size-36)" radius="var(--ui-size-6)" />
              ))}
            </div>
          ) : versions.isError ? (
            <p className="vh-note" role="alert">Couldn't load the history: {errorMessage(versions.error)}</p>
          ) : rows.length === 0 ? (
            <EmptyState icon={<IconHistory />} title="No versions yet" description="vanGogh saves one when you accept AI changes, pause for 3 minutes, or close the file." />
          ) : (
            <>
              <p className="vh-label">History</p>
              {rows.map((r) =>
                r.type === "version" ? (
                  row(r.version)
                ) : (
                  <div key={r.id} className="vh-group">
                    <button
                      type="button"
                      className="vh-group__head"
                      aria-expanded={open.has(r.id)}
                      onClick={() => setOpen((o) => (o.has(r.id) ? new Set([...o].filter((x) => x !== r.id)) : new Set([...o, r.id])))}
                    >
                      <IconChevronRight className="vh-group__chevron" data-open={open.has(r.id) || undefined} aria-hidden="true" />
                      <span>{plural(r.versions.length, "autosave")}</span>
                      <span className="vh-row__meta u-num">{versionTime(r.versions[0]!)}</span>
                    </button>
                    {open.has(r.id) ? r.versions.map((v) => row(v, true)) : null}
                  </div>
                ),
              )}
              {versions.hasNextPage ? (
                <Button variant="ghost" size="sm" className="vh-more" loading={versions.isFetchingNextPage} onClick={() => void versions.fetchNextPage()}>
                  Show older
                </Button>
              ) : null}
            </>
          )}
        </div>
      </ScrollArea>
    </aside>
  );
}

/** A named version whose version isn't loaded yet (older than the pages shown). */
function NamedOnly({ fileId, name, versionId, selected }: { fileId: string; name: string; versionId: string; selected: boolean }) {
  const select = () =>
    void api.getVersion(fileId, versionId).then(
      (v) => previewVersion(fileId, v),
      (err: unknown) => say({ tone: "failed", text: "Couldn't open that version.", detail: errorMessage(err) }),
    );
  return (
    <div className="vh-row" data-selected={selected || undefined} data-named>
      <button type="button" className="vh-row__main" aria-current={selected || undefined} onClick={select}>
        <IconSave className="vh-row__icon" aria-hidden="true" />
        <span className="vh-row__text">
          <span className="vh-row__title u-truncate">{name}</span>
        </span>
      </button>
    </div>
  );
}

function VersionRow({ fileId, version: v, nested, selected, onSelect }: { fileId: string; version: VersionInfo; nested: boolean; selected: boolean; onSelect: () => void }) {
  const Icon = KIND_ICON[v.kind.type];
  const compare = useVersionCompare(fileId, selected ? v.id : null);
  const tag = v.tags[0];
  const description = tag?.description || (tag ? "" : v.summary.split("\n").slice(1).join(" ").trim());
  return (
    <div className="vh-row" data-selected={selected || undefined} data-nested={nested || undefined} data-named={!!tag || undefined}>
      <button type="button" className="vh-row__main" aria-current={selected || undefined} onClick={onSelect}>
        <Icon className="vh-row__icon" aria-hidden="true" data-kind={v.kind.type} />
        <span className="vh-row__text">
          <span className="vh-row__title u-truncate">{versionTitle(v)}</span>
          {description ? <span className="vh-row__desc">{description}</span> : null}
          <span className="vh-row__meta u-truncate">
            {versionByline(v)} · {versionTime(v)}
          </span>
          {selected && compare.data ? <span className="vh-row__meta u-num">{changedSincePrevious(compare.data)}</span> : null}
        </span>
      </button>
      <Menu>
        <MenuTrigger asChild>
          <IconButton label={`Version actions: ${versionTitle(v)}`} icon={<IconMore />} size="sm" tooltip={false} className="vh-row__menu" />
        </MenuTrigger>
        <MenuContent align="end">
          {tag ? (
            <>
              <MenuItem icon={<IconEditVersion />} onSelect={() => openVersionDialog({ kind: "rename", version: v })}>Edit version info</MenuItem>
              <MenuItem
                icon={<IconUnnameVersion />}
                onSelect={() =>
                  void api.deleteNamedVersion(useEditor.getState().projectId ?? "", tag.id).then(
                    () => say({ tone: "done", text: `Removed the name “${tag.name}”. The version stays.` }),
                    (err: unknown) => say({ tone: "failed", text: "Couldn't remove the name.", detail: errorMessage(err) }),
                  )
                }
              >
                Delete version info
              </MenuItem>
            </>
          ) : (
            <MenuItem icon={<IconNameVersion />} onSelect={() => openVersionDialog({ kind: "name", version: v })}>Name this version</MenuItem>
          )}
          <MenuItem icon={<IconReset />} onSelect={() => void restoreVersion(fileId, v)}>
            Restore this version
          </MenuItem>
          <MenuSeparator />
          <MenuItem icon={<IconTrash />} onSelect={() => openVersionDialog({ kind: "purge", version: v })}>
            Purge this version…
          </MenuItem>
        </MenuContent>
      </Menu>
    </div>
  );
}

/** The open version dialog (the panel's menus, ⌥⌘S, File ▸ Save to version history). */
export function VersionDialogs({ fileId, projectId }: { fileId: string; projectId: string }) {
  const dialog = useVersionDialog((s) => s.dialog);
  const onClose = () => openVersionDialog(null);
  if (!dialog) return null;
  if (dialog.kind === "purge") return <PurgeDialog fileId={fileId} projectId={projectId} version={dialog.version} onClose={onClose} />;
  return <NameDialog fileId={fileId} projectId={projectId} dialog={dialog} onClose={onClose} />;
}

/** Save to version history (⌥⌘S) / Name this version / Edit version info: a title and a description (Figma). */
function NameDialog({ fileId, projectId, dialog, onClose }: { fileId: string; projectId: string; dialog: Exclude<VersionDialog, { kind: "purge" }>; onClose: () => void }) {
  const tag = dialog.kind === "rename" ? dialog.version.tags[0] : undefined;
  const [name, setName] = useState(tag?.name ?? "");
  const [description, setDescription] = useState(tag?.description ?? "");
  const [busy, setBusy] = useState(false);
  const qc = useQueryClient();
  const title = dialog.kind === "save" ? "Save to version history" : dialog.kind === "name" ? "Name this version" : "Edit version info";
  const submit = async () => {
    if (busy || (dialog.kind !== "save" && !name.trim())) return;
    setBusy(true);
    try {
      const body = { name: name.trim(), description: description.trim() };
      if (dialog.kind === "save") {
        const saved = await api.saveVersion(fileId, body.name ? body : {});
        say(saved.created ? { tone: "done", text: body.name ? `Saved “${body.name}”` : "Saved a version" } : { tone: "info", text: body.name ? `Nothing changed since the last version; it is named “${body.name}”.` : "Nothing changed since the last version." });
      } else if (dialog.kind === "name") {
        await api.nameVersion(projectId, { version: dialog.version.id, ...body });
      } else if (tag) {
        await api.renameNamedVersion(projectId, tag.id, body);
      }
      void qc.invalidateQueries({ queryKey: keys.versions(fileId) });
      onClose();
    } catch (err) {
      say({ tone: "failed", text: "Couldn't save the version.", detail: errorMessage(err), ttl: 6000 });
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent
        title={title}
        width="small"
        footer={
          <>
            <Button variant="ghost" onClick={onClose}>
              Cancel
            </Button>
            <Button variant="primary" loading={busy} disabled={dialog.kind !== "save" && !name.trim()} onClick={() => void submit()}>
              Save
            </Button>
          </>
        }
      >
        <form
          className="vh-form"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <label className="vh-form__field">
            <span>Title</span>
            <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder={dialog.kind === "save" ? "Optional" : undefined} aria-label="Title" />
          </label>
          <label className="vh-form__field">
            <span>Description</span>
            <textarea className="vh-form__desc" value={description} rows={3} onChange={(e) => setDescription(e.target.value)} aria-label="Description" />
          </label>
          <button type="submit" hidden />
        </form>
      </DialogContent>
    </Dialog>
  );
}

/** Purge: gone for good, so it is held to confirm (Decision Kit), with what it does not cover. */
function PurgeDialog({ fileId, projectId, version, onClose }: { fileId: string; projectId: string; version: VersionInfo; onClose: () => void }) {
  const qc = useQueryClient();
  const purge = async () => {
    try {
      if (useVersionPreview.getState().preview) exitPreview(); // ids change: what is shown may be gone
      const r = await api.purgeVersion(projectId, version.id);
      await qc.invalidateQueries({ queryKey: keys.versions(fileId) });
      say({ tone: "done", text: `Version purged: ${versionTitle(version)}${r.namesRemoved.length ? ` (and its ${plural(r.namesRemoved.length, "name")})` : ""}` });
    } catch (err) {
      say({ tone: "failed", text: "Couldn't purge that version.", detail: errorMessage(err), ttl: 6000 });
    }
    onClose();
  };
  return (
    <Dialog open onOpenChange={(o) => !o && onClose()}>
      <DialogContent
        title="Purge this version?"
        width="small"
        footer={
          <>
            <Button variant="secondary" onClick={onClose}>
              Cancel
            </Button>
            <HoldButton label={`Hold to purge “${versionTitle(version)}”`} size="md" icon={<IconTrash />} onConfirm={() => void purge()} onEarlyRelease={(k) => say({ tone: "info", text: k === "early" ? "Released early. Nothing was purged." : k === "reading" ? "A beat to read it first." : "Press and hold to purge." })}>
              Hold to purge
            </HoldButton>
          </>
        }
      >
        <p className="vh-purge">
          <strong className="u-truncate">{versionTitle(version)}</strong>
          It is removed from this project's history for good and can't be restored. Content that other versions also have stays in them, and copies outside the history are not touched: the live file and its undo history, AI drafts and run logs, the trash, backups and synced copies of the project folder.
        </p>
      </DialogContent>
    </Dialog>
  );
}

/** In a session's transcript: the version an applied run recorded, one click from its preview. */
export function RunVersionLink({ fileId, runId }: { fileId: string; runId: string }) {
  const versions = useFileVersions(fileId);
  const version = versions.data?.pages.flatMap((p) => p.versions).find((v) => isRunVersion(v, runId));
  if (!version) return null;
  return (
    <button
      type="button"
      className="msg__version"
      onClick={() => {
        useEditor.getState().setVersionsPanel(true);
        void previewVersion(fileId, version);
      }}
    >
      <IconHistory aria-hidden="true" /> Version
    </button>
  );
}
