import { Link, useNavigate } from "../navigation";
import { ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuSeparator, ContextMenuTrigger, IconButton, Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger } from "@vangogh/ui";
import { IconDuplicate, IconExternal, IconFindFolder, IconGrid, IconMore, IconPencil, IconStar, IconTrash } from "@vangogh/ui/icons";
import { useId, useState, type ReactNode } from "react";
import type { FileMeta, FileStatus } from "../api";
import { reveal, useDeleteFile, useDuplicateFile, useUpdateFile } from "../api/queries";
import { plural } from "../lib/text";
import { relativeTime } from "../lib/time";
import { useApp, type FileSort } from "../state/app";
import { ConfirmDialog } from "./ConfirmDialog";
import { RenameField } from "./RenameField";
import { Thumbnail } from "./Thumbnail";

type Action = "open" | "newTab" | "screens" | "reveal" | "rename" | "duplicate" | "star" | "delete";

function useFileActions(file: FileMeta) {
  const navigate = useNavigate();
  const update = useUpdateFile();
  const duplicate = useDuplicateFile();
  const del = useDeleteFile();
  const [renaming, setRenaming] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);

  const run = (a: Action) => {
    switch (a) {
      case "open":
        void navigate({ to: "/files/$fileId", params: { fileId: file.id } });
        break;
      case "newTab":
        window.open(`/files/${encodeURIComponent(file.id)}`, "_blank", "noopener");
        break;
      case "screens":
        void navigate({ to: "/files/$fileId/screens", params: { fileId: file.id } });
        break;
      case "reveal":
        reveal({ fileId: file.id }, `“${file.name}”`);
        break;
      case "rename":
        setRenaming(true);
        break;
      case "duplicate":
        duplicate.mutate(file);
        break;
      case "star":
        update.mutate({ id: file.id, patch: { starred: !file.starred } });
        break;
      case "delete":
        setConfirmDelete(true);
        break;
    }
  };

  const items = (Item: typeof MenuItem | typeof ContextMenuItem, Sep: () => ReactNode) => (
    <>
      <Item icon={<IconExternal />} onSelect={() => run("open")}>Open</Item>
      <Item icon={<IconExternal />} onSelect={() => run("newTab")}>Open in new tab</Item>
      <Item icon={<IconGrid />} onSelect={() => run("screens")}>Screens</Item>
      <Item icon={<IconFindFolder />} onSelect={() => run("reveal")}>Reveal in folder</Item>
      <Sep />
      <Item icon={<IconPencil />} shortcut="Mod+R" onSelect={() => run("rename")}>Rename</Item>
      <Item icon={<IconDuplicate />} onSelect={() => run("duplicate")}>Duplicate</Item>
      <Item icon={<IconStar />} onSelect={() => run("star")}>{file.starred ? "Remove from starred" : "Add to starred"}</Item>
      <Sep />
      <Item icon={<IconTrash />} tone="danger" onSelect={() => run("delete")}>Move to trash</Item>
    </>
  );

  const dialogs = (
    <ConfirmDialog
      open={confirmDelete}
      onOpenChange={setConfirmDelete}
      title={`Move “${file.name}” to trash?`}
      description="You can restore it from Trash."
      confirmLabel="Move to trash"
      onConfirm={() => del.mutate(file)}
    />
  );

  return { run, items, dialogs, renaming, setRenaming, rename: (name: string) => update.mutate({ id: file.id, patch: { name } }) };
}

function FileName({
  file,
  renaming,
  onRename,
  onDone,
  link,
}: {
  file: FileMeta;
  renaming: boolean;
  onRename: (n: string) => void;
  onDone: () => void;
  /** Render the name as the card's link (focusable; F2 / ⌘R renames). */
  link?: { describedBy: string; onRenameKey: () => void };
}) {
  if (renaming)
    return (
      <RenameField
        className="file-card__name"
        value={file.name}
        ariaLabel="File name"
        onCommit={(n) => {
          onRename(n);
          onDone();
        }}
        onCancel={onDone}
      />
    );
  if (link) {
    return (
      <Link
        to="/files/$fileId"
        params={{ fileId: file.id }}
        className="file-card__name file-card__link u-truncate"
        title={file.name}
        aria-describedby={link.describedBy}
        onClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === "F2" || ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "r")) {
            e.preventDefault();
            link.onRenameKey();
          }
        }}
      >
        {file.name}
      </Link>
    );
  }
  return <span className="file-card__name u-truncate" title={file.name}>{file.name}</span>;
}

/**
 * Work on the file as plain semantic text on the meta line (Q-01): no badge, so every card keeps
 * the same row track. Home leaves out the review count, which its session surface already states.
 */
function StatusText({ status, review = true }: { status: FileStatus | undefined; review?: boolean }) {
  if (!status) return null;
  const parts = [
    status.runningRuns ? <span key="ai" data-tone="ai">AI working</span> : null,
    review && status.pendingSuggestions ? <span key="review" data-tone="review">{status.pendingSuggestions} to review</span> : null,
    status.openComments ? <span key="comments">{plural(status.openComments, "comment")}</span> : null,
  ].filter(Boolean);
  if (!parts.length) return null;
  return <span className="file-status">{parts}</span>;
}

