import { overlayMetrics } from "@vangogh/ui";
import type { Node, NodeId, StyleType } from "@vangogh/engine";
import { ContextMenu, ContextMenuContent, ContextMenuItem, ContextMenuSeparator, ContextMenuTrigger, IconButton, Menu, MenuContent, MenuItem, MenuTrigger, Popover, PopoverAnchor, PopoverContent } from "@vangogh/ui";
import { IconAdjust, IconBlend, IconChevronRight, IconDuplicate, IconGuides, IconHidden, IconPalette, IconPencil, IconPlus, IconText, IconTrash, IconVisible } from "@vangogh/ui/icons";
import { useState, type DragEvent } from "react";
import { RenameField, useMenuRename } from "../../components/RenameField";
import { inFolders } from "../../lib/folders";
import { run, runAsOneStep } from "../doc/actions";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { fontForNewText } from "../doc/richText";
import { DEFAULT_SHADOW } from "../paint/EffectsSection";
import { newGrid } from "../inspector/LayoutGridSection";
import { StylePreview } from "./LibraryPicker";
import { STYLE_GROUPS, stylesOf, textStyleDetail } from "./styles";
import { EditStyle } from "./StyleRow";
import { freshName, groupKey, groupOf, leafOf } from "./variables";

/*
 * Local styles (the Design tab with nothing selected; Figma § 6): Text / Color / Effect / Layout
 * guide groups in their order, slash folders, a row per style with its preview. Hover ▸ adjust
 * edits it; right-click: Edit, Rename, Duplicate, Delete; drag a row to reorder within its kind.
 * "+" creates a style of a kind and opens it for editing.
 */

const DEFAULTS: Record<StyleType, () => Record<string, unknown>> = {
  fill: () => ({ paints: [{ type: "solid", color: { r: 0.85, g: 0.85, b: 0.85, a: 1 }, opacity: 1, visible: true }] }),
  text: () => ({
    text: { fontFamily: fontForNewText(docSnapshot().doc), fontWeight: 400, italic: false, fontSize: 16, letterSpacing: 0, paragraphSpacing: 0, paragraphIndent: 0, case: "original", decoration: "none", verticalTrim: "standard" },
  }),
  effect: () => ({ effects: [DEFAULT_SHADOW] }),
  grid: () => ({ layoutGrids: [newGrid("grid")] }),
};
const BASE: Record<StyleType, string> = { fill: "Color", text: "Text", effect: "Effect", grid: "Grid" };

function sameStyles(a: readonly Node[], b: readonly Node[]) {
  return a.length === b.length && a.every((n, i) => n === b[i]);
}

export function LocalStylesSection() {
  const styles = useDoc((s) => (s.doc ? stylesOf(s.doc) : []), sameStyles);
  const [editing, setEditing] = useState<NodeId | null>(null);
  const create = async (type: StyleType) => {
    const name = freshName(BASE[type], styles.map((s) => s.name));
    const res = await run({ command: "style.create", args: { type, name, ...DEFAULTS[type]() } });
    const id = res?.select?.[0];
    if (id) setEditing(id);
  };
  // A resource row (Atelier E-01b): "+" creates; the styles that exist list beneath it.
  return (
    <section className="local-styles" aria-label="Local styles">
      <div className="resource-row resource-row--static">
        <IconPalette />
        <span className="resource-row__label">Local styles</span>
        <Menu>
          <MenuTrigger asChild>
            <IconButton label="Create style" icon={<IconPlus />} size="sm" className="resource-row__end" />
          </MenuTrigger>
          <MenuContent align="end">
            {STYLE_GROUPS.map((g) => (
              <MenuItem key={g.type} icon={{ fill: <IconPalette />, text: <IconText />, effect: <IconBlend />, grid: <IconGuides /> }[g.type]} onSelect={() => void create(g.type)}>
                {g.label.replace(" styles", " style")}
              </MenuItem>
            ))}
          </MenuContent>
        </Menu>
      </div>
      {styles.length
        ? STYLE_GROUPS.map((g) => {
            const list = styles.filter((s) => s.style!.styleType === g.type);
            return list.length ? <StyleGroup key={g.type} label={g.label} styles={list} editing={editing} setEditing={setEditing} /> : null;
          })
        : null}
    </section>
  );
}

