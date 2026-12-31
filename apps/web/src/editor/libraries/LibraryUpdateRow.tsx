import type { NodeId } from "@vangogh/engine";
import { Button } from "@vangogh/ui";
import { useState } from "react";
import { useDoc } from "../doc/useFileSync";
import { takeUpdates } from "./actions";
import { updateForInstance } from "./model";
import { useLibrariesModal } from "./state";
import { useLibraryStatus } from "./status";

/*
 * Design tab ▸ Instance: "Update available" when the selected instance's library published a
 * newer version of its component (Figma § 11), with Update and Review update. The file keeps one
 * copy per library component (D31), so Update brings that component — and so every instance of
 * it in this file — to the new version (Figma's "Update selected instance" can leave others on
 * the old version; vanGogh's copies can't differ per instance). One undo step.
 */

export function LibraryUpdateRow({ instance }: { instance: NodeId }) {
  const { updates } = useLibraryStatus();
  const update = useDoc((s) => (s.doc && updates.length ? updateForInstance(s.doc, instance, updates) : null), (a, b) => a?.item.key === b?.item.key && a?.library.version === b?.library.version);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  if (!update) return null;
  const { library, item } = update;
  return (
    <div className="ds-update" role="group" aria-label="Library update">
      <p className="ds-update__text">
        <span className="ds-update__dot" aria-hidden="true" />
        <span className="ds-update__title">Update available</span>
        <span className="ds-update__meta u-truncate">
          {library.fileName} · version {library.version}
        </span>
      </p>
      <div className="ds-update__actions">
        <Button
          size="sm"
          loading={busy}
          onClick={async () => {
            setBusy(true);
            setError(await takeUpdates([{ file: library.file, items: [item.key] }]));
            setBusy(false);
          }}
        >
          Update component
        </Button>
        <Button size="sm" onClick={() => useLibrariesModal.getState().show("updates", { kind: "review", file: library.file, key: item.key })}>
          Review update
        </Button>
      </div>
      {error ? <p className="libs__error">{error}</p> : null}
    </div>
  );
}
