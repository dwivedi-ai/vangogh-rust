import { overlayMetrics } from "@vangogh/ui";
import type { NodeId } from "@vangogh/engine";
import { frameLike } from "../doc/kinds";
import { ComponentMenuItems } from "../designSystem/ComponentMenuItems";
import { Menu, MenuContent, MenuItem, MenuLabel, MenuSeparator, MenuSub, MenuSubContent, MenuSubTrigger, MenuTrigger } from "@vangogh/ui";
import { IconActualSize, IconAddAutoLayout, IconAttach, IconBack, IconComment, IconCompanion, IconCopy, IconCopyPng, IconCopyProperties, IconCopySvg, IconCut, IconFit, IconFlatten, IconFlipX, IconFlipY, IconFrame, IconFront, IconGroup, IconHidden, IconLayers, IconLocked, IconLower, IconMask, IconOutlineStroke, IconPaste, IconPasteProperties, IconPath, IconRaise, IconRemoveAutoLayout, IconSelectInverse, IconSelectMatching, IconSkill, IconTrash, IconUngroup, IconUnlocked, IconVisible, IconWrapInSection } from "@vangogh/ui/icons";
import { addToSession, askAi, askAiAbout } from "../ai/runs";
import { copy, copyAsPng, copyAsSvg, copyProperties, cut, hasClipboard, hasCopiedStyle, pasteAt, pasteProperties } from "../clipboard/transfer";
import { commentAt } from "../comments/threads";
import {
  booleanSelection, deleteSelection, flattenSelection, maskSelection, outlineStrokeSelection, flipSelection, frameSelection, canWrapInSection, wrapInSection, addAutoLayoutSelection, removeAutoLayoutSelection, groupSelection, reorderSelection, toggleLockedSelection, toggleVisibleSelection, ungroupSelection, selectInverse, selectMatching,
} from "../doc/actions";
import { useDoc } from "../doc/useFileSync";
import { canCombine, layersAt, topLevelIds } from "../doc/selection";
import { layerIcon } from "../layers/layerIcons";
import { canFlatten, POINT_EDITABLE } from "../doc/vector";
import { BOOLEAN_OPS, booleanIcon } from "../layers/booleans";
import { useProjectSkills } from "../ai/skills";
import { useEditor } from "../store";
import { fitAll, zoomAt } from "./viewport";
import { CHORDS } from "../../lib/shortcuts";

export interface ContextMenuState {
  /** Canvas-relative position of the click (where the menu opens). */
  x: number;
  y: number;
  /** Page-space point (Paste here, Add comment here). */
  world: { x: number; y: number };
}

/**
 * The canvas right-click menu (Figma): layer actions for the selection — clipboard, AI, order,
 * group, flip, visibility, lock, delete — or canvas actions on empty space. Every item runs the
 * same registered command as its shortcut.
 */
