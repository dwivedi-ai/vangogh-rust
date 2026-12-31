import { Button, Spinner } from "@vangogh/ui";
import { IconRefresh, IconServer } from "@vangogh/ui/icons";
import { useEffect, useRef, type ReactNode } from "react";
import { useHealth } from "../api/queries";
import { appUpdate } from "../lib/appUpdate";
import { VanGoghMark } from "./VanGoghMark";

/**
 * Blocks the app with a friendly explanation until the local server first answers. After that a
 * failed check (a server restart, a refetch on focus) only shows a banner: unmounting the app
 * would throw away the open editor, dialogs and drafts, and the sync socket reconnects on its own.
 */
export function ServerGate({ children }: { children: ReactNode }) {
  const health = useHealth();
  // Each later answer (after a restart, or on returning to the tab) may come from a newer vanGogh.
  const answered = useRef(0);
  useEffect(() => {
    if (answered.current && health.dataUpdatedAt !== answered.current) void appUpdate.check();
    answered.current = health.dataUpdatedAt;
  }, [health.dataUpdatedAt]);
  if (health.isSuccess) return <>{children}</>;
  // A failed refetch keeps the last good data: the server did answer once.
  if (health.data) {
    return (
      <>
        {children}
        <div className="server-banner" role="status">
          <IconServer />
          <span>The local server isn't answering. Reconnecting…</span>
          <Button variant="ghost" size="sm" loading={health.isFetching} onClick={() => void health.refetch()}>
            Retry now
          </Button>
        </div>
      </>
    );
  }
  if (health.isPending) {
    return (
      <div className="gate" aria-busy="true">
        <VanGoghMark />
        <Spinner label="Connecting to the local server" />
      </div>
    );
  }
  return (
    <div className="gate">
      <div className="gate__column" role="alert">
        <VanGoghMark />
        <div className="gate__text">
          <h1 className="gate__title">Start the local server</h1>
          <p className="gate__desc">
            Open vanGogh on this computer to start the local server. This page reconnects automatically when your workspace is available.
          </p>
        </div>
        <Button variant="primary" icon={<IconRefresh />} loading={health.isFetching} onClick={() => void health.refetch()}>
          Retry now
        </Button>
      </div>
    </div>
  );
}
