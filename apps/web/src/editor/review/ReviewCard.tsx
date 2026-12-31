import type { RunState } from "@vangogh/engine";
import { IconCheck, IconClose, IconReview, IconWaiting, IconWarning } from "@vangogh/ui/icons";
import { useRef } from "react";
import { stoppedNote } from "../../lib/sessions";
import { plural } from "../../lib/text";
import { RunActions, useRunDecision } from "../ai/AiControls";
import { useReview } from "./useReview";
import { useReviewConflicts } from "./conflicts";
import { useEditor } from "../store";
import { VerificationLine } from "./VerificationLine";

/*
 * A run waiting for review, in its session's transcript (A-09b · C-01 §4.5): one outcome row that
 * says what waits and where (amber review glyph), the design check as a disclosure, then Reject |
 * Accept as the strongest element: two equal 32 px keys, 8 px apart, Reject filled, Accept primary.
 * Once decided the keys' row becomes a single receipt and keeps its height, so nothing moves under
 * the pointer; it folds into the run's outcome when the decision lands. Undo (status line, ⌘Z)
 * brings the answers back.
 */

export function ReviewCard({ run }: { run: RunState }) {
  const info = run.info;
  const review = useReview();
  const setReviewRun = useEditor((s) => s.setReviewRun);
  const decision = useRunDecision(info.runId);
  const isReview = !!review && review.run.info.runId === info.runId;
  const after = useEditor((s) => s.reviewView === "after");
  const showing = isReview && !!review.preview && after;
  const check = useReviewConflicts(isReview ? run : null);
  const count = isReview ? (review.preview?.count ?? 0) : 0;
  // The count stays while the decision waits (the run then leaves the review).
  const shown = useRef(0);
  if (count) shown.current = count;
  const title = shown.current ? `${plural(shown.current, "change")} waiting` : "Changes waiting";
  const accept = decision?.kind === "accept";
  const changes = shown.current ? plural(shown.current, "change") : "Changes";
  return (
    <div className="run-card" data-status={decision ? "decided" : "review"} data-previewing={(showing && !decision) || undefined}>
      <div className="run-card__head">
        <IconReview className="run-card__icon" data-decided={decision ? true : undefined} aria-hidden="true" />
        {/* One outcome: what waits and whether the canvas shows it. Accepted, it is on the canvas
            as decided (useFileSync); rejected, nothing is. */}
        {showing && !decision ? (
          <span className="run-card__title u-truncate">{`Previewing ${changes.toLowerCase()} on canvas`}</span>
        ) : (
          <>
            <span className="run-card__title u-truncate">{title}</span>
            {decision ? null : (
              <button type="button" className="run-card__link" onClick={() => setReviewRun(info.runId)}>
                Show on canvas
              </button>
            )}
          </>
        )}
      </div>
      {decision ? null : <VerificationLine verification={info.verification} runId={info.runId} />}
      {info.stoppedEarly ? (
        <p className="run-card__note" data-tone="neutral">
          <IconWaiting /> {stoppedNote(info.stoppedEarly)}
        </p>
      ) : info.error ? (
        <p className="run-card__note">
          <IconWarning /> {info.error}
        </p>
      ) : null}
      <div className="run-card__answers">
        {decision ? (
          <span className="run-card__receipt" data-kind={decision.kind} role="status">
            {accept ? <IconCheck /> : <IconClose />}
            {accept ? "Accepted. Applies in a moment" : "Rejected. Discarded in a moment"}
          </span>
        ) : (
          <RunActions run={run} changes={count || undefined} check={check} lead size="md" />
        )}
      </div>
    </div>
  );
}
