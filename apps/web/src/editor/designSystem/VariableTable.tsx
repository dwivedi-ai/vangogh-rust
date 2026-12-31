import { overlayMetrics } from "@vangogh/ui";
import type { Color, Node, NodeId, VariableMode, VariableType, VariableValue } from "@vangogh/engine";
import {
  Button,
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
  IconButton,
  Popover,
  PopoverAnchor,
  PopoverContent,
  useCommitField,
} from "@vangogh/ui";
import { IconAdjust, IconBinding, IconCheck, IconDrag, IconDuplicate, IconNewFolder, IconPencil, IconPlus, IconTrash, IconUngroup, IconUnlink, IconVariable } from "@vangogh/ui/icons";
import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent as ReactMouseEvent } from "react";
import { RenameField, useMenuRename } from "../../components/RenameField";
import { ColorPicker } from "../paint/ColorPicker";
import { colorToCss } from "../paint/color";
import { parseHex } from "../../lib/colorMath";
import { docSnapshot, useDoc } from "../doc/useFileSync";
import { EditVariable } from "./EditVariable";
import { TypeGlyph, VariablePicker } from "./VariablePicker";
import * as cmd from "./variableCommands";
import { aliasMakesCycle, colorHex, formatValue, groupKey, isAlias, isColor, leafOf, resolveValue, tableRows } from "./variables";
import { CreateVariableMenu } from "./CreateVariableMenu";
import { useVariablesView } from "./viewState";
import { useOptimistic } from "./useOptimistic";
import { moveToSlot, useDragReorder, type DragReorder } from "./dragReorder";

/*
 * The variables table (Figma's Local variables): Name, then one column per mode, the default
 * left-most; group header rows for slash groups; select rows (click, ⌘-click, ⇧-click), ⇧↵
 * duplicates, ⌫ deletes; double-click renames; each value edits in place, or becomes an alias
 * (the hexagon, or right-click ▸ Create alias), shown as a chip that detaches on hover. Drag a
 * mode header to move the column (the left-most is the default); drag a row's grip to move it (the
 * selection moves with it) — into another group too.
 */