type StyleListRow = { kind: "folder"; path: string } | { kind: "style"; node: Node };

/** The styles as the list shows them: each folder once with its styles (Figma lists styles in folders). */
const listed = (styles: readonly Node[]) => inFolders(styles, (n) => groupOf(n.name));

/** The style list's rows: the styles as listed, with a folder header where the folder changes. */
export function styleRows(styles: readonly Node[]): StyleListRow[] {
  const rows: StyleListRow[] = [];
  let last: string | null = null;
  for (const s of listed(styles)) {
    const g = groupKey(s.name);
    if (g !== last) {
      last = g;
      if (g) rows.push({ kind: "folder", path: g });
    }
    rows.push({ kind: "style", node: s });
  }
  return rows;
}

/**
 * The `style.reorder` moves (in order) that leave the styles (`styles`, document order) listed as
 * they were with `id` dropped before `before`: the list is folders, so it can differ from the
 * document order (a folder's styles interleaved with others), and a drop is placed in the list
 * the person sees. Usually one move; none when the list stays as it is.
 */
export function dropMoves(styles: readonly Node[], id: NodeId, before: NodeId): { id: NodeId; position: number }[] {
  const shown = listed(styles).filter((s) => s.id !== id);
  const dragged = styles.find((s) => s.id === id);
  const at = shown.findIndex((s) => s.id === before);
  if (!dragged || at < 0) return [];
  shown.splice(at, 0, dragged);
  // Its folder is its name's: the list as it will show (a drop into another folder lands in its own).
  const want = listed(shown).map((s) => s.id);
  if (listed(styles).every((s, i) => s.id === want[i])) return [];
  const order = styles.map((s) => s.id);
  const moves: { id: NodeId; position: number }[] = [];
  want.forEach((w, i) => {
    if (order[i] === w) return;
    order.splice(order.indexOf(w), 1);
    order.splice(i, 0, w);
    moves.push({ id: w, position: i });
  });
  return moves;
}

function StyleGroup({ label, styles, editing, setEditing }: { label: string; styles: Node[]; editing: NodeId | null; setEditing: (id: NodeId | null) => void }) {
  const [drag, setDrag] = useState<{ id: NodeId; over: NodeId | null } | null>(null);
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  const rows = styleRows(styles);
  const hidden = (name: string) => [...closed].some((c) => name.startsWith(`${c}/`));
  const drop = (e: DragEvent, before: NodeId) => {
    e.preventDefault();
    if (!drag) return;
    const moves = dropMoves(styles, drag.id, before);
    setDrag(null);
    if (moves.length) void runAsOneStep(moves.map((m) => ({ command: "style.reorder", args: m })));
  };
  return (
    <div className="lstyles" role="list" aria-label={label}>
      <div className="lstyles__label">{label}</div>
      {rows.map((r) =>
        r.kind === "folder" ? (
          hidden(r.path) ? null : (
            <button
              key={`f:${r.path}`}
              type="button"
              className="lstyles__folder"
              data-open={!closed.has(r.path) || undefined}
              style={{ paddingLeft: `calc(var(--ui-space-6) + ${r.path.split("/").length - 1} * var(--ui-size-12))` }}
              onClick={() =>
                setClosed((c) => {
                  const n = new Set(c);
                  if (n.has(r.path)) n.delete(r.path);
                  else n.add(r.path);
                  return n;
                })
              }
            >
              <IconChevronRight aria-hidden />
              {leafOf(r.path)}
            </button>
          )
        ) : hidden(r.node.name) ? null : (
          <StyleItem
            key={r.node.id}
            style={r.node}
            editing={editing === r.node.id}
            setEditing={(o) => setEditing(o ? r.node.id : null)}
            dropTarget={drag !== null && drag.over === r.node.id && drag.id !== r.node.id}
            onDragStart={() => setDrag({ id: r.node.id, over: null })}
            onDragEnd={() => setDrag(null)}
            onDragOver={(e) => {
              if (!drag) return;
              e.preventDefault();
              if (drag.over !== r.node.id) setDrag({ ...drag, over: r.node.id });
            }}
            onDrop={(e) => drop(e, r.node.id)}
          />
        ),
      )}
    </div>
  );
}

