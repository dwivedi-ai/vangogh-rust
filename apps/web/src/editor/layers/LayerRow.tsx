import type { NodeId } from "@vangogh/engine";
import { autoLayoutLabel } from "./layoutIcons";
import { layerIcon } from "./layerIcons";
import { ModeTag } from "../designSystem/ModeTag";
import { componentTinted } from "../doc/kinds";
import { IconButton } from "@vangogh/ui";
import { IconChevronRight, IconHidden, IconLocked, IconUnlocked, IconVisible } from "@vangogh/ui/icons";
import { memo, useEffect, useState, type KeyboardEvent as ReactKeyboardEvent, type MouseEvent as ReactMouseEvent, type PointerEvent as ReactPointerEvent } from "react";
import { RenameField } from "../../components/RenameField";
import { beginUndoGroup, endUndoGroup, exec, heldBySuggestion, renameNode, setLocked, setVisible } from "../doc/actions";
import { type DropZone } from "../doc/layerDrop";
import { inSuggestion, shownDoc, useShown } from "../doc/scene";
import { useBatchRename } from "./BatchRenameDialog";
import { useTextSession } from "../canvas/textSession";
import { textLayerName } from "../doc/textEdits";
import { useEditor } from "../store";
import { titleIfTruncated } from "../../lib/text";
import { type LayerRowData } from "./tree";
import { changesLabel } from "./layerStatus";

interface LayerRowProps extends LayerRowData {
  /** Drop indicator while dragging layers over this row. */
  drop?: DropZone;
  /** A top-level screen: the taller row (its height must match `.layer-row-metric--screen`). */
  screen?: boolean;
  /** This layer has a change waiting for review. */
  changed?: boolean;
  /** Changes waiting for review inside this top-level layer. */
  pending?: number;
  /** A running AI run's latest step changed this layer. */
  editing?: boolean;
  /** This row is being dragged. */
  dragging?: boolean;
  /** The tree's one Tab stop (roving tabindex). */
  tabbable: boolean;
  onPress: (id: NodeId, e: ReactPointerEvent) => void;
  /** Click: select it; ⇧ selects the range from the last-clicked row, ⌘/Ctrl toggles it. */
  onSelect: (id: NodeId, e: ReactMouseEvent) => void;
  /** Arrow/Home/End: move the selection through the rows (rendered or not). */
  /** Select (and focus) another row; `rename` starts renaming it (Tab while renaming, Figma). */
  onNavigate: (id: NodeId, to: "next" | "prev" | "first" | "last", rename?: boolean) => void;
}

/**
 * Press the eye or lock of a row and drag across others (Figma): every row crossed gets the same
 * state as the first one now has, applied as the pointer crosses it, as one undo step.
 */
function sweepToggle(e: ReactPointerEvent, id: NodeId, prop: "visible" | "locked", value: boolean): void {
  if (e.button !== 0) return;
  e.preventDefault();
  e.stopPropagation();
  if (heldBySuggestion([id])) return;
  const group = beginUndoGroup(`sweep-${prop}`);
  const done = new Set<NodeId>();
  const apply = (target: NodeId) => {
    // Rows the suggestion in view holds are passed by.
    if (done.has(target) || inSuggestion(target)) return;
    done.add(target);
    void exec(prop === "visible" ? "node.setVisible" : "node.setLocked", { ids: [target], value }, { undoGroup: group });
  };
  apply(id);
  const move = (ev: PointerEvent) => {
    const row = (document.elementFromPoint(ev.clientX, ev.clientY) as HTMLElement | null)?.closest?.(".layer-row[data-id]");
    const target = row?.getAttribute("data-id");
    if (target) apply(target);
  };
  const end = () => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", end);
    window.removeEventListener("pointercancel", end);
    endUndoGroup(group);
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", end);
  window.addEventListener("pointercancel", end);
}