export function VariableTable({ collection, variables, filtered, group }: { collection: Node; variables: Node[]; filtered: boolean; group: string }) {
  const modes = collection.variableCollection!.modes;
  const [selected, setSelected] = useState<ReadonlySet<NodeId>>(new Set());
  const anchor = useRef<NodeId | null>(null);
  const [renaming, setRenaming] = useState<NodeId | null>(null);
  const [editing, setEditing] = useState<NodeId | null>(null);
  const [renamingMode, setRenamingMode] = useState<NodeId | null>(null);
  const rows = tableRows(variables);
  // A variable created elsewhere (the empty view's button): select it, its name in edit mode.
  const renameNext = useVariablesView((s) => s.renameNext);
  useEffect(() => {
    if (!renameNext || !variables.some((v) => v.id === renameNext)) return;
    useVariablesView.getState().setRenameNext(null);
    setSelected(new Set([renameNext]));
    anchor.current = renameNext;
    setRenaming(renameNext);
  }, [renameNext, variables]);
  // Range selection, ⌘A and ↑/↓ follow the rows as shown (grouped), not the document order.
  const shownVars = rows.flatMap((r) => (r.kind === "variable" ? [r.id] : []));
  const order = shownVars;
  // Columns keep their width (Figma): "+" sits after the last mode, the rest is empty space.
  // 737:124: a 232 px name column (8 px row inset + 224), mode columns of the same width, a 40 px action column.
  const cols = `minmax(var(--ui-size-200), var(--ui-size-232)) repeat(${modes.length}, minmax(var(--ui-size-180), var(--ui-size-232))) var(--vars-row) 1fr`;

  // Selection follows the list (deleted variables leave it).
  useEffect(() => {
    setSelected((s) => {
      const kept = [...s].filter((id) => order.includes(id));
      return kept.length === s.size ? s : new Set(kept);
    });
  }, [order.join(",")]); // eslint-disable-line react-hooks/exhaustive-deps

  const select = (id: NodeId, e: { metaKey: boolean; ctrlKey: boolean; shiftKey: boolean }) => {
    if (e.shiftKey && anchor.current && order.includes(anchor.current)) {
      const [a, b] = [order.indexOf(anchor.current), order.indexOf(id)].sort((x, y) => x - y);
      setSelected(new Set(order.slice(a!, b! + 1)));
      return;
    }
    anchor.current = id;
    if (e.metaKey || e.ctrlKey) {
      setSelected((s) => {
        const next = new Set(s);
        if (next.has(id)) next.delete(id);
        else next.add(id);
        return next;
      });
    } else setSelected(new Set([id]));
  };

  const picked = order.filter((id) => selected.has(id));
  const modeDrag = useDragReorder({
    axis: "x",
    count: modes.length,
    onMove: (from, slot) => void cmd.reorderModes(collection.id, moveToSlot(modes, from, slot).map((m) => m.modeId)),
  });
  const rowDrag = useDragReorder({
    axis: "y",
    count: shownVars.length,
    picked: (i) => (selected.has(shownVars[i]!) ? shownVars.flatMap((id, j) => (selected.has(id) ? [j] : [])) : [i]),
    onMove: (from, slot) => {
      const ids = from.map((i) => shownVars[i]!);
      const rest = shownVars.filter((id) => !ids.includes(id));
      // Before the row the line is over; after the last row when dropped below them all.
      const before = shownVars.slice(slot).find((id) => !ids.includes(id));
      if (before) void cmd.moveVariables(collection.id, ids, before, "before");
      else if (rest.length) void cmd.moveVariables(collection.id, ids, rest[rest.length - 1]!, "after");
    },
  });
  const duplicate = async (ids: readonly NodeId[]) => {
    const made = await cmd.duplicateVariables(ids);
    if (made.length) setSelected(new Set(made));
  };
  const remove = (ids: readonly NodeId[]) => {
    if (ids.length) void cmd.deleteVariables(ids);
  };
  const newGroup = async (ids: readonly NodeId[]) => {
    await cmd.groupSelection(collection.id, ids);
  };

  const onKeyDown = (e: ReactKeyboardEvent) => {
    if ((e.target as HTMLElement).closest("input, textarea")) return;
    if (e.key === "Enter" && e.shiftKey && picked.length) {
      e.preventDefault();
      void duplicate(picked);
    } else if ((e.key === "Delete" || e.key === "Backspace") && picked.length) {
      e.preventDefault();
      remove(picked);
    } else if (e.key === "Escape" && picked.length) {
      // The first Esc deselects; the next one closes the view.
      e.preventDefault();
      setSelected(new Set());
    } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "a") {
      e.preventDefault();
      setSelected(new Set(order));
    } else if ((e.key === "ArrowDown" || e.key === "ArrowUp") && order.length) {
      e.preventDefault();
      const last = anchor.current && order.includes(anchor.current) ? order.indexOf(anchor.current) : -1;
      const next = order[Math.min(order.length - 1, Math.max(0, last + (e.key === "ArrowDown" ? 1 : -1)))]!;
      select(next, { metaKey: false, ctrlKey: false, shiftKey: false });
      document.querySelector(`[data-var-row="${CSS.escape(next)}"]`)?.scrollIntoView({ block: "nearest" });
    }
  };

  return (
    <div className="vtable" role="grid" aria-label={`${collection.name} variables`} aria-multiselectable tabIndex={0} onKeyDown={onKeyDown} aria-rowcount={rows.length + 1}>
      <div className="vtable__head" role="row" style={{ gridTemplateColumns: cols }} {...modeDrag.container}>
        <div className="vtable__th vtable__th--name" role="columnheader">
          Name
        </div>
        {modes.map((m, i) => (
          <ModeHeader key={m.modeId} collection={collection.id} mode={m} isDefault={i === 0} only={modes.length === 1} renaming={renamingMode === m.modeId} setRenaming={setRenamingMode} drag={modeDrag} index={i} />
        ))}
        <div className="vtable__th vtable__th--add" role="columnheader">
          <IconButton
            label="New variable mode"
            icon={<IconPlus />}
            onClick={() =>
              void cmd.addMode(collection.id).then((m) => {
                if (m) setRenamingMode(m);
              })
            }
          />
        </div>
        <div className="vtable__th vtable__th--fill" />
      </div>
      <div className="vtable__body" role="rowgroup" data-dragging={rowDrag.from !== null || undefined} {...rowDrag.container}>
        {rows.map((r) =>
          r.kind === "group" ? (
            <GroupRow key={`g:${r.path}`} collection={collection.id} path={r.path} base={group} cols={cols} />
          ) : (
            <VariableRow
              key={r.id}
              id={r.id}
              modes={modes}
              cols={cols}
              selected={selected.has(r.id)}
              selection={picked}
              renaming={renaming === r.id}
              editing={editing === r.id}
              onSelect={select}
              setRenaming={setRenaming}
              setEditing={setEditing}
              onDuplicate={duplicate}
              onDelete={remove}
              onNewGroup={newGroup}
              drag={rowDrag}
              index={shownVars.indexOf(r.id)}
            />
          ),
        )}
        {variables.length === 0 ? <p className="vtable__none">{filtered ? "No variables match." : "No variables in this collection yet."}</p> : null}
        <div className="vtable__create">
          <CreateVariableMenu
            collection={collection.id}
            group={group}
            onCreated={(id) => useVariablesView.getState().setRenameNext(id)}
          >
            <Button variant="primary" icon={<IconPlus />}>
              Create variable
            </Button>
          </CreateVariableMenu>
        </div>
      </div>
    </div>
  );
}

