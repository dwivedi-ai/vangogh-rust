import type { FileMeta } from "../api";
import { IconButton, Input, Select } from "@vangogh/ui";
import { IconGrid, IconList, IconSearch } from "@vangogh/ui/icons";
import { useNavigate, useSearch } from "../navigation";
import { useApp, type FileFilter, type FileSort } from "../state/app";

/** The collection's search text and project, kept in the URL so they survive opening a file and coming back. */
interface FileQuery {
  q: string;
  project: string;
}

export function useFileQuery(): [FileQuery, (patch: Partial<FileQuery>) => void] {
  const search = useSearch();
  const navigate = useNavigate();
  const query = { q: search.q ?? "", project: search.project ?? "" };
  const set = (patch: Partial<FileQuery>) =>
    navigate({
      to: ".",
      replace: true,
      search: (current) => {
        const next = { ...current, ...patch, page: undefined };
        return { ...next, q: next.q || undefined, project: next.project || undefined };
      },
    });
  return [query, set];
}

interface FilesToolbarProps {
  showFilter?: boolean;
  /** Search the files by name (and project). */
  search?: string;
  /** Narrow a workspace collection to one project; shown when there are several. */
  projects?: readonly { id: string; name: string }[];
}

/**
 * Collection controls in the Atelier order (265:3): search, project, filter, sort, then view.
 * Search and project live in the URL; filter, sort and view are saved preferences. The selects
 * are quiet (no filled backgrounds) and the search keeps its own width (Q-01).
 */
export function FilesToolbar({ showFilter = true, search, projects }: FilesToolbarProps) {
  const { fileView, fileSort, fileFilter, setFileView, setFileSort, setFileFilter } = useApp();
  const [query, setQuery] = useFileQuery();
  return (
    <div className="files-toolbar">
      {search ? (
        <>
        <Input
          type="search"
          icon={<IconSearch />}
          aria-label={search}
          placeholder={search}
          value={query.q}
          onChange={(e) => setQuery({ q: e.target.value })}
          wrapperClassName="files-toolbar__search"
        />
        <div className="files-toolbar__sp" />
        </>
      ) : (
        <div className="files-toolbar__sp" />
      )}
      {projects && projects.length > 1 ? (
        <Select<string>
          ariaLabel="Project"
          variant="ghost"
          value={projects.some((p) => p.id === query.project) ? query.project : ""}
          onChange={(project) => setQuery({ project })}
          options={[{ value: "", label: "All projects" }, ...projects.map((p) => ({ value: p.id, label: p.name }))]}
        />
      ) : null}
      {showFilter ? (
        <Select<FileFilter>
          ariaLabel="Filter"
          variant="ghost"
          value={fileFilter}
          onChange={setFileFilter}
          options={[
            { value: "all", label: "All files" },
            { value: "starred", label: "Starred" },
            { value: "withScreens", label: "With screens" },
          ]}
        />
      ) : null}
      <Select<FileSort>
        ariaLabel="Sort"
        variant="ghost"
        value={fileSort}
        onChange={setFileSort}
        options={[
          { value: "lastViewed", label: "Last viewed" },
          { value: "lastModified", label: "Last modified" },
          { value: "name", label: "Alphabetical" },
        ]}
      />
      <div className="files-toolbar__view" role="radiogroup" aria-label="View">
        <IconButton label="Grid view" icon={<IconGrid />} active={fileView === "grid"} onClick={() => setFileView("grid")} role="radio" aria-checked={fileView === "grid"} />
        <IconButton label="List view" icon={<IconList />} active={fileView === "list"} onClick={() => setFileView("list")} role="radio" aria-checked={fileView === "list"} />
      </div>
    </div>
  );
}

export function applyFileView(files: FileMeta[], sort: FileSort, filter: FileFilter, query: Partial<FileQuery> = {}): FileMeta[] {
  const words = (query.q ?? "").trim().toLowerCase().split(/\s+/).filter(Boolean);
  const filtered = files.filter((f) => {
    if (filter === "starred" ? !f.starred : filter === "withScreens" ? f.screenCount <= 0 : false) return false;
    if (query.project && f.projectId !== query.project) return false;
    const text = `${f.name} ${f.projectName}`.toLowerCase();
    return words.every((w) => text.includes(w));
  });
  const by = {
    lastViewed: (a: FileMeta, b: FileMeta) => (b.lastOpenedAt ?? b.updatedAt).localeCompare(a.lastOpenedAt ?? a.updatedAt),
    lastModified: (a: FileMeta, b: FileMeta) => b.updatedAt.localeCompare(a.updatedAt),
    name: (a: FileMeta, b: FileMeta) => a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true }),
  }[sort];
  return [...filtered].sort(by);
}
