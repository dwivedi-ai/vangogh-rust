import { Tooltip } from "@vangogh/ui";
import { IconCheck, IconInfo, IconRectangle, IconUndo } from "@vangogh/ui/icons";
import type { ReactNode } from "react";
import { COMMIT_MS, undoPendingDecision, useDecisions, type Decision } from "../review/decisions";
import { useStatusLine, type StatusTone } from "../messages";
import { lineShows, useLensWatch } from "../../lib/lens";
import { useLensRun } from "../lens/sync";
import { LensLine } from "../lens/LensLine";

/*
 * The calm status line over the canvas (messages.ts): a waiting decision with its Undo and a
 * ring that empties over the commit window, else the latest AI event. It floats above the
 * toolbar and never moves anything; nothing in it glows or pulses.
 */

const SHAPES: Record<StatusTone, ReactNode> = {
  done: <IconCheck />,
  undone: <IconUndo />,
  failed: <IconRectangle className="status-line__stop" />,
  info: <IconInfo />,
};

/** "Accepted 3 changes" / "Rejected the fill change". */
function decisionText(d: Pick<Decision, "kind" | "what">): string {
  return `${d.kind === "accept" ? "Accepted" : "Rejected"} ${d.what}`;
}

function Ring({ decision }: { decision: Decision }) {
  // The ring empties over what is left of the window (CSS; reduced motion keeps it full and still).
  const left = Math.max(0, decision.deadline - Date.now());
  return (
    <svg className="status-line__ring" viewBox="0 0 16 16" aria-hidden="true" data-kind={decision.kind}>
      <circle cx="8" cy="8" r="6" className="status-line__track" />
      <circle
        key={decision.id}
        cx="8"
        cy="8"
        r="6"
        pathLength={1}
        className="status-line__left"
        style={{ animationDuration: `${COMMIT_MS}ms`, animationDelay: `${left - COMMIT_MS}ms` }}
      />
    </svg>
  );
}

/**
 * `fileId`: the open file, whose Lens run (lens/sync.ts) has the line while it works — after a waiting
 * decision, and before AI events unless it is waiting for an address.
 */
export function StatusLine({ fileId }: { fileId?: string }) {
  const decision = useDecisions((s) => s.list.find((d) => d.state === "pending") ?? null);
  const message = useStatusLine((s) => s.message);
  const run = useLensRun(fileId);
  const lens = useLensWatch((s) => (lineShows(run, s.watched, s.dismissed) ? run : null));
  if (decision) {
    return (
      <div className="status-line" data-overlay role="status" aria-live="polite" data-tone={decision.kind === "accept" ? "done" : "undone"}>
        <Ring decision={decision} />
        <span className="status-line__text u-truncate">{decisionText(decision)}</span>
        <button type="button" className="status-line__action" onClick={() => undoPendingDecision()}>
          Undo
        </button>
      </div>
    );
  }
  if (lens && (lens.status === "needsUrl" || !message)) return <LensLine run={lens} />;
  if (!message) return null;
  const line = (
    <div key={message.id} className="status-line" data-overlay role="status" aria-live="polite" data-tone={message.tone} tabIndex={message.detail ? 0 : undefined}>
      <span className="status-line__shape" aria-hidden="true">
        {SHAPES[message.tone]}
      </span>
      <span className="status-line__text u-truncate">{message.text}</span>
      {message.action ? (
        <button type="button" className="status-line__action" onClick={message.action.run}>
          {message.action.label}
        </button>
      ) : null}
    </div>
  );
  return message.detail ? <Tooltip content={message.detail}>{line}</Tooltip> : line;
}
