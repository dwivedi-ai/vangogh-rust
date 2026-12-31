import type { NodeId } from "@vangogh/engine";
import { Button, ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuSeparator, ContextMenuTrigger, IconButton, Skeleton } from "@vangogh/ui";
import { IconArrowDown, IconArrowUp, IconCheck, IconChevronDown, IconDuplicate, IconPage, IconPencil, IconPlus, IconTrash } from "@vangogh/ui/icons";
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { RenameField } from "../../components/RenameField";
import { createPage, deletePage, duplicatePage, movePage, renamePage } from "../doc/actions";
import { pageDropPosition } from "../doc/layerDrop";
import { sameItems, useDoc } from "../doc/useFileSync";
import { useEditor } from "../store";
import { usePageDrag } from "./rowDrag";

interface PageRowProps {
  id: NodeId;
  active: boolean;
  canDelete: boolean;
  first: boolean;
  last: boolean;
  /** Drop line while dragging another page over this row. */
  drop?: "above" | "below";
  dragging?: boolean;
  onPress: (id: NodeId, e: ReactPointerEvent) => void;
}

function PageRow({ id, active, canDelete, first, last, drop, dragging, onPress }: PageRowProps) {
  const name = useDoc((s) => s.doc?.get(id)?.name ?? "");
  const layers = useDoc((s) => s.doc?.children(id).length ?? 0);
  const [renaming, setRenaming] = useState(false);
  const setPage = useEditor((s) => s.setPage);
  if (renaming) {
    return (
      <div className="page-row" data-active={active || undefined}>
        <IconPage />
        <RenameField
          className="page-row__rename"
          value={name}
          ariaLabel="Page name"
          onCommit={(next) => {
            setRenaming(false);
            renamePage(id, next);
          }}
          onCancel={() => setRenaming(false)}
        />
      </div>
    );
  }
  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>
        <button
          type="button"
          role="option"
          aria-selected={active}
          className="page-row"
          data-id={id}
          data-active={active || undefined}
          data-drop={drop}
          data-dragging={dragging || undefined}
          onPointerDown={(e) => onPress(id, e)}
          onClick={() => setPage(id)}
          onDoubleClick={() => setRenaming(true)}
          onKeyDown={(e) => {
            if (e.key === "F2") setRenaming(true);
          }}
          title="Double-click to rename"
        >
          <IconPage />
          <span className="page-row__name u-truncate">{name}</span>
          <span className="page-row__count" title={`${layers} top-level ${layers === 1 ? "layer" : "layers"}`}>{layers}</span>
          <span className="page-row__check" aria-hidden>{active ? <IconCheck /> : null}</span>
        </button>
      </ContextMenuTrigger>
      <ContextMenuContent>
        <ContextMenuItem icon={<IconPencil />} onSelect={() => setRenaming(true)}>
          Rename
        </ContextMenuItem>
        <ContextMenuItem icon={<IconDuplicate />} onSelect={() => void duplicatePage(id)}>
          Duplicate page
        </ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem icon={<IconArrowUp />} disabled={first} onSelect={() => movePage(id, -1)}>
          Move up
        </ContextMenuItem>
        <ContextMenuItem icon={<IconArrowDown />} disabled={last} onSelect={() => movePage(id, 1)}>
          Move down
        </ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem icon={<IconTrash />} tone="danger" disabled={!canDelete} onSelect={() => void deletePage(id)}>
          Delete page
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

export function PageSwitcher() {
  const pagesRef = useRef<HTMLDivElement>(null);
  const pageDrag = usePageDrag(pagesRef);
  const pageId = useEditor(s => s.pageId);
  const pages = useDoc(s => s.doc?.pages() ?? [], sameItems);
  const name = useDoc(s => pageId && s.doc?.get(pageId)?.name);
  const readOnly = useDoc(s => !!s.writeIssue || !s.doc);
  const [open, setOpen] = useState(false);
  // Closing collapses over 120 ms before the list leaves the DOM (E-02 §7); the trigger says closed at once.
  const [closing, setClosing] = useState(false);
  const closeTimer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(closeTimer.current), []);
  const toggle = () => {
    clearTimeout(closeTimer.current);
    if (!open || closing) {
      setClosing(false);
      setOpen(true);
      return;
    }
    const ms = parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--ui-duration-120")) || 0;
    if (!ms || matchMedia("(prefers-reduced-motion: reduce)").matches) return setOpen(false);
    setClosing(true);
    closeTimer.current = setTimeout(() => {
      setOpen(false);
      setClosing(false);
    }, ms);
  };
  const expanded = open && !closing;
  return <>
    <div className="page-tools">
      <button type="button" className="topbar__page" aria-label={`Pages: ${name ?? "Loading"}`} aria-expanded={expanded} onClick={toggle}>
        <IconPage aria-hidden /><span className="u-truncate">{name}</span><IconChevronDown className="topbar__page-chevron" aria-hidden />
      </button>
      <Button icon={<IconPlus />} disabled={readOnly} onClick={() => {
        const editor = useEditor.getState();
        editor.select([]);
        editor.setTool("frame");
      }}>New screen</Button>
    </div>
    {open && <div className="pages-disclosure" data-closing={closing || undefined}>
      <div className="pages-head">
        <span className="pages-head__title">Pages <span className="pages-head__count u-num">({pages.length})</span></span>
        <IconButton label="Add page" icon={<IconPlus />} disabled={readOnly} onClick={() => void createPage()} />
      </div>
      <div
        ref={pagesRef}
        className="pages"
        role="listbox"
        aria-label="Pages"
        data-dragging={pageDrag.drag ? true : undefined}
        onClickCapture={(e) => {
          if (pageDrag.suppressClick.current) e.stopPropagation();
        }}
      >
        {pages.length ? (
          pages.map((p, i) => {
            // The drop line sits above the slot's page, or below the last page for the end slot.
            const slot = pageDrag.drag?.slot ?? null;
            const moves = pageDrag.drag && slot !== null && pageDropPosition(pages, pageDrag.drag.id, slot) !== null;
            const drop = !moves ? undefined : slot === i ? "above" : slot === pages.length && i === pages.length - 1 ? "below" : undefined;
            return (
              <PageRow
                key={p}
                id={p}
                active={p === pageId}
                canDelete={pages.length > 1}
                first={i === 0}
                last={i === pages.length - 1}
                drop={drop}
                dragging={pageDrag.drag?.id === p}
                onPress={pageDrag.onPress}
              />
            );
          })
        ) : (
          <div className="pages__loading">
            <Skeleton width="60%" height="var(--ui-size-10)" />
          </div>
        )}
      </div>
    </div>}
  </>;
}
