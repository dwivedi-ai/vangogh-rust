import { useNavigate, type Destination } from "../navigation";
import { Dialog, DialogPanel, FittedList, Kbd, OverflowText, menuMetrics } from "@vangogh/ui";
import { IconCode, IconFile, IconFiles, IconFolder, IconHome, IconImportFile, IconNewFile, IconNewFolder, IconOpenFolder, IconSearch, IconSettings, IconStar, IconTrash } from "@vangogh/ui/icons";
import { Fragment, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useProjects, useAllFiles } from "../api/queries";
import { plural } from "../lib/text";
import { useApp } from "../state/app";

export interface PaletteItem {
  id: string;
  label: string;
  group: string;
  icon: ReactNode;
  hint?: string;
  shortcut?: string;
  keywords?: string;
  run: () => void;
}

/** Subsequence match with a score: prefix and word-start hits rank higher. Exported for tests. */
export function fuzzyScore(query: string, text: string): number {
  const q = query.toLowerCase().trim();
  if (!q) return 1;
  const t = text.toLowerCase();
  const idx = t.indexOf(q);
  if (idx === 0) return 100;
  if (idx > 0) return 80 - Math.min(idx, 40) + (/\s/.test(t[idx - 1] ?? "") ? 10 : 0);
  let ti = 0;
  let score = 0;
  for (const ch of q) {
    const found = t.indexOf(ch, ti);
    if (found < 0) return 0;
    score += found === ti ? 3 : 1;
    ti = found + 1;
  }
  return score;
}

