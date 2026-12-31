import type { RunInfo } from "@vangogh/engine";
import { useEffect, useState } from "react";
import { useAiStatus } from "../../api/queries";
import { usageRows } from "../../components/UsageMeter";
import { plural } from "../../lib/text";
import { formatDuration } from "../../lib/time";

/** A finished run's line while it still works: "12 steps · 3m 12s · 5-hour 42% used". Of the agent's
 * allowance it names the window nearest its end. */
export function RunProgress({ info }: { info: RunInfo }) {
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const tick = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(tick);
  }, []);
  const status = useAiStatus().data;
  const agent = status?.runtimes?.[info.provider ?? ""] ?? (status?.provider === info.provider ? status : null);
  const [fullest] = usageRows(agent?.usage).sort((a, b) => b.percent - a.percent);
  // It stands inside regions that announce their changes, which a ticking clock must not do.
  return (
    <span role="timer" aria-live="off" className="u-num">
      {[info.stepCount ? plural(info.stepCount, "step") : null, formatDuration(now - Date.parse(info.createdAt)), fullest && `${fullest.label} ${fullest.percent}% used`]
        .filter(Boolean).join(" · ")}
    </span>
  );
}