interface ItemProps {
  style: Node;
  editing: boolean;
  setEditing: (open: boolean) => void;
  dropTarget: boolean;
  onDragStart: () => void;
  onDragEnd: () => void;
  onDragOver: (e: DragEvent) => void;
  onDrop: (e: DragEvent) => void;
}

function StyleItem({ style, editing, setEditing, dropTarget, onDragStart, onDragEnd, onDragOver, onDrop }: ItemProps) {
  const [renaming, setRenaming] = useState(false);
  const rename = useMenuRename(() => setRenaming(true));
  const edit = useMenuRename(() => setEditing(true));
  const group = groupKey(style.name);
  const depth = group ? group.split("/").length : 0;
  const duplicate = () => {
    const data = style.style!;
    void run({
      command: "style.create",
      args: {
        type: data.styleType,
        name: `${style.name} copy`,
        description: data.description ?? "",
        ...(data.paints ? { paints: data.paints } : {}),
        ...(data.text ? { text: data.text } : {}),
        ...(data.effects ? { effects: data.effects } : {}),
        ...(data.layoutGrids ? { layoutGrids: data.layoutGrids } : {}),
      },
    });
  };
  return (
    <Popover open={editing} onOpenChange={setEditing}>
      <ContextMenu>
        <ContextMenuTrigger asChild>
          <PopoverAnchor asChild>
            <div
              role="listitem"
              className="lstyles__row"
              data-drop={dropTarget || undefined}
              data-hidden={style.style?.hiddenFromPublishing || undefined}
              title={[style.name, style.style?.description, style.style?.hiddenFromPublishing ? "Hidden when publishing" : ""].filter(Boolean).join("\n")}
              style={{ paddingLeft: `calc(var(--ui-space-6) + ${depth} * var(--ui-size-12))` }}
              draggable={!renaming}
              onDragStart={(e) => {
                e.dataTransfer.effectAllowed = "move";
                e.dataTransfer.setData("text/plain", style.id);
                onDragStart();
              }}
              onDragEnd={onDragEnd}
              onDragOver={onDragOver}
              onDrop={onDrop}
              onDoubleClick={() => setRenaming(true)}
            >
              <StylePreview style={style} />
              {renaming ? (
                <RenameField
                  value={style.name}
                  ariaLabel="Style name"
                  className="vars__rename"
                  onCommit={(name) => {
                    setRenaming(false);
                    void run({ command: "style.rename", args: { id: style.id, name } });
                  }}
                  onCancel={() => setRenaming(false)}
                />
              ) : (
                <span className="lstyles__name u-truncate">{leafOf(style.name)}</span>
              )}
              {style.style?.styleType === "text" && !renaming ? <span className="lstyles__detail">{textStyleDetail(style)}</span> : null}
              <IconButton label="Edit style" icon={<IconAdjust />} size="sm" className="lstyles__edit" tooltip={false} onClick={() => setEditing(true)} />
            </div>
          </PopoverAnchor>
        </ContextMenuTrigger>
        <ContextMenuContent onCloseAutoFocus={(e) => (rename.onCloseAutoFocus(e), edit.onCloseAutoFocus(e))}>
          <ContextMenuItem icon={<IconAdjust />} onSelect={edit.select}>Edit style</ContextMenuItem>
          <ContextMenuItem icon={<IconPencil />} onSelect={rename.select}>Rename</ContextMenuItem>
          <ContextMenuItem icon={<IconDuplicate />} onSelect={duplicate}>Duplicate style</ContextMenuItem>
          <ContextMenuItem icon={style.style?.hiddenFromPublishing ? <IconVisible /> : <IconHidden />} onSelect={() => void run({ command: "library.setHidden", args: { ids: [style.id], hidden: !style.style?.hiddenFromPublishing } })}>
            {style.style?.hiddenFromPublishing ? "Show when publishing" : "Hide when publishing"}
          </ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem icon={<IconTrash />} tone="danger" onSelect={() => void run({ command: "style.delete", args: { ids: [style.id] } })}>
            Delete style
          </ContextMenuItem>
        </ContextMenuContent>
      </ContextMenu>
      <PopoverContent className="vedit-pop" side="left" align="start" sideOffset={overlayMetrics.inspector} onOpenAutoFocus={(e) => e.preventDefault()}>
        <EditStyle id={style.id} onClose={() => setEditing(false)} />
      </PopoverContent>
    </Popover>
  );
}