export function CommandPalette({ extraItems = [] }: { extraItems?: PaletteItem[] }) {
  const open = useApp((s) => s.commandOpen);
  const setOpen = useApp((s) => s.setCommandOpen);
  const openNewProject = useApp((s) => s.setNewProjectOpen);
  const openNewFile = useApp((s) => s.openNewFile);
  const navigate = useNavigate();
  const projects = useProjects();
  const files = useAllFiles(open);
  const [query, setQuery] = useState("");
  const [active, setActive] = useState(0);
  const listRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const ids = useId();

  // M-01: closed, the palette still plays its pop-out (--ui-dur-close). Meanwhile it is out of the
  // way: inert (no focus, no keys) and out of the accessibility tree. Reopened before it has gone,
  // the same surface comes back (Radix keeps it mounted), so it takes focus to the query again.
  // Its name and description go too: lookups by label still reach an aria-hidden surface.
  const labels = useRef<[string, string][]>([]);
  useLayoutEffect(() => {
    const surface = inputRef.current?.closest<HTMLElement>(".palette");
    if (!surface) return;
    surface.toggleAttribute("inert", !open);
    if (open) {
      surface.removeAttribute("aria-hidden");
      for (const [name, value] of labels.current) surface.setAttribute(name, value);
      labels.current = [];
    } else {
      surface.setAttribute("aria-hidden", "true");
      for (const name of ["aria-label", "aria-labelledby", "aria-describedby"]) {
        const value = surface.getAttribute(name);
        if (value === null) continue;
        labels.current.push([name, value]);
        surface.removeAttribute(name);
      }
    }
    if (open && !surface.contains(document.activeElement)) inputRef.current?.focus({ preventScroll: true });
  }, [open]);

  useEffect(() => {
    if (open) {
      setQuery("");
      setActive(0);
    }
  }, [open]);

  const items = useMemo<PaletteItem[]>(() => {
    if (!open) return [];
    const go = (destination: Destination) => () => navigate(destination);
    const base: PaletteItem[] = [
      ...extraItems,
      { id: "new-file", group: "Actions", label: "New design file", icon: <IconNewFile />, run: () => openNewFile() },
      { id: "new-project", group: "Actions", label: "New project", icon: <IconNewFolder />, run: () => openNewProject(true) },
      { id: "open-folder", group: "Actions", label: "Open folder…", icon: <IconOpenFolder />, keywords: "existing project import link", run: () => useApp.getState().setOpenFolderOpen(true) },
      { id: "open-codebase", group: "Actions", label: "Open a codebase…", icon: <IconCode />, keywords: "lens capture website site url project repo screens import", run: () => useApp.getState().openCodebase() },
      { id: "import-file", group: "Actions", label: "Import file…", icon: <IconImportFile />, keywords: "vangogh upload open local copy", run: () => useApp.getState().openImport() },
      { id: "nav-trash", group: "Go to", label: "Trash", icon: <IconTrash />, keywords: "deleted restore", run: go({ to: "/trash" }) },
      { id: "nav-recents", group: "Go to", label: "Home", keywords: "recents", icon: <IconHome />, run: go({ to: "/" }) },
      { id: "nav-files", group: "Go to", label: "All files", icon: <IconFiles />, run: go({ to: "/all-files" }) },
      { id: "nav-starred", group: "Go to", label: "Starred", icon: <IconStar />, run: go({ to: "/starred" }) },
      { id: "nav-settings", group: "Go to", label: "Settings", icon: <IconSettings />, keywords: "preferences", run: go({ to: "/settings/$section", params: { section: "appearance" } }) },
      { id: "nav-workspace", group: "Go to", label: "Workspace settings", icon: <IconOpenFolder />, keywords: "change link storage folder reveal reconnect", run: go({ to: "/settings/$section", params: { section: "workspace" } }) },
      { id: "nav-shortcuts", group: "Go to", label: "Keyboard shortcuts", icon: <IconSettings />, run: go({ to: "/settings/$section", params: { section: "keyboard" } }) },
    ];
    for (const f of files.data ?? []) {
      base.push({ id: `file-${f.id}`, group: "Files", label: f.name, hint: f.projectName, icon: <IconFile />, run: go({ to: "/files/$fileId", params: { fileId: f.id } }) });
    }
    for (const p of projects.data ?? []) {
      base.push({ id: `project-${p.id}`, group: "Projects", label: p.name, hint: plural(p.fileCount, "file"), icon: <IconFolder />, run: go({ to: "/projects/$projectId", params: { projectId: p.id } }) });
    }
    return base;
  }, [open, extraItems, files.data, projects.data, navigate, openNewFile, openNewProject]);

  const results = useMemo(() => {
    if (!query.trim()) return items;
    return items
      .map((it) => ({ it, s: Math.max(fuzzyScore(query, it.label), fuzzyScore(query, `${it.keywords ?? ""} ${it.hint ?? ""}`) * 0.6) }))
      .filter((x) => x.s > 0)
      .sort((a, b) => b.s - a.s)
      .map((x) => x.it);
  }, [items, query, open]);

  useEffect(() => setActive(0), [query]);
  useEffect(() => {
    listRef.current?.querySelector<HTMLElement>(`[data-index="${active}"]`)?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const runItem = (it: PaletteItem | undefined) => {
    if (!it) return;
    setOpen(false);
    it.run();
  };

  let lastGroup = "";
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <DialogPanel title="Command palette" description="Search files, projects and actions" className="palette" overlayClassName="palette-overlay">
          <div className="palette__input">
            <IconSearch />
            <input
              ref={inputRef}
              autoFocus
              placeholder="Search files, projects and actions…"
              value={query}
              role="combobox"
              aria-expanded="true"
              aria-controls={`${ids}-list`}
              aria-activedescendant={results[active] ? `${ids}-${results[active].id}` : undefined}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "ArrowDown") {
                  e.preventDefault();
                  setActive((a) => Math.min(results.length - 1, a + 1));
                } else if (e.key === "ArrowUp") {
                  e.preventDefault();
                  setActive((a) => Math.max(0, a - 1));
                } else if (e.key === "Enter") {
                  e.preventDefault();
                  runItem(results[active]);
                }
              }}
            />
            <Kbd shortcut="Esc" />
          </div>
          <FittedList rows={menuMetrics.rows} surface=".palette" className="palette__list" id={`${ids}-list`} role="listbox" aria-label="Results" ref={listRef}>
            {results.length === 0 ? <div className="palette__empty">No results for “{query}”</div> : null}
            {results.map((it, i) => {
              const header = it.group !== lastGroup ? it.group : null;
              lastGroup = it.group;
              return (
                <Fragment key={it.id}>
                  {header ? <div className="palette__group" role="presentation" data-list-row>{header}</div> : null}
                  <div
                    id={`${ids}-${it.id}`}
                    role="option"
                    aria-selected={i === active}
                    data-index={i}
                    className="palette__item"
                    aria-label={it.hint ? `${it.label}, ${it.hint}` : it.label}
                    onMouseMove={() => setActive(i)}
                    onClick={() => runItem(it)}
                  >
                    {it.icon}
                    <OverflowText text={it.label} middle={it.group === "Files" || it.group === "Projects"} />
                    {it.hint ? <span className="palette__hint u-truncate" title={it.hint}>{it.hint}</span> : null}
                    {it.shortcut ? <Kbd shortcut={it.shortcut} /> : null}
                  </div>
                </Fragment>
              );
            })}
          </FittedList>
      </DialogPanel>
    </Dialog>
  );
}
