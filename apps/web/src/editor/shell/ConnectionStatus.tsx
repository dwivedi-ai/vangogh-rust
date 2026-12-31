import { Tooltip, toast } from "@vangogh/ui";
import { IconCheck, IconLoading, IconLocked, IconOffline, IconRefresh, IconWarning } from "@vangogh/ui/icons";
import { useEffect, useState, type ReactNode } from "react";
import { errorMessage, useReconnectWorkspace, useWorkspaceAccess } from "../../api/queries";
import { confirmAction } from "../../components/ConfirmDialog";
import { activeSession, useActivity, useDoc } from "../doc/useFileSync";

/** True once `value` has stayed true for `ms` (avoids flashing "Saving…" on fast round trips). */
function useDelayed(value: boolean, ms: number): boolean {
  const [late, setLate] = useState(false);
  useEffect(() => {
    if (!value) {
      setLate(false);
      return;
    }
    const t = setTimeout(() => setLate(true), ms);
    return () => clearTimeout(t);
  }, [value, ms]);
  return value && late;
}

/**
 * The state's icon and words (E-02 §7): a shape for every state, so it reads without colour. Keyed by
 * the words, so a change crossfades in place inside the fixed slot instead of jumping.
 */
function StatusBody({ icon, children }: { icon: ReactNode; children: string }) {
  return (
    <span className="sync-status__body" key={children}>
      {icon}
      <span className="sync-status__label">{children}</span>
    </span>
  );
}
const ICONS = {
  saved: <IconCheck className="sync-status__icon" aria-hidden />,
  busy: <IconLoading className="sync-status__icon sync-status__icon--spin" aria-hidden />,
  offline: <IconOffline className="sync-status__icon" aria-hidden />,
  warn: <IconWarning className="sync-status__icon" aria-hidden />,
  locked: <IconLocked className="sync-status__icon" aria-hidden />,
};

function WriteStatus({ issue, journal }: { issue: string; journal: boolean }) {
  const access = useWorkspaceAccess();
  const reconnect = useReconnectWorkspace();
  const offline = access.data?.rootDisconnected;
  const pending = useActivity((s) => s.pending > 0);
  const check = async () => {
    try {
      if (offline) await reconnect.mutateAsync();
      else if (journal) await activeSession()?.retrySave();
      else await access.refetch({ throwOnError: true });
    } catch (err) {
      toast({ tone: "warning", title: journal ? "Couldn't save the design" : "Workspace unavailable", description: errorMessage(err) });
    }
  };
  return <Tooltip content={issue}>
    <span className="sync-status" data-state={offline ? "error" : "warn"} role="status">
      <StatusBody icon={offline ? ICONS.offline : journal ? ICONS.warn : ICONS.locked}>{offline ? "Workspace offline" : journal ? "Save blocked" : "Read-only"}</StatusBody>
      <button type="button" className="sync-status__btn" disabled={access.isFetching || reconnect.isPending || (journal && pending)} onClick={() => void check()}>
        {offline ? "Reconnect" : journal ? "Retry save" : "Check again"}
      </button>
    </span>
  </Tooltip>;
}

/**
 * Sync status (E-02 §7): Saved and Saving share one fixed 80 px slot so routine saves never move Find;
 * recovery states widen it with their one action. Precedence is unchanged.
 */
export function ConnectionStatus() {
  const status = useDoc((s) => s.status);
  const retries = useDoc((s) => s.retries);
  const conflict = useDoc((s) => s.diskConflict);
  const issue = useDoc((s) => s.writeIssue);
  const journal = useDoc((s) => !!s.journalIssue && s.journalIssue === s.writeIssue);
  const hasDoc = useDoc((s) => !!s.doc);
  const pending = useActivity((s) => s.pending > 0);
  // "Saving…" only for round trips you'd notice; aria-busy says it at once (assistive tech, tests).
  const saving = useDelayed(pending, 300);

  if (issue && (!journal || status === "open")) return <WriteStatus issue={issue} journal={journal} />;
  if (status === "open" && conflict) {
    const missing = conflict === "missing";
    const resolve = async () => {
      const session = activeSession();
      if (!session) return;
      const backup = `.vangogh/recovery/${conflict}.vangogh`;
      const ok = await confirmAction({
        title: missing ? "Recreate the missing design?" : "Keep both designs?",
        description: missing
          ? "The project file was removed. Save the current canvas under the original name to resume autosave."
          : <>Autosave is paused. Save the current canvas under the original name and keep the external file in <span style={{ overflowWrap: "anywhere" }}>{backup}</span> in this project. You can import that copy separately.</>,
        confirmLabel: missing ? "Recreate file" : "Keep both",
        tone: "primary",
      });
      if (!ok || activeSession() !== session) return;
      try {
        await session.keepBoth(conflict);
        toast({ tone: "success", title: "Autosave resumed", description: missing ? "Design recreated" : `External copy saved in ${backup}` });
      } catch (e) {
        toast({ tone: "danger", title: "Couldn't save the design", description: errorMessage(e) });
      }
    };
    return (
      <span className="sync-status" data-state="warn" role="status">
        <StatusBody icon={ICONS.warn}>{missing ? "File missing" : "Changed on disk"}</StatusBody>
        <button type="button" className="sync-status__btn" onClick={() => void resolve()}>Resolve…</button>
      </span>
    );
  }
  if (status === "open") {
    return (
      <Tooltip content={saving ? "Saving your changes to the workspace" : "Connected — every change is saved to your workspace"}>
        <span className="sync-status" data-state={saving ? "saving" : "ok"} role="status" aria-busy={pending}>
          <StatusBody icon={saving ? ICONS.busy : ICONS.saved}>{saving ? "Saving…" : "Saved"}</StatusBody>
        </span>
      </Tooltip>
    );
  }
  if (status === "connecting" && retries === 0) {
    return (
      <span className="sync-status" data-state="connecting" role="status">
        <StatusBody icon={ICONS.busy}>Connecting…</StatusBody>
      </span>
    );
  }
  const offline = status === "closed";
  return (
    <span className="sync-status" data-state={offline ? "error" : "warn"} role="status">
      <StatusBody icon={offline ? ICONS.offline : hasDoc ? ICONS.busy : ICONS.offline}>{offline ? "Offline" : hasDoc ? "Reconnecting…" : "Can't reach the server"}</StatusBody>
      {retries > 0 && !offline ? <span className="sync-status__retry u-num">retry {retries}</span> : null}
      <button type="button" className="sync-status__btn" onClick={() => activeSession()?.restart()} aria-label="Retry connection now">
        <IconRefresh aria-hidden />
        Retry
      </button>
    </span>
  );
}
