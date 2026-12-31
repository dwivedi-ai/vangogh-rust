import type { LibraryItem, LibrarySummary } from "@vangogh/engine";
import { Button, ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuTrigger, Dialog, DialogPanel, EmptyState, IconButton, Input, ScrollArea, Skeleton, Tabs, TabsContent, TabsList, TabsTrigger } from "@vangogh/ui";
import { useNavigate } from "../../navigation";
import { IconArrowLeft, IconChevronRight, IconClose, IconExternal, IconLibrary, IconRemoveLibrary, IconSearch, IconSwap } from "@vangogh/ui/icons";
import { useMemo, useState } from "react";
import { errorMessage, useFile, useLibraries, useLibraryPreview } from "../../api/queries";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { disableLibrary, enableLibrary } from "./actions";
import { itemCounts, kindIcon } from "./itemDisplay";
import { enabledLibraries } from "./model";
import { PublishView } from "./PublishView";
import { SwapLibraryView } from "./SwapLibraryView";
import { NoteReader, ResearchNotes } from "./ResearchNotes";
import { useLibrariesModal, type LibrariesTab } from "./state";
import { useLibraryStatus } from "./status";
import { ReviewUpdate, UpdatesView } from "./UpdatesView";
import { titleIfTruncated } from "../../lib/text";

/*
 * The Libraries modal (⌥3; Figma § 11): this file as a library (Publish), the libraries this file
 * uses and the workspace's others (Add to file / Remove), updates of the ones it uses (Updates),
 * and the project's research notes (Research: the project's other library — what it learned).
 * Nothing here interrupts: updates wait in their tab, signalled by a quiet dot.
 */

export function LibrariesModal() {
  const open = useLibrariesModal((s) => s.open);
  const hide = useLibrariesModal((s) => s.hide);
  return (
    <Dialog open={open} onOpenChange={(o) => !o && hide()}>
      {open ? (
        <DialogPanel title="Libraries" description="Publish this file's components, styles and variables; use other files' libraries; take their updates." className="libs" onOpenAutoFocus={keepOwnFocus}>
          <LibrariesBody />
        </DialogPanel>
      ) : null}
    </Dialog>
  );
}

/** The view focuses its own first field (search, description); otherwise the dialog itself, not its Close button. */
function keepOwnFocus(e: Event) {
  const content = e.target as HTMLElement;
  e.preventDefault();
  if (!content.contains(document.activeElement)) content.focus();
}

function LibrariesBody() {
  const { tab, view, setTab, setView, hide } = useLibrariesModal();
  const status = useLibraryStatus();
  // A library, an update under review, a note: Back to the tab's list (the publish form has Cancel).
  const back =
    view.kind === "library" || view.kind === "review" || view.kind === "note"
      ? () => setView({ kind: "list" })
      : view.kind === "swap"
        ? () => setView(view.to ? { kind: "swap", file: view.file } : { kind: "library", file: view.file })
        : null;
  // 737:1 / 745:135: the tabs and Close share the first row (the dialog's name is its first tab; no title above it).
  return (
    <Tabs value={tab} onValueChange={(v) => setTab(v as LibrariesTab)} className="libs__frame">
      <header className="libs__head">
        {back ? <IconButton label="Back" icon={<IconArrowLeft />} tooltip={false} onClick={back} /> : null}
        <TabsList variant="page" className="libs__tabs" aria-label="Libraries sections">
          <TabsTrigger value="libraries">Libraries</TabsTrigger>
          <TabsTrigger value="updates">
            Updates{status.changed ? <span className="libs__count">{status.changed}</span> : null}
          </TabsTrigger>
          <TabsTrigger value="research">Research</TabsTrigger>
        </TabsList>
        <IconButton label="Close" icon={<IconClose />} tooltip={false} onClick={hide} />
      </header>
        <TabsContent value="libraries" className="libs__pane">
          {view.kind === "publish" ? (
            <PublishView />
          ) : view.kind === "library" ? (
            <LibraryDetail file={view.file} />
          ) : view.kind === "swap" ? (
            <SwapLibraryView from={view.file} to={view.to} />
          ) : (
            <LibrariesList />
          )}
        </TabsContent>
        <TabsContent value="updates" className="libs__pane">
          {view.kind === "review" ? <ReviewUpdate file={view.file} itemKey={view.key} /> : <UpdatesView />}
        </TabsContent>
        <TabsContent value="research" className="libs__pane">
          <ScrollArea className="libs__scroll">{view.kind === "note" ? <NoteReader id={view.id} /> : <ResearchNotes onOpen={(id) => setView({ kind: "note", id })} />}</ScrollArea>
        </TabsContent>
    </Tabs>
  );
}

