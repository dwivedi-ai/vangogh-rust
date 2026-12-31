import { Tooltip } from "@vangogh/ui";
import { IconPermission, IconQuestion } from "@vangogh/ui/icons";
import { attentionSummary, firstWaiting, useAttention } from "./attention";

/** Top bar: an agent waiting on the person outranks "AI running". One click opens the
 * oldest decision itself; the request text and its choices stay in that dialog. */
export function AttentionPill() {
  const waiting = useAttention((s) => s.waiting);
  const summary = attentionSummary(Object.values(waiting).flat());
  if (!summary) return null;
  return (
    <Tooltip content="An agent is waiting for your answer">
      <button
        type="button"
        className="topbar__pill"
        data-tone="attention"
        onClick={() => useAttention.getState().focusOn(firstWaiting(useAttention.getState().waiting))}
      >
        {summary.question ? <IconQuestion /> : <IconPermission />}
        {summary.label}
      </button>
    </Tooltip>
  );
}
