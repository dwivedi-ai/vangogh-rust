import { Button, Spinner } from "@vangogh/ui";
import { IconHistory, IconReset } from "@vangogh/ui/icons";
import { useState } from "react";
import { useVersionCompare } from "../../api/queries";
import { useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { RestoreScreen } from "./RestoreScreen";
import { differsFromCurrent, exitPreview, layersChanged, restoreVersion, useVersionPreview, versionByline, versionTime, versionTitle } from "../versions/history";

/**
 * Over the canvas while a version is previewed (read-only): which version, what restoring it
 * would change, and the ways out — back to the current version, or restore this one — with
 * equal weight (Decision Kit; Restore is one undoable step). With one of its screens selected,
 * Restore this screen brings back just that screen (D33).
 */
export function VersionBanner({ fileId }: { fileId: string }) {
  const preview = useVersionPreview((s) => s.preview);
  const live = useVersionCompare(fileId, preview?.version.id ?? null, "live");
  const [restoring, setRestoring] = useState(false);
  // A screen of the version, selected on it (the canvas shows the version while previewing).
  const screen = useEditor((s) => (s.selection.length === 1 ? s.selection[0]! : null));
  const screenName = useDoc((s) => (screen && preview?.doc && s.doc === preview.doc && s.doc.isScreen(screen) ? s.doc.get(screen)?.name ?? null : null));
  if (!preview) return null;
  const v = preview.version;
  const n = live.data ? layersChanged(live.data.layers) : null;
  return (
    <div className="review-bar version-bar" data-overlay role="region" aria-label="Version preview" aria-live="polite">
      <span className="review-bar__icon">{preview.doc ? <IconHistory /> : <Spinner label="Opening the version" />}</span>
      <div className="review-bar__text">
        <span className="review-bar__title u-truncate">{versionTitle(v)}</span>
        <span className="review-bar__meta u-truncate">
          {versionByline(v)} · {versionTime(v)}
          {n === null ? "" : ` · ${differsFromCurrent(n)}`}
        </span>
      </div>
      <span className="review-bar__actions">
        <Button variant="secondary" size="sm" onClick={exitPreview}>
          Back to current version
        </Button>
        {screen && screenName !== null ? <RestoreScreen key={`${v.id}:${screen}`} fileId={fileId} version={v} screen={screen} name={screenName} /> : null}
        <Button
          variant="secondary"
          size="sm"
          icon={<IconReset />}
          loading={restoring}
          disabled={!preview.doc || n === 0}
          onClick={async () => {
            setRestoring(true);
            await restoreVersion(fileId, v);
            setRestoring(false);
          }}
        >
          Restore
        </Button>
      </span>
    </div>
  );
}