/** The time the active sort orders by, then project and screens, on one line (Atelier 271:1). */
export function fileMeta(file: FileMeta, sort: FileSort, showProject: boolean): string {
  const when = sort === "lastViewed" && file.lastOpenedAt ? `Viewed ${relativeTime(file.lastOpenedAt)}` : `Edited ${relativeTime(file.updatedAt)}`;
  return [when, showProject ? file.projectName : null, file.screenCount ? plural(file.screenCount, "screen") : null].filter(Boolean).join(" · ");
}

interface FileCardProps {
  file: FileMeta;
  showProject?: boolean;
  status?: FileStatus;
  /** Show the pending-review count (Home leaves it to its session surface). */
  showReview?: boolean;
  /** A compact row for a file with no preview, next to others without one (Q-01 725:1). */
  compact?: boolean;
}

export function FileCard({ file, showProject = true, status, showReview = true, compact }: FileCardProps) {
  const a = useFileActions(file);
  const sort = useApp((s) => s.fileSort);
  const meta = fileMeta(file, sort, showProject);
  const uid = useId();
  // The file name is the card's one link and tab stop; it stretches over the whole card, so the
  // thumbnail, meta and card body open the file too. Star and More sit above it as their own targets.
  return (
    <>
      <ContextMenu>
        <ContextMenuTrigger asChild>
          <div className="file-card tile" data-compact={compact || undefined} data-renaming={a.renaming || undefined}>
            <div className="file-card__thumb">
              <Thumbnail src={file.thumbnailUrl} />
            </div>
            <div className="file-card__info">
              <div className="file-card__text">
                <FileName file={file} renaming={a.renaming} onRename={a.rename} onDone={() => a.setRenaming(false)} link={{ describedBy: `${uid}-meta`, onRenameKey: () => a.run("rename") }} />
                <span className="file-card__meta u-truncate" id={`${uid}-meta`} title={meta}>
                  <StatusText status={status} review={showReview} />
                  {meta}
                </span>
              </div>
              <div className="file-card__actions">
                <IconButton
                  label={file.starred ? "Remove from starred" : "Add to starred"}
                  icon={<IconStar />}
                  size="sm"
                  tooltip={false}
                  className="file-card__star"
                  data-on={file.starred || undefined}
                  aria-pressed={file.starred}
                  onClick={(e) => {
                    e.stopPropagation();
                    a.run("star");
                  }}
                />
                <Menu>
                  <MenuTrigger asChild>
                    <IconButton label="File actions" icon={<IconMore />} size="sm" tooltip={false} className="file-card__more" onClick={(e) => e.stopPropagation()} />
                  </MenuTrigger>
                  <MenuContent align="end" onClick={(e) => e.stopPropagation()}>
                    {a.items(MenuItem, MenuSeparator)}
                  </MenuContent>
                </Menu>
              </div>
            </div>
          </div>
        </ContextMenuTrigger>
        <ContextMenuContent>{a.items(ContextMenuItem, ContextMenuSeparator)}</ContextMenuContent>
      </ContextMenu>
      {a.dialogs}
    </>
  );
}

export function FileRow({ file, showProject = true, status, showReview = true }: Omit<FileCardProps, "compact">) {
  const a = useFileActions(file);
  return (
    <>
      <ContextMenu>
        <ContextMenuTrigger asChild>
          <div
            className="file-row tile"
            role="row"
            tabIndex={0}
            onClick={() => !a.renaming && a.run("open")}
            // Only the row's own Enter opens the file: Enter on its ⋯ button or in its menus
            // (which bubble here through portals) belongs to them.
            onKeyDown={(e) => e.key === "Enter" && e.target === e.currentTarget && !a.renaming && a.run("open")}
          >
            <div className="file-row__thumb" role="cell">
              <Thumbnail src={file.thumbnailUrl} />
            </div>
            <div className="file-row__name" role="cell">
              <FileName file={file} renaming={a.renaming} onRename={a.rename} onDone={() => a.setRenaming(false)} />
              {file.starred ? <IconStar className="file-row__staricon" aria-label="Starred" /> : null}
              <StatusText status={status} review={showReview} />
            </div>
            {showProject ? <div className="file-row__cell u-muted u-truncate" role="cell">{file.projectName}</div> : null}
            <div className="file-row__cell u-muted u-num" role="cell">{file.screenCount || "—"}</div>
            <div className="file-row__cell u-muted" role="cell">{relativeTime(file.lastOpenedAt)}</div>
            <div className="file-row__cell u-muted" role="cell">{relativeTime(file.updatedAt)}</div>
            <div role="cell">
              <Menu>
                <MenuTrigger asChild>
                  <IconButton label="File actions" icon={<IconMore />} size="sm" tooltip={false} onClick={(e) => e.stopPropagation()} />
                </MenuTrigger>
                <MenuContent align="end" onClick={(e) => e.stopPropagation()}>
                  {a.items(MenuItem, MenuSeparator)}
                </MenuContent>
              </Menu>
            </div>
          </div>
        </ContextMenuTrigger>
        <ContextMenuContent>{a.items(ContextMenuItem, ContextMenuSeparator)}</ContextMenuContent>
      </ContextMenu>
      {a.dialogs}
    </>
  );
}
