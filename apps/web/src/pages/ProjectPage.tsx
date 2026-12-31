import { useHash, useNavigate, useParams, useSearch } from "../navigation";
import { Button, EmptyState, IconButton, Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger, Skeleton, Tabs, TabsContent, TabsList, TabsTrigger, Tooltip } from "@vangogh/ui";
import { IconActivity, IconArrowUpRight, IconAssets, IconComponent, IconFiles, IconLinkedFolder, IconMore, IconParagraph, IconPlus, IconSettings, IconSkill, IconThread } from "@vangogh/ui/icons";
import type { ReactNode } from "react";
import { useRef, useState } from "react";
import { errorMessage, useProject, useSaveBackup, useSessions, useUpdateProject, useWorkspaceAccess } from "../api/queries";
import { FolderPicker } from "../components/FolderPicker";
import { FileCollection } from "../components/FileCollection";
import { applyFileView, FilesToolbar, useFileQuery } from "../components/FilesToolbar";
import { ProjectMenuItems, useProjectActions } from "../components/ProjectActions";
import { ProjectAssets } from "../components/ProjectAssets";
import { ProjectSettings } from "../components/ProjectSettings";
import { ActivityList } from "../components/ActivityList";
import { ProjectSessions } from "../components/ProjectSessions";
import { CollectionEmpty } from "../components/CollectionEmpty";
import { SectionMenu } from "../components/SectionMenu";
import { NoMatches } from "../components/NoMatches";
import { RenameField, useMenuRename } from "../components/RenameField";
import { useApp } from "../state/app";
import { shortPath } from "../components/displayPath";
import { useKeepActiveInView } from "../components/useKeepActiveInView";
import { relativeTime } from "../lib/time";

import { ProjectComponents, ProjectSkills } from "../components/ProjectResources";
import { plural } from "../lib/text";

export const projectTabs = ["files", "assets", "sessions", "components", "skills", "activity", "settings"];
/* C-02 §4: each section's neutral 16 px glyph (I-01 files, assets, thread, component, skill, activity,
   settings; Lucide and the app's own Assets and Component drawings until the I-01 set ships). */
const TAB_ICONS: Record<string, ReactNode> = {
  files: <IconFiles />, assets: <IconAssets />, sessions: <IconThread />, components: <IconComponent />,
  skills: <IconSkill />, activity: <IconActivity />, settings: <IconSettings />,
};
const PROJECT_SECTIONS = projectTabs.map((id) => ({ id, label: id[0]!.toUpperCase() + id.slice(1), icon: TAB_ICONS[id] }));

