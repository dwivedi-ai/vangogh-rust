import { useState } from "react";
import type { DecisionInput } from "../../api";
import { GuidanceDialog } from "../../components/ProjectGuidance";
import { say } from "../messages";
import { decisionContext, preference, reviewedPreference, suggestDecision } from "./memory";

export function RememberAnswer({ answer, projectId, fileId, sessionId, runId, scope }: {
  answer: string; projectId: string; fileId: string; sessionId: string; runId: string; scope: readonly string[];
}) {
  const [draft, setDraft] = useState<DecisionInput | null>(null);
  const proposed = preference(answer);
  const [seen, setSeen] = useState(() => !!proposed && reviewedPreference(runId));
  return <>
    <button type="button" className="run-outcome__action" onClick={() => {
      const context = decisionContext(fileId, sessionId, scope, runId);
      if (proposed && !seen) {
        reviewedPreference(runId, true);
        setSeen(true);
      }
      setDraft({
        ...(proposed ?? suggestDecision(answer)),
        ...context,
        source: [context.source, proposed?.source].filter(Boolean).join(" · "),
        scope: [context.scope, proposed?.scope].filter(Boolean).join(" · ") || undefined,
      });
    }}>{proposed && !seen ? "Review preference…" : "Remember…"}</button>
    {draft && <GuidanceDialog projectId={projectId} editor={{ kind: "remember", draft }}
      onSaved={personal => say({ tone: "done", text: personal ? "Saved in this browser profile" : "Decision saved in project memory" })} close={() => setDraft(null)} />}
  </>;
}
