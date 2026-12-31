import type { RunInfo } from "@vangogh/engine";
import { Button } from "@vangogh/ui";
import { IconReset } from "@vangogh/ui/icons";
import { useState } from "react";
import { pinnedModel } from "../../lib/sessions";
import { plural } from "../../lib/text";
import { providerName } from "../../state/app";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { continuing, retryRun } from "./runs";
import { useProjectSkills } from "./skills";

/** Retry, beneath its terms: runtime, mode, scope and repeated external charges. `primary` when
 * it is the transcript's one next action (A-08). The composer draft is never read or cleared. */
export function RetryAction({ info, fileId, busy, primary = false, size = "sm" }: { info: RunInfo; fileId: string; busy: boolean; primary?: boolean; size?: "sm" | "md" }) {
  const [retrying, setRetrying] = useState(false);
  const resume = continuing(info);
  const selection = useEditor((s) => s.selection);
  const missing = useDoc((s) => info.scope.some((id) => !s.doc?.get(id)));
  const replacement = useDoc((s) => {
    if (!missing || !selection.length || selection.some((id) => !s.doc?.get(id))) return "";
    return selection.map((id) => s.doc?.get(id)?.name || id).join(", ");
  });
  const skills = useProjectSkills();
  const scoped = !info.skill || skills.some((s) => s.name === info.skill && s.scope === "selection");
  return <div className="run-retry">
    <span className="run-retry__terms">
      {missing && (resume ? "The original scope is missing. Choose a new scope in the composer. " : !scoped ? "An original layer is missing. This skill cannot guarantee selection-only edits. " :
        replacement ? `An original layer is missing. Replace the entire scope with “${replacement}”. ` :
        "An original layer is missing. Select replacement layers to retry. ")}
      {resume ? "Continue" : "Retry"} uses {providerName(info.provider)} · {pinnedModel(info)}{info.effort ? ` · ${info.effort} reasoning` : ""} in {!resume && !missing && info.mode === "apply" ? "Apply" : "Suggest"} mode on the current design.
      {info.images?.length ? ` Reuses ${plural(info.images.length, "image")}.` : ""} External actions may repeat and incur charges.
      {info.status === "awaitingReview" && " This starts a new suggestion. The original stays in Review."}
    </span>
    <Button size={size} variant={primary ? "primary" : "secondary"} icon={<IconReset />} loading={retrying}
      disabled={busy || retrying || (missing && (resume || !scoped || !replacement))} onClick={async () => {
        setRetrying(true);
        try { await retryRun(info, fileId, missing ? selection : undefined); }
        finally { setRetrying(false); }
      }}>{resume ? "Continue" : missing ? "Retry on selection" : "Retry"}</Button>
  </div>;
}
