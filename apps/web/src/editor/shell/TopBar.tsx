import { Link, useNavigate } from "../../navigation";
import { BOOLEAN_OPS } from "../layers/booleans";
import { Button, IconButton, Kbd, Menu, Tooltip, MenuCheckboxItem, MenuContent, MenuItem, MenuRadioGroup, MenuRadioItem, MenuSeparator, MenuSub, MenuSubContent, MenuSubTrigger, MenuTrigger, Skeleton, toast } from "@vangogh/ui";
import { IconActualSize, IconAddAutoLayout, IconAlignBottom, IconAlignCenterX, IconAlignCenterY, IconAlignLeft, IconAlignRight, IconAlignTop, IconArrowUpRight, IconBack, IconBold, IconChevronDown, IconCode, IconColourProfile, IconComment, IconCopy, IconCopyPng, IconCopyProperties, IconCopySvg, IconCut, IconDistributeX, IconDistributeY, IconDuplicate, IconExpand, IconExportFile, IconFindFolder, IconFit, IconFitSelection, IconFlatten, IconFlipX, IconFlipY, IconFolder, IconFrame, IconFront, IconGrid, IconGroup, IconHelp, IconHistory, IconItalic, IconKeyboard, IconLink, IconList, IconLocked, IconLower, IconMask, IconMore, IconNudge, IconNumberedList, IconOutlineStroke, IconPage, IconPanelLeft, IconPaste, IconPasteOver, IconPasteProperties, IconPasteReplace, IconPath, IconPencil, IconPlus, IconRaise, IconRedo, IconRefresh, IconRemoveAutoLayout, IconRemoveFill, IconRemoveStroke, IconReplace, IconSaveCopy, IconSearch, IconSelectAll, IconSelectInverse, IconSelectMatching, IconSettings, IconSkill, IconStrike, IconSwapPaints, IconText, IconTidy, IconTrash, IconUnderline, IconUndo, IconUngroup, IconView, IconVisible, IconWrapInSection, IconZoomIn, IconZoomOut } from "@vangogh/ui/icons";
import { useState } from "react";
import { api, type FileMeta } from "../../api";
import { errorMessage, reveal, useComments, useUpdateFile } from "../../api/queries";
import { RenameField, useMenuRename } from "../../components/RenameField";
import { CopiedAnnouncement, CopyGlyph } from "../../components/CopyGlyph";
import { useCopy } from "../../lib/useCopy";
import { useApp } from "../../state/app";
import { useShortcutsPanel } from "./ShortcutsPanel";
import { useLensRun } from "../lens/sync";
import { fitAll, fitSelection, zoomAt, zoomStep } from "../canvas/viewport";
import { booleanSelection, run, flattenSelection, maskSelection, outlineStrokeSelection, flipSelection, frameSelection, wrapInSection, addAutoLayoutSelection, removeAutoLayoutSelection, groupSelection, redo, reorderSelection, undo, selectionAbilities, toggleUiVisibility, ungroupSelection, duplicateSelection, deleteSelection, selectAll, selectInverse, selectMatching, alignSelection, distributeSelection, tidySelection, toggleVisibleSelection, toggleLockedSelection, removePaintsSelection, swapFillStrokeSelection } from "../doc/actions";
import { copy, copyAsPng, copyAsSvg, copyProperties, cut, hasClipboard, pasteFromMemory, pasteProperties, pasteSpecial } from "../clipboard/transfer";
import { textList, textToggle } from "../text/textMenu";
import { useTextSession } from "../canvas/textSession";
import { useDoc } from "../doc/useFileSync";
import { POINT_EDITABLE } from "../doc/vector";
import { topLevelIds } from "../doc/selection";
import { toggleDesignCheck } from "../checks/DesignCheckPanel";
import { useEditor } from "../store";
import { useFind } from "../text/findReplace";
import { MissingFontsButton } from "../text/MissingFonts";
import { useExportDialog } from "../export/ExportDialog";
import { CHORDS } from "../../lib/shortcuts";
import { openVersionDialog } from "../versions/history";
import { useColorProfile, useRenderSettings } from "../canvas/renderSettings";
import { useView } from "../viewState";
import { download } from "../../lib/download";
import { AiPills } from "./AiPills";
import { usePendingRuns } from "../review/useReview";
import { AttentionPill } from "../ai/AttentionPill";
import { ConnectionStatus } from "./ConnectionStatus";
import { PanelToggle } from "./StudioLayout";
import { VanGoghMark } from "../../components/VanGoghMark";

