import { Button, EmptyState, Menu, MenuTrigger, MenuContent, MenuItem } from "@vangogh/ui";
import { IconChevronDown, IconChevronRight, IconCode, IconImportFile, IconNewFolder, IconOpenFolder, IconPlus } from "@vangogh/ui/icons";
import pixelFolder from "../assets/pixel-folder.svg";
import pixelCodebase from "../assets/pixel-codebase.svg";
import { VanGoghMark } from "../components/VanGoghMark";
import { CollectionEmpty, LinkButton } from "../components/CollectionEmpty";
import { NoMatches } from "../components/NoMatches";
import { errorMessage, useAllFiles, useProjects, useRecentFiles, useStarredFiles, useWorkspaceAccess } from "../api/queries";
import { PageHeader } from "../components/AppLayout";
import { ActiveSessions, useReviewOutstanding } from "../components/ActiveSessions";
import { RecentScreens } from "../components/RecentScreens";
import { FileCollection } from "../components/FileCollection";
import { applyFileView, FilesToolbar, useFileQuery } from "../components/FilesToolbar";
import { ReconnectProject } from "../components/WorkspaceSettings";
import { useApp } from "../state/app";
import { plural } from "../lib/text";

export const HomePage = () => <WorkspaceFiles query={useRecentFiles()} home />;

/**
 * First run (Q-04 859:1): before a project exists, Home is one 512 px reading column — the mark, a
 * welcome, the one action that can work now (New project) and two 80 px rows for work that already
 * exists. New design file waits until there is a project to put it in.
 */
function FirstRun({ readOnly }: { readOnly?: boolean }) {
  const { setNewProjectOpen, openCodebase, setOpenFolderOpen } = useApp.getState();
  return (
    <div className="first-run">
      <VanGoghMark />
      <div className="first-run__text">
        <h1 className="first-run__title">Welcome to vanGogh</h1>
        <p>Create a project to keep your designs together in a local folder.</p>
      </div>
      <Button variant="primary" icon={<IconPlus />} disabled={readOnly} onClick={() => setNewProjectOpen(true)}>New project</Button>
      <ul className="first-run__open">
        <li>
          <button type="button" className="first-run__row" onClick={() => setOpenFolderOpen(true)}>
            <img src={pixelFolder} alt="" width={40} height={44} draggable={false} />
            <span className="first-run__row-text"><strong>Open a folder</strong><span>Use a folder where it is.</span></span>
            <IconChevronRight aria-hidden="true" />
          </button>
        </li>
        <li>
          <button type="button" className="first-run__row" onClick={() => openCodebase()}>
            <img src={pixelCodebase} alt="" width={40} height={44} draggable={false} />
            <span className="first-run__row-text"><strong>Open a codebase</strong><span>Capture a site as editable screens.</span></span>
            <IconChevronRight aria-hidden="true" />
          </button>
        </li>
      </ul>
    </div>
  );
}
export const AllFilesPage = () => <WorkspaceFiles query={useAllFiles()} />;