/* ---------- Libraries: this file, the ones it uses, the workspace's ---------- */

function LibrariesList() {
  const fileId = useEditor((s) => s.fileId);
  const libs = useLibraries(true, true);
  const enabled = useDoc((s) => (s.doc ? enabledLibraries(s.doc) : []));
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  const matches = (l: { fileName: string; projectName?: string; items?: readonly LibraryItem[] }) =>
    !q || l.fileName.toLowerCase().includes(q) || (l.projectName ?? "").toLowerCase().includes(q) || (l.items ?? []).some((i) => i.name.toLowerCase().includes(q));
  const byId = useMemo(() => new Map((libs.data ?? []).map((l) => [l.fileId, l])), [libs.data]);
  const used = enabled.filter((e) => e.fileKey !== fileId);
  const usedIds = new Set(used.map((e) => e.fileKey));
  const others = (libs.data ?? []).filter((l) => l.fileId !== fileId && !usedIds.has(l.fileId) && matches(l));
  return (
    <>
      <div className="libs__search">
        <Input icon={<IconSearch />} placeholder="Search libraries" aria-label="Search libraries" value={query} onChange={(e) => setQuery(e.target.value)} onKeyDown={(e) => e.key === "Escape" && query && (e.stopPropagation(), setQuery(""))} />
      </div>
      <ScrollArea className="libs__scroll">
        <ThisFile />
        <section className="libs__section" aria-label="Libraries in this file">
          <h3 className="libs__section-title">Added to this file</h3>
          {used.length === 0 ? <p className="libs__note">No libraries yet. Add one below to use its components, styles and variables here.</p> : null}
          {used
            .filter((e) => matches({ fileName: e.name, ...(byId.get(e.fileKey) ?? {}) }))
            .map((e) => {
              const lib = byId.get(e.fileKey);
              return <LibraryRow key={e.fileKey} file={e.fileKey} name={lib?.fileName ?? e.name} lib={lib} added loading={libs.isLoading} />;
            })}
        </section>
        <section className="libs__section" aria-label="Workspace libraries">
          <h3 className="libs__section-title">In this workspace</h3>
          {libs.isLoading ? (
            <Skeleton width="100%" height="var(--ui-size-44)" />
          ) : libs.isError ? (
            <div className="libs__error" role="alert">
              <span>Couldn't load the libraries. {errorMessage(libs.error)}</span>
              <Button onClick={() => void libs.refetch()}>
                Try again
              </Button>
            </div>
          ) : others.length ? (
            others.map((l) => <LibraryRow key={l.fileId} file={l.fileId} name={l.fileName} lib={l} added={false} loading={false} />)
          ) : (
            <p className="libs__note">{q ? `No library matches “${query.trim()}”.` : "No other file in this workspace has published a library yet."}</p>
          )}
        </section>
      </ScrollArea>
    </>
  );
}

/** This file as a library: its state and Publish (disabled, with the reason, when there is nothing to publish). */
function ThisFile() {
  const fileId = useEditor((s) => s.fileId);
  const file = useFile(fileId ?? "");
  const preview = useLibraryPreview(fileId, true);
  const setView = useLibrariesModal((s) => s.setView);
  const published = useLibrariesModal((s) => s.published);
  const p = preview.data;
  const n = p?.changes.length ?? 0;
  const state = preview.isLoading
    ? null
    : preview.isError
      ? `Couldn't check this file's library. ${errorMessage(preview.error)}`
      : p?.published == null
        ? n
          ? `Not published · ${n} item${n === 1 ? "" : "s"} to publish`
          : (p?.reason ?? "")
        : n
          ? `Version ${p.published} · ${n} unpublished change${n === 1 ? "" : "s"}`
          : `Version ${p.published} · up to date`;
  return (
    <section className="libs__section" aria-label="This file">
      <h3 className="libs__section-title">This file</h3>
      <div className="lib-row">
        <IconLibrary className="lib-row__icon" aria-hidden />
        <span className="lib-row__text">
          <span className="lib-row__name u-truncate" onPointerEnter={titleIfTruncated}>{file.data?.name ?? "This file"}</span>
          <span className="lib-row__meta">{state ?? <Skeleton width="var(--ui-size-160)" height="var(--ui-size-10)" />}</span>
          {published ? <span className="lib-row__meta lib-row__meta--done">Published version {published}.</span> : null}
        </span>
        {n > 0 && p?.published != null ? <span className="lib-row__dot" aria-hidden="true" /> : null}
        <Button variant={n ? "primary" : "secondary"} className="lib-row__action" disabled={!n} onClick={() => setView({ kind: "publish" })} title={!n && p?.reason ? p.reason : undefined}>
          Publish…
        </Button>
      </div>
    </section>
  );
}

