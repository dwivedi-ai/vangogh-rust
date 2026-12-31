import type { NodeId } from "@vangogh/engine";
import { Button, IconButton, Menu, MenuContent, MenuRadioGroup, MenuRadioItem, MenuTrigger, ScrollArea } from "@vangogh/ui";
import { IconChevronDown, IconClose, IconCollapse, IconFilter, IconSearch } from "@vangogh/ui/icons";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type MouseEvent as ReactMouseEvent } from "react";
import { toggleInSelection } from "../doc/selection";
import { useDoc } from "../doc/useFileSync";
import { shownDoc, useShownDoc } from "../doc/scene";
import { useBatchRename } from "./BatchRenameDialog";
import { CanvasContextMenu, type ContextMenuState } from "../canvas/CanvasContextMenu";
import { worldBounds } from "../doc/geometry";
import { useEditor } from "../store";
import { useLayerDrag } from "./rowDrag";
import { useRowHeight, useScrollWindow } from "../../lib/virtual";
import { useReview, useRunningRuns } from "../review/useReview";
import { editingLayers, pendingByTopLevel } from "./layerStatus";
import { rowLayout, rowTop, scrollToRowAt, totalHeight, visibleRows } from "./rowLayout";
import { flattenTree, filterTree, FILTERS, matchesFilter, type LayerFilter } from "./tree";
import { LayerRow } from "./LayerRow";
import { PageSwitcher } from "./PageSwitcher";

/** Rows rendered beyond the viewport on each side. */
const OVERSCAN = 10;
/** `.layers` top padding (px) above the first row. */
const LIST_PAD_TOP = 0;

