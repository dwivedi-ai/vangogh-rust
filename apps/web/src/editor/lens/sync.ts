import { useQuery } from "@tanstack/react-query";
import { useEffect } from "react";
import { api, type LensRun } from "../../api";
import { queryClient } from "../../api/client";
import { keys, reread } from "../../api/queries";
import { isActive, upsertRun, watchRun } from "../../lib/lens";
import { fitPageFirstView } from "../canvas/viewport";
import type { FileSession } from "../doc/session";
import { useEditor } from "../store";

/*
 * The editor's side of a Lens run (docs/api § Lens): the file's newest run for the status line,
 * kept current by the socket's `lens.progress` (re-read over REST after a reconnect, which doesn't
 * replay progress), and the first screen framed when it lands.
 */

/** The file's newest Lens run (null: the file was never captured). */
export function useLensRun(fileId: string | undefined): LensRun | null {
  const q = useQuery({
    queryKey: keys.lensRuns(fileId ?? ""),
    queryFn: () => api.lensRuns(fileId!),
    enabled: !!fileId,
    staleTime: Infinity,
  }, queryClient);
  const run = q.data?.[0] ?? null;
  // Whoever has the file open while it works watches it: its end is news to them.
  useEffect(() => {
    if (run && isActive(run)) watchRun(run.id);
  }, [run]);
  return run;
}

/** Keep the file's Lens runs current from its socket, and frame the first screen when it lands. */
export function useLensSync(session: FileSession): void {
  useEffect(() => {
    const fileId = session.fileId;
    // A page that is empty when the file shows gets framed on its first Lens screen, once.
    let framed: boolean | null = null;
    const off = session.onSyncEvent((e) => {
      if (e.type === "lens") {
        const run = e.run as LensRun;
        if (run?.fileId === fileId) upsertRun(queryClient, run);
      } else if (e.type === "document") {
        void reread(queryClient, { queryKey: keys.lensRuns(fileId) });
        if (framed === null) framed = pageHasLayers(session) ?? null;
      } else if (e.type === "applied" && framed === false && e.tx.actor.type === "system" && e.tx.label.startsWith("Lens:")) {
        if (pageHasLayers(session)) {
          framed = true;
          fitPageFirstView();
        }
      }
    });
    return off;
  }, [session]);
}

/** Whether the editor's current page has any layers (undefined until the document and page are known). */
function pageHasLayers(session: FileSession): boolean | undefined {
  const doc = session.getSnapshot().doc;
  const pageId = useEditor.getState().pageId ?? doc?.pages()[0];
  if (!doc || !pageId || !doc.get(pageId)) return undefined;
  return doc.children(pageId).length > 0;
}