function LibraryRow({ file, name, lib, added, loading }: { file: string; name: string; lib: LibrarySummary | undefined; added: boolean; loading: boolean }) {
  const setView = useLibrariesModal((s) => s.setView);
  const gone = added && !lib && !loading;
  const row = (
    <div className="lib-row" data-gone={gone || undefined}>
      <button type="button" className="lib-row__main" onClick={() => setView({ kind: "library", file })} disabled={gone}>
        <IconLibrary className="lib-row__icon" aria-hidden />
        <span className="lib-row__text">
          <span className="lib-row__name u-truncate" onPointerEnter={titleIfTruncated}>{name}</span>
          <span className="lib-row__meta u-truncate" onPointerEnter={titleIfTruncated}>
            {gone ? "Not available — this file keeps what it uses" : lib ? `${lib.projectName} · ${itemCounts(lib.items)}` : <Skeleton width="var(--ui-size-140)" height="var(--ui-size-10)" />}
          </span>
        </span>
        {added && !gone ? <IconChevronRight className="lib-row__go" aria-hidden /> : null}
      </button>
      {added ? null : (
        <Button className="lib-row__action" onClick={() => void enableLibrary(file, name)}>
          Add to file
        </Button>
      )}
    </div>
  );
  if (!added) return row;
  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>{row}</ContextMenuTrigger>
      <ContextMenuContent>
        <ContextMenuItem icon={<IconSwap />} onSelect={() => setView({ kind: "swap", file })}>Swap library…</ContextMenuItem>
        <ContextMenuItem icon={<IconRemoveLibrary />} onSelect={() => void disableLibrary(file)}>Remove library from file</ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

/** One library: what it offers, Add to file / Remove, Open file. */
function LibraryDetail({ file }: { file: string }) {
  const libs = useLibraries();
  const enabled = useDoc((s) => (s.doc ? enabledLibraries(s.doc) : []));
  const navigate = useNavigate();
  const hide = useLibrariesModal((s) => s.hide);
  const setView = useLibrariesModal((s) => s.setView);
  const lib = libs.data?.find((l) => l.fileId === file);
  const added = enabled.some((e) => e.fileKey === file);
  if (libs.isLoading) return <Skeleton width="100%" height="var(--ui-size-120)" />;
  if (!lib) return <EmptyState title="This library isn't available" description="Its file was deleted or hasn't published. Files that use it keep their copies." />;
  const groups: [string, LibraryItem[]][] = [
    ["Components", lib.items.filter((i) => i.kind === "component" || i.kind === "componentSet")],
    ["Styles", lib.items.filter((i) => i.kind === "style")],
    ["Variables", lib.items.filter((i) => i.kind === "variable")],
  ];
  return (
    <ScrollArea className="libs__scroll">
      <div className="lib-detail">
        <div className="lib-detail__head">
          <div className="lib-row__text">
            <span className="lib-detail__name">{lib.fileName}</span>
            <span className="lib-row__meta">
              {lib.projectName} · version {lib.version} · {new Date(lib.publishedAt).toLocaleDateString()}
            </span>
          </div>
          <Button icon={<IconExternal />} onClick={() => (hide(), void navigate({ to: "/files/$fileId", params: { fileId: file } }))}>
            Open file
          </Button>
          {added ? (
            <>
              <Button onClick={() => setView({ kind: "swap", file })}>
                Swap library…
              </Button>
              <Button onClick={() => void disableLibrary(file)}>
                Remove from file
              </Button>
            </>
          ) : (
            <Button onClick={() => void enableLibrary(file, lib.fileName)}>
              Add to file
            </Button>
          )}
        </div>
        {lib.description ? <p className="lib-detail__desc">{lib.description}</p> : null}
        {groups
          .filter(([, items]) => items.length)
          .map(([title, items]) => (
            <section key={title} className="libs__section" aria-label={title}>
              <h3 className="libs__section-title">
                {title} <span className="u-muted">{items.length}</span>
              </h3>
              <ul className="lib-items">
                {items.map((i) => (
                  <li key={i.key} className="lib-item" title={i.description || undefined}>
                    {kindIcon(i.kind)}
                    <span className="u-truncate" onPointerEnter={titleIfTruncated}>{i.name}</span>
                  </li>
                ))}
              </ul>
            </section>
          ))}
      </div>
    </ScrollArea>
  );
}
