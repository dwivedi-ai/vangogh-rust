import type { RunState } from "@vangogh/engine";
import { Button, IconButton, Spinner, Tooltip } from "@vangogh/ui";
import { IconArrowUp, IconRectangle } from "@vangogh/ui/icons";
import { useState } from "react";
import { providerName } from "../../state/app";
import { stopRun } from "./runs";

/** Stop for the running run. It names the running worker whenever the next request would go
 * to a different one, and stays "Stopping…" until the run itself ends (this unmounts it). */
export function ComposerStop({ run, nextDiffers }: { run: RunState; nextDiffers: boolean }) {
  const [stopping, setStopping] = useState(false);
  const name = `Stop ${providerName(run.info.provider)}`;
  const stop = async () => {
    if (stopping) return;
    setStopping(true);
    // stopRun reports its own failure; Stop is offered again.
    if (!await stopRun(run.info.runId)) setStopping(false);
  };
  const button = (
    <Button variant="secondary" size="md" className="composer__stop ai-stop" disabled={stopping}
      icon={<IconRectangle className="ai-stop-icon" />} aria-label={nextDiffers && !stopping ? name : undefined} onClick={() => void stop()}>
      {stopping ? "Stopping…" : "Stop"}
    </Button>
  );
  return nextDiffers ? <Tooltip content={name}>{button}</Tooltip> : button;
}

export function ComposerSendButton({ label, canSend, busy, waiting, onSend }: {
  label: string; canSend: boolean; busy: boolean; waiting: boolean; onSend: () => void;
}) {
  return (
    <IconButton label={label} shortcut="Enter" shortcutFixed className="composer__send"
      icon={busy ? <Spinner label={waiting ? "Sending once the image is uploaded" : "Sending"} /> : <IconArrowUp />}
      active={canSend} disabled={!canSend} onClick={onSend} />
  );
}
