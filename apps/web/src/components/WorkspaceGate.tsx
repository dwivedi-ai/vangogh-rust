import { Button, Spinner } from "@vangogh/ui";
import { IconChevronRight, IconHistory, IconLocalStorage, IconRefresh, IconSessions } from "@vangogh/ui/icons";
import { VanGoghMark } from "./VanGoghMark";
import { useLayoutEffect, useState, type ReactNode } from "react";
import { errorMessage, useReconnectWorkspace, useWorkspaceAccess } from "../api/queries";
import { matchPage, useLocation } from "../navigation";
import { AgentSettings } from "./AgentSettings";
import { WorkspaceSettings } from "./WorkspaceSettings";

/** A missing drive at launch must not look like an empty workspace. Once a
 * page is open, keep its drafts and editing session alive during an outage. */
export function WorkspaceGate({ children }: { children: ReactNode }) {
  const path = new URL(useLocation()).pathname;
  const access = useWorkspaceAccess();
  const disconnected = access.data?.rootDisconnected;
  const [open, setOpen] = useState<string>();
  useLayoutEffect(() => {
    if (access.data && !disconnected) setOpen(path);
    else if (open !== path) setOpen(undefined);
  }, [access.data, disconnected, open, path]);

  if (!access.data && !open) {
    if (access.isPending) return <div className="gate"><Spinner label="Opening workspace" /></div>;
    // Q-04 861:107: the mark, what failed and the one way forward, in a 496 px column.
    return <main className="gate">
      <div className="gate__column" data-size="retry" role="alert">
        <VanGoghMark />
        <div className="gate__text">
          <h1 className="gate__title">Couldn’t open the workspace</h1>
          <p className="gate__desc">{errorMessage(access.error)}</p>
        </div>
        <Button variant="primary" icon={<IconRefresh />} loading={access.isFetching} onClick={() => void access.refetch()}>Try again</Button>
      </div>
    </main>;
  }
  // Q-04 861:1: why work is unavailable, the location and its recovery first; storage, backup and agent
  // settings stay one disclosure away in a 608 px column.
  if (disconnected && path !== open) return <main className="gate">
    <div className="gate__column" data-size="recovery">
      <VanGoghMark />
      <div className="gate__text">
        <h1 className="gate__title">Workspace unavailable</h1>
        <p className="gate__desc">Connect the drive that holds this folder.</p>
      </div>
      <WorkspaceSettings sections={["location"]} gate />
      <div className="gate__more">
        <details className="gate__disclosure"><summary><IconLocalStorage aria-hidden="true" /><span>Storage</span><IconChevronRight aria-hidden="true" /></summary><WorkspaceSettings sections={["storage"]} gate /></details>
        <details className="gate__disclosure"><summary><IconHistory aria-hidden="true" /><span>Backup and recovery</span><IconChevronRight aria-hidden="true" /></summary><WorkspaceSettings sections={["backup"]} gate /></details>
        <details className="gate__disclosure"><summary><IconSessions aria-hidden="true" /><span>Agent settings</span><IconChevronRight aria-hidden="true" /></summary><AgentSettings /></details>
      </div>
    </div>
  </main>;
  const ownRecovery = matchPage(path).route === "/files/$fileId";
  return <>{children}{disconnected && !ownRecovery && <WorkspaceBanner />}</>;
}

function WorkspaceBanner() {
  const reconnect = useReconnectWorkspace();
  return <div className="server-banner" role="status">
    <span>{reconnect.error ? errorMessage(reconnect.error) : "Workspace unavailable. Reconnect the original folder to resume."}</span>
    <Button size="sm" loading={reconnect.isPending} onClick={() => reconnect.mutate()}>Reconnect</Button>
  </div>;
}
