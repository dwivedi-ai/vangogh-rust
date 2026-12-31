import { Link, useSearch } from "../navigation";
import { Skeleton } from "@vangogh/ui";
import type { FileMeta } from "../api";
import { useFilesStatus } from "../api/queries";
import type { FileView } from "../state/app";
import { FileCard, FileRow } from "./FileCard";

type Collection = { files: FileMeta[]; view: FileView; showProject?: boolean; loading?: boolean; showReview?: boolean };

/**
 * The grid in two runs (C-01 795:1, 795:434): files with a preview form the card grid, then files
 * without one follow as compact rows two columns wide, so no empty preview box or orphaned card
 * interrupts the grid. Each run keeps the sort order.
 */
export function gridRuns(files: readonly FileMeta[]): { compact: boolean; files: FileMeta[] }[] {
  const cards = files.filter(f => f.thumbnailUrl);
  const rows = files.filter(f => !f.thumbnailUrl);
  return [
    ...(cards.length ? [{ compact: false, files: cards }] : []),
    ...(rows.length ? [{ compact: true, files: rows }] : []),
  ];
}

// Keep the number of mounted context menus bounded, even in a very large workspace.
const pageSize = 50;

export function FileCollection(props: Collection) {
  const { files } = props;
  const requested = Number(useSearch().page);
  if (files.length <= pageSize) return <FileItems {...props} />;
  const last = Math.ceil(files.length / pageSize);
  const page = Number.isSafeInteger(requested) ? Math.min(last, Math.max(1, requested)) : 1;
  const start = (page - 1) * pageSize;
  const end = Math.min(start + pageSize, files.length);
  const link = (label: string, next: number) => (
    <Link className="bui-btn" data-variant="secondary" data-size="md" to="."
      search={current => ({ ...current, page: next === 1 ? undefined : String(next) })}>{label}</Link>
  );
  return <>
    <FileItems {...props} files={files.slice(start, end)} />
    <nav className="file-pages" aria-label="File pages">
      {page > 1 && link("Previous", page - 1)}
      <span>{start + 1}–{end} of {files.length}</span>
      {page < last && link("Next", page + 1)}
    </nav>
  </>;
}

function FileItems({ files, view, showProject = true, loading, showReview = true }: Collection) {
  const status = useFilesStatus().data;
  if (loading) {
    return view === "grid" ? (
      <div className="file-grid" aria-busy="true">
        {Array.from({ length: 8 }, (_, i) => (
          <div key={i} className="file-card file-card--skeleton">
            <Skeleton height="100%" radius="var(--ui-size-10)" className="file-card__thumb" />
            <div className="file-card__info">
              <div className="file-card__text" style={{ gap: "var(--ui-space-6)" }}>
                <Skeleton width="60%" height="var(--ui-size-12)" />
                <Skeleton width="40%" height="var(--ui-size-10)" />
              </div>
            </div>
          </div>
        ))}
      </div>
    ) : (
      <div className="file-list" aria-busy="true">
        {Array.from({ length: 6 }, (_, i) => (
          <div key={i} className="file-row">
            <Skeleton width="var(--ui-size-56)" height="var(--ui-size-36)" />
            <Skeleton width="40%" height="var(--ui-size-12)" />
          </div>
        ))}
      </div>
    );
  }
  if (view === "list") {
    return (
      <div className="file-list" role="table" aria-label="Files" data-project={showProject ? "true" : "false"}>
        <div className="file-row file-row--head" role="row">
          <div role="columnheader" />
          <div role="columnheader">Name</div>
          {showProject ? <div role="columnheader">Project</div> : null}
          <div role="columnheader">Screens</div>
          <div role="columnheader">Last viewed</div>
          <div role="columnheader">Edited</div>
          <div role="columnheader" />
        </div>
        {files.map((f) => (
          <FileRow key={f.id} file={f} showProject={showProject} status={status?.[f.id]} showReview={showReview} />
        ))}
      </div>
    );
  }
  return (
    <div className="file-runs">
      {gridRuns(files).map((run) => (
        <div key={run.files[0]!.id} className="file-grid" data-compact={run.compact || undefined}>
          {run.files.map((f) => (
            <FileCard key={f.id} file={f} showProject={showProject} status={status?.[f.id]} showReview={showReview} compact={run.compact} />
          ))}
        </div>
      ))}
    </div>
  );
}
