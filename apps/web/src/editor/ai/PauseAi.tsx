import { Button, Dialog, DialogContent } from "@vangogh/ui";
import { IconAlert, IconSessions } from "@vangogh/ui/icons";
import { useState, type ReactNode } from "react";
import { api, type ActiveSession } from "../../api";
import { queryClient } from "../../api/client";
import { keys, usePauseAi } from "../../api/queries";
import { plural } from "../../lib/text";
import { providerName } from "../../state/app";
import { activitySnapshot } from "../doc/useFileSync";

interface PauseImpact {
  /** Running sessions anywhere in the workspace, by name. */
  sessions: { id: string; name: string; project: string; provider?: string }[];
  /** Running runs on the open file whose session the workspace list didn't report yet. */
  unlisted: number;
}

/** Pause is workspace-wide on the server: every running run in every open file stops. */
export function pauseImpact(active: readonly ActiveSession[] | undefined, localRunning: readonly { sessionId: string | null }[]): PauseImpact {
  const sessions = (active ?? []).filter(s => s.state === "running").map(s => ({ id: s.id, name: s.name, project: s.projectName, provider: s.lastProvider }));
  const listed = new Set(sessions.map(s => s.id));
  const unlisted = localRunning.filter(r => !r.sessionId || !listed.has(r.sessionId)).length;
  return { sessions, unlisted };
}

async function latestActive(): Promise<ActiveSession[] | undefined> {
  try {
    return await queryClient.fetchQuery({ queryKey: keys.activeSessions, queryFn: () => api.activeSessions(), staleTime: 0 });
  } catch {
    return queryClient.getQueryData<ActiveSession[]>(keys.activeSessions);
  }
}

/** "Pause AI" from the top bar. With no active work it pauses at once; otherwise it confirms
 * what stops and what stays. Mount `dialog` next to the menu that calls `request`. */
export function usePauseAiFlow(): { request: () => void; dialog: ReactNode } {
  const pause = usePauseAi();
  const [impact, setImpact] = useState<PauseImpact | null>(null);
  const request = () => {
    const local = [...activitySnapshot().runs.values()]
      .filter(r => r.info.status === "running")
      .map(r => ({ sessionId: r.info.sessionId ?? null }));
    void latestActive().then(active => {
      const next = pauseImpact(active, local);
      if (!next.sessions.length && !next.unlisted) pause.mutate(true);
      else setImpact(next);
    });
  };
  const dialog = <PauseAiDialog impact={impact} close={() => setImpact(null)} confirm={() => {
    setImpact(null);
    pause.mutate(true);
  }} />;
  return { request, dialog };
}

export function PauseAiDialog({ impact, close, confirm }: { impact: PauseImpact | null; close: () => void; confirm: () => void }) {
  const count = (impact?.sessions.length ?? 0) + (impact?.unlisted ?? 0);
  return (
    <Dialog open={!!impact} onOpenChange={open => !open && close()}>
      <DialogContent
        title="Pause AI?"
        icon={<IconAlert />}
        iconTone="review"
        description={count === 1 ? "One AI task is active in this workspace." : `${count} AI tasks are active in this workspace.`}
        width="small"
        footer={<>
          <Button variant="ghost" autoFocus data-autofocus onClick={close}>Keep running</Button>
          <Button variant="primary" onClick={confirm}>Pause AI</Button>
        </>}
      >
        <div className="pause-ai">
          <ul className="pause-ai__list" aria-label="Stops now">
            {impact?.sessions.map(s => (
              <li key={s.id}>
                <IconSessions aria-hidden="true" />
                <span className="u-truncate">{s.name}{s.provider ? ` · ${providerName(s.provider)}` : ""}</span>
                <span className="u-muted u-truncate">{s.project}</span>
              </li>
            ))}
            {impact?.unlisted ? <li><IconSessions aria-hidden="true" /><span>{plural(impact.unlisted, "run")} on this file</span></li> : null}
          </ul>
          <p>
            Canvas edits made so far come back for review.
            Suggestions, conversations and unsent drafts stay.
          </p>
          <p className="u-muted">Actions an agent took outside vanGogh can’t be undone here. Resuming won’t restart stopped runs.</p>
        </div>
      </DialogContent>
    </Dialog>
  );
}
