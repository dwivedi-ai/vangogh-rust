import { Skeleton } from "@vangogh/ui";
import { IconArrowUp, IconChosenFolder, IconFolder } from "@vangogh/ui/icons";
import type { DirListing } from "../api/types";

/**
 * The local server's folder list (`/api/fs/dirs`): the browser can't see local paths, so Open
 * folder and Open a codebase browse through it. `onGo` browses into a folder.
 */
export function FolderBrowser({ listing, pending, fetching, onGo }: { listing: DirListing | undefined; pending: boolean; fetching: boolean; onGo: (path: string) => void }) {
  const d = listing;
  return (
    <div className="folder-browser" role="listbox" aria-label="Folders" aria-busy={fetching || undefined}>
      <button type="button" className="folder-browser__row folder-browser__up" disabled={!d?.parent} onClick={() => d?.parent && onGo(d.parent)}>
        <IconArrowUp />
        <span>Up one level</span>
      </button>
      {pending ? (
        [0, 1, 2, 3].map((i) => (
          <div key={i} className="folder-browser__row" aria-hidden="true">
            <Skeleton width="var(--ui-size-14)" height="var(--ui-size-14)" />
            <Skeleton width={`${40 + i * 12}%`} height="var(--ui-size-10)" />
          </div>
        ))
      ) : d && d.entries.length === 0 ? (
        <p className="folder-browser__empty">No folders inside</p>
      ) : (
        d?.entries.map((e) => (
          <button key={e.path} type="button" role="option" aria-selected={false} className="folder-browser__row" data-project={e.isProject || undefined} onClick={() => onGo(e.path)} title={e.path}>
            {e.isProject ? <IconChosenFolder /> : <IconFolder />}
            <span className="u-truncate">{e.name}</span>
            {e.isProject ? <span className="folder-browser__tag">Project</span> : null}
          </button>
        ))
      )}
      {d?.truncated ? <p className="folder-browser__empty">Only the first 500 folders are shown. Type a path to go further.</p> : null}
    </div>
  );
}
