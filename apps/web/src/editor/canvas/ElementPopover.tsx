import { overlayMetrics } from "@vangogh/ui";
import type { NodeId } from "@vangogh/engine";
import { Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger } from "@vangogh/ui";
import { IconAttach, IconComment, IconCompanion, IconInspect, IconLink } from "@vangogh/ui/icons";
import { addToSession, askAiAbout, breadcrumb } from "../ai/runs";
import { commentOn } from "../comments/threads";
import { worldToScreen } from "../doc/geometry";
import { activeSession, useDoc } from "../doc/useFileSync";
import { copyElementLink } from "../clipboard/links";
import { KIND_LABEL } from "../layers/labels";
import { useEditor } from "../store";
import { useScreenRect } from "./useScreenRect";


function anchorStyle(rect: { left: number; top: number; width: number; height: number }, click: { x: number; y: number } | null) {
  if (!click) return { transform: `translate(${rect.left}px, ${rect.top}px)`, width: rect.width, height: rect.height };
  return { transform: `translate(${click.x}px, ${click.y}px)`, width: 1, height: 1 };
}

/** The Select-elements popover: Comment · Ask AI to fix… · Add to session · Inspect · Copy link. */
export function ElementPopover({ id }: { id: NodeId }) {
  const rect = useScreenRect(id);
  const at = useEditor((s) => s.popoverAt);
  const viewport = useEditor((s) => s.viewport);
  const node = useDoc((s) => s.doc?.get(id));
  const doc = useDoc((s) => s.doc);
  const isScreen = useDoc((s) => !!s.doc?.isScreen(id));
  const { openPopover, setRightTab } = useEditor.getState();
  if (!rect || !node || !doc) return null;
  const kind = isScreen ? "Screen" : KIND_LABEL[node.kind];

  return (
    <Menu open modal={false} onOpenChange={(o) => !o && openPopover(null)}>
      <MenuTrigger asChild>
        {/* Opens where the element was clicked (like Figma), so big elements don't push it off-screen. */}
        <span className="cv-anchor" data-overlay style={anchorStyle(rect, at ? worldToScreen(viewport, at) : null)} />
      </MenuTrigger>
      <MenuContent side="bottom" align="start" sideOffset={overlayMetrics.edge} className="el-popover" onCloseAutoFocus={(e) => e.preventDefault()}>
        <div className="el-popover__head">
          <div className="el-popover__title u-truncate">{node.name}</div>
          <div className="el-popover__sub u-truncate">
            {kind} in {breadcrumb(doc, id)}
          </div>
        </div>
        <MenuItem icon={<IconComment />} shortcut="C" onSelect={() => commentOn(id)}>
          Comment
        </MenuItem>
        <MenuItem icon={<IconCompanion />} tone="ai" shortcut="Mod+Enter" onSelect={() => askAiAbout(id)}>
          Ask AI to fix…
        </MenuItem>
        <MenuItem icon={<IconAttach />} onSelect={() => addToSession(id)}>
          Add to session
        </MenuItem>
        <MenuItem icon={<IconInspect />} onSelect={() => setRightTab("inspect")}>
          Inspect properties
        </MenuItem>
        <MenuSeparator />
        <MenuItem
          icon={<IconLink />}
          onSelect={() => {
            const fileId = activeSession()?.fileId;
            if (fileId) copyElementLink(fileId, id);
          }}
        >
          Copy link to element
        </MenuItem>
      </MenuContent>
    </Menu>
  );
}
