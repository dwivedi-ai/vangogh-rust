import { IconSearch } from "@vangogh/ui/icons";
import { useId, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { inFolders } from "../../lib/folders";

/*
 * The list inside Figma's library pickers (Apply variable, Apply styles and variables): search,
 * section headers (collections, "Styles") and group headers, items with a preview, the keyboard
 * (↑/↓ move, Enter picks, Esc closes). Pickers build their items; this lays them out.
 */

export interface PickerItem {
  id: string;
  /** What shows: the leaf name. */
  label: string;
  /** Searched too (the full name, its collection). */
  search: string;
  /** Section header (a collection, "Styles"). */
  section: string;
  /** Group header inside the section ("" = none). */
  group: string;
  preview: ReactNode;
  /** Shown at the right (a number variable's value, a text style's size). */
  detail?: string;
  /** Tooltip: full name and description. */
  title?: string;
  disabled?: boolean;
}

interface PickerListProps {
  title: string;
  items: readonly PickerItem[];
  current?: string | null;
  /** When nothing exists at all (before searching). */
  empty: string;
  onPick: (id: string) => void;
  onClose: () => void;
  /** Header actions (the + of Create style). */
  actions?: ReactNode;
  /** Replaces the list (the Create style form). */
  children?: ReactNode;
  /** A bigger look at the item under the pointer (or chosen with the keyboard), beside the list (the swap picker's components). */
  hoverPreview?: (id: string) => ReactNode;
}

export function PickerList({ title, items, current, empty, onPick, onClose, actions, children, hoverPreview }: PickerListProps) {
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  // Each section and group once, where it first appears (a group interleaved in the items' order
  // would otherwise show twice); ↑/↓ follow the same order.
  const shown = inFolders(q ? items.filter((i) => i.search.toLowerCase().includes(q)) : items, (i) => [i.section, i.group]);
  const pickable = shown.filter((i) => !i.disabled);
  const [active, setActive] = useState<string | null>(current ?? null);
  // The preview shows once the pointer or the arrow keys have chosen an item, not on open.
  const [previewing, setPreviewing] = useState(false);
  const listRef = useRef<HTMLDivElement>(null);
  // Option ids are per list: two pickers can be in the page at once (one still fading out).
  const listId = useId();
  const activeId = pickable.some((i) => i.id === active) ? active : (pickable[0]?.id ?? null);

  const move = (d: 1 | -1) => {
    if (!pickable.length) return;
    const i = pickable.findIndex((e) => e.id === activeId);
    const next = pickable[(i + d + pickable.length) % pickable.length]!.id;
    setActive(next);
    setPreviewing(true);
    listRef.current?.querySelector(`[data-id="${CSS.escape(next)}"]`)?.scrollIntoView({ block: "nearest" });
  };
  const onKeyDown = (e: KeyboardEvent) => {
    if (children) {
      if (e.key === "Escape") e.stopPropagation();
      return;
    }
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      move(e.key === "ArrowDown" ? 1 : -1);
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (activeId) onPick(activeId);
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    }
  };

  let lastSection: string | null = null;
  let lastGroup: string | null = null;
  return (
    <div className="vpick" role="dialog" aria-label={title} onKeyDown={onKeyDown}>
      {hoverPreview && previewing && activeId && !children ? (
        <div className="vpick__preview" aria-hidden>
          {hoverPreview(activeId)}
        </div>
      ) : null}
      <div className="vpick__head">
        <span className="vpick__title">{title}</span>
        {actions}
      </div>
      {children ?? (
        <>
          <div className="vpick__search">
            <IconSearch aria-hidden />
            {/* Focus stays here while ↑/↓ move through the list: the active option is announced from the focused field. */}
            <input
              autoFocus
              role="combobox"
              aria-expanded
              aria-controls={listId}
              aria-autocomplete="list"
              aria-activedescendant={activeId ? `${listId}-${activeId}` : undefined}
              aria-label="Search"
              placeholder="Search"
              value={query}
              spellCheck={false}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          <div className="vpick__list" id={listId} ref={listRef} onPointerLeave={() => setPreviewing(false)} role="listbox" aria-label={title}>
            {shown.length === 0 ? (
              <p className="vpick__empty">{items.length === 0 ? empty : "Nothing matches."}</p>
            ) : (
              shown.map((item) => {
                const headers: ReactNode[] = [];
                if (item.section !== lastSection) {
                  lastSection = item.section;
                  lastGroup = null;
                  headers.push(
                    <div key={`s:${item.section}`} className="vpick__collection">
                      {item.section}
                    </div>,
                  );
                }
                if (item.group !== lastGroup) {
                  lastGroup = item.group;
                  if (item.group)
                    headers.push(
                      <div key={`g:${item.section}:${item.group}`} className="vpick__group">
                        {item.group.replace(/\//g, " / ")}
                      </div>,
                    );
                }
                return [
                  ...headers,
                  <div
                    key={item.id}
                    id={`${listId}-${item.id}`}
                    data-id={item.id}
                    role="option"
                    aria-selected={item.id === activeId}
                    aria-disabled={item.disabled || undefined}
                    data-current={item.id === current || undefined}
                    className="vpick__item"
                    title={item.title}
                    onPointerMove={() => {
                      if (item.disabled) return;
                      setActive(item.id);
                      setPreviewing(true);
                    }}
                    onClick={() => !item.disabled && onPick(item.id)}
                  >
                    {item.preview}
                    <span className="vpick__name u-truncate">{item.label}</span>
                    {item.detail ? <span className="vpick__value u-truncate">{item.detail}</span> : null}
                  </div>,
                ];
              })
            )}
          </div>
        </>
      )}
    </div>
  );
}