/** Comment mode, with the file's open thread count beside it when there are any (Atelier 419:1). */
function CommentsButton({ fileId }: { fileId: string | undefined }) {
  const active = useEditor((s) => s.tool === "comment");
  const setTool = useEditor((s) => s.setTool);
  const open = useComments(fileId ?? "").data?.filter((t) => !t.resolved).length ?? 0;
  return (
    <span className="topbar__comments">
      <IconButton label="Comments" shortcut="C" icon={<IconComment />} tooltipSide="bottom" active={active} onClick={() => setTool(active ? "move" : "comment")} />
      {open ? <span className="topbar__count" title={`${open} open ${open === 1 ? "comment" : "comments"}`}>{open}</span> : null}
    </span>
  );
}

/**
 * File → Save local copy… (Figma's name): download the file as `<name>.vangogh`, importable anywhere —
 * the server's export, which carries the images the file uses (P3.4d).
 */
async function saveLocalCopy(file: FileMeta): Promise<void> {
  try {
    download(await api.exportVanGogh(file.id), `${file.name.replace(/[\\/:*?"<>|]/g, "-")}.vangogh`);
  } catch (err) {
    toast({ tone: "danger", title: "Couldn't save a local copy", description: errorMessage(err) });
  }
}

export function TopBar({ file }: { file: FileMeta | undefined }) {
  const navigate = useNavigate();
  const update = useUpdateFile();
  const [renaming, setRenaming] = useState(false);
  const issue = useDoc((s) => s.writeIssue);
  const canUndo = useDoc((s) => s.canUndo && !s.writeIssue);
  const canRedo = useDoc((s) => s.canRedo && !s.writeIssue);
  const readOnly = useDoc((s) => !!s.writeIssue);
  const outlineMode = useEditor((s) => s.outlineMode);
  const pixelGrid = useRenderSettings((s) => s.pixelGrid);
  const view = useView();
  const pixelPreview = useRenderSettings((s) => s.pixelPreview);
  const colorProfile = useColorProfile();
  const checking = useEditor((s) => s.checkPanel);
  const { toggleLeft } = useEditor.getState();
  const hasSelection = useEditor((s) => s.selection.length > 0);
  // What the selection allows: items that can't apply are disabled (Figma; their shortcuts do nothing).
  const selection = useEditor((s) => s.selection);
  // The Text menu applies to the text being edited or to selected text layers; Vector ▸ Edit to one vector.
  const editingText = useTextSession((s) => !!s.session);
  const textOn = useDoc((s) => editingText || selection.some((id) => !!s.doc?.get(id)?.text));
  const oneVector = useDoc((s) => (selection.length === 1 && POINT_EDITABLE.has(s.doc?.get(selection[0]!)?.kind ?? "") ? selection[0]! : null));
  const can = useDoc(
    (s) => (s.doc ? selectionAbilities(s.doc, topLevelIds(s.doc, selection.filter((id) => s.doc!.get(id)))) : null),
    (a, b) => JSON.stringify(a) === JSON.stringify(b),
  );
  const openCommand = useApp((s) => s.setCommandOpen);
  const keepToolSelected = useApp((s) => s.keepToolSelected);
  const highlightOnHover = useApp((s) => s.highlightOnHover);
  const menuRename = useMenuRename(() => setRenaming(true));
  const lensRun = useLensRun(file?.id);

  return (
    <header className="topbar">
      <div className="topbar__file-group">
      <Link to="/" aria-label="Back to files"><VanGoghMark /></Link>
      <Menu>
        <MenuTrigger asChild>
          <IconButton label="Main menu" icon={<IconChevronDown />} tooltip={false} className="topbar__menu" />
        </MenuTrigger>
        <MenuContent align="start" className="topbar__main-menu" onCloseAutoFocus={menuRename.onCloseAutoFocus}>
          {/* Figma's main menu (UF2.20), with the file's project first (C-02 897:310): the project · Quick actions · File ·
              Edit · View · Object · Text · Arrange · Vector · Preferences · Help. The Pixel V is Back to files. */}
          <MenuItem icon={<IconFolder />} disabled={!file}
            onSelect={() => file && void navigate({ to: "/projects/$projectId", params: { projectId: file.projectId } })}>
            <span className="u-truncate" title={file?.projectName}>{file?.projectName ?? "Project"}</span>
          </MenuItem>
          <MenuItem icon={<IconSearch />} shortcut={CHORDS.actions} onSelect={() => openCommand(true)}>Quick actions…</MenuItem>
          <MenuSeparator />
          <MenuSub>
            <MenuSubTrigger icon={<IconPage />}>File</MenuSubTrigger>
            <MenuSubContent>
              <MenuItem icon={<IconPencil />} disabled={!!issue} onSelect={menuRename.select}>Rename</MenuItem>
              <MenuItem icon={<IconGrid />} disabled={!file} onSelect={() => file && void navigate({ to: "/files/$fileId/screens", params: { fileId: file.id } })}>Screens overview</MenuItem>
              <MenuItem icon={<IconFindFolder />} disabled={!file} onSelect={() => file && reveal({ fileId: file.id }, `“${file.name}”`)}>Reveal in folder</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconCode />} onSelect={() => useApp.getState().openCodebase()}>Open a codebase…</MenuItem>
              {lensRun ? <MenuItem icon={<IconRefresh />} onSelect={() => useApp.getState().openCodebase(lensRun.source)}>Capture again…</MenuItem> : null}
              <MenuSeparator />
              <MenuItem icon={<IconSaveCopy />} disabled={!file} onSelect={() => file && void saveLocalCopy(file)}>Save local copy…</MenuItem>
              <MenuItem icon={<IconExportFile />} shortcut="Mod+Shift+E" disabled={!file} onSelect={() => useExportDialog.getState().show()}>Export…</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconPlus />} shortcut="Mod+Alt+S" disabled={!file || !!issue} onSelect={() => openVersionDialog({ kind: "save" })}>Save to version history</MenuItem>
              <MenuItem icon={<IconHistory />} disabled={!file} onSelect={() => useEditor.getState().setVersionsPanel(true)}>Show version history</MenuItem>
              <MenuSeparator />
              {/* Figma's File ▸ Color profile (P3.8b): values are kept; they show in the new space. */}
              <MenuSub>
                <MenuSubTrigger icon={<IconColourProfile />}>Colour profile</MenuSubTrigger>
                <MenuSubContent>
                  <MenuRadioGroup value={colorProfile} onValueChange={(profile) => void run({ command: "document.setColorProfile", args: { profile } })}>
                    <MenuRadioItem value="srgb">sRGB</MenuRadioItem>
                    <MenuRadioItem value="displayP3">Display P3</MenuRadioItem>
                  </MenuRadioGroup>
                </MenuSubContent>
              </MenuSub>
            </MenuSubContent>
          </MenuSub>
          <MenuSub>
            <MenuSubTrigger icon={<IconUndo />}>Edit</MenuSubTrigger>
            <MenuSubContent>
              <MenuItem icon={<IconUndo />} shortcut="Mod+Z" disabled={!canUndo} onSelect={() => void undo()}>Undo</MenuItem>
              <MenuItem icon={<IconRedo />} shortcut="Mod+Shift+Z" disabled={!canRedo} onSelect={() => void redo()}>Redo</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconCut />} shortcut="Mod+X" disabled={!hasSelection || readOnly} onSelect={cut}>Cut</MenuItem>
              <MenuItem icon={<IconCopy />} shortcut="Mod+C" disabled={!hasSelection} onSelect={copy}>Copy</MenuItem>
              <MenuItem icon={<IconPaste />} shortcut="Mod+V" disabled={!hasClipboard() || readOnly} onSelect={pasteFromMemory}>Paste</MenuItem>
              <MenuItem icon={<IconPasteOver />} shortcut="Mod+Shift+V" disabled={!hasClipboard() || !hasSelection || readOnly} onSelect={() => pasteSpecial("over")}>Paste over selection</MenuItem>
              <MenuItem icon={<IconPasteReplace />} shortcut="Mod+Shift+R" disabled={!hasClipboard() || !hasSelection || readOnly} onSelect={() => pasteSpecial("replace")}>Paste to replace</MenuItem>
              <MenuItem icon={<IconDuplicate />} shortcut="Mod+D" disabled={!hasSelection || readOnly} onSelect={() => void duplicateSelection()}>Duplicate</MenuItem>
              <MenuItem icon={<IconTrash />} shortcut="Backspace" disabled={!hasSelection || readOnly} onSelect={deleteSelection}>Delete</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconSelectAll />} shortcut="Mod+A" onSelect={selectAll}>Select all</MenuItem>
              <MenuItem icon={<IconSelectInverse />} shortcut="Mod+Shift+A" onSelect={selectInverse}>Select inverse</MenuItem>
              <MenuItem icon={<IconSelectMatching />} shortcut="Mod+Alt+A" disabled={!hasSelection} onSelect={selectMatching}>Select all matching layers</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconCopyPng />} shortcut="Mod+Shift+C" disabled={!hasSelection} onSelect={() => void copyAsPng()}>Copy as PNG</MenuItem>
              <MenuItem icon={<IconCopySvg />} disabled={!hasSelection} onSelect={() => void copyAsSvg()}>Copy as SVG</MenuItem>
              <MenuItem icon={<IconCopyProperties />} shortcut="Mod+Alt+C" disabled={!hasSelection} onSelect={copyProperties}>Copy properties</MenuItem>
              <MenuItem icon={<IconPasteProperties />} shortcut="Mod+Alt+V" disabled={!hasSelection || readOnly} onSelect={pasteProperties}>Paste properties</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconReplace />} shortcut="Mod+F" onSelect={() => useFind.getState().show()}>Find and replace…</MenuItem>
            </MenuSubContent>
          </MenuSub>
          <MenuSub>
            <MenuSubTrigger icon={<IconView />}>View</MenuSubTrigger>
            <MenuSubContent>
              <MenuItem icon={<IconSkill />} onSelect={() => useEditor.getState().setLeftSection("skills")}>Skills</MenuItem>
              <MenuItem icon={<IconExpand />} shortcut={CHORDS.hideUi} onSelect={toggleUiVisibility}>Hide UI</MenuItem>
              <MenuItem icon={<IconPanelLeft />} shortcut="Mod+Shift+\" onSelect={toggleLeft}>Toggle left panel</MenuItem>
              <MenuSeparator />
              <MenuCheckboxItem shortcut={CHORDS.outline} checked={outlineMode} onCheckedChange={() => useEditor.getState().toggleOutlineMode()}>
                Outline mode
              </MenuCheckboxItem>
              <MenuCheckboxItem shortcut={CHORDS.pixelGrid} checked={pixelGrid} onCheckedChange={() => useRenderSettings.getState().togglePixelGrid()}>
                Pixel grid
              </MenuCheckboxItem>
              <MenuCheckboxItem shortcut={CHORDS.snapPixelGrid} checked={view.snapToPixelGrid} onCheckedChange={() => useView.getState().toggleSnapToPixelGrid()}>
                Snap to pixel grid
              </MenuCheckboxItem>
              <MenuCheckboxItem shortcut={CHORDS.layoutGrids} checked={view.layoutGrids} onCheckedChange={() => useView.getState().toggleLayoutGrids()}>
                Layout guides
              </MenuCheckboxItem>
              <MenuCheckboxItem shortcut={CHORDS.rulers} checked={view.rulers} onCheckedChange={() => useView.getState().toggleRulers()}>
                Rulers
              </MenuCheckboxItem>
              <MenuCheckboxItem shortcut={CHORDS.pixelPreview || undefined} checked={pixelPreview} onCheckedChange={() => useRenderSettings.getState().togglePixelPreview()}>
                Pixel preview
              </MenuCheckboxItem>
              <MenuCheckboxItem shortcut="Alt+Shift+C" checked={checking} onCheckedChange={toggleDesignCheck}>
                Design check
              </MenuCheckboxItem>
              <MenuSeparator />
              <MenuItem icon={<IconZoomIn />} shortcut="Mod+=" onSelect={() => zoomStep(1)}>Zoom in</MenuItem>
              <MenuItem icon={<IconZoomOut />} shortcut="Mod+-" onSelect={() => zoomStep(-1)}>Zoom out</MenuItem>
              <MenuItem icon={<IconActualSize />} shortcut="Shift+0" onSelect={() => zoomAt(1)}>Zoom to 100%</MenuItem>
              <MenuItem icon={<IconFit />} shortcut="Shift+1" onSelect={fitAll}>Zoom to fit</MenuItem>
              <MenuItem icon={<IconFitSelection />} shortcut="Shift+2" disabled={!hasSelection} onSelect={fitSelection}>Zoom to selection</MenuItem>
            </MenuSubContent>
          </MenuSub>
          <MenuSub>
            <MenuSubTrigger icon={<IconGroup />}>Object</MenuSubTrigger>
            <MenuSubContent>
              <MenuItem icon={<IconGroup />} shortcut="Mod+G" disabled={!hasSelection || readOnly} onSelect={groupSelection}>Group selection</MenuItem>
              <MenuItem icon={<IconUngroup />} shortcut="Mod+Shift+G" disabled={!can?.ungroup || readOnly} onSelect={ungroupSelection}>Ungroup</MenuItem>
              <MenuItem icon={<IconFrame />} shortcut="Mod+Alt+G" disabled={!hasSelection || readOnly} onSelect={frameSelection}>Frame selection</MenuItem>
              <MenuItem icon={<IconWrapInSection />} shortcut="Mod+S" disabled={!can?.wrapSection || readOnly} onSelect={wrapInSection}>Wrap in new section</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconAddAutoLayout />} shortcut="Shift+A" disabled={!hasSelection || readOnly} onSelect={addAutoLayoutSelection}>Add auto layout</MenuItem>
              <MenuItem icon={<IconRemoveAutoLayout />} shortcut="Alt+Shift+A" disabled={!hasSelection || readOnly} onSelect={removeAutoLayoutSelection}>Remove auto layout</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconMask />} shortcut={CHORDS.mask} disabled={!hasSelection || readOnly} onSelect={maskSelection}>Use as mask</MenuItem>
              {BOOLEAN_OPS.map((b) => (
                <MenuItem key={b.op} icon={b.icon} shortcut={b.shortcut} disabled={!can?.boolean || readOnly} onSelect={() => booleanSelection(b.op)}>
                  {b.label}
                </MenuItem>
              ))}
              <MenuSeparator />
              <MenuItem icon={<IconFront />} shortcut={CHORDS.bringToFront} disabled={!hasSelection || readOnly} onSelect={() => reorderSelection("front")}>Bring to front</MenuItem>
              <MenuItem icon={<IconRaise />} shortcut="Mod+]" disabled={!hasSelection || readOnly} onSelect={() => reorderSelection("forward")}>Bring forward</MenuItem>
              <MenuItem icon={<IconLower />} shortcut="Mod+[" disabled={!hasSelection || readOnly} onSelect={() => reorderSelection("backward")}>Send backward</MenuItem>
              <MenuItem icon={<IconBack />} shortcut={CHORDS.sendToBack} disabled={!hasSelection || readOnly} onSelect={() => reorderSelection("back")}>Send to back</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconFlipX />} shortcut="Shift+H" disabled={!hasSelection || readOnly} onSelect={() => flipSelection("horizontal")}>Flip horizontal</MenuItem>
              <MenuItem icon={<IconFlipY />} shortcut="Shift+V" disabled={!hasSelection || readOnly} onSelect={() => flipSelection("vertical")}>Flip vertical</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconVisible />} shortcut="Mod+Shift+H" disabled={!hasSelection || readOnly} onSelect={toggleVisibleSelection}>Show / hide selection</MenuItem>
              <MenuItem icon={<IconLocked />} shortcut="Mod+Shift+L" disabled={!hasSelection || readOnly} onSelect={toggleLockedSelection}>Lock / unlock selection</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconRemoveFill />} shortcut={CHORDS.removeFill} disabled={!hasSelection || readOnly} onSelect={() => removePaintsSelection("fills")}>Remove fill</MenuItem>
              <MenuItem icon={<IconRemoveStroke />} shortcut={CHORDS.removeStroke} disabled={!hasSelection || readOnly} onSelect={() => removePaintsSelection("strokes")}>Remove stroke</MenuItem>
              <MenuItem icon={<IconSwapPaints />} shortcut={CHORDS.swapFillStroke} disabled={!hasSelection || readOnly} onSelect={swapFillStrokeSelection}>Swap fill and stroke</MenuItem>
            </MenuSubContent>
          </MenuSub>
          <MenuSub>
            <MenuSubTrigger icon={<IconText />}>Text</MenuSubTrigger>
            <MenuSubContent>
              <MenuItem icon={<IconBold />} shortcut="Mod+B" disabled={!textOn || readOnly} onSelect={() => textToggle("bold")}>Bold</MenuItem>
              <MenuItem icon={<IconItalic />} shortcut="Mod+I" disabled={!textOn || readOnly} onSelect={() => textToggle("italic")}>Italic</MenuItem>
              <MenuItem icon={<IconUnderline />} shortcut="Mod+U" disabled={!textOn || readOnly} onSelect={() => textToggle("underline")}>Underline</MenuItem>
              <MenuItem icon={<IconStrike />} shortcut="Mod+Shift+X" disabled={!textOn || readOnly} onSelect={() => textToggle("strikethrough")}>Strikethrough</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconList />} shortcut="Mod+Shift+8" disabled={!textOn || readOnly} onSelect={() => textList("bullet")}>Bulleted list</MenuItem>
              <MenuItem icon={<IconNumberedList />} shortcut="Mod+Shift+7" disabled={!textOn || readOnly} onSelect={() => textList("ordered")}>Numbered list</MenuItem>
            </MenuSubContent>
          </MenuSub>
          <MenuSub>
            <MenuSubTrigger icon={<IconAlignLeft />}>Arrange</MenuSubTrigger>
            <MenuSubContent>
              <MenuItem icon={<IconAlignLeft />} shortcut="Alt+A" disabled={!hasSelection || readOnly} onSelect={() => alignSelection("left")}>Align left</MenuItem>
              <MenuItem icon={<IconAlignCenterX />} shortcut="Alt+H" disabled={!hasSelection || readOnly} onSelect={() => alignSelection("horizontalCenter")}>Align horizontal centers</MenuItem>
              <MenuItem icon={<IconAlignRight />} shortcut="Alt+D" disabled={!hasSelection || readOnly} onSelect={() => alignSelection("right")}>Align right</MenuItem>
              <MenuItem icon={<IconAlignTop />} shortcut="Alt+W" disabled={!hasSelection || readOnly} onSelect={() => alignSelection("top")}>Align top</MenuItem>
              <MenuItem icon={<IconAlignCenterY />} shortcut="Alt+V" disabled={!hasSelection || readOnly} onSelect={() => alignSelection("verticalCenter")}>Align vertical centers</MenuItem>
              <MenuItem icon={<IconAlignBottom />} shortcut="Alt+S" disabled={!hasSelection || readOnly} onSelect={() => alignSelection("bottom")}>Align bottom</MenuItem>
              <MenuSeparator />
              <MenuItem icon={<IconDistributeX />} shortcut={CHORDS.distributeH} disabled={!can?.distribute || readOnly} onSelect={() => distributeSelection("horizontal")}>Distribute horizontal spacing</MenuItem>
              <MenuItem icon={<IconDistributeY />} shortcut={CHORDS.distributeV} disabled={!can?.distribute || readOnly} onSelect={() => distributeSelection("vertical")}>Distribute vertical spacing</MenuItem>
              <MenuItem icon={<IconTidy />} shortcut="Ctrl+Alt+T" disabled={!can?.tidy || readOnly} onSelect={tidySelection}>Tidy up</MenuItem>
            </MenuSubContent>
          </MenuSub>
          <MenuSub>
            <MenuSubTrigger icon={<IconPath />}>Vector</MenuSubTrigger>
            <MenuSubContent>
              <MenuItem icon={<IconPath />} shortcut="Enter" disabled={!oneVector || readOnly} onSelect={() => oneVector && useEditor.getState().setEditingVector(oneVector)}>Edit vector</MenuItem>
              <MenuItem icon={<IconFlatten />} shortcut="Mod+E" disabled={!can?.flatten || readOnly} onSelect={flattenSelection}>Flatten</MenuItem>
              <MenuItem icon={<IconOutlineStroke />} shortcut="Mod+Alt+O" disabled={!can?.outline || readOnly} onSelect={outlineStrokeSelection}>Outline stroke</MenuItem>
            </MenuSubContent>
          </MenuSub>
          <MenuSeparator />
          <MenuSub>
            <MenuSubTrigger icon={<IconSettings />}>Preferences</MenuSubTrigger>
            <MenuSubContent>
              <MenuItem icon={<IconSettings />} onSelect={() => void navigate({ to: "/settings/$section", params: { section: "appearance" } })}>Settings…</MenuItem>
              <MenuSeparator />
              <MenuCheckboxItem checked={keepToolSelected} onCheckedChange={(on) => useApp.getState().setKeepToolSelected(on)}>Keep tool selected after use</MenuCheckboxItem>
              <MenuCheckboxItem checked={highlightOnHover} onCheckedChange={(on) => useApp.getState().setHighlightOnHover(on)}>Highlight layers on hover</MenuCheckboxItem>
              <MenuSeparator />
              <MenuItem icon={<IconNudge />} onSelect={() => void navigate({ to: "/settings/$section", params: { section: "keyboard" } })}>Nudge amount…</MenuItem>
            </MenuSubContent>
          </MenuSub>
          <MenuSub>
            <MenuSubTrigger icon={<IconHelp />}>Help</MenuSubTrigger>
            <MenuSubContent>
              <MenuItem icon={<IconKeyboard />} shortcut={CHORDS.shortcutsPanel} onSelect={() => useShortcutsPanel.getState().toggle()}>Keyboard shortcuts</MenuItem>
              <MenuItem icon={<IconKeyboard />} onSelect={() => void navigate({ to: "/settings/$section", params: { section: "keyboard" } })}>Customize keyboard shortcuts…</MenuItem>
            </MenuSubContent>
          </MenuSub>
        </MenuContent>
      </Menu>

      {/* C-02 §5: the file name alone, protected (its project is the main menu's first item). */}
      <div className="topbar__crumb">
        {file ? (
          <>
            {renaming ? (
              <RenameField
                className="topbar__rename"
                value={file.name}
                ariaLabel="File name"
                onCommit={(name) => {
                  update.mutate({ id: file.id, patch: { name } });
                  setRenaming(false);
                }}
                onCancel={() => setRenaming(false)}
              />
            ) : (
              <button type="button" className="topbar__file u-truncate" disabled={!!issue} onClick={() => setRenaming(true)} title={issue ?? "Rename file"}>
                {file.name}
              </button>
            )}
          </>
        ) : (
          <Skeleton width="var(--ui-size-180)" height="var(--ui-size-12)" />
        )}
      </div>

      <PanelToggle side="left" />
      </div>
      <div className="topbar__actions">
        <div className="history-actions">
          <IconButton label="Undo" shortcut="Mod+Z" disabled={!canUndo} icon={<IconUndo />} onClick={() => void undo()} />
          <IconButton label="Redo" shortcut="Mod+Shift+Z" disabled={!canRedo} icon={<IconRedo />} onClick={() => void redo()} />
        </div>
        <ConnectionStatus />
        <MissingFontsButton />
        <button type="button" className="topbar__find" title="Find tools and actions" onClick={() => openCommand(true)}>
          <IconSearch aria-hidden /><span>Find tools and actions</span><Kbd shortcut={CHORDS.actions} />
        </button>
        <AttentionPill />
        <AiPills />
      </div>
      <div className="topbar__share">
        <CommentsButton fileId={file?.id} />
        <LocalLinkButton />
        <PreviewButton />
        <PanelToggle side="right" />
        <PhoneMore />
      </div>
    </header>
  );
}

