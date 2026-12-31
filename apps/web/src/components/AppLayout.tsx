import { useState, type ReactNode } from "react";
import { IconPanelLeft, IconSearch } from "@vangogh/ui/icons";
import { Dialog, DialogPanel, IconButton } from "@vangogh/ui";
import { useWorkspace } from "../api/queries";
import { useApp } from "../state/app";
import { AppSidebar } from "./AppSidebar";

export function AppLayout({ children }: { children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const ws = useWorkspace();
  const openCommand = useApp((s) => s.setCommandOpen);
  return (
    <div className="app-layout">
      <AppSidebar />
      <div className="workspace-menu">
        {/* C-01 823:434 / 809:291: the sidebar toggle, the workspace and Search, 44 px targets in a 56 px band. */}
        <IconButton label="Open navigation" icon={<IconPanelLeft />} tooltip={false} onClick={() => setOpen(true)} />
        <span className="workspace-menu__name u-truncate">{ws.data?.name ?? "Workspace"}</span>
        <IconButton label="Search or run" icon={<IconSearch />} tooltip={false} onClick={() => openCommand(true)} />
        <Dialog open={open} onOpenChange={setOpen}>
          <DialogPanel title="Workspace navigation" className="workspace-drawer">
            <AppSidebar close={() => setOpen(false)} />
          </DialogPanel>
        </Dialog>
      </div>
      <main className="app-main" id="main">
        {children}
      </main>
    </div>
  );
}

export function PageHeader({ title, children, subtitle }: { title: ReactNode; subtitle?: ReactNode; children?: ReactNode }) {
  return (
    <header className="page-header">
      <div className="page-header__text">
        <h1 className="page-title">{title}</h1>
        {subtitle ? <div className="page-subtitle">{subtitle}</div> : null}
      </div>
      <div className="page-header__actions">{children}</div>
    </header>
  );
}
