import { Link, matchPage, useNavigate, type Destination } from "../navigation";
import { ContextMenu, ContextMenuContent, ContextMenuTrigger, IconButton, Kbd, Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger, Skeleton } from "@vangogh/ui";
import { IconActivity, IconCopy, IconFiles, IconFindFolder, IconFolder, IconHome, IconLinkedFolder, IconPlus, IconSearch, IconSessions, IconSettings, IconStar, IconSwitch, IconTrash } from "@vangogh/ui/icons";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { reveal, useAllSessions, useProjects, useTrashCount, useUpdateProject, useWorkspace, useWorkspaceAccess } from "../api/queries";
import { plural } from "../lib/text";
import { copyPath, shortPath } from "./displayPath";
import { ProjectMenuItems, useProjectActions } from "./ProjectActions";
import { RenameField } from "./RenameField";
import { useApp } from "../state/app";
import { VanGoghMark } from "./VanGoghMark";

function NavItem({ icon, trailing, children, currentWithin, ...destination }: Destination & { icon: ReactNode; trailing?: ReactNode; children: ReactNode; currentWithin?: string }) {
  return (
    <Link {...destination} currentWithin={currentWithin} className="side-item">
      {icon}
      <span className="u-truncate">{children}</span>
      {trailing}
    </Link>
  );
}

/** Work waiting while you browse: running AI and suggestions to review, per project (zero is hidden).
 * Counted from every session (the same list Home and All sessions use): the active list stops at 12. */
function useSidebarCounts() {
  const sessions = useAllSessions();
  const trashed = useTrashCount();
  const running = sessions.data?.filter((s) => s.state === "running").length ?? 0;
  const review = new Map<string, number>();
  for (const s of sessions.data ?? []) if (s.pending && !s.archived) review.set(s.projectId, (review.get(s.projectId) ?? 0) + s.pending);
  return { running, review, trashed };
}

function WorkspaceMenu({ close }: { close?: () => void }) {
  const ws = useWorkspace();
  const navigate = useNavigate();
  const root = ws.data?.root;
  return (
    <Menu>
      <MenuTrigger asChild>
        <button type="button" className="sidebar__ws" title="Workspace">
          <VanGoghMark />
          <span className="sidebar__ws-text">
            <span className="sidebar__ws-name u-truncate">{ws.data?.name ?? "Workspace"}</span>
            <span className="sidebar__ws-path u-truncate" title={root}>{root ? shortPath(root) : "Local"}</span>
          </span>
          <IconSwitch className="sidebar__ws-chevron" aria-hidden="true" />
        </button>
      </MenuTrigger>
      <MenuContent align="start">
        <MenuItem icon={<IconFindFolder />} disabled={!root} onSelect={() => reveal({}, "the workspace")}>
          Reveal in folder
        </MenuItem>
        <MenuItem icon={<IconCopy />} disabled={!root} onSelect={() => root && void copyPath(root)}>
          Copy path
        </MenuItem>
        <MenuSeparator />
        <MenuItem icon={<IconSettings />} onSelect={() => {
          close?.();
          void navigate({ to: "/settings/$section", params: { section: "workspace" } });
        }}>
          Workspace settings
        </MenuItem>
      </MenuContent>
    </Menu>
  );
}