/**
 * Phone (≤ editor-small, Atelier E-01b 554:158): the commands the bar no longer has room for, all
 * existing destinations. Review stays on the canvas review bar; AI chat is a tab of the inspector.
 */
function PhoneMore() {
  const open = useApp((s) => s.setCommandOpen);
  const { setVersionsPanel, setTool, setRightTab } = useEditor.getState();
  return (
    <Menu>
      <MenuTrigger asChild>
        <IconButton label="More commands" icon={<IconMore />} tooltipSide="bottom" className="topbar__more" />
      </MenuTrigger>
      <MenuContent align="end" className="topbar__more-menu">
        <MenuItem icon={<IconSearch />} shortcut={CHORDS.actions} onSelect={() => open(true)}>Find tools and actions</MenuItem>
        <MenuItem icon={<IconHistory />} onSelect={() => setVersionsPanel(true)}>Version history</MenuItem>
        <MenuItem icon={<IconComment />} shortcut="C" onSelect={() => setTool("comment")}>Comments</MenuItem>
        <MenuItem icon={<span className="pixel-companion" aria-hidden />} onSelect={() => setRightTab("ai")}>AI chat</MenuItem>
        <MenuSeparator />
        <MenuItem icon={<IconLink />} onSelect={() => void copyLocalLink()}>Copy local link</MenuItem>
        <MenuItem icon={<IconArrowUpRight />} shortcut={CHORDS.hideUi} onSelect={toggleUiVisibility}>Preview</MenuItem>
      </MenuContent>
    </Menu>
  );
}