function WorkspaceFiles({ query: recent, home }: { query: ReturnType<typeof useRecentFiles>; home?: boolean }) {
  const { data } = useWorkspaceAccess();
  const projects = useProjects();
  const readOnly = data?.readOnly || data?.rootDisconnected;
  const fileView = useApp(s => s.fileView);
  const fileSort = useApp(s => s.fileSort);
  const fileFilter = useApp(s => s.fileFilter);
  const { openNewFile, setNewProjectOpen, openImport, openCodebase, setOpenFolderOpen } = useApp.getState();
  const [query, setQuery] = useFileQuery();
  // Home shows the recent files as they are; All files can be searched and narrowed to a project.
  const files = applyFileView(recent.data ?? [], fileSort, fileFilter, home ? {} : query);
  // An outstanding review owns Home's primary action; creation steps back to neutral until then.
  const reviewing = useReviewOutstanding() && home;
  const create = reviewing ? "secondary" : "primary";

  // No project yet: one welcome with the one action that works, instead of a header and an empty list
  // that both offer New design file (Q-04 §5).
  if (home && projects.isSuccess && projects.data.length === 0 && !data?.rootDisconnected) {
    return <div className="page page--center"><FirstRun readOnly={readOnly} /></div>;
  }

  return (
    <div className="page">
      <PageHeader title={home ? "Home" : "All files"} subtitle={!home && recent.data ? <span className="page-count">{plural(recent.data.length, "file")}</span> : undefined}>
        <div className="create-file">
          <Button variant={create} disabled={readOnly} icon={<IconPlus />} onClick={() => openNewFile()}>New design file</Button>
          <Menu>
            <MenuTrigger asChild>
              <Button variant={create} aria-label="More creation options" icon={<IconChevronDown />} />
            </MenuTrigger>
            <MenuContent align="end">
              <MenuItem icon={<IconNewFolder />} disabled={readOnly} onSelect={() => setNewProjectOpen(true)}>New project</MenuItem>
              <MenuItem icon={<IconOpenFolder />} onSelect={() => setOpenFolderOpen(true)}>Open folder…</MenuItem>
              <MenuItem icon={<IconCode />} onSelect={() => openCodebase()}>Open a codebase…</MenuItem>
              <MenuItem icon={<IconImportFile />} onSelect={() => openImport()}>Import</MenuItem>
            </MenuContent>
          </Menu>
        </div>
      </PageHeader>
      {data?.issue && !data.rootDisconnected && <p role="status">{data.issue}</p>}
      {data?.readOnly && <p role="status">Workspace is read-only. You can still edit files in writable project folders.</p>}
      {data?.disconnected.map((path) => <ReconnectProject key={path} path={path} disabled={readOnly} />)}
      {home && <><ActiveSessions /><RecentScreens /></>}
      {recent.data?.length ? (
        <div className="file-heading">
          {home && <h2>Recent files</h2>}
          <FilesToolbar search={home ? undefined : "Search files"} projects={home ? undefined : projects.data} />
        </div>
      ) : null}
      {recent.isError ? (
        <EmptyState title="Couldn't load your files" description={errorMessage(recent.error)} action={<Button onClick={() => void recent.refetch()}>Try again</Button>} />
      ) : recent.isSuccess && recent.data.length === 0 ? (
        // The header already offers New design file: the empty list only says what goes here.
        <CollectionEmpty>{home ? "Your recent design files will appear here." : "Design files in every project appear here."}</CollectionEmpty>
      ) : recent.isSuccess && files.length === 0 ? (
        <NoMatches query={home ? "" : query.q} clear={() => { setQuery({ q: "", project: "" }); useApp.getState().setFileFilter("all"); }} />
      ) : (
        <FileCollection files={files} view={fileView} loading={recent.isPending} showReview={!home} />
      )}
    </div>
  );
}

export function StarredPage() {
  const starredQuery = useStarredFiles();
  const { fileView, fileSort } = useApp();
  const starred = applyFileView(starredQuery.data ?? [], fileSort, "starred");
  const pending = starredQuery.isPending;
  const error = starredQuery.error;
  return (
    <div className="page">
      {/* Sort and view sit beside the heading, so the previews start one row higher (Q-01 715:470). */}
      <PageHeader title="Starred" subtitle={starred.length ? <span className="page-count">{plural(starred.length, "starred file")}</span> : undefined}>
        {starred.length ? <FilesToolbar showFilter={false} /> : null}
      </PageHeader>
      {error ? (
        <EmptyState title="Couldn't load your files" description={errorMessage(error)} action={<Button onClick={() => void starredQuery.refetch()}>Try again</Button>} />
      ) : !pending && starred.length === 0 ? (
        <CollectionEmpty action={<LinkButton to="/all-files">All files</LinkButton>}>Star a file to find it here.</CollectionEmpty>
      ) : (
        <FileCollection files={starred} view={fileView} loading={pending} />
      )}
    </div>
  );
}
