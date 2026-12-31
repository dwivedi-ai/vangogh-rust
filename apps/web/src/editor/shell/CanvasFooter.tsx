import { IconButton, Menu, MenuContent, MenuItem, MenuSeparator, MenuTrigger } from "@vangogh/ui";
import { IconActualSize, IconChevronDown, IconFit, IconFitSelection, IconMinus, IconPlus, IconReview, IconScope, IconZoomIn, IconZoomOut } from "@vangogh/ui/icons";
import { type ComponentProps } from "react";
import { plural } from "../../lib/text";
import { fitAll, fitSelection, zoomAt, zoomStep } from "../canvas/viewport";
import { useDoc } from "../doc/useFileSync";
import { toggleDesignCheck } from "../checks/DesignCheckPanel";
import { useEditor } from "../store";

export function CanvasFooter() {
  const selection = useEditor(s => s.selection);
  const label = useDoc(s => selection.length === 1 ? s.doc?.get(selection[0]!)?.name : null);
  const summary = selection.length ? (label || plural(selection.length, "layer")) + " selected" : "Nothing selected";
  return (
    <footer className="canvas-footer">
      <span className="u-truncate" title={summary}>{summary}</span>
      <button type="button" aria-label="Design check" onClick={toggleDesignCheck}><IconReview /><span>Design check</span></button>
      <IconButton label="Zoom out" icon={<IconMinus />} onClick={() => zoomStep(-1)} />
      <Menu>
        <MenuTrigger asChild>
          <ZoomButton />
        </MenuTrigger>
        <MenuContent align="end">
          <MenuItem icon={<IconZoomIn />} shortcut="Mod+=" onSelect={() => zoomStep(1)}>Zoom in</MenuItem>
          <MenuItem icon={<IconZoomOut />} shortcut="Mod+-" onSelect={() => zoomStep(-1)}>Zoom out</MenuItem>
          <MenuSeparator />
          <MenuItem icon={<IconActualSize />} shortcut="Shift+0" onSelect={() => zoomAt(1)}>Zoom to 100%</MenuItem>
          <MenuItem icon={<IconFit />} shortcut="Shift+1" onSelect={fitAll}>Zoom to fit</MenuItem>
          <MenuItem icon={<IconFitSelection />} shortcut="Shift+2" onSelect={fitSelection}>Zoom to selection</MenuItem>
        </MenuContent>
      </Menu>
      <IconButton label="Zoom in" icon={<IconPlus />} onClick={() => zoomStep(1)} />
      <button type="button" onClick={fitAll}><IconScope />Fit</button>
    </footer>
  );
}

/**
 * The zoom readout: its own component, so zooming (every frame of a pinch) re-renders this button,
 * not the top bar and its menus.
 */
function ZoomButton(props: ComponentProps<"button">) {
  const zoom = useEditor((s) => Math.round(s.viewport.zoom * 100));
  return (
    <button {...props} type="button" className="topbar__zoom u-num" aria-label={`Zoom ${zoom}%`}>
      {zoom}%
      <IconChevronDown />
    </button>
  );
}