/**
 * Hides the editor's panels and toolbars; the canvas stays editable. Not a playback mode. While a suggestion
 * waits, Accept owns the region's one brand fill, so Preview steps down to a raised key (P-01, C-01 §4.3).
 */
function PreviewButton() {
  const reviewing = usePendingRuns().length > 0;
  return (
    <Tooltip content="Preview without panels and toolbars. Editing stays on." shortcut={CHORDS.hideUi} side="bottom">
      <Button variant={reviewing ? "secondary" : "primary"} onClick={toggleUiVisibility} iconRight={<IconArrowUpRight />}>Preview</Button>
    </Tooltip>
  );
}

/** Copy local link confirms in place: the link icon turns into a check for a moment (no toast). */
function LocalLinkButton() {
  const { copied, copy } = useCopy("Couldn't copy the link");
  return <>
    <button type="button" className="local-link" onClick={() => void copy(location.origin + location.pathname)} aria-label="Copy local link">
      <CopyGlyph copied={copied} icon={<IconLink />} /><span>Copy local link</span>
    </button>
    <CopiedAnnouncement copied={copied} />
  </>;
}

async function copyLocalLink() {
  try {
    await navigator.clipboard.writeText(location.origin + location.pathname);
    toast({ title: "Local link copied" });
  } catch (err) {
    toast({ tone: "danger", title: "Couldn't copy the link", description: errorMessage(err) });
  }
}