/* ---------- Mode column header ---------- */

function ModeHeader({ collection, mode, isDefault, only, renaming, setRenaming, drag, index }: { collection: NodeId; mode: VariableMode; isDefault: boolean; only: boolean; renaming: boolean; setRenaming: (m: NodeId | null) => void; drag: DragReorder; index: number }) {
  const rename = useMenuRename(() => setRenaming(mode.modeId));
  const handle = drag.handle(index);
  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>
        <div
          className="vtable__th vtable__th--mode"
          role="columnheader"
          data-reorder-item
          data-drop={drag.dropAt(index)}
          data-dragging={drag.from === index || undefined}
          title={isDefault ? `${mode.name} (default mode)` : mode.name}
          onDoubleClick={() => setRenaming(mode.modeId)}
          {...(renaming ? {} : handle)}
        >
          {renaming ? (
            <RenameField
              value={mode.name}
              ariaLabel="Mode name"
              className="vars__rename"
              onCommit={(name) => {
                setRenaming(null);
                void cmd.renameMode(collection, mode.modeId, name);
              }}
              onCancel={() => setRenaming(null)}
            />
          ) : (
            <span className="u-truncate">{mode.name}</span>
          )}
        </div>
      </ContextMenuTrigger>
      <ContextMenuContent onCloseAutoFocus={rename.onCloseAutoFocus}>
        <ContextMenuItem icon={<IconPencil />} onSelect={rename.select}>Rename mode</ContextMenuItem>
        <ContextMenuItem icon={<IconDuplicate />} onSelect={() => void cmd.addMode(collection, mode.modeId)}>Duplicate mode</ContextMenuItem>
        <ContextMenuItem icon={<IconCheck />} disabled={isDefault} onSelect={() => void cmd.setDefaultMode(collection, mode.modeId)}>
          Set as default
        </ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem icon={<IconTrash />} tone="danger" disabled={only} onSelect={() => void cmd.removeMode(collection, mode.modeId)}>
          Delete mode
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

/* ---------- Group header row ---------- */

function GroupRow({ collection, path, base, cols }: { collection: NodeId; path: string; base: string; cols: string }) {
  const [renaming, setRenaming] = useState(false);
  const rename = useMenuRename(() => setRenaming(true));
  // Relative to the sidebar's group: "bg" inside "color", "color / bg" from All.
  const shown = base && path.startsWith(`${base}/`) ? path.slice(base.length + 1) : path;
  const leaf = leafOf(path);
  return (
    <ContextMenu>
      <ContextMenuTrigger asChild>
        <div className="vtable__group" role="row" style={{ gridTemplateColumns: cols }} onDoubleClick={() => setRenaming(true)}>
          <div className="vtable__group-name" role="rowheader">
            {renaming ? (
              <RenameField
                value={leaf}
                ariaLabel="Group name"
                className="vars__rename"
                onCommit={(name) => {
                  setRenaming(false);
                  void cmd.renameGroup(collection, path, path.slice(0, path.length - leaf.length) + name);
                }}
                onCancel={() => setRenaming(false)}
              />
            ) : (
              shown.split("/").join(" / ")
            )}
          </div>
        </div>
      </ContextMenuTrigger>
      <ContextMenuContent onCloseAutoFocus={rename.onCloseAutoFocus}>
        <ContextMenuItem icon={<IconPencil />} onSelect={rename.select}>Rename group</ContextMenuItem>
        <ContextMenuItem icon={<IconUngroup />} onSelect={() => void cmd.ungroup(collection, path)}>Ungroup</ContextMenuItem>
        <ContextMenuSeparator />
        <ContextMenuItem icon={<IconTrash />} tone="danger" onSelect={() => cmd.deleteGroup(collection, path)}>
          Delete group
        </ContextMenuItem>
      </ContextMenuContent>
    </ContextMenu>
  );
}

/* ---------- Variable row ---------- */

interface RowProps {
  id: NodeId;
  modes: readonly VariableMode[];
  cols: string;
  selected: boolean;
  selection: readonly NodeId[];
  renaming: boolean;
  editing: boolean;
  onSelect: (id: NodeId, e: { metaKey: boolean; ctrlKey: boolean; shiftKey: boolean }) => void;
  setRenaming: (id: NodeId | null) => void;
  setEditing: (id: NodeId | null) => void;
  onDuplicate: (ids: readonly NodeId[]) => void;
  onDelete: (ids: readonly NodeId[]) => void;
  onNewGroup: (ids: readonly NodeId[]) => void;
  drag: DragReorder;
  index: number;
}

function VariableRow({ id, modes, cols, selected, selection, renaming, editing, onSelect, setRenaming, setEditing, onDuplicate, onDelete, onNewGroup, drag, index }: RowProps) {
  const node = useDoc((s) => s.doc?.get(id));
  const rename = useMenuRename(() => setRenaming(id));
  const edit = useMenuRename(() => setEditing(id));
  if (!node?.variable) return null;
  const type = node.variable.resolvedType;
  // The rows a menu acts on: the selection when this row is in it, else this row.
  const targets = selected && selection.length ? selection : [id];
  const group = groupKey(node.name);
  return (
    <Popover open={editing} onOpenChange={(o) => setEditing(o ? id : null)}>
      <ContextMenu onOpenChange={(o) => o && !selected && onSelect(id, { metaKey: false, ctrlKey: false, shiftKey: false })}>
        <ContextMenuTrigger asChild>
            <div
              className="vtable__row"
              role="row"
              aria-selected={selected}
              data-selected={selected || undefined}
              data-var-row={id}
              data-reorder-item
              data-drop={drag.dropAt(index)}
              data-dragging={drag.moving.includes(index) || undefined}
              style={{ gridTemplateColumns: cols }}
            >
              <PopoverAnchor asChild>
              <div
                className="vtable__name"
                role="rowheader"
                title={[node.name, node.variable.description].filter(Boolean).join("\n")}
                onClick={(e) => onSelect(id, e)}
                onDoubleClick={() => setRenaming(id)}
              >
                {renaming ? null : (
                  <span className="vtable__grip" aria-hidden title="Drag to reorder" {...drag.handle(index)}>
                    <IconDrag />
                  </span>
                )}
                {/* 737:124: colour rows carry the variable glyph here; their swatches sit in the mode columns. */}
                {type === "color" ? <IconVariable className="var-glyph" aria-hidden /> : <TypeGlyph type={type} />}
                {renaming ? (
                  <RenameField
                    value={leafOf(node.name)}
                    ariaLabel="Variable name"
                    className="vars__rename"
                    onCommit={(name) => {
                      setRenaming(null);
                      void cmd.renameVariable(id, group ? `${group}/${name}` : name);
                    }}
                    onCancel={() => setRenaming(null)}
                  />
                ) : (
                  <span className="vtable__leaf u-truncate">{leafOf(node.name)}</span>
                )}
              </div>
              </PopoverAnchor>
              {modes.map((m) => (
                <ValueCell key={m.modeId} id={id} mode={m} node={node} onFocusRow={() => !selected && onSelect(id, { metaKey: false, ctrlKey: false, shiftKey: false })} />
              ))}
              <div className="vtable__end">
                <IconButton label="Edit variable" icon={<IconAdjust />} className="vtable__edit" tooltip={false} onClick={(e) => (e.stopPropagation(), setEditing(id))} />
              </div>
              <div />
            </div>
        </ContextMenuTrigger>
        <ContextMenuContent onCloseAutoFocus={(e) => (rename.onCloseAutoFocus(e), edit.onCloseAutoFocus(e))}>
          <ContextMenuItem icon={<IconAdjust />} onSelect={edit.select} disabled={targets.length > 1}>
            Edit variable
          </ContextMenuItem>
          <ContextMenuItem icon={<IconPencil />} onSelect={rename.select} disabled={targets.length > 1}>
            Rename
          </ContextMenuItem>
          <ContextMenuItem icon={<IconDuplicate />} shortcut="Shift+Enter" onSelect={() => onDuplicate(targets)}>
            {targets.length > 1 ? `Duplicate ${targets.length} variables` : "Duplicate variable"}
          </ContextMenuItem>
          <ContextMenuItem icon={<IconNewFolder />} onSelect={() => onNewGroup(targets)}>New group with selection</ContextMenuItem>
          <ContextMenuSeparator />
          <ContextMenuItem icon={<IconTrash />} tone="danger" onSelect={() => onDelete(targets)}>
            {targets.length > 1 ? `Delete ${targets.length} variables` : "Delete variable"}
          </ContextMenuItem>
        </ContextMenuContent>
      </ContextMenu>
      <PopoverContent className="vedit-pop" side="right" align="start" sideOffset={overlayMetrics.edge} onOpenAutoFocus={(e) => e.preventDefault()}>
        <EditVariable id={id} onClose={() => setEditing(null)} />
      </PopoverContent>
    </Popover>
  );
}

/* ---------- Value cells ---------- */

function ValueCell({ id, mode, node, onFocusRow }: { id: NodeId; mode: VariableMode; node: Node; onFocusRow: () => void }) {
  const v = node.variable!;
  const value = v.valuesByMode[mode.modeId];
  const [picking, setPicking] = useState(false);
  const aliasMenu = useMenuRename(() => setPicking(true));
  const doc = docSnapshot().doc;
  const alias = isAlias(value) ? value : null;
  const target = alias ? doc?.get(alias.id) : undefined;
  const resolved = alias && doc ? resolveValue(doc, alias.id) : value;

  return (
    <Popover open={picking} onOpenChange={setPicking}>
      <ContextMenu>
        <ContextMenuTrigger asChild>
          <PopoverAnchor asChild>
            <div className="vtable__cell" role="gridcell" data-alias={alias ? true : undefined} onPointerDown={onFocusRow}>
              {alias ? (
                <span className="valias" title={target?.name ?? "Missing variable"}>
                  <button type="button" className="valias__chip" aria-label={`Alias of ${target?.name ?? "a missing variable"} — change`} onClick={() => setPicking(true)}>
                    <TypeGlyph type={v.resolvedType} color={isColor(resolved) ? resolved : null} />
                    <span className="u-truncate">{target ? target.name.split("/").join(" / ") : "Missing"}</span>
                  </button>
                  <IconButton label="Detach alias" icon={<IconUnlink />} size="sm" className="valias__detach" onClick={() => cmd.detachAlias(id, mode.modeId)} />
                </span>
              ) : (
                <LiteralEditor id={id} mode={mode.modeId} type={v.resolvedType} value={value} />
              )}
              {alias ? null : <IconButton label="Create alias" icon={<IconBinding />} size="sm" className="vtable__apply" onClick={() => setPicking(true)} />}
            </div>
          </PopoverAnchor>
        </ContextMenuTrigger>
        <ContextMenuContent onCloseAutoFocus={aliasMenu.onCloseAutoFocus}>
          <ContextMenuItem icon={<IconBinding />} onSelect={aliasMenu.select}>{alias ? "Change alias" : "Create alias"}</ContextMenuItem>
          {alias ? <ContextMenuItem icon={<IconUnlink />} onSelect={() => cmd.detachAlias(id, mode.modeId)}>Detach alias</ContextMenuItem> : null}
        </ContextMenuContent>
      </ContextMenu>
      <PopoverContent className="vpick-pop" side="bottom" align="start" onOpenAutoFocus={(e) => e.preventDefault()}>
        <VariablePicker
          type={v.resolvedType}
          title="Create alias"
          current={alias?.id ?? null}
          disabled={(t) => (doc ? aliasMakesCycle(doc, id, mode.modeId, t) : t === id)}
          onPick={(t) => {
            setPicking(false);
            void cmd.setAlias(id, mode.modeId, t);
          }}
          onClose={() => setPicking(false)}
        />
      </PopoverContent>
    </Popover>
  );
}

function LiteralEditor({ id, mode, type, value }: { id: NodeId; mode: NodeId; type: VariableType; value: VariableValue | undefined }) {
  switch (type) {
    case "color":
      return <ColorValue id={id} mode={mode} color={isColor(value) ? value : { r: 1, g: 1, b: 1, a: 1 }} />;
    case "boolean":
      return <BoolValue id={id} mode={mode} value={value === true} />;
    default:
      return <TextValue id={id} mode={mode} numeric={type === "float"} value={value} />;
  }
}

function BoolValue({ id, mode, value }: { id: NodeId; mode: NodeId; value: boolean }) {
  const [shown, show] = useOptimistic(value);
  return (
    <label className="vbool">
      <input
        type="checkbox"
        checked={shown}
        onChange={(e) => {
          const v = e.currentTarget.checked;
          show(v, cmd.setValue(id, mode, v));
        }}
      />
      <span>{shown ? "True" : "False"}</span>
    </label>
  );
}

function TextValue({ id, mode, numeric, value }: { id: NodeId; mode: NodeId; numeric: boolean; value: VariableValue | undefined }) {
  const shown = formatValue(value);
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    const d = draft;
    setDraft(null);
    if (d === null || d === shown) return;
    if (numeric) {
      const n = Number(d.trim().replace(",", "."));
      if (d.trim() === "" || !Number.isFinite(n)) return;
      void cmd.setValue(id, mode, n);
    } else void cmd.setValue(id, mode, d);
  };
  const field = useCommitField({ commit, cancel: () => setDraft(null) });
  return (
    <input
      className="vtable__input"
      data-numeric={numeric || undefined}
      aria-label="Value"
      inputMode={numeric ? "decimal" : undefined}
      value={draft ?? shown}
      placeholder={numeric ? "0" : "Empty"}
      spellCheck={false}
      onChange={(e) => setDraft(e.target.value)}
      onFocus={(e) => e.currentTarget.select()}
      onKeyDown={(e: ReactKeyboardEvent<HTMLInputElement>) => {
        e.stopPropagation();
        if (numeric && (e.key === "ArrowUp" || e.key === "ArrowDown") && typeof value === "number") {
          e.preventDefault();
          const next = Math.round((value + (e.key === "ArrowUp" ? 1 : -1) * (e.shiftKey ? 10 : 1)) * 100) / 100;
          setDraft(null);
          void cmd.setValue(id, mode, next, `var:${id}:${mode}`);
          return;
        }
        field.onKeyDown(e);
      }}
      onBlur={field.onBlur}
    />
  );
}