export function LayersSection() {
  const treeRef = useRef<HTMLDivElement>(null);
  const viewportRef = useRef<HTMLDivElement>(null);
  const { drag, onPress, suppressClick } = useLayerDrag(treeRef);
  const pageId = useEditor((s) => s.pageId);
  const expanded = useEditor((s) => s.expanded);
  const selection = useEditor((s) => s.selection);
  // Layers lists what the canvas shows: a suggestion's After view while it is shown.
  const doc = useShownDoc();
  const edited = useDoc((s) => s.doc);
  const version = useDoc((s) => s.version);
  // Search (the magnifier in the Layers header): matches and their parents, across collapsed groups.
  const [search, setSearch] = useState("");
  const [filter, setFilter] = useState<LayerFilter>("All layers");
  const preview = useReview()?.preview;
  const changes = useMemo(() => preview && new Set([...preview.added, ...preview.changed, ...preview.removed]), [preview]);
  const query = search?.trim() ?? "";
  const found = useMemo(() => ((query || filter !== "All layers") && doc && pageId && doc.get(pageId) ? filterTree(doc, pageId, query, n => matchesFilter(filter, n, pageId, changes ?? undefined)) : null), [doc, pageId, query, version, filter, changes]);
  // Rows depend on structure only; each row subscribes to its own node for names and flags.
  const tree = useMemo(() => (doc && pageId && doc.get(pageId) ? flattenTree(doc, pageId, expanded) : []), [doc, pageId, expanded, version]);
  const rows = found ? found.rows : tree;
  const indexOf = useMemo(() => new Map(rows.map((r, i) => [r.id, i])), [rows]);
  // Pending review per screen (aggregate) and the layers a running run is editing right now.
  const pending = useMemo(() => (edited && pageId && preview ? pendingByTopLevel(preview, edited, pageId) : null), [edited, pageId, preview]);
  const running = useRunningRuns();
  const editing = useMemo(() => editingLayers(running), [running]);

  // Virtualization: only the rows near the viewport are in the DOM (100k-layer files stay fast).
  // Top-level screens are taller than the layers inside them; both heights are measured from CSS.
  const win = useScrollWindow(viewportRef);
  const metric = useRef<HTMLDivElement>(null);
  const screenMetric = useRef<HTMLDivElement>(null);
  const rowHeight = useRowHeight(metric);
  const screenHeight = useRowHeight(screenMetric);
  const screens = useMemo(() => rows.map((r) => r.depth === 0 && !!doc?.isScreen(r.id)), [rows, doc, version]);
  const layout = useMemo(() => rowLayout(screens, rowHeight, screenHeight || rowHeight), [screens, rowHeight, screenHeight]);
  const range = rowHeight > 0 ? visibleRows(layout, win.scrollTop, win.height, LIST_PAD_TOP, OVERSCAN) : { start: 0, end: 0 };
  const shown = rows.slice(range.start, range.end);
  // Roving tabindex: Tab reaches the tree at its first selected row, else its first row (with
  // nothing selected, or the selection scrolled out of the rendered range, Tab skipped the tree).
  const selected = new Set(selection);
  const tabStop = (shown.find((r) => selected.has(r.id)) ?? shown[0])?.id;

  const reveal = useCallback(
    (index: number) => {
      const vp = viewportRef.current;
      if (!vp) return;
      const top = scrollToRowAt(layout, vp.scrollTop, vp.clientHeight, index, LIST_PAD_TOP);
      if (top !== null) vp.scrollTop = top;
    },
    [layout],
  );

  // Reveal layers selected elsewhere (canvas, AI steps): scroll the first one into view once
  // per selection change, not on every expand/collapse.
  const lastSelection = useRef(selection);
  useEffect(() => {
    if (lastSelection.current === selection) return;
    lastSelection.current = selection;
    const i = selection.map((id) => indexOf.get(id)).find((x) => x !== undefined);
    if (i !== undefined) reveal(i);
  }, [selection, indexOf, reveal]);

  // ⇧-click selects the rows between the last-clicked one and this one, in panel order (Figma).
  const anchor = useRef<NodeId | null>(null);
  const rowsRef = useRef(rows);
  rowsRef.current = rows;
  const onSelect = useCallback((id: NodeId, e: ReactMouseEvent) => {
    const st = useEditor.getState();
    const list = rowsRef.current.filter((r) => !r.context).map((r) => r.id);
    const from = anchor.current ? list.indexOf(anchor.current) : -1;
    const to = list.indexOf(id);
    if (e.shiftKey && from >= 0 && to >= 0) {
      st.select(list.slice(Math.min(from, to), Math.max(from, to) + 1));
      return;
    }
    anchor.current = id;
    if (e.metaKey || e.ctrlKey) st.select(toggleInSelection(st.selection, id));
    else st.select([id]);
  }, []);

  // Right-click a row: the layer menu (the canvas one), for the row's layer — selected first (Figma).
  const [rowMenu, setRowMenu] = useState<ContextMenuState | null>(null);
  const onContextMenu = (e: ReactMouseEvent) => {
    const row = (e.target as Element).closest<HTMLElement>("[role=treeitem]");
    const id = row?.dataset.id;
    const d = shownDoc();
    if (!id || !d?.get(id)) return;
    e.preventDefault();
    const st = useEditor.getState();
    if (!st.selection.includes(id)) {
      anchor.current = id;
      st.select([id]);
    }
    const b = worldBounds(d, id);
    setRowMenu({ x: e.clientX, y: e.clientY, world: { x: b.x + b.w / 2, y: b.y + b.h / 2 } });
  };
  const anyExpanded = useMemo(() => !!doc && rows.some((r) => r.hasChildren && expanded[r.id]), [doc, rows, expanded]);

  const onNavigate = useCallback(
    (id: NodeId, to: "next" | "prev" | "first" | "last", rename = false) => {
      const i = indexOf.get(id);
      if (i === undefined || !rows.length) return;
      const j = to === "first" ? 0 : to === "last" ? rows.length - 1 : Math.max(0, Math.min(rows.length - 1, i + (to === "next" ? 1 : -1)));
      const target = rows[j]!.id;
      if (rename && target === id) return;
      lastSelection.current = [target];
      useEditor.getState().select([target]);
      // Renaming moves on: the row's field takes the focus.
      if (rename) useBatchRename.getState().renameInline(target);
      else pendingFocus.current = target;
      reveal(j);
    },
    [indexOf, rows, reveal],
  );

  // Focus the row keyboard navigation moved to once it is rendered (it may have just scrolled in).
  const pendingFocus = useRef<NodeId | null>(null);
  useLayoutEffect(() => {
    const id = pendingFocus.current;
    if (!id) return;
    const el = treeRef.current?.querySelector<HTMLElement>(`[role=treeitem][data-id="${CSS.escape(id)}"]`);
    if (el) {
      pendingFocus.current = null;
      el.focus({ preventScroll: true });
    }
  });

  return (
    <>
      <PageSwitcher />
      <div className="layer-tools">
        <div className="layers-search">
          <IconSearch aria-hidden="true" />
          <input
            value={search}
            placeholder="Find a layer"
            aria-label="Search layers"
            spellCheck={false}
            onChange={(e) => setSearch(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                e.stopPropagation();
                setSearch("");
                e.currentTarget.blur();
              }
              if (e.key === "Enter" && found?.rows.length) {
                // Enter selects every match.
                const ids = found.rows.filter((r) => !r.context).map((r) => r.id);
                useEditor.getState().select(ids);
              }
            }}
          />
          {query ? <span className="layers-search__count u-muted" aria-live="polite">{found?.matches ? `${found.matches}` : "0"}</span> : null}
        </div>
        <Menu>
          <MenuTrigger asChild>
            <Button className="layer-tools__filter" icon={<IconFilter />} iconRight={<IconChevronDown />} aria-label="Filter" title="Filter layers"><span>Filter</span></Button>
          </MenuTrigger>
          <MenuContent align="end">
            <MenuRadioGroup value={filter} onValueChange={v => setFilter(v as LayerFilter)}>
              {FILTERS.map(label => <MenuRadioItem key={label} value={label}>{label}</MenuRadioItem>)}
            </MenuRadioGroup>
          </MenuContent>
        </Menu>
        <IconButton label="Collapse all" icon={<IconCollapse />} disabled={!anyExpanded} shortcut="Alt+L" onClick={() => useEditor.getState().collapseLayers()} />
      </div>
      {filter !== "All layers" && <Button className="filter-chip" iconRight={<IconClose />} onClick={() => setFilter("All layers")}>{filter}</Button>}
      <div ref={metric} aria-hidden className="u-row-metric layer-row-metric" />
      <div ref={screenMetric} aria-hidden className="u-row-metric layer-row-metric--screen" />
      <ScrollArea ref={viewportRef}>
        <div
          ref={treeRef}
          role={rows.length ? "tree" : "group"}
          aria-label="Layers"
          className="layers"
          data-dragging={drag ? true : undefined}
          data-rows={rows.length}
          onClickCapture={(e) => {
            if (suppressClick.current) e.stopPropagation();
          }}
          onContextMenu={onContextMenu}
        >
          {range.start > 0 ? <div aria-hidden="true" style={{ height: rowTop(layout, range.start) }} /> : null}
          {shown.map((r, i) => (
            <LayerRow
              key={r.id}
              id={r.id}
              depth={r.depth}
              hasChildren={r.hasChildren}
              context={r.context}
              screen={screens[range.start + i]}
              changed={changes?.has(r.id)}
              pending={r.depth === 0 ? pending?.get(r.id) : undefined}
              editing={editing.has(r.id)}
              drop={drag?.hint?.rowId === r.id ? drag.hint.zone : undefined}
              dragging={drag ? drag.ids.includes(r.id) : undefined}
              tabbable={r.id === tabStop}
              onPress={onPress}
              onSelect={onSelect}
              onNavigate={onNavigate}
            />
          ))}
          {range.end < rows.length ? <div aria-hidden="true" style={{ height: totalHeight(layout) - rowTop(layout, range.end) }} /> : null}
          {doc && rows.length === 0 ? (
            <p className="list-note">{found ? `No layers match on this page.` : "This page has no layers yet. Press F to add a frame or a screen."}</p>
          ) : null}
        </div>
      </ScrollArea>
      {rowMenu ? <CanvasContextMenu menu={rowMenu} fixed onClose={() => setRowMenu(null)} /> : null}
    </>
  );
}
