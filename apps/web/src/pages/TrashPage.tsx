import { Button, EmptyState, IconButton, Menu, MenuContent, MenuItem, MenuTrigger, Skeleton } from "@vangogh/ui";
import { IconFolder, IconMore, IconPage, IconReset, IconTrash } from "@vangogh/ui/icons";
import { useState } from "react";
import type { TrashedFile, TrashedProject } from "../api";
import { errorMessage, useEmptyTrash, usePurgeFromTrash, useRestoreFromTrash, useTrash } from "../api/queries";
import { PageHeader } from "../components/AppLayout";
import { CollectionEmpty, LinkButton } from "../components/CollectionEmpty";
import { ConfirmDialog } from "../components/ConfirmDialog";
import { EmptyTrashDialog } from "../components/EmptyTrashDialog";
import { plural } from "../lib/text";
import { relativeTime } from "../lib/time";

type Item = { kind: "file"; data: TrashedFile } | { kind: "project"; data: TrashedProject };

function detail(item: Item): string {
  if (item.kind === "project") return `Project · ${plural(item.data.fileCount, "file")}`;
  const f = item.data;
  return `${f.projectName} · ${f.screenCount ? plural(f.screenCount, "screen") : plural(f.pageCount, "page")}`;
}

/** Newest deletion first, projects and files together. */
function byDeletion(a: Item, b: Item): number {
  return b.data.deletedAt.localeCompare(a.data.deletedAt) || a.data.name.localeCompare(b.data.name);
}

/**
 * Trash (docs/15 § Routes, Atelier 265:1134): deleted projects and files wait here until they are
 * restored or deleted forever. Files go back into their project with the same id, so comments,
 * sessions and AI runs still apply. Restore stays visible; permanent deletion is in More.
 */
export function TrashPage() {
  const trash = useTrash();
  const restore = useRestoreFromTrash();
  const purge = usePurgeFromTrash();
  const empty = useEmptyTrash();
  const [confirm, setConfirm] = useState<Item | null>(null);
  const [emptying, setEmptying] = useState(false);

  const projects = trash.data?.projects.length ?? 0;
  const files = trash.data?.files.length ?? 0;
  const items: Item[] = trash.data
    ? [...trash.data.projects.map((data) => ({ kind: "project" as const, data })), ...trash.data.files.map((data) => ({ kind: "file" as const, data }))].sort(byDeletion)
    : [];
  const busy = (item: Item, m: typeof restore | typeof purge) => m.isPending && m.variables?.id === item.data.id && m.variables.kind === item.kind;

  return (
    <div className="page">
      <PageHeader title="Trash" subtitle={items.length ? "Items stay here until you delete them." : undefined}>
        {items.length ? (
          <Button variant="secondary" className="trash-empty" loading={empty.isPending} onClick={() => setEmptying(true)}>
            Empty trash
          </Button>
        ) : null}
      </PageHeader>

      {trash.isPending ? (
        <div className="trash-list" aria-busy="true" aria-label="Loading trash">
          {[0, 1, 2].map((i) => (
            <div key={i} className="trash-row">
              <Skeleton width="var(--ui-size-16)" height="var(--ui-size-16)" />
              <div className="trash-row__text">
                <Skeleton width="40%" height="var(--ui-size-10)" />
                <Skeleton width="25%" height="var(--ui-size-8)" />
              </div>
            </div>
          ))}
        </div>
      ) : trash.isError ? (
        <EmptyState
          title="Couldn't load the trash"
          description={errorMessage(trash.error)}
          action={
            <Button variant="secondary" onClick={() => void trash.refetch()}>
              Try again
            </Button>
          }
        />
      ) : !items.length ? (
        <CollectionEmpty action={<LinkButton to="/all-files">All files</LinkButton>}>You can restore deleted files and projects here.</CollectionEmpty>
      ) : (
        <div className="trash-list" role="list" aria-label="Deleted items">
          {items.map((item) => (
            <div key={`${item.kind}:${item.data.id}`} className="trash-row" role="listitem" data-kind={item.kind}>
              <span className="trash-row__icon" aria-hidden="true">
                {item.kind === "project" ? <IconFolder /> : <IconPage />}
              </span>
              <div className="trash-row__text">
                <span className="trash-row__name u-truncate" title={item.data.name}>
                  {item.data.name}
                </span>
                <span className="trash-row__meta u-truncate">
                  {detail(item)} · <time dateTime={item.data.deletedAt} title={new Date(item.data.deletedAt).toLocaleString()}>Deleted {relativeTime(item.data.deletedAt)}</time>
                </span>
              </div>
              <div className="trash-row__actions">
                <Button
                  variant="secondary"
                  size="sm"
                  icon={<IconReset />}
                  loading={busy(item, restore)}
                  disabled={busy(item, purge)}
                  onClick={() => restore.mutate({ kind: item.kind, id: item.data.id, name: item.data.name })}
                >
                  Restore
                </Button>
                <Menu>
                  <MenuTrigger asChild>
                    <IconButton label={`More for “${item.data.name}”`} icon={<IconMore />} size="sm" tooltip={false} disabled={busy(item, restore) || busy(item, purge)} />
                  </MenuTrigger>
                  <MenuContent align="end">
                    <MenuItem icon={<IconTrash />} tone="danger" onSelect={() => setConfirm(item)}>
                      Delete forever…
                    </MenuItem>
                  </MenuContent>
                </Menu>
              </div>
            </div>
          ))}
        </div>
      )}

      <ConfirmDialog
        open={confirm !== null}
        onOpenChange={(o) => !o && setConfirm(null)}
        title={`Delete “${confirm?.data.name ?? ""}” forever?`}
        description={
          confirm?.kind === "project"
            ? "The project folder and everything in it will be deleted from disk. This can't be undone."
            : "The file, its comments and its AI history will be deleted from disk. This can't be undone."
        }
        confirmLabel="Delete forever"
        onConfirm={() => confirm && purge.mutate({ kind: confirm.kind, id: confirm.data.id, name: confirm.data.name })}
      />
      <EmptyTrashDialog open={emptying} onOpenChange={setEmptying} projects={projects} files={files} onConfirm={() => empty.mutate()} />
    </div>
  );
}