export function CanvasContextMenu({ menu, onClose, fixed }: {
  menu: ContextMenuState;
  onClose: () => void;
  /** `x`/`y` are viewport coordinates (opened from the layers panel), not canvas ones. */
  fixed?: boolean;
}) {
  const selection = useEditor((s) => s.selection);
  const doc = useDoc((s) => s.doc);
  const readOnly = useDoc((s) => !!s.writeIssue);
  const skills = useProjectSkills();
  if (!doc) return null;
  const live = selection.filter((id) => doc.get(id));
  const nodes = live.map((id) => doc.get(id)!);
  const one = live.length === 1 ? live[0]! : null;
  const anyGroup = nodes.some((n) => n.kind === "group" || n.kind === "booleanOp");
  const canWrap = canWrapInSection(doc, topLevelIds(doc, live));
  const allHidden = nodes.length > 0 && nodes.every((n) => !n.visible);
  const allLocked = nodes.length > 0 && nodes.every((n) => n.locked);
  // Figma's Select layer ▸: every layer under the pointer, in Layers-panel order (canvas menus only).
  const pageId = useEditor.getState().pageId;
  const under = !fixed && pageId ? layersAt(doc, pageId, menu.world) : [];
  const selectLayer =
    under.length > 0 ? (
      <MenuSub>
        <MenuSubTrigger icon={<IconLayers />}>Select layer</MenuSubTrigger>
        <MenuSubContent className="cv-context cv-context__layers">
          {under.map((id) => {
            const n = doc.get(id)!;
            return (
              <MenuItem key={id} icon={layerIcon(n, !!n.screen)} onSelect={() => useEditor.getState().select([id])}>
                <span className="u-truncate">{n.name}</span>
                {n.locked ? <IconLocked className="cv-context__lock" aria-label="Locked" /> : null}
              </MenuItem>
            );
          })}
        </MenuSubContent>
      </MenuSub>
    ) : null;

  return (
    <Menu open modal={false} onOpenChange={(o) => !o && onClose()}>
      <MenuTrigger asChild>
        <span className="cv-anchor" data-overlay style={{ transform: `translate(${menu.x}px, ${menu.y}px)`, width: 1, height: 1, position: fixed ? "fixed" : undefined }} />
      </MenuTrigger>
      {/* Opens to the right of the pointer so it can slide up or down to stay on screen (Figma). */}
      <MenuContent side="right" align="start" sideOffset={overlayMetrics.tight} className="cv-context" onCloseAutoFocus={(e) => e.preventDefault()}>
        {live.length ? (
          <>
            {one ? <MenuLabel>{doc.get(one)!.name}</MenuLabel> : <MenuLabel>{live.length} layers</MenuLabel>}
            {selectLayer}
            <MenuItem icon={<IconSelectMatching />} shortcut="Mod+Alt+A" onSelect={selectMatching}>Select all matching layers</MenuItem>
            <MenuItem icon={<IconSelectInverse />} shortcut="Mod+Shift+A" onSelect={selectInverse}>Select inverse</MenuItem>
            <MenuSeparator />
            <MenuItem icon={<IconCopy />} shortcut="Mod+C" onSelect={copy}>Copy</MenuItem>
            <MenuItem icon={<IconCut />} shortcut="Mod+X" disabled={readOnly} onSelect={cut}>Cut</MenuItem>
            <MenuItem icon={<IconPaste />} disabled={!hasClipboard() || readOnly} onSelect={() => void pasteAt(menu.world)}>Paste here</MenuItem>
            <MenuSub>
              <MenuSubTrigger icon={<IconCopy />}>Copy as</MenuSubTrigger>
              <MenuSubContent>
                <MenuItem icon={<IconCopyPng />} shortcut="Mod+Shift+C" onSelect={() => void copyAsPng()}>Copy as PNG</MenuItem>
                <MenuItem icon={<IconCopySvg />} onSelect={() => void copyAsSvg()}>Copy as SVG</MenuItem>
                <MenuSeparator />
                <MenuItem icon={<IconCopyProperties />} shortcut="Mod+Alt+C" disabled={!one} onSelect={copyProperties}>Copy properties</MenuItem>
              </MenuSubContent>
            </MenuSub>
            <MenuItem icon={<IconPasteProperties />} shortcut="Mod+Alt+V" disabled={!hasCopiedStyle() || readOnly} onSelect={pasteProperties}>Paste properties</MenuItem>
            <MenuSeparator />
            <MenuItem icon={<IconCompanion />} tone="ai" shortcut="Mod+Enter" disabled={readOnly} onSelect={() => (one ? askAiAbout(one) : useEditor.getState().setQuickPrompt(true))}>
              Ask AI about {one ? "this" : "these"}…
            </MenuItem>
            <MenuSub>
              <MenuSubTrigger icon={<IconSkill />} disabled={readOnly || !skills.length}>AI skills</MenuSubTrigger>
              <MenuSubContent className="cv-context__skills">
                {skills.map((s) => (
                  <MenuItem key={s.name} icon={<IconSkill />} hint={<span className="u-truncate">{s.description}</span>}
                    onSelect={() => void askAi({ prompt: "", scope: live as NodeId[], skill: s.name, skillScope: s.scope })}>
                    /{s.name}
                  </MenuItem>
                ))}
              </MenuSubContent>
            </MenuSub>
            <MenuItem icon={<IconAttach />} onSelect={() => live.forEach((id) => addToSession(id))}>Add to session</MenuItem>
            <MenuItem icon={<IconComment />} disabled={readOnly} onSelect={() => commentAt(menu.world)}>Add comment here</MenuItem>
            <MenuSeparator />
            <MenuItem icon={<IconFront />} shortcut={CHORDS.bringToFront} disabled={readOnly} onSelect={() => reorderSelection("front")}>Bring to front</MenuItem>
            <MenuItem icon={<IconRaise />} shortcut="Mod+]" disabled={readOnly} onSelect={() => reorderSelection("forward")}>Bring forward</MenuItem>
            <MenuItem icon={<IconLower />} shortcut="Mod+[" disabled={readOnly} onSelect={() => reorderSelection("backward")}>Send backward</MenuItem>
            <MenuItem icon={<IconBack />} shortcut={CHORDS.sendToBack} disabled={readOnly} onSelect={() => reorderSelection("back")}>Send to back</MenuItem>
            <MenuSeparator />
            <MenuItem icon={<IconGroup />} shortcut="Mod+G" disabled={readOnly} onSelect={groupSelection}>Group selection</MenuItem>
            <MenuItem icon={<IconFrame />} shortcut="Mod+Alt+G" disabled={readOnly} onSelect={frameSelection}>Frame selection</MenuItem>
            <MenuItem icon={<IconWrapInSection />} shortcut="Mod+S" disabled={readOnly || !canWrap} onSelect={wrapInSection}>Wrap in new section</MenuItem>
            {nodes.length && nodes.every((n) => frameLike(n) && n.autoLayout) ? (
              <MenuItem icon={<IconRemoveAutoLayout />} shortcut="Alt+Shift+A" disabled={readOnly} onSelect={removeAutoLayoutSelection}>Remove auto layout</MenuItem>
            ) : (
              <MenuItem icon={<IconAddAutoLayout />} shortcut="Shift+A" disabled={readOnly} onSelect={addAutoLayoutSelection}>Add auto layout</MenuItem>
            )}
            {anyGroup ? (
              <MenuItem icon={<IconUngroup />} shortcut="Mod+Shift+G" disabled={readOnly} onSelect={ungroupSelection}>Ungroup</MenuItem>
            ) : null}
            <MenuItem icon={<IconFlipX />} shortcut="Shift+H" disabled={readOnly} onSelect={() => flipSelection("horizontal")}>Flip horizontal</MenuItem>
            <MenuItem icon={<IconFlipY />} shortcut="Shift+V" disabled={readOnly} onSelect={() => flipSelection("vertical")}>Flip vertical</MenuItem>
            {canCombine(doc, live) || (live.length > 0 && nodes.every((n) => n.kind === "booleanOp")) ? (
              <MenuSub>
                <MenuSubTrigger icon={booleanIcon(nodes.find((n) => n.boolean)?.boolean?.op)} disabled={readOnly}>Boolean groups</MenuSubTrigger>
                <MenuSubContent>
                  {BOOLEAN_OPS.map((b) => (
                    <MenuItem key={b.op} icon={b.icon} shortcut={b.shortcut} onSelect={() => booleanSelection(b.op)}>
                      {b.label}
                    </MenuItem>
                  ))}
                </MenuSubContent>
              </MenuSub>
            ) : null}
            {one && POINT_EDITABLE.has(doc.get(one)!.kind) ? (
              <MenuItem icon={<IconPath />} shortcut="Enter" disabled={readOnly || doc.get(one)!.locked} onSelect={() => useEditor.getState().setEditingVector(one)}>
                Edit vector
              </MenuItem>
            ) : (
              <MenuItem icon={<IconFlatten />} shortcut="Mod+E" disabled={readOnly || !canFlatten(doc, live)} onSelect={flattenSelection}>
                Flatten
              </MenuItem>
            )}
            {nodes.some((n) => n.strokes.some((p) => p.visible) && !["text", "group", "frame"].includes(n.kind)) ? (
              <MenuItem icon={<IconOutlineStroke />} shortcut="Mod+Alt+O" disabled={readOnly} onSelect={outlineStrokeSelection}>
                Outline stroke
              </MenuItem>
            ) : null}
            <MenuItem icon={<IconMask />} shortcut={CHORDS.mask} disabled={readOnly} onSelect={maskSelection}>
              {live.length === 1 && doc.get(live[0]!)?.mask ? "Remove mask" : "Use as mask"}
            </MenuItem>
            <ComponentMenuItems nodes={nodes} readOnly={readOnly} />
            <MenuSeparator />
            <MenuItem icon={allHidden ? <IconVisible /> : <IconHidden />} shortcut="Mod+Shift+H" disabled={readOnly} onSelect={toggleVisibleSelection}>
              {allHidden ? "Show" : "Hide"}
            </MenuItem>
            <MenuItem icon={allLocked ? <IconUnlocked /> : <IconLocked />} shortcut="Mod+Shift+L" disabled={readOnly} onSelect={toggleLockedSelection}>
              {allLocked ? "Unlock" : "Lock"}
            </MenuItem>
            <MenuSeparator />
            <MenuItem icon={<IconTrash />} tone="danger" shortcut="Backspace" disabled={readOnly} onSelect={deleteSelection}>Delete</MenuItem>
          </>
        ) : (
          <>
            {selectLayer}
            {selectLayer ? <MenuSeparator /> : null}
            <MenuItem icon={<IconPaste />} disabled={!hasClipboard() || readOnly} onSelect={() => void pasteAt(menu.world)}>Paste here</MenuItem>
            <MenuItem icon={<IconComment />} disabled={readOnly} onSelect={() => commentAt(menu.world)}>Add comment here</MenuItem>
            <MenuSeparator />
            <MenuItem icon={<IconFit />} shortcut="Shift+1" onSelect={fitAll}>Zoom to fit</MenuItem>
            <MenuItem icon={<IconActualSize />} shortcut="Shift+0" onSelect={() => zoomAt(1)}>Zoom to 100%</MenuItem>
          </>
        )}
      </MenuContent>
    </Menu>
  );
}
