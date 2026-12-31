import type { Node, NodeId, VariableType } from "@vangogh/engine";
import {
  Button,
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
  IconButton,
  Input,
  Menu,
  MenuContent,
  MenuItem,
  MenuSeparator,
  MenuSub,
  MenuSubContent,
  MenuSubTrigger,
  MenuTrigger,
  Select,
  toast,
  variableWindow,
  overlayMetrics,
  editorMetrics,
} from "@vangogh/ui";
import { IconChevronRight, IconClose, IconCodeFile, IconContract, IconDownload, IconExpand, IconHidden, IconJson, IconPanelLeft, IconPencil, IconPlus, IconSearch, IconTrash, IconUngroup, IconUpload, IconVisible } from "@vangogh/ui/icons";
import { useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { api } from "../../api";
import { RenameField, useMenuRename } from "../../components/RenameField";
import { plural } from "../../lib/text";
import { activeSession, useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { ImportTokensDialog, useImportDialog } from "./ImportTokensDialog";
import { download, EXPORT_FORMATS, planImport, type PickedFile } from "./tokensIO";
import * as cmd from "./variableCommands";
import { VariableTable } from "./VariableTable";
import { CreateVariableMenu } from "./CreateVariableMenu";
import { collections, groupTree, matchesSearch, TYPE_LABEL, TYPES, variablesOf, type GroupNode } from "./variables";
import { useVariablesView } from "./viewState";

/*
 * Local variables (Figma: the Variables view; docs/research/figma-design-system-parity.md § 7):
 * a sidebar of collections and their slash groups, a table with a column per mode (the default
 * left-most), search and a type filter, Import / Export, full-window or a floating window.
 * Every edit is a registered command; the canvas keeps its own keys (only undo / redo pass).
 */

/** Keys the editor keeps while the view has focus: undo and redo. Everything else stays in the view. */
function passesThrough(e: ReactKeyboardEvent): boolean {
  if (!(e.metaKey || e.ctrlKey)) return false;
  const k = e.key.toLowerCase();
  return k === "z" || k === "y";
}

export function VariablesView() {
  const open = useVariablesView((s) => s.open);
  if (!open) return null;
  return <VariablesWindow />;
}

function VariablesWindow() {
  const { minimized, sidebar, close, setMinimized, toggleSidebar, setCollection } = useVariablesView();
  const chosen = useVariablesView((s) => s.collection);
  const group = useVariablesView((s) => s.group);
  const cols = useDoc((s) => (s.doc ? collections(s.doc) : []), sameNodes);
  const current = cols.find((c) => c.id === chosen) ?? cols[0] ?? null;
  const [query, setQuery] = useState("");
  const [typeFilter, setTypeFilter] = useState<VariableType | "all">("all");
  const rootRef = useRef<HTMLDivElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const fileId = useEditor((s) => s.fileId);

  // Focus moves into the view as it opens, and back to the canvas as it closes (Esc, ×).
  useEffect(() => {
    rootRef.current?.focus();
    return () => {
      const active = document.activeElement as HTMLElement | null;
      if (!active || active === document.body || rootRef.current?.contains(active)) (document.querySelector(".canvas") as HTMLElement | null)?.focus?.();
    };
  }, []);

  // A deleted collection: show the first one.
  useEffect(() => {
    if (chosen && !cols.some((c) => c.id === chosen)) setCollection(null);
  }, [chosen, cols, setCollection]);

  const onKeyDown = (e: ReactKeyboardEvent) => {
    if (passesThrough(e)) return;
    e.stopPropagation();
    // Esc in a menu or popover (portaled, but bubbling here through React) closes only that.
    const inside = rootRef.current?.contains(e.target as globalThis.Node);
    if (e.key === "Escape" && inside && !e.defaultPrevented) {
      e.preventDefault();
      close();
    }
    // Full-window, the view is modal (aria-modal): Tab cycles inside it, never into the editor behind.
    if (e.key === "Tab" && !minimized && inside && rootRef.current) keepTabInside(e, rootRef.current);
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "f") {
      e.preventDefault();
      searchRef.current?.focus();
    }
  };

  const floating = useFloating(minimized);

  return (
    <div
      ref={rootRef}
      className="vars"
      data-minimized={minimized || undefined}
      role="dialog"
      aria-label="Local variables"
      aria-modal={!minimized}
      tabIndex={-1}
      onKeyDown={onKeyDown}
      style={minimized ? floating.style : undefined}
    >
      <header className="vars__head" onPointerDown={minimized ? floating.onPointerDown : undefined}>
        {/* 745:135: an empty file shows only the title and the window's own actions; search, type and the sidebar come with the first variable. */}
        {cols.length ? <IconButton label={sidebar ? "Hide sidebar" : "Show sidebar"} icon={<IconPanelLeft />} onClick={toggleSidebar} /> : null}
        <span className="vars__title">Local variables</span>
        <span className="vars__sp" />
        {cols.length ? (
          <>
            <Input
              ref={searchRef}
              wrapperClassName="vars__search"
              icon={<IconSearch aria-hidden />}
              aria-label="Search variables"
              placeholder="Search"
              value={query}
              spellCheck={false}
              onChange={(e) => setQuery(e.target.value)}
              onKeyDown={(e) => e.key === "Escape" && query && (e.preventDefault(), setQuery(""))}
            />
            <Select<VariableType | "all">
              ariaLabel="Variable type"
              value={typeFilter}
              onChange={setTypeFilter}
              options={[{ value: "all", label: "All types" }, ...TYPES.map((t) => ({ value: t, label: TYPE_LABEL[t] }))]}
            />
          </>
        ) : null}
        <ImportExportMenu fileId={fileId} hasVariables={cols.length > 0} />
        <IconButton label={minimized ? "Expand" : "Minimize"} icon={minimized ? <IconExpand /> : <IconContract />} onClick={() => setMinimized(!minimized)} />
        <IconButton label="Close" icon={<IconClose />} shortcut="Escape" shortcutFixed onClick={close} />
      </header>
      <div className="vars__body">
        {sidebar && cols.length ? <Sidebar collections={cols} current={current} /> : null}
        <main className="vars__main">
          {current ? (
            <CollectionTable collection={current} group={group} query={query} typeFilter={typeFilter} />
          ) : (
            <EmptyFile />
          )}
        </main>
      </div>
      {minimized ? <span className="vars__grip" aria-hidden onPointerDown={floating.onResizeDown} /> : null}
      <ImportTokensDialog />
    </div>
  );
}

function sameNodes(a: readonly Node[], b: readonly Node[]): boolean {
  return a.length === b.length && a.every((n, i) => n === b[i]);
}

/* ---------- Floating window (Minimize) ---------- */

interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** The minimized window's box: dragged by its header, resized from its corner, kept on screen. */
function fitWindow(b?: Box): Box {
  const { edge } = overlayMetrics;
  const { width, height, minWidth, minHeight } = variableWindow;
  const w = Math.min(Math.max(b?.w ?? width, minWidth), window.innerWidth - edge * 2);
  const h = Math.min(Math.max(b?.h ?? height, minHeight), window.innerHeight - edge * 2);
  const x = Math.min(Math.max(b?.x ?? (window.innerWidth - w) / 2, edge), window.innerWidth - w - edge);
  const y = Math.min(Math.max(b?.y ?? (window.innerHeight - h) / 2, editorMetrics.topbar), window.innerHeight - h - edge);
  return { w, h, x, y };
}

function useFloating(minimized: boolean) {
  const [current, setBox] = useState<Box>(() => fitWindow());
  useEffect(() => {
    const resize = () => setBox(fitWindow);
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  }, []);
  const drag = (e: ReactPointerEvent, resize: boolean) => {
    if (e.button !== 0 || (!resize && (e.target as HTMLElement).closest("button,input,select,[role=combobox]"))) return;
    e.preventDefault();
    const start = { px: e.clientX, py: e.clientY, ...current };
    const move = (ev: PointerEvent) => {
      const dx = ev.clientX - start.px;
      const dy = ev.clientY - start.py;
      setBox(fitWindow(resize ? { ...start, w: start.w + dx, h: start.h + dy } : { ...start, x: start.x + dx, y: start.y + dy }));
    };
    const up = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
  };
  return {
    style: minimized ? { left: current.x, top: current.y, width: current.w, height: current.h } : undefined,
    onPointerDown: (e: ReactPointerEvent) => drag(e, false),
    onResizeDown: (e: ReactPointerEvent) => drag(e, true),
  };
}

/* ---------- Sidebar: collections and groups ---------- */

function Sidebar({ collections: cols, current }: { collections: Node[]; current: Node | null }) {
  const setCollection = useVariablesView((s) => s.setCollection);
  const group = useVariablesView((s) => s.group);
  const setGroup = useVariablesView((s) => s.setGroup);
  const [renaming, setRenaming] = useState<NodeId | null>(null);
  const names = useDoc((s) => (s.doc && current ? variablesOf(s.doc, current.id).map((v) => v.name) : []), (a, b) => a.length === b.length && a.every((n, i) => n === b[i]));
  const tree = useMemo(() => groupTree(names), [names]);
  const nests = tree.some((g) => g.children.length > 0);

  const create = async () => {
    const id = await cmd.createCollection();
    if (id) {
      setCollection(id);
      setRenaming(id);
    }
  };

  return (
    <aside className="vars__side" aria-label="Collections">
      <div className="vars__side-head">
        <span>Collections</span>
        <IconButton label="Create collection" icon={<IconPlus />} onClick={() => void create()} />
      </div>
      <ul className="vars__cols" role="listbox" aria-label="Collections">
        {cols.map((c) => (
          <CollectionItem key={c.id} collection={c} active={c.id === current?.id} renaming={renaming === c.id} setRenaming={setRenaming} />
        ))}
      </ul>
      {current && tree.length ? (
        <>
          <div className="vars__side-head vars__side-head--groups">
            <span>Groups</span>
          </div>
          <ul className="vars__groups" role="tree" aria-label="Groups">
            <li role="treeitem" aria-selected={group === ""} className="vars__group" data-active={group === "" || undefined} onClick={() => setGroup("")}>
              <span className="vars__group-name">All</span>
              <span className="vars__count">{names.length}</span>
            </li>
            {tree.map((g) => (
              <GroupItem key={g.path} node={g} depth={0} collection={current.id} nested={nests} />
            ))}
          </ul>
        </>
      ) : null}
    </aside>
  );
}

function CollectionItem({ collection, active, renaming, setRenaming }: { collection: Node; active: boolean; renaming: boolean; setRenaming: (id: NodeId | null) => void }) {
  const setCollection = useVariablesView((s) => s.setCollection);
  const rename = useMenuRename(() => setRenaming(collection.id));
  const modes = collection.variableCollection!.modes.length;
  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>
        <li
          role="option"
          aria-selected={active}
          className="vars__col"
          data-active={active || undefined}
          onClick={() => setCollection(collection.id)}
          onDoubleClick={() => setRenaming(collection.id)}
        >
          {renaming ? (
            <RenameField
              value={collection.name}
              ariaLabel="Collection name"
              className="vars__rename"
              onCommit={(name) => {
                setRenaming(null);
                void cmd.renameCollection(collection.id, name);
              }}
              onCancel={() => setRenaming(null)}
            />
          ) : (
            <>
              <span className="vars__col-name u-truncate">{collection.name}</span>
              <span className="vars__count">{modes > 1 ? plural(modes, "mode") : ""}</span>
            </>
          )}
        </li>
      </ContextMenuTrigger>
      <ContextMenuContent onCloseAutoFocus={rename.onCloseAutoFocus}>
        <ContextMenuItem icon={<IconPencil />} onSelect={rename.select}>Rename collection</ContextMenuItem>
        <ContextMenuItem icon={collection.variableCollection!.hiddenFromPublishing ? <IconVisible /> : <IconHidden />} onSelect={() => void cmd.setHidden([collection.id], !collection.variableCollection!.hiddenFromPublishing)}>
          {collection.variableCollection!.hiddenFromPublishing ? "Show when publishing" : "Hide from publishing"}
        </ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem icon={<IconTrash />} tone="danger" onSelect={() => void cmd.deleteCollection(collection.id)}>
          Delete collection
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

function GroupItem({ node, depth, collection, nested }: { node: GroupNode; depth: number; collection: NodeId; nested: boolean }) {
  const group = useVariablesView((s) => s.group);
  const setGroup = useVariablesView((s) => s.setGroup);
  const [renaming, setRenaming] = useState(false);
  const [open, setOpen] = useState(true);
  const rename = useMenuRename(() => setRenaming(true));
  const active = group === node.path;
  return (
    <>
      <ContextMenu>
        <ContextMenuTrigger asChild>
          <li
            role="treeitem"
            aria-selected={active}
            aria-expanded={node.children.length ? open : undefined}
            className="vars__group"
            data-active={active || undefined}
            style={depth ? { paddingLeft: `calc(var(--ui-inline) + ${depth} * var(--ui-size-16))` } : undefined}
            onClick={() => setGroup(node.path)}
            onDoubleClick={() => setRenaming(true)}
          >
            {node.children.length ? (
              <button type="button" className="vars__twisty" aria-label={open ? "Collapse" : "Expand"} data-open={open || undefined} onClick={(e) => (e.stopPropagation(), setOpen(!open))}>
                <IconChevronRight />
              </button>
            ) : nested ? (
              <span className="vars__twisty" />
            ) : null}
            {renaming ? (
              <RenameField
                value={node.name}
                ariaLabel="Group name"
                className="vars__rename"
                onCommit={(name) => {
                  setRenaming(false);
                  const parent = node.path.slice(0, node.path.length - node.name.length);
                  const to = `${parent}${name}`;
                  if (group === node.path) setGroup(to);
                  void cmd.renameGroup(collection, node.path, to);
                }}
                onCancel={() => setRenaming(false)}
              />
            ) : (
              <span className="vars__group-name u-truncate">{node.name}</span>
            )}
            <span className="vars__count">{node.count}</span>
          </li>
        </ContextMenuTrigger>
        <ContextMenuContent onCloseAutoFocus={rename.onCloseAutoFocus}>
          <ContextMenuItem icon={<IconPencil />} onSelect={rename.select}>Rename group</ContextMenuItem>
          <ContextMenuItem
            icon={<IconUngroup />}
            onSelect={() => {
              if (group.startsWith(node.path)) setGroup("");
              void cmd.ungroup(collection, node.path);
            }}
          >
            Ungroup
          </ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem
            icon={<IconTrash />}
            tone="danger"
            onSelect={() => {
              if (group.startsWith(node.path)) setGroup("");
              cmd.deleteGroup(collection, node.path);
            }}
          >
            Delete group
          </ContextMenuItem>
        </ContextMenuContent>
      </ContextMenu>
      {open ? node.children.map((c) => <GroupItem key={c.path} node={c} depth={depth + 1} collection={collection} nested={nested} />) : null}
    </>
  );
}

const TABBABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** Tab from the last control goes to the first, ⇧Tab from the first (or the view itself) to the last. */
function keepTabInside(e: ReactKeyboardEvent, root: HTMLElement): void {
  const list = [...root.querySelectorAll<HTMLElement>(TABBABLE)].filter((el) => !el.closest("[hidden], [inert]"));
  const first = list[0];
  const last = list[list.length - 1];
  if (!first || !last) return;
  const at = document.activeElement;
  if (e.shiftKey && (at === first || at === root)) {
    e.preventDefault();
    last.focus();
  } else if (!e.shiftKey && at === last) {
    e.preventDefault();
    first.focus();
  }
}

/* ---------- The table of the current collection ---------- */

function CollectionTable({ collection, group, query, typeFilter }: { collection: Node; group: string; query: string; typeFilter: VariableType | "all" }) {
  const vars = useDoc((s) => (s.doc ? variablesOf(s.doc, collection.id) : []), sameNodes);
  // The document only matters to a search (alias names, values); without one, a document that
  // changes elsewhere (the canvas, an AI decision shown in its commit window) doesn't re-render the table.
  const doc = useDoc((s) => (query.trim() ? s.doc : null));
  const modes = collection.variableCollection!.modes;
  const shown = vars.filter(
    (v) => (group === "" || v.name.startsWith(`${group}/`)) && (typeFilter === "all" || v.variable!.resolvedType === typeFilter) && (!doc || matchesSearch(doc, v, query, modes)),
  );
  const filtered = shown.length !== vars.length;
  return <VariableTable collection={collection} variables={shown} filtered={filtered} group={group} />;
}

/** No variables in the file yet (745:135): one line and Create variable ▸ type, on the content edge. */
function EmptyFile() {
  const setCollection = useVariablesView((s) => s.setCollection);
  return (
    <div className="vars__empty">
      <p className="vars__empty-title">No variables yet</p>
      <CreateVariableMenu
        collection={null}
        group=""
        onCreated={(id) => {
          const col = activeSession()?.getSnapshot().doc?.get(id)?.parent;
          if (col) setCollection(col);
          useVariablesView.getState().setRenameNext(id);
        }}
      >
        <Button variant="primary" icon={<IconPlus />}>
          Create variable
        </Button>
      </CreateVariableMenu>
    </div>
  );
}

/* ---------- Import / Export ---------- */

function ImportExportMenu({ fileId, hasVariables }: { fileId: string | null; hasVariables: boolean }) {
  const input = useRef<HTMLInputElement>(null);
  const showImport = useImportDialog((s) => s.show);
  const exportAs = async (format: (typeof EXPORT_FORMATS)[number]["format"]) => {
    if (!fileId) return;
    try {
      const out = await api.exportTokens(fileId, format);
      download(out.filename, out.text, out.mediaType);
      if (out.warnings.length) {
        toast({ tone: "warning", title: `Exported ${out.filename} — ${plural(out.warnings.length, "item")} left out`, description: out.warnings.slice(0, 4).join("\n") + (out.warnings.length > 4 ? "\n…" : ""), duration: 8000 });
      }
    } catch (err) {
      toast({ tone: "danger", title: "Couldn't export the variables", description: err instanceof Error ? err.message : String(err) });
    }
  };
  const onFiles = async (list: FileList | null) => {
    if (!list?.length) return;
    const files: PickedFile[] = await Promise.all([...list].map(async (f) => ({ name: f.name, text: await f.text() })));
    const plan = planImport(files);
    if ("error" in plan) {
      toast({ tone: "warning", title: "Can't import these files", description: plan.error });
      return;
    }
    showImport(plan);
  };
  return (
    <>
      <Menu>
        <MenuTrigger asChild>
          <IconButton label="Import and export" icon={<IconDownload />} />
        </MenuTrigger>
        <MenuContent align="end">
          <MenuItem icon={<IconUpload />} onSelect={() => input.current?.click()}>
            Import variables…
          </MenuItem>
          <MenuSeparator />
          <MenuSub>
            <MenuSubTrigger icon={<IconDownload />} disabled={!hasVariables}>
              Export variables
            </MenuSubTrigger>
            <MenuSubContent>
              {EXPORT_FORMATS.map((f) => (
                <MenuItem key={f.format} icon={f.hint.endsWith(".json") ? <IconJson /> : <IconCodeFile />} hint={f.hint} onSelect={() => void exportAs(f.format)}>
                  {f.label}
                </MenuItem>
              ))}
            </MenuSubContent>
          </MenuSub>
        </MenuContent>
      </Menu>
      <input
        ref={input}
        type="file"
        hidden
        multiple
        accept=".json,.css,application/json,text/css"
        aria-label="Token files"
        data-testid="tokens-file-input"
        onChange={(e) => {
          void onFiles(e.currentTarget.files);
          e.currentTarget.value = "";
        }}
      />
    </>
  );
}