function ColorValue({ id, mode, color }: { id: NodeId; mode: NodeId; color: Color }) {
  const [open, setOpen] = useState(false);
  const [live, setLive] = useState<Color | null>(null);
  const [draft, setDraft] = useState<string | null>(null);
  const shown = live ?? color;
  const hex = colorHex(color);
  const commitHex = () => {
    const c = draft === null ? null : parseHex(draft);
    setDraft(null);
    if (c && colorHex(c) !== hex) void cmd.setValue(id, mode, { ...c, a: color.a });
  };
  const field = useCommitField({ commit: commitHex, cancel: () => setDraft(null) });
  const alpha = Math.round(shown.a * 100);
  return (
    <span className="vcolor">
      <Popover open={open} onOpenChange={(o) => (setOpen(o), o || setLive(null))}>
        <PopoverAnchor asChild>
          <button type="button" className="vcolor__swatch" aria-label="Edit color" onClick={(e: ReactMouseEvent) => (e.stopPropagation(), setOpen(true))}>
            <span style={{ background: colorToCss(shown) }} />
          </button>
        </PopoverAnchor>
        <PopoverContent className="cpick-pop" side="bottom" align="start" onOpenAutoFocus={(e) => e.preventDefault()}>
          <ColorPicker
            title="Color"
            color={shown}
            onClose={() => setOpen(false)}
            onChange={(c, final, keys) => {
              setLive(c);
              // Drags commit when they end; arrow-key bursts fold into one step.
              if (final) void cmd.setValue(id, mode, c, keys ? `var:${id}:${mode}` : undefined);
            }}
          />
        </PopoverContent>
      </Popover>
      <input
        className="vtable__input vcolor__hex u-mono"
        aria-label="Hex"
        value={draft ?? colorHex(shown)}
        spellCheck={false}
        onChange={(e) => setDraft(e.target.value)}
        onFocus={(e) => e.currentTarget.select()}
        onKeyDown={(e) => (e.stopPropagation(), field.onKeyDown(e))}
        onBlur={field.onBlur}
      />
      {alpha < 100 ? <span className="vcolor__alpha">{alpha}%</span> : null}
    </span>
  );
}