export function ProjectPage() {
  const projectId = useParams("projectId");
  const hash = useHash();
  const tab = projectTabs.includes(hash) ? hash : "files";
  const navigate = useNavigate();
  const selectTab = (next: string) => void navigate({
    to: ".", hash: next === "files" ? "" : next,
    search: (current) => ({ ...current, asset: undefined }),
  });
  const viewFiles = () => selectTab("files");
  const { asset } = useSearch();
  const project = useProject(projectId);
  const access = useWorkspaceAccess();
  const backup = useSaveBackup(projectId);
  const [backupOpen, setBackupOpen] = useState(false);
  const sessions = useSessions(projectId);
  const activeSessions = sessions.data?.filter((s) => !s.archived).length;
  const update = useUpdateProject();
  const { fileView, fileSort, fileFilter, openNewFile, openImport } = useApp();
  const [renaming, setRenaming] = useState(false);
  const menuRename = useMenuRename(() => setRenaming(true));
  const [editingDesc, setEditingDesc] = useState(false);
  const menuDesc = useMenuRename(() => setEditingDesc(true));
  const tabList = useRef<HTMLDivElement>(null);
  const [query, setQuery] = useFileQuery();
  useKeepActiveInView(tabList, '[data-state="active"]', tab);
  const actions = useProjectActions(() => void navigate({ to: "/" }));

  if (project.isError) {
    return (
      <div className="page">
        <EmptyState title="Project not found" description={errorMessage(project.error)} />
      </div>
    );
  }
  const p = project.data;
  const readOnly = !!p && !!access.data?.readOnlyProjects.includes(p.path);
  const files = applyFileView(p?.files ?? [], fileSort, fileFilter, { q: query.q });
  const edited = p ? p.files.reduce((latest, f) => (f.updatedAt > latest ? f.updatedAt : latest), p.updatedAt) : null;

  return (
    <div className="page">
      <header className="page-header">
        <div className="page-header__text">
          {!p ? (
            <Skeleton width="var(--ui-size-220)" height="var(--ui-size-24)" />
          ) : renaming && !readOnly ? (
            <RenameField
              className="page-title-input"
              value={p.name}
              ariaLabel="Project name"
              onCommit={(name) => {
                update.mutate({ id: p.id, patch: { name } });
                setRenaming(false);
              }}
              onCancel={() => setRenaming(false)}
            />
          ) : (
            <h1 className={readOnly ? "page-title" : "page-title page-title--editable"}
              onDoubleClick={readOnly ? undefined : () => setRenaming(true)} title={readOnly ? undefined : "Double-click to rename"}>
              {p.name}
            </h1>
          )}
          {!p ? (
            <Skeleton width="var(--ui-size-320)" height="var(--ui-size-12)" />
          ) : readOnly ? (
            <p className="page-subtitle" role="status">Read-only project{p.description && ` · ${p.description}`}</p>
          ) : editingDesc ? (
            <RenameField
              className="page-subtitle-input"
              value={p.description}
              ariaLabel="Project description"
              onCommit={(description) => {
                update.mutate({ id: p.id, patch: { description } });
                setEditingDesc(false);
              }}
              onCancel={() => setEditingDesc(false)}
            />
          ) : p.description ? (
            <button type="button" className="page-subtitle page-subtitle--editable" title="Edit description" onClick={() => setEditingDesc(true)}>
              {p.description}
            </button>
          ) : null}
          {p ? (
            <div className="page-meta">
              <Tooltip content={`${p.linked ? "Linked folder outside the workspace. " : ""}Reveal ${p.path}`}>
                <button type="button" className="page-path" onClick={() => actions.reveal(p)}>
                  {p.linked ? <IconLinkedFolder aria-label="Linked folder" /> : null}
                  <span className="u-truncate">{shortPath(p.path)}</span>
                  <IconArrowUpRight aria-hidden="true" />
                </button>
              </Tooltip>
              {/* The folder, then the facts as one group, so a wrap never starts a line with a separator. On a
                  phone the folder takes its own line and the count joins the recency (C-02 893:154); on a
                  wider window the Files tab carries the count. */}
              <span className="page-meta__facts">
                <span className="page-meta__count">{plural(p.files.length, "file")}</span>
                {edited ? <span>Edited {relativeTime(edited)}</span> : null}
              </span>
            </div>
          ) : null}
        </div>
        <div className="page-header__actions">
          <Button variant="secondary" onClick={() => openImport(projectId)} disabled={!p || readOnly}>
            Import file
          </Button>
          {/* One primary action per region: on Assets, Import image leads and New file steps back (Q-04 887:1). */}
          <Button variant={tab === "assets" ? "secondary" : "primary"} icon={<IconPlus />} onClick={() => openNewFile(projectId)} disabled={!p || readOnly}>
            New file
          </Button>
          <Menu>
            <MenuTrigger asChild>
              <IconButton label="Project actions" icon={<IconMore />} disabled={!p} />
            </MenuTrigger>
            {p ? (
              <MenuContent align="end" onCloseAutoFocus={(e) => {
                menuRename.onCloseAutoFocus(e);
                menuDesc.onCloseAutoFocus(e);
              }}>
                {readOnly ? null : (
                  <>
                    <MenuItem icon={<IconParagraph />} onSelect={menuDesc.select}>
                      {p.description ? "Edit description" : "Add description"}
                    </MenuItem>
                    <MenuSeparator />
                  </>
                )}
                <ProjectMenuItems
                  project={p}
                  kind="menu"
                  readOnly={readOnly}
                  actions={{
                    rename: menuRename.select,
                    reveal: () => actions.reveal(p),
                    remove: () => actions.remove(p),
                    backup: () => setBackupOpen(true),
                  }}
                />
              </MenuContent>
            ) : null}
          </Menu>
        </div>
        {actions.dialog}
        {backupOpen && <FolderPicker title="Save project backup"
          description="Choose an existing folder outside the workspace, any project and personal settings. vanGogh creates a new folder and verifies the complete project copy."
          label="Backup destination" confirmLabel="Save backup"
          onSubmit={backup.mutateAsync} close={() => setBackupOpen(false)} />}
      </header>

      <Tabs value={tab} className="project-tabs" onValueChange={selectTab}>
        {/* A phone shows the current section as a menu instead of a scrolling strip (576:296). */}
        <SectionMenu label="Project section" className="project-tabs__menu" sections={PROJECT_SECTIONS} current={tab} onSelect={selectTab} />
        <TabsList ref={tabList} variant="page" aria-label="Project sections">
          <TabsTrigger value="files">{TAB_ICONS.files}Files{p ? <span className="tab-count">{p.files.length}</span> : null}</TabsTrigger>
          <TabsTrigger value="assets">{TAB_ICONS.assets}Assets</TabsTrigger>
          <TabsTrigger value="sessions">{TAB_ICONS.sessions}Sessions{activeSessions ? <span className="tab-count">{activeSessions}</span> : null}</TabsTrigger>
          <TabsTrigger value="components">{TAB_ICONS.components}Components</TabsTrigger>
          <TabsTrigger value="skills">{TAB_ICONS.skills}Skills</TabsTrigger>
          <TabsTrigger value="activity">{TAB_ICONS.activity}Activity</TabsTrigger>
          <TabsTrigger value="settings">{TAB_ICONS.settings}Settings</TabsTrigger>
        </TabsList>
        <TabsContent value="files">
          {p?.files.length ? <FilesToolbar search="Search design files" /> : null}
          {p && p.files.length === 0 ? (
            <CollectionEmpty action={readOnly ? undefined : <Button variant="primary" icon={<IconPlus />} onClick={() => openNewFile(projectId)}>New file</Button>}>
              Start the first file in this project.
            </CollectionEmpty>
          ) : p && files.length === 0 ? (
            <NoMatches query={query.q} clear={() => { setQuery({ q: "" }); useApp.getState().setFileFilter("all"); }} />
          ) : (
            <FileCollection files={files} view={fileView} showProject={false} loading={!p} />
          )}
        </TabsContent>
        <TabsContent value="assets">
          {p && <ProjectAssets key={asset} initialFilter={asset} projectId={projectId} fileId={p.files[0]?.id} readOnly={readOnly} />}
        </TabsContent>
        <TabsContent value="sessions">
          <ProjectSessions key={projectId} projectId={projectId} files={p?.files} readOnly={readOnly} />
        </TabsContent>
        <TabsContent value="activity">
          <ActivityList projectId={projectId} />
        </TabsContent>
        <TabsContent value="settings">
          <ProjectSettings projectId={projectId} readOnly={readOnly} />
        </TabsContent>
        <TabsContent value="components"><ProjectComponents projectId={projectId} viewFiles={viewFiles} /></TabsContent>
        <TabsContent value="skills"><ProjectSkills projectId={projectId} viewFiles={viewFiles} /></TabsContent>
      </Tabs>
    </div>
  );
}
