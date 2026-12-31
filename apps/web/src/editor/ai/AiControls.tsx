import type { RunState } from "@vangogh/engine";
import { Button } from "@vangogh/ui";
import { IconCheck, IconClose, IconRectangle, IconReview } from "@vangogh/ui/icons";
import { useRef, useState } from "react";
import { acceptRun, rejectRun, stopRun } from "./runs";
import { useLatestDecision, type Decision } from "../review/decisions";
import { useDecided } from "../review/useReview";
import type { useReviewConflicts } from "../review/conflicts";
import { say } from "../messages";
import { useEditor, type ReviewView } from "../store";

/** What a hold that didn't finish says, in the status line. */
export function holdHint(kind: "early" | "click" | "reading", gate: string): void {
  const text =
    kind === "early" ? "Released early. Nothing was accepted." : kind === "reading" ? "A beat to read it first." : `Press and hold to accept: ${gate.charAt(0).toLowerCase()}${gate.slice(1)}.`;
  say({ tone: "info", text });
}

/**
 * The decision a run waits on in its commit window, once nothing of it is left to review (it
 * shows the decision instead of the answers); null otherwise.
 */
export function useRunDecision(runId: string): Decision | null {
  const latest = useLatestDecision(runId);
  const settled = useDecided().settled.has(runId);
  return latest && (latest.picks === null || settled) ? latest : null;
}

/**
 * Accept / Reject for a run awaiting review, or Stop for a running one (xo-swim Decision Kit):
 * the two answers carry equal weight and neither is focused or pre-selected. A destructive
 * suggestion (`gate`) opens the Review panel, where Accept all includes deletions and individual
 * changes can also be reviewed. A decided run's card shows its decision instead
 * (SessionsSection; the review bar leaves with the run).
 */
export function RunActions({ run, changes, size = "sm", check, lead = false }: {
  run: RunState; changes?: number; size?: "sm" | "md"; check?: ReturnType<typeof useReviewConflicts>;
  /** In the transcript (A-08): Review is the one next action, named for what it opens. A-09b: the
   * chat's keys are clean semibold labels, no glyphs. */
  lead?: boolean;
}) {
  const [stopping, setStopping] = useState(false);
  const id = run.info.runId;
  if (run.info.status === "running") {
    const stop = async () => {
      if (stopping) return;
      setStopping(true);
      try {
        await stopRun(id);
      } finally {
        setStopping(false);
      }
    };
    return (
      <Button variant="secondary" size={size} className="ai-stop" icon={<IconRectangle className="ai-stop-icon" />} loading={stopping} onClick={() => void stop()}>
        Stop
      </Button>
    );
  }
  if (run.info.status !== "awaitingReview") return null;
  const gate = run.info.gate;
  // Loading a preview may coincide with a pointer press. Keep each answer in
  // its own slot and never turn a focused Review control into a decision.
  return (
    <>
      {/* Reject is a filled secondary key (never a bare text button); the forward answer (Accept, or Review when inspection is
          required) owns the primary colour, in the same slot. */}
      <Button key={`reject-${id}`} disabled={!!run.preview} variant="secondary" size={size} icon={lead ? undefined : <IconClose />} className="decide-btn" data-decision="reject" onClick={() => rejectRun(id, changes)}>
        Reject
      </Button>
      {run.preview || gate || check?.issue || check?.selected === false ? (
        <Button key={`review-${id}`} disabled={!!run.preview && check?.selected && !run.preview.error}
          variant="primary" size={size} icon={lead ? undefined : <IconReview />} className="decide-btn"
          title={check?.issue ?? (gate ? `${gate}. Review the changes, then accept them together or individually.` : "Inspect this suggestion")}
          onClick={() => reviewGated(id)}>
          {lead ? "Review changes" : "Review"}
        </Button>
      ) : (
        <Button key={`accept-${id}`} variant="primary" size={size} icon={lead ? undefined : <IconCheck />} className="decide-btn" data-decision="accept" disabled={check?.checking} onClick={() => acceptRun(id, changes)}>
          Accept
        </Button>
      )}
    </>
  );
}

/** A destructive suggestion's answer: the Review panel, on that suggestion. */
function reviewGated(runId: string): void {
  const st = useEditor.getState();
  st.setReviewRun(runId);
  st.setReviewPanel(true);
}

const VIEWS: { value: ReviewView; label: string }[] = [
  { value: "before", label: "Before" },
  { value: "after", label: "After" },
];

/** Before / After toggle for the suggestion on the canvas. Arrow keys move the checked option
 * and DOM focus together (roving tabindex); it only previews, never decides. */
export function BeforeAfter() {
  const view = useEditor((s) => s.reviewView);
  const setView = useEditor((s) => s.setReviewView);
  const refs = useRef<Partial<Record<ReviewView, HTMLButtonElement | null>>>({});
  return (
    <div className="seg seg--review" role="radiogroup" aria-label="Show the canvas">
      {VIEWS.map((v) => (
        <button
          key={v.value}
          ref={(el) => { refs.current[v.value] = el; }}
          type="button"
          role="radio"
          aria-checked={view === v.value}
          className="seg__btn"
          onClick={() => setView(v.value)}
          onKeyDown={(e) => {
            if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
              e.preventDefault();
              const next = view === "after" ? "before" : "after";
              setView(next);
              refs.current[next]?.focus();
            }
          }}
          tabIndex={view === v.value ? 0 : -1}
        >
          {v.label}
        </button>
      ))}
    </div>
  );
}