export function AppSidebar({ close }: { close?: () => void }) {
  const { data } = useWorkspaceAccess();
  const counts = useSidebarCounts();
  const projects = useProjects();
  const projectList = useRef<HTMLDivElement>(null);
  const loaded = !!projects.data;
  // In the drawer, the open project is in view when it opens (S-02b 576:114).
  useEffect(() => {
    if (!close || !loaded) return;
    const list = projectList.current;
    const active = list?.querySelector<HTMLElement>('[aria-current="page"]');
    if (!list || !active) return;
    const l = list.getBoundingClientRect();
    const a = active.getBoundingClientRect();
    if (a.top < l.top || a.bottom > l.bottom) list.scrollTop += a.top - l.top - (l.height - a.height) / 2;
  }, [close, loaded]);
  const openCommand = useApp((s) => s.setCommandOpen);
  const openNewProject = useApp((s) => s.setNewProjectOpen);
  const update = useUpdateProject();
  const navigate = useNavigate();
  const [renaming, setRenaming] = useState<string | null>(null);
  // Deleting the project that is open goes back Home.
  const actions = useProjectActions((p) => {
    if (matchPage(location.pathname).params.projectId === p.id) void navigate({ to: "/" });
  });

  return (
    <nav className="sidebar" aria-label="Main" onClick={e => {
      if (e.target instanceof Element && e.target.closest("a, .sidebar__search, .sidebar__label button")) close?.();
    }}>
      <WorkspaceMenu close={close} />

      <button type="button" className="sidebar__search" onClick={() => openCommand(true)}>
        <IconSearch />
        <span>Search or run…</span>
        <Kbd shortcut="Mod+K" />
      </button>

      <div className="sidebar__group">
        <NavItem to="/" icon={<IconHome />}>Home</NavItem>
        <NavItem to="/all-files" icon={<IconFiles />}>All files</NavItem>
        <NavItem to="/sessions" icon={<IconSessions />}>All sessions</NavItem>
        <NavItem to="/starred" icon={<IconStar />}>Starred</NavItem>
        <NavItem to="/activity" icon={<IconActivity />} trailing={counts.running ? <span className="side-item__status" data-tone="ai">{counts.running} running</span> : null}>
          Activity
        </NavItem>
      </div>

      <div className="sidebar__label">
        <span>Projects</span>
        <IconButton label="New project" disabled={data?.readOnly || data?.rootDisconnected} icon={<IconPlus />} size="sm" onClick={() => openNewProject(true)} tooltipSide="right" />
      </div>
      <div ref={projectList} className="sidebar__projects">
        {projects.isPending
          ? Array.from({ length: 3 }, (_, i) => (
              <div key={i} className="side-item">
                <Skeleton width="var(--ui-size-16)" height="var(--ui-size-16)" />
                <Skeleton width={`${50 + i * 15}%`} />
              </div>
            ))
          : projects.data?.map((p) =>
              renaming === p.id ? (
                <div key={p.id} className="side-item side-item--editing">
                  <IconFolder />
                  <RenameField
                    className="side-item__rename"
                    value={p.name}
                    ariaLabel="Project name"
                    onCommit={(name) => {
                      setRenaming(null);
                      update.mutate({ id: p.id, patch: { name } });
                    }}
                    onCancel={() => setRenaming(null)}
                  />
                </div>
              ) : (
                <ContextMenu key={p.id}>
                  <ContextMenuTrigger asChild>
                    <div className="side-item__wrap" title={p.linked ? p.path : undefined}>
                      <NavItem
                        to="/projects/$projectId"
                        params={{ projectId: p.id }}
                        icon={p.linked ? <IconLinkedFolder aria-hidden="true" /> : <IconFolder />}
                        trailing={counts.review.get(p.id) ? (
                          <span className="side-item__badge" title={`${plural(counts.review.get(p.id)!, "suggestion")} to review`}>
                            {counts.review.get(p.id)}
                            <span className="u-sr-only"> to review</span>
                          </span>
                        ) : null}
                      >
                        {p.name}
                      </NavItem>
                    </div>
                  </ContextMenuTrigger>
                  <ContextMenuContent onCloseAutoFocus={(e) => e.preventDefault()}>
                    <ProjectMenuItems
                      project={p}
                      readOnly={data?.readOnlyProjects?.includes(p.path) || data?.rootDisconnected}
                      kind="context"
                      actions={{ open: () => { actions.open(p); close?.(); }, rename: () => setRenaming(p.id), reveal: () => actions.reveal(p), remove: () => actions.remove(p) }}
                    />
                  </ContextMenuContent>
                </ContextMenu>
              ),
            )}
        {projects.isError && (
          <button type="button" className="side-item" onClick={() => void projects.refetch()}>Retry loading projects</button>
        )}
      </div>

      {actions.dialog}
      <div className="sidebar__bottom">
        <NavItem to="/trash" icon={<IconTrash />} trailing={counts.trashed ? <span className="side-item__status">{plural(counts.trashed, "item")}</span> : null}>
          Trash
        </NavItem>
        <NavItem to="/settings/$section" params={{ section: "appearance" }} currentWithin="/settings" icon={<IconSettings />}>
          Settings
        </NavItem>
      </div>
    </nav>
  );
}