export const LayerRow = memo(function LayerRow({ id, depth, hasChildren, context, screen, changed, pending, editing, drop, dragging, tabbable, onPress, onSelect, onNavigate }: LayerRowProps) {
  // The layer as the canvas shows it: a suggestion's After view while it is shown.
  const node = useShown((doc) => doc?.get(id));
  // A text layer being typed into is named after what is typed, as it is typed (Figma), while its
  // name still follows its content.
  const typedName = useTextSession((s) =>
    s.session?.id === id && node?.text && node.name === textLayerName(node.text.characters) ? textLayerName(s.session.model.characters) : null,
  );
  const isScreen = useShown((doc) => !!doc?.isScreen(id));
  // Layers of a main component or of an instance show in the component colour (Figma).
  const dsTinted = useShown((doc) => !!doc && componentTinted(doc, id));
  // Inside a locked layer: locked too (canvas presses pass it by); only the parent unlocks it (Figma).
  const lockedAbove = useShown((d) => {
    for (let p = d?.get(id)?.parent; d && p; p = d.get(p)?.parent) if (d.get(p)?.locked) return true;
    return false;
  });
  const selected = useEditor((s) => s.selection.includes(id));
  const hovered = useEditor((s) => s.hover === id);
  const expanded = useEditor((s) => !!s.expanded[id]);
  const [renaming, setRenaming] = useState(false);
  // Renaming a layer the suggestion in view holds waits for it.
  const rename = () => !heldBySuggestion([id]) && setRenaming(true);
  const { setHover, toggleExpanded } = useEditor.getState();
  // ⌘R on the canvas asks this row to start renaming.
  const requested = useBatchRename((s) => s.inline === id);
  useEffect(() => {
    if (!requested) return;
    rename();
    useBatchRename.getState().renameInline(null);
  }, [requested]);

  if (!node) return null;

  const onClick = (e: ReactMouseEvent) => onSelect(id, e);
  const onKeyDown = (e: ReactKeyboardEvent) => {
    if (renaming) return;
    if (e.key === "ArrowRight" && hasChildren && !expanded) toggleExpanded(id, true);
    else if (e.key === "ArrowLeft" && hasChildren && expanded) toggleExpanded(id, false);
    else if (e.key === "Enter" || e.key === "F2") {
      e.preventDefault();
      e.stopPropagation();
      rename();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp" || e.key === "Home" || e.key === "End") {
      e.preventDefault();
      e.stopPropagation();
      onNavigate(id, e.key === "ArrowDown" ? "next" : e.key === "ArrowUp" ? "prev" : e.key === "Home" ? "first" : "last");
    }
  };

  return (
    <div
      role="treeitem"
      aria-level={depth + 1}
      aria-selected={selected}
      aria-expanded={hasChildren ? expanded : undefined}
      tabIndex={tabbable ? 0 : -1}
      className="layer-row"
      data-id={id}
      data-screen={screen || undefined}
      data-selected={selected || undefined}
      data-hover={hovered || undefined}
      data-hidden={!node.visible || undefined}
      data-locked={node.locked || lockedAbove || undefined}
      data-drop={drop}
      data-dragging={dragging || undefined}
      data-context={context || undefined}
      data-ds={node.kind === "component" || node.kind === "componentSet" || node.kind === "instance" ? "main" : dsTinted ? "inside" : undefined}
      style={{ ["--depth" as string]: depth }}
      onPointerDown={(e) => !renaming && onPress(id, e)}
      onClick={onClick}
      onDoubleClick={rename}
      onMouseEnter={() => setHover(id, true)}
      onMouseLeave={() => setHover(null)}
      onKeyDown={onKeyDown}
    >
      <button
        type="button"
        className="layer-row__twisty"
        aria-label={expanded ? "Collapse" : "Expand"}
        title="⌥-click: with everything inside"
        tabIndex={-1}
        data-open={expanded || undefined}
        style={{ visibility: hasChildren ? "visible" : "hidden" }}
        onClick={(e) => {
          e.stopPropagation();
          // ⌥-click: this layer and everything inside it (Figma).
          if (e.altKey) {
            const doc = shownDoc();
            if (doc) useEditor.getState().setExpanded(doc.subtree(id).filter((d) => doc.children(d).length > 0), !expanded);
          } else toggleExpanded(id);
        }}
        onDoubleClick={(e) => e.stopPropagation()}
      >
        <IconChevronRight />
      </button>
      <span className="layer-row__icon" title={!isScreen && node.kind === "frame" && node.autoLayout ? autoLayoutLabel(node.autoLayout) : undefined}>
        {layerIcon(node, isScreen)}
      </span>
      {renaming ? (
        <RenameField
          className="layer-row__rename"
          value={node.name}
          ariaLabel="Layer name"
          onCommit={(name) => {
            setRenaming(false);
            renameNode(id, name);
          }}
          onCancel={() => setRenaming(false)}
          onTab={(back) => onNavigate(id, back ? "prev" : "next", true)}
        />
      ) : (
        <span className="layer-row__name u-truncate" onPointerEnter={titleIfTruncated}>
          {typedName ?? node.name}
        </span>
      )}
      {node.explicitVariableModes && !renaming ? <ModeTag modes={node.explicitVariableModes} /> : null}
      {editing ? (
        <span className="layer-status layer-status--editing">
          <span className="bui-spinner" aria-hidden />
          Editing
        </span>
      ) : pending ? (
        <span className="layer-status layer-status--pending">
          <span className="layer-change" aria-hidden />
          {changesLabel(pending)}
        </span>
      ) : changed ? (
        <span className="layer-change" role="img" aria-label="Change to review" title="Change to review" />
      ) : null}
      <span className="layer-row__actions" onDoubleClick={(e) => e.stopPropagation()}>
        <IconButton
          label={lockedAbove && !node.locked ? "Locked with its parent" : node.locked ? "Unlock" : "Lock"}
          icon={node.locked || lockedAbove ? <IconLocked /> : <IconUnlocked />}
          size="sm"
          tooltip={false}
          tabIndex={-1}
          disabled={lockedAbove && !node.locked}
          data-pinned={node.locked || lockedAbove || undefined}
          data-inherited={(lockedAbove && !node.locked) || undefined}
          onPointerDown={(e) => !(lockedAbove && !node.locked) && sweepToggle(e, id, "locked", !node.locked)}
          onClick={(e) => {
            e.stopPropagation();
            // The press already toggled it (and drags across rows); keyboard activation lands here.
            if (e.detail === 0 && !heldBySuggestion([id])) setLocked([id], !node.locked);
          }}
        />
        <IconButton
          label={node.visible ? "Hide" : "Show"}
          icon={node.visible ? <IconVisible /> : <IconHidden />}
          size="sm"
          tooltip={false}
          tabIndex={-1}
          data-pinned={!node.visible || undefined}
          onPointerDown={(e) => sweepToggle(e, id, "visible", !node.visible)}
          onClick={(e) => {
            e.stopPropagation();
            if (e.detail === 0 && !heldBySuggestion([id])) setVisible([id], !node.visible);
          }}
        />
      </span>
    </div>
  );
});
